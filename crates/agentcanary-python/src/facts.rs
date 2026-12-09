//! The structure of a file's calls, returns and attribute assignments.
//!
//! One pass per file produces the [`CallInfo`], [`ReturnInfo`] and [`AttributeAssignment`] rows
//! the adapters read: spans, resolved callee, sink kind, loop context, literal text. It tracks no
//! origins and no flows. It only types names: which name was bound to a resolved constructor
//! call (`client = OpenAI()`), which to a producer object (`conn = sqlite3.connect(..)`), and
//! which names are local, so a call or attribute chain rooted at them resolves to a qualified
//! name. Origins and flow kinds are filled in from the graph engine
//! ([`crate::graph_engine::GraphRows`]).
//!
//! Each function starts from the module bindings assigned before its top-level statement.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use agentcanary_core::ir::{FlowKind, LoopBound, OriginSet, Sink};
use agentcanary_core::model::Span;
use ruff_python_ast::{Expr, Stmt};
use ruff_text_size::Ranged;

use crate::credential_shape::{is_secret_literal_content, is_secret_shaped_name};
use crate::engine::{ArgInfo, AttributeAssignment, CallId, CallInfo, ReturnInfo};
use crate::flow::{self, MAX_DEPTH};
use crate::module::{Module, convert_span, join_path};

/// Keyword names that carry credentials when given a string literal.
const CREDENTIAL_KEYWORDS: &[&str] = &["api_key", "token", "secret", "password"];

/// True when a keyword names a credential position, case-insensitively.
pub(crate) fn is_credential_keyword(name: &str) -> bool {
    CREDENTIAL_KEYWORDS
        .iter()
        .any(|keyword| keyword.eq_ignore_ascii_case(name))
}

/// The structural facts of one function body (or of the module body).
#[derive(Clone, Debug, Default)]
pub(crate) struct FnStructure {
    pub calls: Vec<CallInfo>,
    pub returns: Vec<ReturnInfo>,
    pub attributes: Vec<AttributeAssignment>,
}

/// The structural facts of one file, by the definition span (the module body under the whole-file
/// span `(0, len)`).
pub(crate) type FileStructure = HashMap<Span, FnStructure>;

/// Name typing at one point of a scope.
#[derive(Clone, Debug, Default)]
struct Typing {
    /// Names bound to the result of a resolved call: the call's qualified name.
    ctors: HashMap<String, String>,
    /// Names bound to a producer object or a chained call on one.
    producers: HashMap<String, String>,
    /// Every name assigned in the scope, parameters included: a local shadows import resolution.
    locals: HashSet<String>,
}

/// What an expression is, as far as naming goes.
#[derive(Default)]
struct Typed {
    /// Raw text of a string literal.
    literal: Option<String>,
    /// Qualified name when this is a resolved call result.
    ctor: Option<String>,
    /// Qualified root of a chained call on a producer.
    produced: Option<String>,
    /// Qualified name of the producer object itself.
    producer: Option<String>,
}

/// The structure of every function of `module`, in one pass over its top-level statements.
pub(crate) fn file_structure(module: &Module, call_ids: &HashMap<Span, CallId>) -> FileStructure {
    let body = module.ast().body.as_slice();
    let mut out = FileStructure::new();
    let attrs = instance_factories(module);
    let mut walker = Walker::new(module, call_ids, Typing::default(), &attrs);
    let mut seeds: Option<Arc<Typing>> = None;
    for stmt in body {
        let seed = seeds
            .get_or_insert_with(|| {
                Arc::new(Typing {
                    ctors: walker.typing.ctors.clone(),
                    producers: walker.typing.producers.clone(),
                    locals: HashSet::new(),
                })
            })
            .clone();
        let _ = crate::walk::walk(std::slice::from_ref(stmt), &mut |event| {
            if let crate::walk::Event::Node(crate::walk::Node::Stmt(Stmt::FunctionDef(def))) = event
            {
                let mut scope = Walker::new(module, call_ids, (*seed).clone(), &attrs);
                for parameter in &def.parameters {
                    let name = parameter.name().as_str();
                    scope.typing.locals.insert(name.to_owned());
                    scope.typing.ctors.remove(name);
                    scope.typing.producers.remove(name);
                }
                scope.suite(def.body.as_slice(), 0);
                out.insert(convert_span(def.range()), scope.finish());
            }
            std::ops::ControlFlow::Continue(())
        });
        let before = (walker.typing.ctors.len(), walker.typing.producers.len());
        let versions = walker.versions;
        walker.stmt(stmt, 0);
        if walker.versions != versions
            || before != (walker.typing.ctors.len(), walker.typing.producers.len())
        {
            seeds = None;
        }
    }
    out.insert(Span::new(0, usize::MAX), walker.finish());
    out
}

