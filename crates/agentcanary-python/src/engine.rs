//! The v2 Python engine: per-call facts with IR origins.
//!
//! [`Engine`] parses a set of files, resolves import bindings through
//! [`crate::module::Module`], and exposes one [`Function`] per function
//! definition, nested definitions included, plus one synthetic [`Function`]
//! named `"<module>"` per file whose scope is the module body, placed first
//! among that file's functions. A function's calls and returns
//! are walked call by call, in source order, against the alias state
//! produced by the assignments made before the call in the same scope,
//! joined with the module-level bindings assigned before the `def` (a
//! parameter shadows a module-level binding of the same name).
//! Origins come from [`agentcanary_core::ir::Origin`], recognized from syntax
//! alone and refined by adapter marks, within the node and depth budgets
//! [`crate::flow::NODE_BUDGET`] and [`crate::flow::MAX_DEPTH`].

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use agentcanary_core::ir::{FlowKind, LoopBound, Origin, OriginSet, Sink};
use agentcanary_core::model::{SourceId, Span};
use ruff_python_ast::{Expr, PySourceType, Stmt};
use ruff_text_size::Ranged;
use serde::{Deserialize, Serialize};

use crate::credential_shape::{
    has_provider_prefix, is_model_provider_key, is_placeholder_literal, is_secret_shaped_name,
    looks_like_name_or_label, name_rejects_credential,
};
use crate::module::{Module, convert_span};

/// One syntax error with its byte range. The AST is kept and the file is
/// still analysed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyntaxIssue {
    /// Half-open byte range of the offending input.
    pub span: Span,
    /// Parser message.
    pub message: String,
}

/// Opaque index of a function, valid for one [`Engine`]. Only an engine
/// hands these out, so a caller cannot forge an invalid handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FunctionId(u32);

/// Opaque index of one call expression, valid for one [`Engine`]. Only an
/// engine hands these out, so a caller cannot forge an invalid handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CallId(u32);

/// Name of the synthetic [`Function`] that carries each file's module
/// body. It cannot collide with a real function name, which Python
/// forbids as an identifier.
pub const MODULE_FUNCTION_NAME: &str = "<module>";

/// One declared parameter of a function.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parameter {
    /// The parameter name as written.
    pub name: String,
    /// The annotation as written, when the parameter is annotated.
    pub annotation: Option<String>,
}

/// One function definition collected from a module, nested definitions
/// included, or one file's synthetic module-body scope.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Function {
    /// Stable handle for [`Engine::function`] and adapter marks.
    pub id: FunctionId,
    /// Source file the function was parsed from.
    pub source: SourceId,
    /// Half-open byte range covering the whole `def` statement, or the
    /// whole file (byte 0 to the end of the source text) for the
    /// module-body scope.
    pub span: Span,
    /// The function's simple name, or [`MODULE_FUNCTION_NAME`] for the
    /// module-body scope.
    pub name: String,
    /// Declared parameters in source order, including `*args`/`**kwargs`;
    /// empty for the module-body scope.
    pub parameters: Vec<Parameter>,
    /// Enclosing class names, outermost first; empty for free functions
    /// and for the module-body scope.
    pub class_path: Vec<String>,
}

impl Function {
    /// True when this [`Function`] is the synthetic module-body scope.
    #[must_use]
    pub fn is_module(&self) -> bool {
        self.name == MODULE_FUNCTION_NAME
    }

    /// Facts for every call in this function body, in source order. Each
    /// call sees only the local bindings made before it in the same scope.
    /// For the module-body scope, the module's own statements' calls, in
    /// source order.
    #[must_use]
    pub fn calls(&self, engine: &Engine) -> Vec<CallInfo> {
        engine.call_infos(self)
    }

    /// Facts for every `return <expr>` statement in this function body, in
    /// source order; a bare `return` is skipped. Always empty for the
    /// module-body scope: a bare `return` at module level is not valid
    /// Python.
    #[must_use]
    pub fn returns(&self, engine: &Engine) -> Vec<ReturnInfo> {
        engine.return_infos(self)
    }

    /// Spans of assignments whose value is a secret read (environment or a
    /// recognized secret store), in source order.
    #[must_use]
    pub fn assignments_to_secret(&self, engine: &Engine) -> Vec<Span> {
        engine.secret_assignments(self)
    }

    /// Facts for every attribute assignment in this function body, in
    /// source order: `obj.attr = <expr>`, annotated attribute assignments,
    /// and tuple unpacking where every target is an attribute.
    #[must_use]
    pub fn attribute_assignments(&self, engine: &Engine) -> Vec<AttributeAssignment> {
        engine.attribute_assignments(self)
    }
}

/// Facts about one argument of one call.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArgInfo {
    /// Keyword name, `None` for a positional argument.
    pub name: Option<String>,
    /// Half-open byte range covering the argument expression.
    pub span: Span,
    /// Where the argument's value may come from, with adapter marks
    /// applied; empty when untracked.
    pub origins: OriginSet,
    /// How the value travels from its origin to this position.
    pub flow: FlowKind,
    /// Source text of a literal argument, unless the argument is
    /// secret-shaped; credentials are never exposed as text.
    pub value_text: Option<String>,
    /// True for the receiver of a method call that a sink entry selects (`path.unlink()`): it
    /// comes after the written arguments and is not one of them.
    #[serde(default)]
    pub receiver: bool,
}

