//! Parsing and raw fact extraction for Python sources.

use ruff_python_ast::{Expr, ModModule, PySourceType, Stmt};
use ruff_python_parser::Parsed;
use ruff_text_size::Ranged;

use agentcanary_core::model::{SourceId, Span};

use crate::ImportTable;

/// How a file was parsed and what raw facts were extracted from it.
#[derive(Debug)]
pub struct Module {
    /// Handle for the parsed source text inside one `SourceManager`.
    source: SourceId,
    /// Full parse result, including any syntax errors.
    parsed: Parsed<ModModule>,
    /// Import bindings extracted from the module body.
    imports: ImportTable,
    /// Top-level and nested function definitions, in source order.
    functions: Vec<FunctionInfo>,
    /// Every call expression in the module, in source order.
    calls: Vec<CallSite>,
}

impl Module {
    /// Parses `text` and extracts raw facts. Syntax errors are kept on the
    /// returned `Module` (see [`Module::syntax_errors`]); this never fails.
    #[must_use]
    pub fn new(source: SourceId, text: &str, source_type: PySourceType) -> Self {
        Self::from_parts(source, text, source_type)
    }

    /// Parses an already-stored source and extracts raw facts.
    #[must_use]
    pub fn from_parts(source: SourceId, text: &str, source_type: PySourceType) -> Self {
        // Parsing recursion is driven by input nesting; ruff's parser only
        // grows the stack inside a few constructs, so run it on a
        // stacker-grown segment like ruff's own tests do (`stacker::grow`,
        // not `maybe_grow`: the remaining-space probe reflects the original
        // thread stack and would run deep files without growing).
        let parsed = stacker::grow(crate::engine::STACK_GROW_SIZE, || {
            ruff_python_parser::parse_unchecked_source(text, source_type)
        });
        let mut imports = ImportTable::default();
        collect_imports(parsed.syntax().body.as_slice(), &mut imports);
        collect_rebindings(parsed.syntax().body.as_slice(), &mut imports);
        let functions = collect_functions(parsed.syntax().body.as_slice());
        let calls = collect_calls(parsed.syntax().body.as_slice());
        Self {
            source,
            parsed,
            imports,
            functions,
            calls,
        }
    }

    /// The parsed module AST.
    pub fn ast(&self) -> &ModModule {
        self.parsed.syntax()
    }

    /// Handle for this module's source text.
    pub fn source(&self) -> SourceId {
        self.source
    }

    /// Syntax errors found while parsing, as `(message, range)` pairs. The
    /// range is half-open byte offsets into the source text and stays byte
    /// accurate for any input encoding, including CRLF line endings.
    pub fn syntax_errors(&self) -> Vec<(String, Span)> {
        let mut errors = Vec::new();
        for error in self.parsed.errors() {
            errors.push((error.to_string(), convert_span(error.range())));
        }
        for error in self.parsed.unsupported_syntax_errors() {
            errors.push((error.to_string(), convert_span(error.range())));
        }
        errors
    }

    /// True when the module parsed without syntax errors.
    pub fn has_syntax_errors(&self) -> bool {
        self.parsed.has_syntax_errors()
    }

    /// Import binding table extracted from the module.
    pub fn imports(&self) -> &ImportTable {
        &self.imports
    }

    /// Function facts collected from the syntax tree.
    pub fn functions(&self) -> &[FunctionInfo] {
        &self.functions
    }

    /// Call sites collected from the syntax tree.
    pub fn calls(&self) -> &[CallSite] {
        &self.calls
    }

    /// Resolves how the local name `root` (the first segment of a dotted
    /// reference) is bound, as of `at` (byte offset of the use site).
    ///
    /// Returns `Some(qualified)` for an import binding or a re-export chain
    /// rooted at one, `None` when the name is unbound, shadowed, or bound
    /// later than `at` (use-before-import).
    #[must_use]
    pub fn binding_at(&self, root: &str, at: usize) -> Option<&str> {
        self.imports.binding_at(root, at)
    }

    /// Like [`Module::binding_at`] but ignores positions and shadowing; the
    /// last binding wins. Used to follow re-export chains to their source.
    #[must_use]
    pub fn binding_anywhere(&self, root: &str) -> Option<&str> {
        self.imports.binding_anywhere(root)
    }

    /// Like [`Module::binding_at`] but distinguishing three root states, so
    /// engine resolution can shadow on rebindings to opaque values:
    /// `None` when the root is unbound at `at` (a builtin or dynamic use),
    /// `Some(None)` when it is bound to a statically opaque value, and
    /// `Some(Some(qualified))` for an import binding or re-export chain.
    #[must_use]
    pub fn binding_target_at(&self, root: &str, at: usize) -> Option<Option<&str>> {
        self.imports.binding_target_at(root, at)
    }
}