struct Walker<'a> {
    module: &'a Module,
    call_ids: &'a HashMap<Span, CallId>,
    typing: Typing,
    /// `self.<attr>` paths assigned a factory call of a known library object anywhere in the
    /// file (`self.conn = sqlite3.connect(..)`), by the factory's qualified name.
    attrs: &'a HashMap<String, String>,
    /// Bumped on every typing change, so the module snapshot is rebuilt only when it moved.
    versions: u64,
    loop_ctx: Option<LoopBound>,
    facts: FnStructure,
}

impl<'a> Walker<'a> {
    fn new(
        module: &'a Module,
        call_ids: &'a HashMap<Span, CallId>,
        typing: Typing,
        attrs: &'a HashMap<String, String>,
    ) -> Self {
        Walker {
            module,
            call_ids,
            typing,
            attrs,
            versions: 0,
            loop_ctx: None,
            facts: FnStructure::default(),
        }
    }

    fn finish(self) -> FnStructure {
        self.facts
    }

    fn suite(&mut self, stmts: &[Stmt], depth: usize) {
        for stmt in stmts {
            self.stmt(stmt, depth);
        }
    }

    fn join(&mut self, states: Vec<Typing>) {
        let mut states = states.into_iter();
        let Some(mut joined) = states.next() else {
            return;
        };
        for state in states {
            joined
                .ctors
                .retain(|name, value| state.ctors.get(name) == Some(value));
            joined
                .producers
                .retain(|name, value| state.producers.get(name) == Some(value));
            joined.locals.extend(state.locals);
        }
        self.typing = joined;
        self.versions += 1;
    }