/// Facts about one call inside a function.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallInfo {
    /// Stable handle for adapter marks.
    pub id: CallId,
    /// Half-open byte range covering the whole call.
    pub span: Span,
    /// Resolved qualified name of the callee, the written path for
    /// unbound builtins such as `open`, and `None` when shadowed or
    /// dynamic.
    pub qualname: Option<String>,
    /// The method name of `x.method(..)`, whatever `x` is.
    #[serde(default)]
    pub method: Option<String>,
    /// Arguments in source order, positional first, keywords after.
    pub arguments: Vec<ArgInfo>,
    /// The dangerous operation this call performs, from its qualified name
    /// or, for method calls, from its resolved base object or the method
    /// name alone when the method is unambiguous for exactly one sink.
    pub sink: Option<Sink>,
    /// Bound state of the enclosing loops; [`LoopBound::Unbounded`] wins
    /// when any enclosing loop is unbounded, [`LoopBound::NotInLoop`]
    /// outside loops.
    pub in_loop: LoopBound,
}

/// Facts about one `return <expr>` inside a function.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReturnInfo {
    /// Half-open byte range covering the returned expression.
    pub span: Span,
    /// Where the returned value comes from, with adapter marks applied.
    /// Tool-marked functions retain [`Origin::Secret`] when the returned
    /// value is a secret; other values are classified as tool results.
    pub origins: OriginSet,
    /// How the value travels from its origin to the return.
    pub flow: FlowKind,
}

/// Facts about one attribute assignment: `obj.attr = <expr>`, an annotated
/// `obj.attr: T = <expr>`, or a tuple unpacking where every target is an
/// attribute. The written target chain is the dotted path as it appears in
/// the source; `qualname` additionally resolves the base name when it is
/// bound to a constructor call (`client = OpenAI()` makes
/// `client.timeout` resolve against `openai.OpenAI`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttributeAssignment {
    /// The written attribute chain, e.g. `resp.timeout`.
    pub target: String,
    /// The qualified name when the base resolves through a constructor
    /// binding or an import, e.g. `openai.OpenAI.timeout`; `None` when the
    /// base is not statically resolvable.
    pub qualname: Option<String>,
    /// Source text of a literal value, unless the target is secret-shaped;
    /// credentials are never exposed as text.
    pub value_text: Option<String>,
    /// True when the value expression is the `None` literal.
    pub value_is_none: bool,
    /// Where the assigned value comes from, non-`Unknown` only when the
    /// value expression carries a tracked origin.
    pub origins: OriginSet,
    /// Byte range covering the whole assignment statement.
    pub span: Span,
}

/// A string literal shaped like a real credential (a provider prefix or a
/// high-entropy token) that was passed under a credential-named keyword or
/// assigned to a credential-shaped name and is not itself a name or a
/// label. The literal value itself is never part of the report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HardcodedCredential {
    /// The source file the credential was found in.
    pub source: SourceId,
    /// Byte range of the string literal in the source.
    pub literal_span: Span,
    /// The keyword or variable name that received the literal.
    pub parameter: String,
    /// Byte range of the assignment statement or keyword the literal was
    /// passed in.
    pub span: Span,
}

use crate::facts::is_credential_keyword;

// ---------- Engine ----------

/// The per-file work of [`Engine::add_file`] that needs no engine state: run in parallel by
/// [`Engine::add_files`]. Call ids count from 0 and are offset at registration.
struct ParsedFile {
    module: Module,
    issues: Vec<SyntaxIssue>,
    call_ids: HashMap<Span, CallId>,
    call_count: u32,
    raw_functions: Vec<RawFunction>,
}

impl ParsedFile {
    fn new(source: SourceId, path: &str, text: &str) -> ParsedFile {
        let module = Module::new(source, text, source_type_for_path(path));
        let issues = module
            .syntax_errors()
            .into_iter()
            .map(|(message, span)| SyntaxIssue { span, message })
            .collect();
        let mut call_count = 0;
        let call_ids = collect_call_ids(&mut call_count, module.ast());
        let raw_functions = collect_raw_functions(module.ast());
        ParsedFile {
            module,
            issues,
            call_ids,
            call_count,
            raw_functions,
        }
    }
}

/// One parsed file inside the engine, with its resolution module and per-call handles.
#[derive(Debug)]
struct EngineFile {
    source: SourceId,
    /// Parsing, import bindings and syntax errors for this file; shared with framework recognition.
    module: Arc<Module>,
    /// Per call-node span, the stable [`CallId`] handed out for it.
    call_ids: HashMap<Span, CallId>,
    /// The structure of the file's functions, computed on the first fact read.
    structure: OnceLock<crate::facts::FileStructure>,
}

/// Lowered, typed IR per file and the engine-typed callee of each call.
type TypedIrs = (
    Vec<crate::ir_lower::FileIr>,
    HashMap<(SourceId, Span), String>,
);

