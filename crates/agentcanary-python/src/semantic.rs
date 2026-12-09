//! Per-file semantic model: scopes, bindings and name resolution.
//!
//! Built in one pass over a parsed module, like Ruff's `SemanticModel` but
//! reduced to what the analyzer needs. It owns plain data only (no `Rc`, no
//! `RefCell`, no AST borrows), so it is `Send` and can be cached next to the
//! parsed file.
//!
//! `recognize.rs` resolves every name through it; `engine.rs` still keeps
//! its own resolver.
//!
//! Resolution rules:
//!
//! - Scopes are module, class, function, lambda and comprehension. A scope
//!   keeps its bindings per name in source order, so shadowing is the order
//!   of that list.
//! - A name resolves to the latest binding that starts before the use site
//!   in the innermost scope containing it. When that scope has none, the
//!   lookup climbs to the enclosing scopes (class scopes are skipped, as in
//!   Python); in an enclosing scope a binding made after the use site still
//!   counts when nothing earlier exists (late binding: a function body runs
//!   after its module finished).
//! - `global x` / `nonlocal x` redirect later assignments of `x` and the
//!   lookup of `x` to the module / the nearest enclosing function scope.
//! - `from m import *` is a [`BindingKind::StarImport`]: it never binds a
//!   known name, so a name found nowhere stays unresolved and
//!   [`SemanticModel::star_import_at`] tells a consumer that a star import
//!   could have provided it.
//!
//! shortcut: `scope_at` scans every scope, linear in the scope count; index
//! the ranges when a consumer queries it in a hot loop.

use std::collections::{HashMap, HashSet};

use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{
    Comprehension, Decorator, ExceptHandler, Expr, ExprContext, Identifier, ModModule, Parameters,
    Pattern, Stmt, StmtFunctionDef,
};
use ruff_text_size::Ranged;

use agentcanary_core::model::Span;

/// Handle of one scope inside a [`SemanticModel`]; scope 0 is the module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ScopeId(usize);

/// Handle of one binding inside a [`SemanticModel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BindingId(usize);

/// What opened a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeKind {
    /// The file itself.
    Module,
    /// A `class` body.
    Class,
    /// A `def` body (parameters live here).
    Function,
    /// A `lambda` body.
    Lambda,
    /// A list/set/dict comprehension or generator expression.
    Comprehension,
}

/// How a name got bound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindingKind {
    /// Plain assignment, loop/with/except/match/walrus target.
    Assignment,
    /// A function or lambda parameter.
    Parameter,
    /// `import a.b as c` (`qualified` is `a.b`) or `import a.b` (binds `a`,
    /// `qualified` is `a`).
    Import {
        /// Module the local name stands for.
        qualified: String,
    },
    /// `from a import b as c` (`qualified` is `a.b`). Relative imports keep
    /// their dots (`from .m import x` gives `.m.x`).
    FromImport {
        /// Fully qualified symbol.
        qualified: String,
        /// True when written with `as`.
        aliased: bool,
    },
    /// `from m import *`: binds nothing known; the name is `*`.
    StarImport {
        /// The module whose public names may have been pulled in.
        module: String,
    },
    /// A `def` statement.
    FunctionDef,
    /// A `class` statement.
    ClassDef,
    /// A `global x` declaration.
    Global,
    /// A `nonlocal x` declaration.
    Nonlocal,
}

/// The right-hand side of an assignment, when it is a name or attribute
/// chain (`a.b`) or the callee of a call (`a.B()`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueRef {
    /// The dotted path as written.
    pub path: String,
    /// True when the value is the call of that path, not the path itself.
    pub call: bool,
    /// Byte span of the whole value expression (the call, when `call`).
    pub span: Span,
}

/// One binding of a name.
#[derive(Debug, Clone)]
pub struct Binding {
    /// The bound local name.
    pub name: String,
    /// How it was bound.
    pub kind: BindingKind,
    /// Byte span of the bound identifier (the alias for imports).
    pub span: Span,
    /// Scope that owns the binding.
    pub scope: ScopeId,
    /// For assignments, the value when it is a path or a call of one.
    pub value: Option<ValueRef>,
}

/// A `self.attr = ...` assignment inside a method.
#[derive(Debug, Clone)]
pub struct Attribute {
    /// The class scope the method belongs to.
    pub class: ScopeId,
    /// The method scope holding the assignment.
    pub method: ScopeId,
    /// The attribute name.
    pub name: String,
    /// Span of the attribute name in `self.attr`.
    pub span: Span,
    /// The assigned value, when it is a path or a call of one.
    pub value: Option<ValueRef>,
}