    #[allow(clippy::too_many_lines)] // one arm per statement kind
    fn stmt(&mut self, stmt: &Stmt, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        match stmt {
            Stmt::Assign(assign) => {
                let value = self.expr(&assign.value, depth + 1);
                self.note_attribute_assignment(
                    assign.targets.as_slice(),
                    Some(&assign.value),
                    stmt,
                );
                for target in &assign.targets {
                    self.bind_target(target, &value);
                }
            }
            Stmt::AnnAssign(assign) => {
                if let Some(value) = &assign.value {
                    let evaluated = self.expr(value, depth + 1);
                    self.note_attribute_assignment(
                        std::slice::from_ref(&assign.target),
                        Some(value),
                        stmt,
                    );
                    self.bind_target(&assign.target, &evaluated);
                }
            }
            Stmt::AugAssign(assign) => {
                self.expr(&assign.value, depth + 1);
                if let Some(name) = assign.target.as_name_expr() {
                    self.typing.locals.insert(name.id.to_string());
                    self.typing.ctors.remove(name.id.as_str());
                    self.typing.producers.remove(name.id.as_str());
                    self.versions += 1;
                }
            }
            Stmt::Return(statement) => {
                if let Some(value) = &statement.value {
                    self.expr(value, depth + 1);
                    self.facts.returns.push(ReturnInfo {
                        span: convert_span(value.range()),
                        origins: OriginSet::empty(),
                        flow: FlowKind::Direct,
                    });
                }
            }
            Stmt::Expr(statement) => {
                self.expr(&statement.value, depth + 1);
            }
            Stmt::If(if_stmt) => {
                self.expr(&if_stmt.test, depth + 1);
                let mut next = self.typing.clone();
                let mut ends = Vec::new();
                self.suite(if_stmt.body.as_slice(), depth + 1);
                ends.push(self.typing.clone());
                let mut has_else = false;
                for clause in &if_stmt.elif_else_clauses {
                    self.typing = next.clone();
                    if let Some(test) = &clause.test {
                        self.expr(test, depth + 1);
                        next = self.typing.clone();
                    } else {
                        has_else = true;
                    }
                    self.suite(clause.body.as_slice(), depth + 1);
                    ends.push(self.typing.clone());
                }
                if !has_else {
                    ends.push(next);
                }
                self.join(ends);
            }
            Stmt::While(while_stmt) => {
                let parent = self.enter_loop(crate::loops::while_bound(while_stmt));
                self.expr(&while_stmt.test, depth + 1);
                self.suite(while_stmt.body.as_slice(), depth + 1);
                self.suite(while_stmt.orelse.as_slice(), depth + 1);
                self.loop_ctx = parent;
            }
            Stmt::For(for_stmt) => {
                let parent = self.enter_loop(crate::loops::for_bound(for_stmt));
                let iter = self.expr(&for_stmt.iter, depth + 1);
                self.bind_target(&for_stmt.target, &iter);
                self.suite(for_stmt.body.as_slice(), depth + 1);
                self.suite(for_stmt.orelse.as_slice(), depth + 1);
                self.loop_ctx = parent;
            }
            Stmt::With(with_stmt) => {
                for item in &with_stmt.items {
                    let value = self.expr(&item.context_expr, depth + 1);
                    if let Some(vars) = &item.optional_vars {
                        self.bind_target(vars, &value);
                    }
                }
                self.suite(with_stmt.body.as_slice(), depth + 1);
            }
            Stmt::Try(try_stmt) => {
                self.suite(try_stmt.body.as_slice(), depth + 1);
                for handler in &try_stmt.handlers {
                    let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                    self.suite(handler.body.as_slice(), depth + 1);
                }
                self.suite(try_stmt.orelse.as_slice(), depth + 1);
                self.suite(try_stmt.finalbody.as_slice(), depth + 1);
            }
            Stmt::Match(match_stmt) => {
                self.expr(&match_stmt.subject, depth + 1);
                for case in &match_stmt.cases {
                    if let Some(guard) = &case.guard {
                        self.expr(guard, depth + 1);
                    }
                    self.suite(case.body.as_slice(), depth + 1);
                }
            }
            Stmt::Raise(raise) => {
                for part in [&raise.exc, &raise.cause].into_iter().flatten() {
                    self.expr(part, depth + 1);
                }
            }
            Stmt::Assert(assert) => {
                self.expr(&assert.test, depth + 1);
                if let Some(msg) = &assert.msg {
                    self.expr(msg, depth + 1);
                }
            }
            Stmt::Delete(delete) => {
                for target in &delete.targets {
                    self.expr(target, depth + 1);
                }
            }
            Stmt::TypeAlias(alias) => {
                self.expr(&alias.value, depth + 1);
            }
            // Nested definitions have their own scope; the rest binds nothing that is typed.
            Stmt::FunctionDef(_)
            | Stmt::ClassDef(_)
            | Stmt::Import(_)
            | Stmt::ImportFrom(_)
            | Stmt::Global(_)
            | Stmt::Nonlocal(_)
            | Stmt::Pass(_)
            | Stmt::Break(_)
            | Stmt::Continue(_)
            | Stmt::IpyEscapeCommand(_) => {}
        }
    }