/// Owns parsing, resolution and flow for a set of files.
#[derive(Debug, Default)]
pub struct Engine {
    sources: crate::source::SourceManager,
    files: Vec<EngineFile>,
    /// Every function of every file, in registration order; [`FunctionId`]
    /// indexes this vector densely.
    functions: Vec<Function>,
    next_call_id: u32,
    /// Adapter overrides of per-call-result origins.
    call_marks: HashMap<CallId, Origin>,
    /// Functions the adapter marked as tools, by their function ids.
    tool_functions: HashSet<FunctionId>,
    http_handlers: HashSet<FunctionId>,
    /// The marked tools by simple name, so a callee is matched against same-named tools only.
    tool_names: HashMap<String, Vec<FunctionId>>,
    /// True while the adapters set their marks: the graph is built once, after the last mark,
    /// so reads in this window carry no origins.
    marking: bool,
    /// The graph engine's rows, built on first read and dropped by every mark.
    graph_rows: OnceLock<Arc<crate::graph_engine::GraphRows>>,
    /// Types for calls the engine's own resolution leaves unresolved (ty, set by the CLI). Taken
    /// and freed once the IRs are typed: nothing asks it again.
    type_oracle: std::sync::Mutex<Option<Arc<dyn crate::types::TypeOracle>>>,
    /// The lowered and typed IR per file. Marks do not change it, so it outlives `graph_rows`.
    typed_irs: OnceLock<TypedIrs>,
}

impl Drop for Engine {
    fn drop(&mut self) {
        // Each held `Parsed` tree is as deep as the input file's nesting
        // was, and dropping it is itself recursive drop glue. The drop
        // always runs on a freshly grown stack segment (`stacker::grow`,
        // not `maybe_grow`: the remaining-space probe reflects the
        // original thread stack and would under-estimate what a deep tree
        // needs). One file at a time; the file moved into the closure is
        // destroyed there, on the grown stack.
        while let Some(file) = self.files.pop() {
            stacker::grow(STACK_GROW_SIZE, || {
                let owned: Option<EngineFile> = Some(file);
                drop(owned);
            });
        }
    }
}

/// Byte size of the stack segment the engine parses and drops trees on.
/// Deeply nested Python files need more than a default thread stack; the
/// segment is mapped lazily and released when the region exits.
pub(crate) const STACK_GROW_SIZE: usize = 64 * 1024 * 1024;

impl Engine {
    /// Creates an empty engine.
    #[must_use]
    pub fn new() -> Engine {
        Engine::default()
    }

    /// Parses `text` under `path`, registers it and returns its source id
    /// with the syntax issues found. The AST is kept and the file is fully
    /// analysed even when it has syntax issues.
    pub fn add_file(&mut self, path: &str, text: &str) -> (SourceId, Vec<SyntaxIssue>) {
        let source = SourceId(u32::try_from(self.sources.len()).unwrap_or(u32::MAX));
        let parsed = ParsedFile::new(source, path, text);
        self.register(path, text, parsed)
    }

    /// [`Engine::add_file`] for every `(path, text)`, parsing on worker threads; ids and
    /// results are the same as adding the files one by one in order.
    pub fn add_files(&mut self, files: &[(&str, &str)]) -> Vec<(SourceId, Vec<SyntaxIssue>)> {
        let base = self.sources.len();
        let indexed: Vec<(usize, &(&str, &str))> = files.iter().enumerate().collect();
        let parsed = crate::par_map(&indexed, |&(i, &(path, text))| {
            let source = SourceId(u32::try_from(base + i).unwrap_or(u32::MAX));
            ParsedFile::new(source, path, text)
        });
        files
            .iter()
            .zip(parsed)
            .map(|(&(path, text), parsed)| self.register(path, text, parsed))
            .collect()
    }

    fn register(
        &mut self,
        path: &str,
        text: &str,
        parsed: ParsedFile,
    ) -> (SourceId, Vec<SyntaxIssue>) {
        let ParsedFile {
            module,
            issues,
            call_ids,
            call_count,
            raw_functions,
        } = parsed;
        let source = self.sources.add(path, text);
        debug_assert_eq!(source, module.source());
        let base = self.next_call_id;
        self.next_call_id = self.next_call_id.saturating_add(call_count);
        let call_ids = call_ids
            .into_iter()
            .map(|(span, CallId(id))| (span, CallId(base.saturating_add(id))))
            .collect();

        // The module body comes first among the file's functions so that
        // module facts stay reachable through the plain [`Function`] API.
        let module_id = FunctionId(u32::try_from(self.functions.len()).unwrap_or(u32::MAX));
        self.functions.push(Function {
            id: module_id,
            source,
            span: Span::new(0, text.len()),
            name: MODULE_FUNCTION_NAME.to_owned(),
            parameters: Vec::new(),
            class_path: Vec::new(),
        });

        for raw in raw_functions {
            let id = FunctionId(u32::try_from(self.functions.len()).unwrap_or(u32::MAX));
            let parameters = raw
                .parameters
                .into_iter()
                .map(|(name, annotation_span)| Parameter {
                    name,
                    annotation: annotation_span.map(|span| text[span.start..span.end].to_owned()),
                })
                .collect();
            self.functions.push(Function {
                id,
                source,
                span: raw.span,
                name: raw.name,
                parameters,
                class_path: raw.class_path,
            });
        }

        self.typed_irs = OnceLock::new();
        self.files.push(EngineFile {
            source,
            module: Arc::new(module),
            call_ids,
            structure: OnceLock::new(),
        });
        (source, issues)
    }

    /// Sets the type oracle asked about unresolved calls when the graph is built.
    pub fn set_type_oracle(&mut self, oracle: Arc<dyn crate::types::TypeOracle>) {
        self.type_oracle = std::sync::Mutex::new(Some(oracle));
        self.typed_irs = OnceLock::new();
        self.graph_rows = OnceLock::new();
    }