/// One call expression found in the module.
#[derive(Debug)]
pub struct CallSite {
    /// Half-open byte range covering the whole `ExprCall` node.
    pub span: Span,
    /// Half-open byte range covering the callee expression (`func`).
    pub func_span: Span,
}

/// Facts about one function definition.
#[derive(Debug)]
pub struct FunctionInfo {
    /// Half-open byte range covering the whole `StmtFunctionDef` node.
    pub span: Span,
    /// The function's simple name.
    pub name: String,
    /// Names of the function's parameters, including `*args`/`**kwargs`.
    pub parameters: Vec<String>,
    /// Enclosing class names, outermost first; empty for free functions.
    pub class_path: Vec<String>,
}

/// Converts a ruff byte range to the workspace span representation.
pub(crate) fn convert_span(range: ruff_text_size::TextRange) -> Span {
    Span::new(usize::from(range.start()), usize::from(range.end()))
}

/// Collects import bindings by walking statements in source order inside
/// `scope_end` (the end offset of the enclosing scope, `None` at module
/// level). Each binding carries its position, so use sites only see
/// bindings textually before them within their own scope.
#[allow(clippy::too_many_lines)]
fn collect_imports(suite: &[Stmt], imports: &mut ImportTable) {
    // One entry per body entered, `Some(scope end)` for a function or
    // class body; the traversal's `ExitScope` pops one, and the recorded
    // scope ends stay attached to the bindings made inside.
    let mut open_scopes: Vec<Option<usize>> = Vec::new();
    let _ = crate::walk::walk(suite, &mut |event| {
        match event {
            crate::walk::Event::Node(crate::walk::Node::Stmt(Stmt::Import(import_stmt))) => {
                for alias in &import_stmt.names {
                    let local = alias.asname.as_ref().map_or_else(
                        || import_module_base(alias.name.as_str()).unwrap_or(alias.name.as_str()),
                        ruff_python_ast::Identifier::as_str,
                    );
                    imports.record(
                        local,
                        convert_span(alias.range()),
                        Some(alias.name.as_str().to_owned()),
                        open_scopes.last().copied().flatten(),
                    );
                }
            }
            crate::walk::Event::Node(crate::walk::Node::Stmt(Stmt::ImportFrom(import_from))) => {
                let base = if import_from.level == 0 {
                    import_from.module.as_ref().map(|m| m.as_str().to_owned())
                } else {
                    let dots = relative_base(import_from.level);
                    let base = import_from
                        .module
                        .as_ref()
                        .map(|module| format!("{dots}{}", module.as_str()));
                    Some(base.unwrap_or(dots))
                };
                let Some(base) = base else {
                    return std::ops::ControlFlow::Continue(());
                };
                for alias in &import_from.names {
                    if alias.name.as_str() == "*" {
                        continue;
                    }
                    let local = alias
                        .asname
                        .as_ref()
                        .map_or_else(|| alias.name.as_str(), ruff_python_ast::Identifier::as_str);
                    imports.record(
                        local,
                        convert_span(alias.range()),
                        Some(format!("{}.{}", base, alias.name.as_str())),
                        open_scopes.last().copied().flatten(),
                    );
                }
            }
            crate::walk::Event::Node(crate::walk::Node::Stmt(Stmt::FunctionDef(function))) => {
                open_scopes.push(Some(usize::from(function.range().end())));
            }
            crate::walk::Event::Node(crate::walk::Node::Stmt(Stmt::ClassDef(class))) => {
                open_scopes.push(Some(usize::from(class.range().end())));
            }
            crate::walk::Event::ExitScope => {
                open_scopes.pop();
            }
            crate::walk::Event::Node(_) => {}
        }
        std::ops::ControlFlow::Continue(())
    });
}

/// Local name bound by `import a.b` (`a`) and `import a.b as c` (`c`).
fn import_module_base(module: &str) -> Option<&str> {
    module.split('.').next()
}

/// Dots standing in for a relative import's `level` (`level=2` gives `".."`).
fn relative_base(level: u32) -> String {
    ".".repeat(usize::try_from(level).unwrap_or(2))
}