    /// Unbounded wins over nested bounded loops.
    fn enter_loop(&mut self, bound: LoopBound) -> Option<LoopBound> {
        let parent = self.loop_ctx;
        self.loop_ctx = Some(match (parent, bound) {
            (_, LoopBound::Unbounded) | (Some(LoopBound::Unbounded), _) => LoopBound::Unbounded,
            _ => LoopBound::Bounded,
        });
        parent
    }

    fn bind_target(&mut self, target: &Expr, value: &Typed) {
        match target {
            Expr::Name(name) => self.bind_name(name.id.as_str(), value),
            Expr::Tuple(tuple) => {
                for element in &tuple.elts {
                    self.bind_target(element, value);
                }
            }
            Expr::List(list) => {
                for element in &list.elts {
                    self.bind_target(element, value);
                }
            }
            Expr::Starred(starred) => self.bind_target(&starred.value, value),
            _ => {}
        }
    }

    fn bind_name(&mut self, name: &str, value: &Typed) {
        self.versions += 1;
        self.typing.locals.insert(name.to_owned());
        self.typing.ctors.remove(name);
        self.typing.producers.remove(name);
        if let Some(qualified) = &value.ctor {
            self.typing.ctors.insert(name.to_owned(), qualified.clone());
        }
        if let Some(qualified) = value.producer.as_ref().or(value.produced.as_ref()) {
            self.typing
                .producers
                .insert(name.to_owned(), qualified.clone());
        }
    }

    /// `obj.attr = <expr>`, annotated forms, and tuple unpacking where every target is an
    /// attribute chain rooted at a plain name.
    fn note_attribute_assignment(&mut self, targets: &[Expr], value: Option<&Expr>, stmt: &Stmt) {
        let mut attribute_targets: Vec<&Expr> = Vec::new();
        for target in targets {
            match target {
                Expr::Tuple(tuple) => {
                    if tuple.elts.iter().any(|e| !is_attribute_target(e)) {
                        return;
                    }
                    attribute_targets.extend(tuple.elts.iter());
                }
                other => {
                    if !is_attribute_target(other) {
                        return;
                    }
                    attribute_targets.push(other);
                }
            }
        }
        if attribute_targets.is_empty() {
            return;
        }
        let span = convert_span(stmt.range());
        let value_is_none = value.is_some_and(Expr::is_none_literal_expr);
        let secret_target = attribute_targets
            .iter()
            .filter_map(|target| target.as_attribute_expr())
            .any(|attribute| is_secret_shaped_name(attribute.attr.as_str()));
        let value_text = match value {
            Some(Expr::StringLiteral(literal)) if !secret_target => {
                Some(literal.value.to_str().to_owned())
            }
            _ => None,
        };
        for target in attribute_targets {
            let Some(written) = dotted_path_text(target) else {
                continue;
            };
            let qualname = self.attribute_qualname(target, &written);
            self.facts.attributes.push(AttributeAssignment {
                target: written,
                qualname,
                value_text: value_text.clone(),
                value_is_none,
                origins: OriginSet::empty(),
                span,
            });
        }
    }

    /// The written chain joined to a constructor binding's qualified name, else resolved through
    /// imports (unbound builtins keep the written chain); a local base without a constructor
    /// binding resolves to `None`.
    fn attribute_qualname(&self, target: &Expr, written: &str) -> Option<String> {
        let root = dotted_root(target)?;
        if let Some(qualified) = self.typing.ctors.get(root) {
            return Some(join_path(qualified, &written[root.len()..]));
        }
        if self.typing.locals.contains(root) {
            return None;
        }
        let at = usize::from(target.range().start());
        resolved_path(self.module, written, at).or(Some(written.to_owned()))
    }