    /// Opens the marking window: the adapters read facts and set marks; nothing builds the graph.
    pub fn begin_marks(&mut self) {
        self.marking = true;
    }

    /// Closes the marking window. The graph is built on the next read, with every mark applied.
    pub fn end_marks(&mut self) {
        self.marking = false;
        self.graph_rows = OnceLock::new();
    }

    /// True when graph facts may be read (the adapters are not setting marks).
    fn graph_active(&self) -> bool {
        !self.marking
    }

    /// The lowered IR of every file, typed through the engine's resolution and the oracle, and
    /// the callees the engine typed itself; built once.
    fn typed_irs(&self) -> &TypedIrs {
        self.typed_irs.get_or_init(|| {
            let t_lower = std::time::Instant::now();
            let modules: Vec<&Module> = self.files.iter().map(|file| &*file.module).collect();
            let mut irs = crate::ir_lower::lower_files(&modules);
            crate::graph_engine::phase("lowering", t_lower);
            let mut typed: HashMap<(SourceId, Span), String> = HashMap::new();
            for function in &self.functions {
                if let Some(structure) = self.structure(function) {
                    for call in &structure.calls {
                        if let Some(name) = &call.qualname {
                            typed.insert((function.source, call.span), name.clone());
                        }
                    }
                }
            }
            let sources: Vec<SourceId> = self.files.iter().map(|f| f.source).collect();
            crate::types::resolve_with_typing(&mut irs, &sources, &typed);
            let oracle = self
                .type_oracle
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(oracle) = oracle {
                let t_types = std::time::Instant::now();
                let paths: Vec<&str> = self
                    .files
                    .iter()
                    .map(|f| self.sources.path(f.source))
                    .collect();
                let texts: Vec<&str> = self
                    .files
                    .iter()
                    .map(|f| self.sources.text(f.source))
                    .collect();
                crate::types::resolve_with_oracle(&mut irs, &paths, &texts, oracle.as_ref());
                // The ty database is large and slow to drop: freed off the scan's thread.
                std::thread::spawn(move || drop(oracle));
                crate::graph_engine::phase("types", t_types);
            }
            (irs, typed)
        })
    }

    /// The graph engine's rows over every registered file, with the adapter marks applied. A
    /// graph failure leaves no rows: facts then carry no origins.
    #[must_use]
    pub fn graph_rows(&self) -> Arc<crate::graph_engine::GraphRows> {
        use crate::graph_engine::{GraphFile, Marks};
        Arc::clone(self.graph_rows.get_or_init(|| {
            let (irs, typed) = self.typed_irs();
            let files: Vec<GraphFile<'_>> = self
                .files
                .iter()
                .zip(irs)
                .map(|(file, ir)| GraphFile {
                    ir,
                    path: self.sources.path(file.source),
                    text: self.sources.text(file.source),
                    module: &file.module,
                })
                .collect();
            let mut marks = Marks {
                typed_callees: typed.clone(),
                ..Marks::default()
            };
            for file in &self.files {
                for (span, id) in &file.call_ids {
                    if let Some(origin) = self.call_marks.get(id) {
                        marks.call_origins.insert((file.source, *span), *origin);
                    }
                }
            }
            for id in &self.tool_functions {
                if let Some(function) = self.function(*id) {
                    marks
                        .tool_functions
                        .insert((function.source, function.span));
                }
            }
            for id in &self.http_handlers {
                if let Some(function) = self.function(*id) {
                    marks.http_handlers.insert((function.source, function.span));
                }
            }
            Arc::new(crate::graph_engine::analyze(&files, &marks))
        }))
    }

    /// Overrides the origin of one call's result for every later consumer.
    pub fn mark_call_origin(&mut self, call: CallId, origin: Origin) {
        self.call_marks.insert(call, origin);
        self.invalidate_marked_facts();
    }

    /// Marks a function as an HTTP route handler: its parameters carry [`Origin::HttpInput`].
    pub fn mark_http_handler(&mut self, function: FunctionId) {
        self.http_handlers.insert(function);
        self.invalidate_marked_facts();
    }

    /// True for a function marked as an HTTP route handler.
    #[must_use]
    pub fn is_http_handler(&self, function: FunctionId) -> bool {
        self.http_handlers.contains(&function)
    }

    /// Marks a function as a tool: its parameters become model-supplied
    /// arguments and its returns carry [`Origin::ToolResult`].
    pub fn mark_tool_function(&mut self, function: FunctionId) {
        if self.tool_functions.insert(function)
            && let Some(found) = self.function(function)
        {
            let name = found.name.clone();
            self.tool_names.entry(name).or_default().push(function);
        }
        self.invalidate_marked_facts();
    }

    /// Marks change what the graph derives, so the solved graph is dropped.
    fn invalidate_marked_facts(&mut self) {
        self.graph_rows = OnceLock::new();
    }

    /// The sink kind this engine assigned to `call`, mirroring
    /// [`CallInfo::sink`]. `None` when the call was not collected by one of
    /// this engine's scopes or performs no modelled dangerous operation.
    #[must_use]
    pub fn sink_of_call(&self, call: &CallInfo) -> Option<Sink> {
        call.sink
    }