/// One scope.
#[derive(Debug, Clone)]
pub struct Scope {
    /// What opened it.
    pub kind: ScopeKind,
    /// Byte range of the scope body.
    pub range: Span,
    /// The enclosing scope; `None` for the module.
    pub parent: Option<ScopeId>,
    /// Bindings per name in source order (the shadowing order).
    by_name: HashMap<String, Vec<BindingId>>,
    /// Every binding of the scope in source order.
    bindings: Vec<BindingId>,
    global_names: HashSet<String>,
    nonlocal_names: HashSet<String>,
    /// For a method: its class scope and the name of its first parameter.
    method_of: Option<(ScopeId, String)>,
}

/// The semantic model of one file.
#[derive(Debug, Clone)]
pub struct SemanticModel {
    scopes: Vec<Scope>,
    bindings: Vec<Binding>,
    attributes: Vec<Attribute>,
}

/// Follow at most this many `x = y` alias hops (guards `x = x` cycles).
const MAX_ALIAS_DEPTH: usize = 8;
const RED_ZONE: usize = 256 * 1024;

impl SemanticModel {
    /// Builds the model for `module` in one pass.
    #[must_use]
    pub fn new(module: &ModModule) -> Self {
        let mut builder = Builder {
            model: SemanticModel {
                scopes: Vec::new(),
                bindings: Vec::new(),
                attributes: Vec::new(),
            },
            current: ScopeId(0),
        };
        builder.open(ScopeKind::Module, Span::new(0, usize::MAX), None);
        builder.visit_body(&module.body);
        builder.model
    }

    /// All scopes, module first, in source order.
    #[must_use]
    pub fn scopes(&self) -> &[Scope] {
        &self.scopes
    }

    /// One scope.
    #[must_use]
    pub fn scope(&self, id: ScopeId) -> &Scope {
        &self.scopes[id.0]
    }

    /// The module scope.
    #[must_use]
    pub fn module_scope(&self) -> ScopeId {
        ScopeId(0)
    }

    /// One binding.
    #[must_use]
    pub fn binding(&self, id: BindingId) -> &Binding {
        &self.bindings[id.0]
    }