    /// The qualified name of a call: a producer or constructor root joins the written chain; a
    /// local root without one is dynamic (`None`); then the resolved import path, the written
    /// path for an unbound root (builtins such as `open`), or `None` for a shadowed root.
    fn call_qualname(&self, call: &ruff_python_ast::ExprCall) -> Option<String> {
        let path = crate::resolve::dotted_path(&call.func)?;
        let at = usize::from(call.func.range().start());
        if let Some((prefix, qualified)) = self
            .attrs
            .iter()
            .filter(|(prefix, _)| {
                path.strip_prefix(prefix.as_str())
                    .is_some_and(|rest| rest.starts_with('.'))
            })
            .max_by_key(|(prefix, _)| prefix.len())
        {
            return Some(join_path(qualified, &path[prefix.len()..]));
        }
        let root = path.split('.').next().unwrap_or(&path);
        if path.contains('.')
            && let Some(qualified) = self.typing.producers.get(root)
        {
            return Some(join_path(qualified, &path[root.len()..]));
        }
        if let Some(qualified) = self.typing.ctors.get(root) {
            return Some(join_path(qualified, &path[root.len()..]));
        }
        if self.typing.locals.contains(root) {
            return None;
        }
        match self.module.binding_target_at(root, at) {
            Some(None) => None,
            Some(Some(_)) => resolved_path(self.module, &path, at).or_else(|| Some(path.clone())),
            None => Some(path),
        }
    }

    /// The name of a call, and for a method called straight on a call result
    /// (`httpx.Client().get(..)`, which has no dotted path) the base's name joined to the method.
    fn chain_qualname(&self, call: &ruff_python_ast::ExprCall) -> Option<String> {
        self.call_qualname(call).or_else(|| {
            let attribute = call.func.as_attribute_expr()?;
            let base = attribute.value.as_call_expr()?;
            // A library object only: `open(..).write` stays unnamed.
            let base = self
                .chain_qualname(base)
                .filter(|name| name.contains('.'))?;
            Some(format!("{base}.{}", attribute.attr.as_str()))
        })
    }