    /// Every collected function, in registration order: for each file, its
    /// [`MODULE_FUNCTION_NAME`] scope first, then the file's real
    /// functions in source order.
    #[must_use]
    pub fn functions(&self) -> &[Function] {
        &self.functions
    }

    /// Every function defined in `source`, in registration order; the
    /// file's module-body scope comes first, then its real functions in
    /// source order.
    #[must_use]
    pub fn functions_in(&self, source: SourceId) -> Vec<&Function> {
        self.functions
            .iter()
            .filter(|function| function.source == source)
            .collect()
    }

    /// The function registered under `id`, or `None` if `id` was not produced
    /// by this engine.
    #[must_use]
    pub fn function(&self, id: FunctionId) -> Option<&Function> {
        usize::try_from(id.0)
            .ok()
            .and_then(|slot| self.functions.get(slot))
    }

    /// The text this engine keeps for `source`.
    #[must_use]
    pub fn source_text(&self, source: SourceId) -> &str {
        self.sources.text(source)
    }

    /// The engine's parse of `source`, shared rather than parsed again.
    #[must_use]
    pub fn shared_module(&self, source: SourceId) -> Option<Arc<Module>> {
        self.file_for(source).map(|file| Arc::clone(&file.module))
    }

    /// Path associated with a source in this engine.
    #[must_use]
    pub fn source_path(&self, source: SourceId) -> &str {
        self.sources.path(source)
    }

    /// The substring of the registered source covered by `span`.
    #[must_use]
    pub fn source_slice(&self, source: SourceId, span: Span) -> Option<&str> {
        self.sources.slice(source, span)
    }

    /// The source text of the string literal covered by `span`, when that
    /// span wraps one. Adapters may inspect a literal only after deciding
    /// it is not sensitive.
    #[must_use]
    pub fn literal_text(&self, source: SourceId, span: Span) -> Option<&str> {
        let expr = self.expr_node_at(source, span)?;
        match expr {
            Expr::StringLiteral(literal) => Some(literal.value.to_str()),
            _ => None,
        }
    }

    /// Origin of an expression in the specified source, within the budgets.
    /// `None` when that source has no expression at the given span.
    ///
    /// The expression is evaluated in the scope of the innermost function
    /// containing it (or at module scope), so adapter-mapped origins and
    /// local aliases are reflected. Files are indexed: the function that
    /// contains a position is found through the per-file extents, and the
    /// origin itself is read from the containing function's kept facts,
    /// which record every evaluated expression's origin in the same
    /// single walk that produced the call and return facts — a capture
    /// walk per query would evaluate exactly the same prefix of the same
    /// scope and stop at the queried node.
    #[must_use]
    pub fn validate_expression(&self, source: SourceId, expr_span: Span) -> Option<OriginSet> {
        self.expr_node_at(source, expr_span)?;
        Some(self.graph_rows().value_origins(source, expr_span))
    }

    /// Origins of one leaf of a value expression. A leaf nested in an argument of a network call
    /// or of a project function is skipped: the call's own leaf carries what the call returns.
    #[must_use]
    pub fn leaf_origins(&self, source: SourceId, leaf: Span) -> Option<OriginSet> {
        let origins = self.validate_expression(source, leaf)?;
        if self.graph_rows().inside_closed_call_arg(source, leaf) {
            return Some(OriginSet::empty());
        }
        Some(origins)
    }

    /// Reports hardcoded string-literal credentials: values shaped like
    /// real credentials (a provider prefix or a high-entropy token) passed
    /// under credential-named keywords or assigned to credential-shaped
    /// names, never placeholders. The literal value itself never appears in
    /// the report.
    #[must_use]
    pub fn hardcoded_credentials(&self) -> Vec<HardcodedCredential> {
        let mut found = Vec::new();
        for file in &self.files {
            let mut collector = CredentialCollector {
                found: &mut found,
                source: file.source,
                assigned: Vec::new(),
            };
            collector.walk_file(file.module.ast());
            let assigned = std::mem::take(&mut collector.assigned);
            if assigned.is_empty() {
                continue;
            }
            // shortcut: loads are matched by name across the file, not by scope; upgrade to the
            // semantic bindings if a shadowed name ever matters.
            let names: HashSet<&str> = assigned.iter().map(|(_, name)| name.as_str()).collect();
            let mut usage = LoadUsage::new(&names);
            usage.visit_body(file.module.ast().body.as_slice());
            for (at, name) in assigned.iter().rev() {
                if usage.only_inert(name) {
                    found.remove(*at);
                }
            }
        }
        found
    }

    // ---------- internals ----------

    fn expr_node_at(&self, source: SourceId, span: Span) -> Option<&Expr> {
        let file = self.file_for(source)?;
        find_expr_by_span(file.module.ast(), span)
    }

    fn file_for(&self, source: SourceId) -> Option<&EngineFile> {
        self.files.iter().find(|file| file.source == source)
    }

    /// The structure of `function` (spans, callees, sinks, literals), computed once per file.
    fn structure(&self, function: &Function) -> Option<&crate::facts::FnStructure> {
        let file = self.file_for(function.source)?;
        let all = file
            .structure
            .get_or_init(|| crate::facts::file_structure(&file.module, &file.call_ids));
        all.get(&Self::structure_key(function))
    }

    /// The lowered module scope spans the whole address space.
    fn structure_key(function: &Function) -> Span {
        if function.is_module() {
            Span::new(0, usize::MAX)
        } else {
            function.span
        }
    }