    /// Every binding of the file, in creation order.
    #[must_use]
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// The bindings of `name` owned by `scope`, in shadowing (source) order.
    pub fn bindings_of<'m>(
        &'m self,
        scope: ScopeId,
        name: &str,
    ) -> impl Iterator<Item = &'m Binding> + 'm {
        self.scopes[scope.0]
            .by_name
            .get(name)
            .into_iter()
            .flatten()
            .map(|id| &self.bindings[id.0])
    }

    /// Every binding owned by `scope`, in source order.
    pub fn scope_bindings(&self, scope: ScopeId) -> impl Iterator<Item = &Binding> {
        self.scopes[scope.0]
            .bindings
            .iter()
            .map(|id| &self.bindings[id.0])
    }

    /// The innermost scope whose body contains byte offset `at`.
    #[must_use]
    pub fn scope_at(&self, at: usize) -> ScopeId {
        // Scopes are stored in pre-order, so among the scopes containing
        // `at` the last one is the deepest.
        let found = self
            .scopes
            .iter()
            .rposition(|scope| scope.range.start <= at && at < scope.range.end);
        ScopeId(found.unwrap_or(0))
    }

    /// The binding `name` refers to at byte offset `at`, or `None` when it
    /// is unbound (a builtin, a star import, or a dynamic name).
    #[must_use]
    pub fn resolve(&self, name: &str, at: usize) -> Option<BindingId> {
        self.resolve_from(self.scope_at(at), name, at)
    }

    /// Like [`SemanticModel::resolve`] starting from an explicit scope.
    #[must_use]
    pub fn resolve_from(&self, start: ScopeId, name: &str, at: usize) -> Option<BindingId> {
        let mut current = Some(start);
        let mut strict = true;
        while let Some(id) = current {
            let scope = &self.scopes[id.0];
            if strict || scope.kind != ScopeKind::Class {
                let found = self.pick(scope, name, at, strict);
                match found.map(|b| (b, &self.bindings[b.0].kind)) {
                    Some((_, BindingKind::Global)) => {
                        return self.pick(&self.scopes[0], name, usize::MAX, false);
                    }
                    Some((_, BindingKind::Nonlocal)) => {
                        // Continue outward from the declaring scope.
                        strict = false;
                        current = scope.parent;
                        continue;
                    }
                    Some((binding, _)) => return Some(binding),
                    None => {}
                }
            }
            strict = false;
            current = scope.parent;
        }
        None
    }

    /// Latest binding of `name` in `scope` that starts before `at`; when
    /// `strict` is false and there is none, the last binding of the scope.
    fn pick(&self, scope: &Scope, name: &str, at: usize, strict: bool) -> Option<BindingId> {
        let list = scope.by_name.get(name)?;
        let before = list
            .iter()
            .rev()
            .find(|id| self.bindings[id.0].span.start < at);
        before.or(if strict { None } else { list.last() }).copied()
    }

    /// The qualified name `binding` stands for: the imported symbol for an
    /// import, or the chain an `x = a.b` alias leads to. `None` for any
    /// binding whose value is not statically an import.
    #[must_use]
    pub fn qualified_binding(&self, id: BindingId) -> Option<String> {
        self.qualified_binding_at(id, 0)
    }

    fn qualified_binding_at(&self, id: BindingId, depth: usize) -> Option<String> {
        let binding = &self.bindings[id.0];
        match &binding.kind {
            BindingKind::Import { qualified } | BindingKind::FromImport { qualified, .. } => {
                Some(qualified.clone())
            }
            BindingKind::Assignment if depth < MAX_ALIAS_DEPTH => {
                let value = binding.value.as_ref().filter(|value| !value.call)?;
                self.qualify(&value.path, binding.span.start, depth + 1)
            }
            _ => None,
        }
    }

    /// The qualified name of the written dotted `path` used at offset `at`
    /// (`O.chat` after `from openai import OpenAI as O` gives
    /// `openai.OpenAI.chat`). `None` when the root is unbound, shadowed by
    /// a non-import, or only provided by a star import.
    #[must_use]
    pub fn qualified_name(&self, path: &str, at: usize) -> Option<String> {
        self.qualify(path, at, 0)
    }

    fn qualify(&self, path: &str, at: usize, depth: usize) -> Option<String> {
        let root = path.split('.').next().unwrap_or(path);
        let binding = self.resolve(root, at)?;
        let mut qualified = self.qualified_binding_at(binding, depth)?;
        qualified.push_str(&path[root.len()..]);
        Some(qualified)
    }

    /// The span of the `def` name a call of the written `path` at offset `at` runs, when it is
    /// statically a function of this file: a plain name bound by a `def`, or `self.m` inside a
    /// method of a class that defines `m`. Dynamic dispatch (a subclass override, an instance
    /// held in a variable) is not followed.
    #[must_use]
    pub fn local_callee(&self, path: &str, at: usize) -> Option<Span> {
        let function_def = |binding: &Binding| {
            matches!(binding.kind, BindingKind::FunctionDef).then_some(binding.span)
        };
        let Some((root, method)) = path.split_once('.') else {
            return function_def(self.binding(self.resolve(path, at)?));
        };
        if method.contains('.') {
            return None;
        }
        let mut current = Some(self.scope_at(at));
        while let Some(id) = current {
            let scope = &self.scopes[id.0];
            if let Some((class, own)) = &scope.method_of {
                return (own == root)
                    .then(|| {
                        self.bindings_of(*class, method)
                            .last()
                            .and_then(function_def)
                    })
                    .flatten();
            }
            current = scope.parent;
        }
        None
    }

    /// The `def` name spans of the methods of the class enclosing offset `at` whose name starts
    /// with `prefix` (the candidates of `getattr(self, f"prefix{x}")`), last definition per name.
    #[must_use]
    pub fn methods_with_prefix(&self, at: usize, prefix: &str) -> Vec<Span> {
        let mut current = Some(self.scope_at(at));
        while let Some(id) = current {
            let scope = &self.scopes[id.0];
            if let Some((class, _)) = &scope.method_of {
                let mut found: Vec<(&str, Span)> = Vec::new();
                for binding in self.scope_bindings(*class) {
                    if matches!(binding.kind, BindingKind::FunctionDef)
                        && binding.name.starts_with(prefix)
                    {
                        found.retain(|(name, _)| *name != binding.name);
                        found.push((binding.name.as_str(), binding.span));
                    }
                }
                return found.into_iter().map(|(_, span)| span).collect();
            }
            current = scope.parent;
        }
        Vec::new()
    }

    /// A star import visible at `at` that could have provided `name`: only
    /// answered when `name` itself resolves to nothing.
    #[must_use]
    pub fn star_import_at(&self, name: &str, at: usize) -> Option<&Binding> {
        if self.resolve(name, at).is_some() {
            return None;
        }
        let mut current = Some(self.scope_at(at));
        while let Some(id) = current {
            let scope = &self.scopes[id.0];
            let star = self
                .bindings_of(id, "*")
                .filter(|b| b.span.start < at)
                .last();
            if star.is_some() {
                return star;
            }
            current = scope.parent;
        }
        None
    }

    /// Class attributes: the bindings made directly in the class body.
    pub fn class_attributes(&self, class: ScopeId) -> impl Iterator<Item = &Binding> {
        self.scope_bindings(class)
    }

    /// `self.attr = ...` assignments made in the methods of `class`.
    pub fn instance_attributes(&self, class: ScopeId) -> impl Iterator<Item = &Attribute> {
        self.attributes
            .iter()
            .filter(move |attribute| attribute.class == class)
    }
}

struct Builder {
    model: SemanticModel,
    current: ScopeId,
}

impl Builder {
    fn open(&mut self, kind: ScopeKind, range: Span, parent: Option<ScopeId>) -> ScopeId {
        let id = ScopeId(self.model.scopes.len());
        self.model.scopes.push(Scope {
            kind,
            range,
            parent,
            by_name: HashMap::new(),
            bindings: Vec::new(),
            global_names: HashSet::new(),
            nonlocal_names: HashSet::new(),
            method_of: None,
        });
        self.current = id;
        id
    }