    /// Visits `expr` in source order, recording every call; returns its naming.
    #[allow(clippy::too_many_lines)] // one arm per expression kind
    fn expr(&mut self, expr: &Expr, depth: usize) -> Typed {
        if depth > MAX_DEPTH {
            return Typed::default();
        }
        match expr {
            Expr::Name(name) => {
                let root = self
                    .typing
                    .ctors
                    .get(name.id.as_str())
                    .or_else(|| self.typing.producers.get(name.id.as_str()))
                    .cloned();
                Typed {
                    ctor: root.clone(),
                    producer: root,
                    ..Typed::default()
                }
            }
            Expr::Attribute(attribute) => {
                let inner = self.expr(&attribute.value, depth + 1);
                if let Some(qualified) = dotted_path_text(expr).and_then(|p| self.attrs.get(&p)) {
                    return Typed {
                        producer: Some(qualified.clone()),
                        ..Typed::default()
                    };
                }
                Typed {
                    produced: inner.produced,
                    producer: inner.producer,
                    ..Typed::default()
                }
            }
            Expr::Call(call) => self.call(call, depth),
            Expr::StringLiteral(literal) => Typed {
                literal: Some(literal.value.to_str().to_owned()),
                ..Typed::default()
            },
            Expr::FString(fstring) => {
                for part in &fstring.value {
                    if let ruff_python_ast::FStringPartRef::FString(part) = part {
                        self.interpolations(&part.elements, depth);
                    }
                }
                Typed::default()
            }
            Expr::TString(tstring) => {
                for part in tstring.value.as_slice() {
                    self.interpolations(&part.elements, depth);
                }
                Typed::default()
            }
            Expr::BinOp(bin) => {
                self.expr(&bin.left, depth + 1);
                self.expr(&bin.right, depth + 1);
                Typed::default()
            }
            Expr::List(list) => self.all(list.elts.iter(), depth),
            Expr::Tuple(tuple) => self.all(tuple.elts.iter(), depth),
            Expr::Set(set) => self.all(set.elts.iter(), depth),
            Expr::Dict(dict) => {
                for item in &dict.items {
                    if let Some(key) = &item.key {
                        self.expr(key, depth + 1);
                    }
                    self.expr(&item.value, depth + 1);
                }
                Typed::default()
            }
            Expr::Subscript(subscript) => {
                let value = self.expr(&subscript.value, depth + 1);
                self.expr(&subscript.slice, depth + 1);
                Typed {
                    produced: value.produced,
                    producer: value.producer,
                    ..Typed::default()
                }
            }
            Expr::Starred(starred) => {
                self.expr(&starred.value, depth + 1);
                Typed::default()
            }
            Expr::Named(named) => {
                let value = self.expr(&named.value, depth + 1);
                self.bind_target(&named.target, &value);
                self.expr(&named.target, depth + 1);
                Typed::default()
            }
            Expr::BoolOp(bool_op) => self.all(bool_op.values.iter(), depth),
            Expr::If(if_expr) => {
                self.expr(&if_expr.test, depth + 1);
                self.expr(&if_expr.body, depth + 1);
                self.expr(&if_expr.orelse, depth + 1);
                Typed::default()
            }
            Expr::Await(await_expr) => {
                self.expr(&await_expr.value, depth + 1);
                Typed::default()
            }
            Expr::Yield(yield_expr) => {
                if let Some(value) = &yield_expr.value {
                    self.expr(value, depth + 1);
                }
                Typed::default()
            }
            Expr::YieldFrom(yield_from) => {
                self.expr(&yield_from.value, depth + 1);
                Typed::default()
            }
            Expr::Lambda(lambda) => {
                self.expr(&lambda.body, depth + 1);
                Typed::default()
            }
            Expr::ListComp(comp) => self.comprehension(&comp.generators, [&*comp.elt], depth),
            Expr::SetComp(comp) => self.comprehension(&comp.generators, [&*comp.elt], depth),
            Expr::Generator(comp) => self.comprehension(&comp.generators, [&*comp.elt], depth),
            Expr::DictComp(comp) => self.comprehension(
                &comp.generators,
                comp.key.iter().map(|key| &**key).chain([&*comp.value]),
                depth,
            ),
            Expr::UnaryOp(unary) => {
                self.expr(&unary.operand, depth + 1);
                Typed::default()
            }
            Expr::Compare(compare) => {
                for operand in &compare.operands {
                    self.expr(operand, depth + 1);
                }
                Typed::default()
            }
            Expr::Slice(slice) => {
                for part in [&slice.lower, &slice.upper, &slice.step]
                    .into_iter()
                    .flatten()
                {
                    self.expr(part, depth + 1);
                }
                Typed::default()
            }
            Expr::BytesLiteral(_)
            | Expr::NumberLiteral(_)
            | Expr::BooleanLiteral(_)
            | Expr::NoneLiteral(_)
            | Expr::EllipsisLiteral(_)
            | Expr::IpyEscapeCommand(_) => Typed::default(),
        }
    }