    /// Facts for every call of `function`: the structure with origins and flow kinds from the
    /// graph.
    fn call_infos(&self, function: &Function) -> Vec<CallInfo> {
        let Some(structure) = self.structure(function) else {
            return Vec::new();
        };
        let mut calls = structure.calls.clone();
        if !self.graph_active() {
            return calls;
        }
        let rows = self.graph_rows();
        for call in &mut calls {
            // Arguments of a call to a tool-marked function are what the model writes.
            let to_tool = call
                .qualname
                .as_deref()
                .is_some_and(|qualified| self.is_marked_tool_qualname(qualified));
            let row = rows.call(function.source, call.span);
            for argument in &mut call.arguments {
                if to_tool {
                    argument.origins = OriginSet::MODEL_OUTPUT;
                    argument.flow = FlowKind::FunctionArgument;
                    argument.value_text = None;
                } else if let Some(arg) = row.and_then(|row| {
                    row.args
                        .iter()
                        .find(|r| r.span == argument.span && r.name == argument.name)
                }) {
                    argument.origins = arg.origins;
                    argument.flow = if arg.origins.is_empty() {
                        FlowKind::Direct
                    } else {
                        arg.flow
                    };
                }
            }
            if let Some(arg) = row.and_then(|row| row.args.iter().find(|a| a.receiver)) {
                call.arguments.push(ArgInfo {
                    name: None,
                    span: arg.span,
                    origins: arg.origins,
                    flow: if arg.origins.is_empty() {
                        FlowKind::Direct
                    } else {
                        arg.flow
                    },
                    value_text: None,
                    receiver: true,
                });
            }
        }
        calls
    }

    /// Facts for every `return <expr>` of `function`. Never carried by the module-body scope.
    fn return_infos(&self, function: &Function) -> Vec<ReturnInfo> {
        if function.is_module() {
            return Vec::new();
        }
        let Some(structure) = self.structure(function) else {
            return Vec::new();
        };
        let mut returns = structure.returns.clone();
        if !self.graph_active() {
            return returns;
        }
        let rows = self.graph_rows();
        let tool = self.tool_functions.contains(&function.id);
        for returned in &mut returns {
            let Some((found, flow)) = rows.return_origins(function.source, returned.span) else {
                continue;
            };
            // A tool's return is a tool result, except a secret, which stays visible.
            (returned.origins, returned.flow) = match (tool, found.has(Origin::Secret)) {
                (false, _) => (found, flow),
                (true, false) => (OriginSet::TOOL_RESULT, FlowKind::FunctionReturn),
                (true, true) => (OriginSet::SECRET, flow),
            };
            if returned.origins.is_empty() {
                returned.flow = FlowKind::Direct;
            }
        }
        returns
    }

    /// Spans of `name = <secret read>` statements in `function`.
    fn secret_assignments(&self, function: &Function) -> Vec<Span> {
        if !self.graph_active() {
            return Vec::new();
        }
        self.graph_rows()
            .secret_assignments(function.source, Self::structure_key(function))
            .to_vec()
    }

    /// Facts for every attribute assignment of `function`.
    fn attribute_assignments(&self, function: &Function) -> Vec<AttributeAssignment> {
        let Some(structure) = self.structure(function) else {
            return Vec::new();
        };
        let mut attributes = structure.attributes.clone();
        if self.graph_active() {
            let rows = self.graph_rows();
            for attribute in &mut attributes {
                if let Some(found) =
                    rows.attribute_origins(function.source, attribute.span, &attribute.target)
                {
                    attribute.origins = found;
                }
            }
        }
        attributes
    }

    /// True when a call to `qualname` reaches a tool-marked function, matched by the function's
    /// class path and name.
    fn is_marked_tool_qualname(&self, qualname: &str) -> bool {
        let segments: Vec<&str> = qualname.split('.').collect();
        // A qualified name ends with the callee's simple name: look only at tools of that name.
        let Some(candidates) = segments.last().and_then(|name| self.tool_names.get(*name)) else {
            return false;
        };
        candidates
            .iter()
            .filter_map(|id| self.function(*id))
            .any(|function| qualname_matches_function(&segments, function))
    }
}

/// True when `segments` ends with the function's class path and name.
fn qualname_matches_function(segments: &[&str], function: &Function) -> bool {
    let mut expected: Vec<&str> = function.class_path.iter().map(String::as_str).collect();
    expected.push(&function.name);
    segments.ends_with(&expected)
}

/// Source type from file extension: stub files parse differently.
fn source_type_for_path(path: &str) -> PySourceType {
    std::path::Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .map_or(PySourceType::Python, PySourceType::from_extension)
}

// ---------- collection passes over a fresh module ----------
//
// These passes are depth-budgeted manual walks rather than the ruff
// `Visitor` recursions: parsing of a few megabytes of source can nest
// expressions far deeper than a thread stack survives, and every pass here
// must terminate inside [`crate::flow::MAX_DEPTH`] like the analyzer does.

struct RawFunction {
    span: Span,
    name: String,
    /// Parameter names with the byte range of their annotation, if any.
    parameters: Vec<(String, Option<Span>)>,
    class_path: Vec<String>,
}