    fn enter(&mut self, kind: ScopeKind, range: Span) -> ScopeId {
        let parent = self.current;
        self.open(kind, range, Some(parent))
    }

    fn exit(&mut self) {
        if let Some(parent) = self.model.scopes[self.current.0].parent {
            self.current = parent;
        }
    }

    fn scope(&self, id: ScopeId) -> &Scope {
        &self.model.scopes[id.0]
    }

    /// Adds a binding to exactly `scope`.
    fn add_in(
        &mut self,
        scope: ScopeId,
        name: &str,
        kind: BindingKind,
        span: Span,
        value: Option<ValueRef>,
    ) {
        let id = BindingId(self.model.bindings.len());
        self.model.bindings.push(Binding {
            name: name.to_owned(),
            kind,
            span,
            scope,
            value,
        });
        let owner = &mut self.model.scopes[scope.0];
        owner.bindings.push(id);
        owner.by_name.entry(name.to_owned()).or_default().push(id);
    }

    /// Adds a binding to the current scope, honouring `global`/`nonlocal`.
    fn add(&mut self, name: &str, kind: BindingKind, span: Span, value: Option<ValueRef>) {
        let current = self.scope(self.current);
        let target = if current.global_names.contains(name) {
            ScopeId(0)
        } else if current.nonlocal_names.contains(name) {
            self.enclosing_owner(name).unwrap_or(self.current)
        } else {
            self.current
        };
        self.add_in(target, name, kind, span, value);
    }

    /// The nearest enclosing function scope that already binds `name`.
    fn enclosing_owner(&self, name: &str) -> Option<ScopeId> {
        let mut current = self.scope(self.current).parent;
        while let Some(id) = current {
            let scope = self.scope(id);
            if scope.kind != ScopeKind::Class && scope.by_name.contains_key(name) {
                return Some(id);
            }
            current = scope.parent;
        }
        None
    }

    fn add_name(&mut self, identifier: &Identifier, kind: BindingKind) {
        self.add(identifier.as_str(), kind, span_of(identifier), None);
    }

    /// The first-parameter name when the current scope is a method.
    fn method_context(&self) -> Option<(ScopeId, &str)> {
        self.scope(self.current)
            .method_of
            .as_ref()
            .map(|(class, name)| (*class, name.as_str()))
    }

    fn is_self(&self, expr: &Expr) -> bool {
        match (expr, self.method_context()) {
            (Expr::Name(name), Some((_, own))) => name.id.as_str() == own,
            _ => false,
        }
    }

    fn record_attribute(
        &mut self,
        attribute: &ruff_python_ast::ExprAttribute,
        value: Option<ValueRef>,
    ) {
        let Some((class, _)) = self.method_context() else {
            return;
        };
        self.model.attributes.push(Attribute {
            class,
            method: self.current,
            name: attribute.attr.as_str().to_owned(),
            span: span_of(&attribute.attr),
            value,
        });
    }

    /// Binds an assignment target, attaching `value` to plain names and
    /// `self.attr` targets.
    fn assign(&mut self, target: &'_ Expr, value: Option<ValueRef>) {
        match target {
            Expr::Name(name) => self.add(
                name.id.as_str(),
                BindingKind::Assignment,
                span_of(name),
                value,
            ),
            Expr::Attribute(attribute) if self.is_self(&attribute.value) => {
                self.record_attribute(attribute, value);
            }
            Expr::Tuple(tuple) => {
                for element in &tuple.elts {
                    self.assign(element, None);
                }
            }
            Expr::List(list) => {
                for element in &list.elts {
                    self.assign(element, None);
                }
            }
            Expr::Starred(starred) => self.assign(&starred.value, None),
            other => self.visit_expr_inner(other),
        }
    }

    fn parameters(&mut self, parameters: &Parameters) {
        for parameter in parameters {
            let name = parameter.name();
            self.add_in(
                self.current,
                name.as_str(),
                BindingKind::Parameter,
                span_of(name),
                None,
            );
        }
    }

    /// Defaults and annotations are evaluated in the enclosing scope.
    fn parameter_exprs(&mut self, parameters: &Parameters) {
        for parameter in parameters {
            if let Some(default) = parameter.default() {
                self.visit_expr(default);
            }
            if let Some(annotation) = parameter.annotation() {
                self.visit_annotation(annotation);
            }
        }
    }