    fn all<'e>(&mut self, elements: impl Iterator<Item = &'e Expr>, depth: usize) -> Typed {
        for element in elements {
            self.expr(element, depth + 1);
        }
        Typed::default()
    }

    fn interpolations(
        &mut self,
        elements: &ruff_python_ast::InterpolatedStringElements,
        depth: usize,
    ) {
        for element in elements {
            if let ruff_python_ast::InterpolatedStringElement::Interpolation(interpolation) =
                element
            {
                self.expr(&interpolation.expression, depth + 1);
            }
        }
    }

    fn comprehension<'e>(
        &mut self,
        generators: &[ruff_python_ast::Comprehension],
        elements: impl IntoIterator<Item = &'e Expr>,
        depth: usize,
    ) -> Typed {
        for generator in generators {
            let iter = self.expr(&generator.iter, depth + 1);
            self.bind_target(&generator.target, &iter);
            for condition in &generator.ifs {
                self.expr(condition, depth + 1);
            }
        }
        for element in elements {
            self.expr(element, depth + 1);
        }
        Typed::default()
    }

    /// Records the calls inside a callee expression (`a()` of `a().b()`), innermost first.
    fn calls_in_callee(&mut self, expr: &Expr, depth: usize) {
        match expr {
            Expr::Attribute(attribute) => self.calls_in_callee(&attribute.value, depth),
            Expr::Call(call) => {
                self.call(call, depth + 1);
            }
            _ => {}
        }
    }

    fn call(&mut self, call: &ruff_python_ast::ExprCall, depth: usize) -> Typed {
        self.calls_in_callee(&call.func, depth);
        let qualname = self.call_qualname(call);
        let span = convert_span(call.range());
        let mut arguments = Vec::new();
        for argument in &call.arguments.args {
            arguments.push(self.argument(argument, None, depth + 1));
        }
        for keyword in &call.arguments.keywords {
            let name = keyword
                .arg
                .as_ref()
                .map(ruff_python_ast::Identifier::as_str);
            arguments.push(self.argument(&keyword.value, name, depth + 1));
        }
        // The object the call is made on: a call base is typed from the chain call that was
        // already recorded above, never evaluated twice.
        let producer = call.func.as_attribute_expr().map(|attribute| {
            let base = match &*attribute.value {
                Expr::Call(inner) => Typed {
                    producer: self.chain_qualname(inner),
                    ..Typed::default()
                },
                other => self.expr(other, depth + 1),
            };
            (attribute.attr.as_str().to_owned(), base)
        });
        let followup_root = producer.as_ref().and_then(|(method, base)| {
            let root = base.producer.as_ref().or(base.ctor.as_ref())?;
            Some(format!("{root}.{method}"))
        });
        let qualname = qualname.or_else(|| {
            let on_call = call
                .func
                .as_attribute_expr()
                .is_some_and(|a| a.value.is_call_expr());
            followup_root.clone().filter(|root| {
                // A library object only: `open(..).write` stays unnamed.
                on_call
                    && root
                        .rsplit_once('.')
                        .is_some_and(|(base, _)| base.contains('.'))
            })
        });
        let sink = classify_sink(qualname.as_deref(), producer.as_ref(), self.module);
        // A factory call of a known library object (`sqlite3.connect`, `openai.OpenAI`).
        let factory = match (&producer, &qualname) {
            (None, Some(qualified)) if flow::sink_of(qualified).is_none() => {
                Some(qualified.as_str())
            }
            _ => None,
        };
        let producer_root = factory.and_then(|qualified| {
            resolved_path(self.module, qualified, 0)
                .or_else(|| Some(qualified.to_owned()))
                .filter(|name| name.contains('.'))
        });
        if let Some(id) = self.call_ids.get(&span) {
            self.facts.calls.push(CallInfo {
                id: *id,
                span,
                qualname: qualname.clone(),
                method: call
                    .func
                    .as_attribute_expr()
                    .map(|a| a.attr.as_str().to_owned()),
                sink,
                arguments,
                in_loop: self.loop_ctx.unwrap_or(LoopBound::NotInLoop),
            });
        }
        Typed {
            literal: None,
            ctor: qualname,
            produced: followup_root,
            producer: producer_root,
        }
    }

    fn argument(&mut self, argument: &Expr, keyword: Option<&str>, depth: usize) -> ArgInfo {
        let value = self.expr(argument, depth);
        // A credential-keyword argument's text is never exposed, and a secret-shaped literal is
        // hidden wherever it appears.
        let value_text = value.literal.filter(|text| {
            !keyword.is_some_and(is_credential_keyword) && !is_secret_literal_content(text)
        });
        ArgInfo {
            name: keyword.map(str::to_owned),
            span: convert_span(argument.range()),
            origins: OriginSet::empty(),
            flow: FlowKind::Direct,
            value_text,
            receiver: false,
        }
    }
}