/// Collects every function definition, nested definitions included, with
/// the enclosing class names for each. Iterative: the traversal's heap
/// work stack absorbs input nesting. Class context follows the traversal's
/// `ExitScope` events, which are paired with the `ClassDef`/`FunctionDef`
/// statements that opened a body.
fn collect_raw_functions(module: &ruff_python_ast::ModModule) -> Vec<RawFunction> {
    let mut collector = FunctionCollector {
        class_path: Vec::new(),
        functions: Vec::new(),
        // One entry per body entered: `Some(class name)` for a class body,
        // `None` for a function body. `ExitScope` pops exactly one.
        entered_bodies: Vec::new(),
    };
    let _ = crate::walk::walk(module.body.as_slice(), &mut |event| {
        match event {
            crate::walk::Event::Node(crate::walk::Node::Stmt(Stmt::FunctionDef(function))) => {
                let mut parameters = Vec::new();
                for parameter in &function.parameters {
                    let annotation = parameter
                        .annotation()
                        .map(|expr| convert_span(expr.range()));
                    parameters.push((parameter.name().as_str().to_owned(), annotation));
                }
                collector.functions.push(RawFunction {
                    span: convert_span(function.range()),
                    name: function.name.as_str().to_owned(),
                    parameters,
                    class_path: collector.class_path.clone(),
                });
                collector.entered_bodies.push(None);
            }
            crate::walk::Event::Node(crate::walk::Node::Stmt(Stmt::ClassDef(class))) => {
                let name = class.name.as_str().to_owned();
                collector.class_path.push(name.clone());
                collector.entered_bodies.push(Some(name));
            }
            crate::walk::Event::ExitScope => {
                // The traversal exits bodies in exactly the order they
                // were entered, so one pop per ExitScope keeps the class
                // path in step. Popping a class entry drops its name too.
                if matches!(collector.entered_bodies.pop(), Some(Some(_))) {
                    let _ = collector.class_path.pop();
                }
            }
            crate::walk::Event::Node(_) => {}
        }
        std::ops::ControlFlow::Continue(())
    });
    collector.functions
}

struct FunctionCollector {
    class_path: Vec<String>,
    functions: Vec<RawFunction>,
    /// One entry per body entered: `Some(class name)` for a class body,
    /// `None` for a function body; popped on `ExitScope`.
    entered_bodies: Vec<Option<String>>,
}

/// Assigns a stable [`CallId`] to every call node in the module, in the
/// traversal's pre-order. Ids are keyed by span when looked up, so only
/// their presence matters, never their order.
///
/// Iterative: the traversal's heap work stack absorbs input nesting.
fn collect_call_ids(
    next_id: &mut u32,
    module: &ruff_python_ast::ModModule,
) -> HashMap<Span, CallId> {
    let mut ids = HashMap::new();
    let _ = crate::walk::walk(module.body.as_slice(), &mut |event| {
        if let crate::walk::Event::Node(crate::walk::Node::Expr(Expr::Call(call))) = event {
            let id = CallId(*next_id);
            *next_id = next_id.saturating_add(1);
            ids.insert(convert_span(call.range()), id);
        }
        std::ops::ControlFlow::Continue(())
    });
    ids
}

/// Walks every assignment and call looking for string literals in
/// credential positions; scope-free and iterative.
struct CredentialCollector<'a> {
    found: &'a mut Vec<HardcodedCredential>,
    /// The file being walked; every credential it reports belongs here.
    source: SourceId,
    /// Index in `found` and variable name of each entropy-shaped literal assigned to a name:
    /// reported only if the name is used as a credential.
    assigned: Vec<(usize, String)>,
}

/// Where a loaded name sits: `Inert` positions (comparison, membership, text interpolation) only
/// test or mention the value; `Credential` positions hand it to a credential keyword or a dict
/// value (an auth header); the rest is `Plain`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LoadContext {
    Plain,
    Inert,
    Credential,
}

/// Classifies every load of the watched names as inert or a real use.
struct LoadUsage<'n> {
    names: &'n HashSet<&'n str>,
    context: LoadContext,
    /// Per name: (loads seen, loads that are a use).
    seen: HashMap<String, (u32, u32)>,
}

impl<'n> LoadUsage<'n> {
    fn new(names: &'n HashSet<&'n str>) -> Self {
        Self {
            names,
            context: LoadContext::Plain,
            seen: HashMap::new(),
        }
    }

    fn visit_body(&mut self, body: &[Stmt]) {
        <Self as ruff_python_ast::visitor::Visitor>::visit_body(self, body);
    }

    /// True when the name is loaded in the file and no load is a credential use. A name never
    /// loaded here may be imported elsewhere, so it stays reported.
    fn only_inert(&self, name: &str) -> bool {
        self.seen
            .get(name)
            .is_some_and(|(loads, uses)| *loads > 0 && *uses == 0)
    }

    fn with_context(&mut self, context: LoadContext, walk: impl FnOnce(&mut Self)) {
        let saved = std::mem::replace(&mut self.context, context);
        walk(self);
        self.context = saved;
    }
}