    fn function(&mut self, function: &StmtFunctionDef) {
        for decorator in &function.decorator_list {
            self.visit_decorator(decorator);
        }
        self.parameter_exprs(&function.parameters);
        if let Some(returns) = &function.returns {
            self.visit_annotation(returns);
        }
        self.add_name(&function.name, BindingKind::FunctionDef);
        let class = self.current;
        let in_class = self.scope(class).kind == ScopeKind::Class;
        let start = function
            .body
            .first()
            .map_or(usize::from(function.range().end()), |s| {
                usize::from(s.range().start())
            });
        let range = Span::new(start, usize::from(function.range().end()));
        let scope = self.enter(ScopeKind::Function, range);
        if in_class && !function.decorator_list.iter().any(is_staticmethod) {
            let first = function.parameters.iter().next();
            self.model.scopes[scope.0].method_of =
                first.map(|first| (class, first.name().as_str().to_owned()));
        }
        self.parameters(&function.parameters);
        self.visit_body(&function.body);
        self.exit();
    }

    fn class(&mut self, class: &ruff_python_ast::StmtClassDef) {
        for decorator in &class.decorator_list {
            self.visit_decorator(decorator);
        }
        if let Some(arguments) = &class.arguments {
            self.visit_arguments(arguments);
        }
        self.add_name(&class.name, BindingKind::ClassDef);
        let start = class
            .body
            .first()
            .map_or(usize::from(class.range().end()), |s| {
                usize::from(s.range().start())
            });
        self.enter(
            ScopeKind::Class,
            Span::new(start, usize::from(class.range().end())),
        );
        self.visit_body(&class.body);
        self.exit();
    }

    fn import(&mut self, import: &ruff_python_ast::StmtImport) {
        for alias in &import.names {
            let root = alias.name.as_str().split('.').next().unwrap_or_default();
            let (local, qualified) = alias.asname.as_ref().map_or((root, root), |asname| {
                (asname.as_str(), alias.name.as_str())
            });
            self.add(
                local,
                BindingKind::Import {
                    qualified: qualified.to_owned(),
                },
                span_of(alias),
                None,
            );
        }
    }

    fn import_from(&mut self, import: &ruff_python_ast::StmtImportFrom) {
        let dots = ".".repeat(usize::try_from(import.level).unwrap_or(2));
        let module = import.module.as_ref().map(Identifier::as_str);
        let base = match (import.level, module) {
            (0, Some(module)) => module.to_owned(),
            (0, None) => return,
            (_, Some(module)) => format!("{dots}{module}"),
            (_, None) => dots,
        };
        for alias in &import.names {
            let name = alias.name.as_str();
            let (local, kind) = if name == "*" {
                (
                    "*",
                    BindingKind::StarImport {
                        module: base.clone(),
                    },
                )
            } else {
                (
                    alias.asname.as_ref().map_or(name, Identifier::as_str),
                    BindingKind::FromImport {
                        // `from . import m` is `.m`: the dots are the level, never a separator.
                        qualified: if base.ends_with('.') {
                            format!("{base}{name}")
                        } else {
                            format!("{base}.{name}")
                        },
                        aliased: alias.asname.is_some(),
                    },
                )
            };
            self.add(local, kind, span_of(alias), None);
        }
    }

    fn comprehension(&mut self, range: Span, generators: &[Comprehension], parts: &[&Expr]) {
        // The first iterable is evaluated in the enclosing scope.
        if let Some(first) = generators.first() {
            self.visit_expr(&first.iter);
        }
        self.enter(ScopeKind::Comprehension, range);
        for (index, generator) in generators.iter().enumerate() {
            if index > 0 {
                self.visit_expr(&generator.iter);
            }
            self.visit_expr(&generator.target);
            for condition in &generator.ifs {
                self.visit_expr(condition);
            }
        }
        for part in parts {
            self.visit_expr(part);
        }
        self.exit();
    }

    fn visit_expr_inner(&mut self, expr: &Expr) {
        match expr {
            Expr::Lambda(lambda) => {
                if let Some(parameters) = &lambda.parameters {
                    self.parameter_exprs(parameters);
                }
                self.enter(ScopeKind::Lambda, span_of(&*lambda.body));
                if let Some(parameters) = &lambda.parameters {
                    self.parameters(parameters);
                }
                self.visit_expr(&lambda.body);
                self.exit();
            }
            Expr::ListComp(c) => self.comprehension(span_of(c), &c.generators, &[&c.elt]),
            Expr::SetComp(c) => self.comprehension(span_of(c), &c.generators, &[&c.elt]),
            Expr::Generator(c) => self.comprehension(span_of(c), &c.generators, &[&c.elt]),
            Expr::DictComp(c) => {
                let mut parts: Vec<&Expr> = c.key.iter().map(|key| &**key).collect();
                parts.push(&c.value);
                self.comprehension(span_of(c), &c.generators, &parts);
            }
            Expr::Named(named) => {
                self.visit_expr(&named.value);
                if let Expr::Name(target) = &*named.target {
                    // A walrus inside a comprehension binds in the
                    // enclosing non-comprehension scope.
                    let saved = self.current;
                    while self.scope(self.current).kind == ScopeKind::Comprehension {
                        self.exit();
                    }
                    self.add(
                        target.id.as_str(),
                        BindingKind::Assignment,
                        span_of(target),
                        None,
                    );
                    self.current = saved;
                } else {
                    self.visit_expr(&named.target);
                }
            }
            Expr::Name(name) if matches!(name.ctx, ExprContext::Store) => self.add(
                name.id.as_str(),
                BindingKind::Assignment,
                span_of(name),
                None,
            ),
            Expr::Attribute(attribute)
                if matches!(attribute.ctx, ExprContext::Store)
                    && self.is_self(&attribute.value) =>
            {
                self.record_attribute(attribute, None);
            }
            _ => visitor::walk_expr(self, expr),
        }
    }