/// Collects function facts by walking statements, tracking class scope.
/// Iterative: the traversal's heap work stack absorbs input nesting.
fn collect_functions(suite: &[Stmt]) -> Vec<FunctionInfo> {
    let mut functions = Vec::new();
    let mut class_path: Vec<String> = Vec::new();
    // One entry per body entered: `Some(class name)` for a class body,
    // `None` for a function body; popped on `ExitScope`.
    let mut entered_bodies: Vec<Option<String>> = Vec::new();
    let _ = crate::walk::walk(suite, &mut |event| {
        match event {
            crate::walk::Event::Node(crate::walk::Node::Stmt(Stmt::FunctionDef(function))) => {
                let mut parameters = Vec::new();
                for parameter in function.parameters.iter_non_variadic_params() {
                    parameters.push(parameter.parameter.name.as_str().to_owned());
                }
                if let Some(vararg) = function.parameters.vararg.as_ref() {
                    parameters.push(format!("*{}", vararg.name.as_str()));
                }
                if let Some(kwarg) = &function.parameters.kwarg {
                    parameters.push(format!("**{}", kwarg.name.as_str()));
                }
                functions.push(FunctionInfo {
                    span: convert_span(function.range()),
                    name: function.name.as_str().to_owned(),
                    parameters,
                    class_path: class_path.clone(),
                });
                entered_bodies.push(None);
            }
            crate::walk::Event::Node(crate::walk::Node::Stmt(Stmt::ClassDef(class))) => {
                let name = class.name.as_str().to_owned();
                class_path.push(name.clone());
                entered_bodies.push(Some(name));
            }
            crate::walk::Event::ExitScope => {
                if entered_bodies.pop().is_some() {
                    let _ = class_path.pop();
                }
            }
            crate::walk::Event::Node(_) => {}
        }
        std::ops::ControlFlow::Continue(())
    });
    functions
}

/// Collects every call expression with the shared iterative traversal.
fn collect_calls(suite: &[Stmt]) -> Vec<CallSite> {
    let mut calls = Vec::new();
    let _ = crate::walk::walk(suite, &mut |event| {
        if let crate::walk::Event::Node(crate::walk::Node::Expr(ruff_python_ast::Expr::Call(
            call,
        ))) = event
        {
            calls.push(CallSite {
                span: convert_span(call.range()),
                func_span: convert_span(call.func.range()),
            });
        }
        std::ops::ControlFlow::Continue(())
    });
    calls
}

#[allow(clippy::too_many_lines)]
/// Walks top-level simple assignments and merges them into the binding
/// timeline:
///
/// - `x = <non-name expression>` shadows any earlier import of `x` from the
///   assignment's position onward (recorded as a binding with no target).
/// - `x = a.b` where the chain roots at a bound name records a re-export
///   binding for `x` referring to the resolved source of `a.b`.
///
/// Assignments inside functions and classes are skipped: they may shadow
/// lexically there but never affect module-level resolution. Iterative via
/// the shared traversal; only top-level statements are read, which the
/// traversal reports in order before any nested body.
fn collect_rebindings(suite: &[Stmt], imports: &mut ImportTable) {
    for stmt in suite {
        if let Stmt::Assign(assign) = stmt {
            let value_path_result = value_path(&assign.value);
            for target in &assign.targets {
                if let Expr::Name(name) = target {
                    let at = convert_span(name.range());
                    let resolved = value_path_result.as_ref().and_then(|path| {
                        let root = path.split('.').next().unwrap_or(path);
                        imports
                            .binding_anywhere(root)
                            .map(|qualified| join_path(qualified, &path[root.len()..]))
                    });
                    imports.record(name.id.as_str(), at, resolved, None);
                }
            }
        }
    }
}

/// Returns the dotted name an expression denotes if it is a plain name or
/// attribute chain rooted at a name: `Some("a.b.c")`. Anything else
/// (literals, calls, subscripts, f-strings) gives `None`. Iterative: the
/// work stack absorbs arbitrary attribute-chain depth.
fn value_path(expr: &Expr) -> Option<String> {
    let mut segments: Vec<&str> = Vec::new();
    let mut current = Some(expr);
    while let Some(node) = current {
        match node {
            Expr::Name(name) => {
                segments.push(name.id.as_str());
                current = None;
            }
            Expr::Attribute(attribute) => {
                segments.push(attribute.attr.as_str());
                current = Some(&attribute.value);
            }
            _ => return None,
        }
    }
    Some(segments.into_iter().rev().collect::<Vec<_>>().join("."))
}

/// Joins a resolved base with the attribute suffix that followed it in the
/// source path (`suffix` starts with `.` or is empty).
#[must_use]
pub(crate) fn join_path(qualified: &str, suffix: &str) -> String {
    let mut result = String::with_capacity(qualified.len() + suffix.len());
    result.push_str(qualified);
    result.push_str(suffix);
    result
}