// A comparison (`hdr == ADMIN_TOKEN`) or an f-string (`f"...?key={API_KEY}"`) is a real use:
// the literal is the credential the code checks or sends.
// shortcut: a compared-only literal is reported at the rule's normal confidence, not lower;
// upgrade by carrying a confidence on `HardcodedCredential`.
impl<'a> ruff_python_ast::visitor::Visitor<'a> for LoadUsage<'_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        use ruff_python_ast::visitor::walk_expr;
        match expr {
            Expr::Name(name) if name.ctx.is_load() && self.names.contains(name.id.as_str()) => {
                let entry = self.seen.entry(name.id.to_string()).or_default();
                entry.0 += 1;
                if self.context != LoadContext::Inert {
                    entry.1 += 1;
                }
            }
            Expr::Dict(dict) => {
                for item in &dict.items {
                    if let Some(key) = &item.key {
                        self.visit_expr(key);
                    }
                    self.with_context(LoadContext::Credential, |this| this.visit_expr(&item.value));
                }
            }
            Expr::Call(call) => {
                self.visit_expr(&call.func);
                let compares = matches!(&*call.func, Expr::Attribute(a) if a.attr.as_str() == "compare_digest");
                let positional = if compares {
                    LoadContext::Inert
                } else {
                    LoadContext::Plain
                };
                for arg in &call.arguments.args {
                    self.with_context(positional, |this| this.visit_expr(arg));
                }
                for keyword in &call.arguments.keywords {
                    let context = match keyword
                        .arg
                        .as_ref()
                        .map(ruff_python_ast::Identifier::as_str)
                    {
                        Some(name) if is_credential_keyword(name) || name == "headers" => {
                            LoadContext::Credential
                        }
                        _ if matches!(
                            keyword.value,
                            Expr::Tuple(_) | Expr::List(_) | Expr::Set(_)
                        ) =>
                        {
                            LoadContext::Inert
                        }
                        _ => LoadContext::Plain,
                    };
                    self.with_context(context, |this| this.visit_expr(&keyword.value));
                }
            }
            _ => walk_expr(self, expr),
        }
    }
}

impl CredentialCollector<'_> {
    fn walk_file(&mut self, module: &ruff_python_ast::ModModule) {
        let _ = crate::walk::walk(module.body.as_slice(), &mut |event| {
            match event {
                crate::walk::Event::Node(crate::walk::Node::Stmt(stmt)) => {
                    self.stmt(stmt);
                }
                crate::walk::Event::Node(crate::walk::Node::Expr(expr)) => {
                    self.expr(expr);
                }
                crate::walk::Event::ExitScope => {}
            }
            std::ops::ControlFlow::Continue(())
        });
    }

    /// String literals bound to credential-shaped names.
    fn stmt(&mut self, stmt: &Stmt) {
        if let Stmt::Assign(assign) = stmt {
            self.assign_check(
                assign.targets.iter().filter(|target| target.is_name_expr()),
                &assign.value,
                convert_span(assign.range()),
            );
        } else if let Stmt::AnnAssign(assign) = stmt
            && let Some(value) = &assign.value
        {
            self.assign_check(
                std::iter::once(&*assign.target),
                value,
                convert_span(assign.range()),
            );
        }
    }

    /// String literals under credential-named keywords.
    fn expr(&mut self, expr: &Expr) {
        let Expr::Call(call) = expr else {
            return;
        };
        for keyword in &call.arguments.keywords {
            let Some(name) = keyword.arg.as_ref() else {
                continue;
            };
            if !is_credential_keyword(name.as_str()) {
                continue;
            }
            self.literal_check(name.as_str(), &keyword.value, convert_span(keyword.range()));
        }
    }

    fn assign_check<'b>(
        &mut self,
        targets: impl Iterator<Item = &'b Expr>,
        value: &Expr,
        at: Span,
    ) {
        let Some(string) = value.as_string_literal_expr() else {
            return;
        };
        for target in targets {
            let Some(name) = target.as_name_expr() else {
                continue;
            };
            if !is_secret_shaped_name(name.id.as_str()) || name_rejects_credential(name.id.as_str())
            {
                continue;
            }
            let before = self.found.len();
            self.push_credential(name.id.as_str(), string, at);
            if self.found.len() > before && !has_provider_prefix(string.value.to_str()) {
                self.assigned.push((before, name.id.to_string()));
            }
        }
    }

    fn literal_check(&mut self, parameter: &str, literal: &Expr, at: Span) {
        let Some(string) = literal.as_string_literal_expr() else {
            return;
        };
        self.push_credential(parameter, string, at);
    }

    fn push_credential(
        &mut self,
        parameter: &str,
        string: &ruff_python_ast::ExprStringLiteral,
        at: Span,
    ) {
        let text = string.value.to_str();
        if !is_model_provider_key(parameter, text)
            || looks_like_name_or_label(text)
            || name_rejects_credential(parameter)
            || is_placeholder_literal(text)
        {
            return;
        }
        self.found.push(HardcodedCredential {
            source: self.source,
            literal_span: convert_span(string.range()),
            parameter: parameter.to_owned(),
            span: at,
        });
    }
}
// ---------- node lookup helpers ----------

/// Finds the expression node whose whole-node range equals `span`.
fn find_expr_by_span(module: &ruff_python_ast::ModModule, span: Span) -> Option<&Expr> {
    let mut found = None;
    let _ = crate::walk::walk(module.body.as_slice(), &mut |event| {
        if found.is_some() {
            return std::ops::ControlFlow::Break(());
        }
        if let crate::walk::Event::Node(crate::walk::Node::Expr(expr)) = event
            && convert_span(expr.range()) == span
        {
            found = Some(expr);
            return std::ops::ControlFlow::Break(());
        }
        std::ops::ControlFlow::Continue(())
    });
    found
}