    fn visit_stmt_inner(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::FunctionDef(function) => self.function(function),
            Stmt::ClassDef(class) => self.class(class),
            Stmt::Import(import) => self.import(import),
            Stmt::ImportFrom(import) => self.import_from(import),
            Stmt::Global(global) => {
                for name in &global.names {
                    let current = self.current;
                    self.model.scopes[current.0]
                        .global_names
                        .insert(name.as_str().to_owned());
                    self.add_in(
                        current,
                        name.as_str(),
                        BindingKind::Global,
                        span_of(name),
                        None,
                    );
                }
            }
            Stmt::Nonlocal(nonlocal) => {
                for name in &nonlocal.names {
                    let current = self.current;
                    self.model.scopes[current.0]
                        .nonlocal_names
                        .insert(name.as_str().to_owned());
                    self.add_in(
                        current,
                        name.as_str(),
                        BindingKind::Nonlocal,
                        span_of(name),
                        None,
                    );
                }
            }
            Stmt::Assign(assign) => {
                self.visit_expr(&assign.value);
                let value = value_ref(&assign.value);
                for target in &assign.targets {
                    self.assign(target, value.clone());
                }
            }
            Stmt::With(with_stmt) => {
                for item in &with_stmt.items {
                    self.visit_expr(&item.context_expr);
                    if let Some(target) = &item.optional_vars {
                        self.assign(target, value_ref(&item.context_expr));
                    }
                }
                self.visit_body(&with_stmt.body);
            }
            Stmt::AnnAssign(assign) => {
                self.visit_annotation(&assign.annotation);
                if let Some(value) = &assign.value {
                    self.visit_expr(value);
                    self.assign(&assign.target, value_ref(value));
                } else {
                    // `x: int` binds nothing at runtime.
                    self.visit_expr(&assign.target);
                }
            }
            _ => visitor::walk_stmt(self, stmt),
        }
    }
}

impl<'a> Visitor<'a> for Builder {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        stacker::maybe_grow(RED_ZONE, crate::engine::STACK_GROW_SIZE, || {
            self.visit_stmt_inner(stmt);
        });
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        stacker::maybe_grow(RED_ZONE, crate::engine::STACK_GROW_SIZE, || {
            self.visit_expr_inner(expr);
        });
    }

    fn visit_decorator(&mut self, decorator: &'a Decorator) {
        self.visit_expr(&decorator.expression);
    }

    fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(handler) = handler;
        if let Some(type_) = &handler.type_ {
            self.visit_expr(type_);
        }
        if let Some(name) = &handler.name {
            self.add_name(name, BindingKind::Assignment);
        }
        self.visit_body(&handler.body);
    }

    fn visit_pattern(&mut self, pattern: &'a Pattern) {
        match pattern {
            Pattern::MatchAs(p) => {
                if let Some(name) = &p.name {
                    self.add_name(name, BindingKind::Assignment);
                }
            }
            Pattern::MatchStar(p) => {
                if let Some(name) = &p.name {
                    self.add_name(name, BindingKind::Assignment);
                }
            }
            Pattern::MatchMapping(p) => {
                if let Some(rest) = &p.rest {
                    self.add_name(rest, BindingKind::Assignment);
                }
            }
            _ => {}
        }
        visitor::walk_pattern(self, pattern);
    }
}

fn span_of(node: &impl Ranged) -> Span {
    let range = node.range();
    Span::new(usize::from(range.start()), usize::from(range.end()))
}

fn is_staticmethod(decorator: &Decorator) -> bool {
    matches!(&decorator.expression, Expr::Name(name) if name.id.as_str() == "staticmethod")
}