/// `self.<attr> = factory(..)` anywhere in the file, where the factory resolves to a qualified
/// library name that is not itself a sink: the attribute then types like a local bound to it.
/// shortcut: any method of any class of the file counts and the last assignment wins; upgrade
/// with per-class attributes from the semantic model.
fn instance_factories(module: &Module) -> HashMap<String, String> {
    let mut found = HashMap::new();
    let _ = crate::walk::walk(&module.ast().body, &mut |event| {
        if let crate::walk::Event::Node(crate::walk::Node::Stmt(Stmt::Assign(assign))) = event
            && let [target] = assign.targets.as_slice()
            && let Some(written) = dotted_path_text(target)
            && written.starts_with("self.")
            && let Expr::Call(call) = &*assign.value
            && let Some(path) = crate::resolve::dotted_path(&call.func)
            && let Some(qualified) =
                resolved_path(module, &path, usize::from(call.func.range().start()))
            && qualified.contains('.')
            && flow::sink_of(&qualified).is_none()
        {
            found.insert(written, qualified);
        }
        std::ops::ControlFlow::Continue(())
    });
    found
}

/// The qualified name the dotted path `path` denotes at `at`, `None` when its root is shadowed or
/// rebinds to an opaque value.
pub(crate) fn resolved_path(module: &Module, path: &str, at: usize) -> Option<String> {
    let root = path.split('.').next().unwrap_or(path);
    match module.binding_target_at(root, at)? {
        None => None,
        Some(qualified) => {
            if path == qualified
                || path
                    .strip_prefix(qualified)
                    .is_some_and(|rest| rest.starts_with('.'))
            {
                Some(path.to_owned())
            } else {
                Some(join_path(qualified, &path[root.len()..]))
            }
        }
    }
}

/// The dotted path of a name or attribute chain rooted at a plain name.
fn dotted_path_text(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Name(name) => Some(name.id.as_str().to_owned()),
        Expr::Attribute(attribute) => {
            let mut path = dotted_path_text(&attribute.value)?;
            path.push('.');
            path.push_str(attribute.attr.as_str());
            Some(path)
        }
        _ => None,
    }
}

/// The root name of a name or attribute chain rooted at a plain name.
fn dotted_root(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Name(name) => Some(name.id.as_str()),
        Expr::Attribute(attribute) => dotted_root(&attribute.value),
        _ => None,
    }
}

/// True when `expr` is an attribute chain rooted at a plain name: an attribute-assignment target.
fn is_attribute_target(expr: &Expr) -> bool {
    expr.as_attribute_expr()
        .is_some_and(|attribute| dotted_root(&attribute.value).is_some())
}

/// The operation a call performs: the resolved qualified name first, then a known method on a
/// classified producer, then an unambiguous method name on an unresolved base. A function of a
/// module that only holds safe parsers (`json.loads`, `tomllib.loads`) is never a sink.
fn classify_sink(
    qualname: Option<&str>,
    producer: Option<&(String, Typed)>,
    module: &Module,
) -> Option<Sink> {
    let from_safe_module = qualname.is_some_and(|qualified| {
        matches!(
            qualified.split('.').next().unwrap_or(""),
            "json" | "tomllib" | "toml"
        )
    });
    match qualname {
        Some(_) if from_safe_module => None,
        Some(qualified) => flow::sink_of(qualified).or_else(|| {
            flow::sink_of_method_on(qualified.rsplit('.').next().unwrap_or(qualified), qualified)
                .filter(|_| qualified.contains('.'))
                .filter(|_| {
                    let root = qualified.split('.').next().unwrap_or("");
                    module.binding_target_at(root, 0).is_none()
                })
        }),
        None => producer.and_then(|(method, base)| {
            let base_root = base.producer.as_deref().or(base.ctor.as_deref());
            let base_sink = base_root.and_then(flow::sink_of);
            if base_root.is_some() && (base_sink.is_some() || method != "get") {
                flow::sink_of_method_on(method, base_root.unwrap_or_default())
            } else {
                flow::sink_of_unambiguous_method(method)
            }
        }),
    }
}