/// The dotted path of a name/attribute chain, or of a call's callee.
/// Iterative: attribute chains can be arbitrarily deep.
fn value_ref(expr: &Expr) -> Option<ValueRef> {
    let (mut node, call) = match expr {
        Expr::Call(call) => (&*call.func, true),
        other => (other, false),
    };
    let mut segments: Vec<&str> = Vec::new();
    loop {
        match node {
            Expr::Name(name) => {
                segments.push(name.id.as_str());
                break;
            }
            Expr::Attribute(attribute) => {
                segments.push(attribute.attr.as_str());
                node = &attribute.value;
            }
            _ => return None,
        }
    }
    segments.reverse();
    Some(ValueRef {
        path: segments.join("."),
        call,
        span: span_of(expr),
    })
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use ruff_python_ast::PySourceType;

    use super::*;
    use crate::Module;
    use agentcanary_core::model::SourceId;

    fn model(code: &str) -> SemanticModel {
        let module = Module::new(SourceId(0), code, PySourceType::Python);
        SemanticModel::new(module.ast())
    }

    fn at(code: &str, needle: &str) -> usize {
        code.find(needle).expect("needle in code")
    }

    fn qualified(code: &str, path: &str, needle: &str) -> Option<String> {
        model(code).qualified_name(path, at(code, needle))
    }

    #[test]
    fn model_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<SemanticModel>();
    }

    #[test]
    fn scope_kinds_and_nesting() {
        let code = "class A:\n    def m(self):\n        f = lambda q: [i for i in q]\n";
        let m = model(code);
        let kinds: Vec<ScopeKind> = m.scopes().iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            [
                ScopeKind::Module,
                ScopeKind::Class,
                ScopeKind::Function,
                ScopeKind::Lambda,
                ScopeKind::Comprehension
            ]
        );
        assert_eq!(m.scope_at(at(code, "[i for")), ScopeId(4));
        assert_eq!(m.scope_at(at(code, "self")), ScopeId(1));
        assert_eq!(m.scope_at(at(code, "f = ")), ScopeId(2));
    }

    #[test]
    fn import_kinds_and_qualified_names() {
        let code = "import os.path\nimport numpy as np\nfrom openai import OpenAI as O\nfrom .pkg import thing\nuse\n";
        let m = model(code);
        let kinds: Vec<&BindingKind> = m.bindings().iter().map(|b| &b.kind).collect();
        assert!(matches!(
            kinds[2],
            BindingKind::FromImport { aliased: true, .. }
        ));
        assert!(matches!(
            kinds[3],
            BindingKind::FromImport { aliased: false, .. }
        ));
        let end = at(code, "use");
        assert_eq!(m.qualified_name("O", end).as_deref(), Some("openai.OpenAI"));
        assert_eq!(
            m.qualified_name("O.chat", end).as_deref(),
            Some("openai.OpenAI.chat")
        );
        assert_eq!(
            m.qualified_name("np.array", end).as_deref(),
            Some("numpy.array")
        );
        assert_eq!(
            m.qualified_name("os.path.join", end).as_deref(),
            Some("os.path.join")
        );
        assert_eq!(m.qualified_name("os", end).as_deref(), Some("os"));
        assert_eq!(
            m.qualified_name("thing", end).as_deref(),
            Some(".pkg.thing")
        );
        assert_eq!(m.qualified_name("open", end), None);
    }

    #[test]
    fn use_before_import_is_unresolved_at_module_level() {
        let code = "use\nimport os\n";
        assert_eq!(qualified(code, "os.system", "use"), None);
    }

    #[test]
    fn shadowing_follows_source_order() {
        let code = "from openai import OpenAI\nMARK_A\nOpenAI = make()\nMARK_B\nfrom anthropic import OpenAI\nMARK_C\n";
        assert_eq!(
            qualified(code, "OpenAI", "MARK_A").as_deref(),
            Some("openai.OpenAI")
        );
        assert_eq!(qualified(code, "OpenAI", "MARK_B"), None);
        assert_eq!(
            qualified(code, "OpenAI", "MARK_C").as_deref(),
            Some("anthropic.OpenAI")
        );
        let m = model(code);
        let order: Vec<&BindingKind> = m
            .bindings_of(m.module_scope(), "OpenAI")
            .map(|b| &b.kind)
            .collect();
        assert_eq!(order.len(), 3);
        assert_eq!(order[1], &BindingKind::Assignment);
    }

    #[test]
    fn parameter_shadows_import_inside_function_only() {
        let code = "import os\ndef f(os):\n    inner\nouter\n";
        assert_eq!(qualified(code, "os.system", "inner"), None);
        assert_eq!(
            qualified(code, "os.system", "outer").as_deref(),
            Some("os.system")
        );
        let m = model(code);
        let id = m.resolve("os", at(code, "inner")).expect("bound");
        assert_eq!(m.binding(id).kind, BindingKind::Parameter);
    }

    #[test]
    fn function_scope_import_does_not_leak() {
        let code = "def f():\n    import os\n    inner\nouter\n";
        assert_eq!(
            qualified(code, "os.system", "inner").as_deref(),
            Some("os.system")
        );
        assert_eq!(qualified(code, "os.system", "outer"), None);
    }

    #[test]
    fn function_sees_module_import_bound_later() {
        let code = "def f():\n    inner\nimport os\n";
        assert_eq!(
            qualified(code, "os.system", "inner").as_deref(),
            Some("os.system")
        );
    }

    #[test]
    fn class_scope_is_skipped_by_nested_functions() {
        let code =
            "import os\nclass A:\n    os = 1\n    cls_level\n    def m(self):\n        inner\n";
        assert_eq!(qualified(code, "os", "cls_level"), None);
        assert_eq!(qualified(code, "os", "inner").as_deref(), Some("os"));
    }

    #[test]
    fn global_redirects_assignment_and_lookup() {
        let code = "import os\ndef f():\n    global os\n    os = fake()\n    inner\nafter\n";
        let m = model(code);
        let module = m.module_scope();
        assert_eq!(m.bindings_of(module, "os").count(), 2);
        assert!(
            m.scope_bindings(ScopeId(1))
                .any(|b| b.kind == BindingKind::Global)
        );
        // The module-level rebinding is the latest one, so `os` is opaque.
        assert_eq!(m.qualified_name("os", at(code, "inner")), None);
        assert_eq!(m.qualified_name("os", at(code, "after")), None);
    }

    #[test]
    fn nonlocal_redirects_to_enclosing_function() {
        let code =
            "def f():\n    x = 1\n    def g():\n        nonlocal x\n        x = 2\n    return x\n";
        let m = model(code);
        let f = ScopeId(1);
        assert_eq!(m.bindings_of(f, "x").count(), 2);
        assert!(
            m.scope_bindings(ScopeId(2))
                .any(|b| b.kind == BindingKind::Nonlocal)
        );
    }

    #[test]
    fn alias_assignment_follows_import() {
        let code = "import openai\nclient_cls = openai.OpenAI\nuse\n";
        assert_eq!(
            qualified(code, "client_cls", "use").as_deref(),
            Some("openai.OpenAI")
        );
        let looped = "x = x\nuse\n";
        assert_eq!(qualified(looped, "x", "use"), None);
    }

    #[test]
    fn assignment_from_call_is_opaque_but_recorded() {
        let code = "from openai import OpenAI\nclient = OpenAI()\nuse\n";
        assert_eq!(qualified(code, "client", "use"), None);
        let m = model(code);
        let binding = m
            .bindings_of(m.module_scope(), "client")
            .next()
            .expect("bound");
        assert_eq!(
            binding.value,
            Some(ValueRef {
                path: "OpenAI".into(),
                call: true,
                span: Span::new(
                    code.find("OpenAI()").expect("call"),
                    code.find("OpenAI()").expect("call") + 8
                ),
            })
        );
    }

    #[test]
    fn star_import_is_unresolved_and_reported() {
        let code = "from openai import *\nuse\n";
        let m = model(code);
        let place = at(code, "use");
        assert_eq!(m.qualified_name("OpenAI", place), None);
        let star = m.star_import_at("OpenAI", place).expect("star visible");
        assert_eq!(
            star.kind,
            BindingKind::StarImport {
                module: "openai".into()
            }
        );
        let code2 = "from openai import *\nimport os\nuse\n";
        let m2 = model(code2);
        assert!(m2.star_import_at("os", at(code2, "use")).is_none());
    }

    #[test]
    fn class_and_self_attributes() {
        let code = "class A:\n    limit = 3\n    def __init__(self, c):\n        self.client = make(c)\n        self.name = c\n    @staticmethod\n    def s(self):\n        self.ignored = 1\n";
        let m = model(code);
        let class = ScopeId(1);
        let class_attrs: Vec<&str> = m.class_attributes(class).map(|b| b.name.as_str()).collect();
        assert_eq!(class_attrs, ["limit", "__init__", "s"]);
        let attrs: Vec<(&str, bool)> = m
            .instance_attributes(class)
            .map(|a| (a.name.as_str(), a.value.as_ref().is_some_and(|v| v.call)))
            .collect();
        assert_eq!(attrs, [("client", true), ("name", false)]);
    }

    #[test]
    fn comprehension_and_walrus_targets() {
        let code = "def f(xs):\n    ys = [y for y in xs if (z := y)]\n    inner\n";
        let m = model(code);
        let comp = ScopeId(2);
        assert_eq!(m.bindings_of(comp, "y").count(), 1);
        assert_eq!(m.bindings_of(ScopeId(1), "y").count(), 0);
        assert_eq!(m.bindings_of(ScopeId(1), "z").count(), 1);
    }

    #[test]
    fn loop_with_except_and_match_targets_bind() {
        let code = "for i in x:\n    pass\nwith a as b:\n    pass\ntry:\n    pass\nexcept E as e:\n    pass\nmatch v:\n    case [h, *t]:\n        pass\n    case {'k': 1, **r}:\n        pass\n    case P() as p:\n        pass\n";
        let m = model(code);
        let names: HashSet<&str> = m.bindings().iter().map(|b| b.name.as_str()).collect();
        for name in ["i", "b", "e", "h", "t", "r", "p"] {
            assert!(names.contains(name), "{name} should be bound");
        }
    }

    #[test]
    fn deep_nesting_does_not_overflow() {
        let code = format!("x = {}1\n", "-".repeat(3000));
        let m = model(&code);
        assert_eq!(m.bindings().len(), 1);
    }
}
