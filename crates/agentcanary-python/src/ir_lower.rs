//! Lowering of one parsed Python file to a [`FileIr`]: the per-file input of
//! the graph engine (engine-architecture.md, phase 2 and step 12).
//!
//! Nothing consumes it yet (no `engine.rs` or scan-path change): the next
//! step bulk-loads it into `AnalysisGraph`. A `FileIr` owns plain data only
//! (no `Rc`, no `RefCell`, no AST borrows), so it is `Send` and is built in
//! parallel per file.
//!
//! One [`FunctionIr`] per scope: the synthetic `<module>` scope, every `def`
//! (nested ones included) and every `class` body. Ids inside a function
//! ([`ValueId`], [`BlockId`]) are dense indices local to that function; the
//! loader offsets them with the node id it assigned to the function's first
//! value/block.
//!
//! # Mapping to the section 1 schema
//!
//! | `FileIr` | Graph |
//! |---|---|
//! | `FunctionIr` | `Function` (`name`, `qualname`, `is_module`, `complete`, `incomplete_reason()`); `parent` gives `CONTAINS` Function→Function, the file gives `CONTAINS` File→Function |
//! | `CallIr` | `Call` (`callee` = `callee`, `resolved` = `callee.is_some()`, `in_loop`); `CONTAINS` Function→Call |
//! | `CallIr::args` | `Arg` on the value `ArgIr::value` (extra label), `ARG_OF` Arg→Call with `pos`/`keyword` on the edge |
//! | `CallIr::result` | `Value` of kind `CallResult`, `RESULT_OF` Value→Call |
//! | `CallIr::receiver` | the value of `x` in `x.m(..)`; spec propagators (`receiver`) read it |
//! | `ValueIr` | `Value` (`name`; `origins` empty until the spec and the fixpoint fill them) |
//! | `FunctionIr::params` | `PARAM_OF` Value→Function with `pos` and `name` |
//! | `FunctionIr::flows` | `FLOWS_TO` Value→Value |
//! | `FunctionIr::blocks`, `edges` | internal `_Block` nodes and `_CFG` (`Normal`), `_CFG_TRUE`, `_CFG_FALSE`, `_CFG_EXC` edges |
//! | `FunctionIr::defs` / `uses` | internal `_DEF` Block→Value / `_USE` Value→Block |
//! | `FunctionIr::returns` | the values of `return` expressions, for summaries (phase 7) |
//!
//! Locations: every value, call and block carries a byte [`Span`]; the loader
//! converts it with the file's `SourceId` (`FileIr::source`).
//!
//! # What `FLOWS_TO` contains
//!
//! - assignment: right-hand side to the bound value (`x = e`, `for x in e`,
//!   `with e as x`, `(x := e)`, `except E as x` binds without a source);
//! - composition: every operand to the result (`a + b`, f-string, container
//!   literal, subscript, comparison, comprehension, lambda body);
//! - attribute read: root name to the `a.b` read;
//! - reaching definitions: a definition value to every use of the same key
//!   it reaches over the CFG. A key is a name or a dotted path rooted at a
//!   name (`x`, `self.x`). Assigning a key kills it and every longer path
//!   below it; `d[k] = v` is a weak definition of `d` (does not kill).
//!
//! Calls never add a flow from arguments to result: propagators come from the
//! spec in the next phase. Exception edges carry the state *before* the
//! raising block, so a handler never sees a definition its own statement did
//! not finish.
//!
//! # Incompleteness
//!
//! `complete = false` plus a non-empty reason list when the work budget ran
//! out, an expression nested deeper than the cap, a `global`/`nonlocal`
//! declaration (writes escape the scope), or a file with syntax errors.
//! Flows already computed stay in the output (they are real, the set may be
//! short).
//!
//! shortcut: attribute keys are per function; `self.x = v` in one method does
//! not flow to `self.x` read in another (cross-method flow comes from
//! `SemanticModel::instance_attributes` in the graph phase). Free variables
//! (module globals, closure reads) get no local flow either.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use agentcanary_core::ir::LoopBound;
use agentcanary_core::model::{SourceId, Span};
use ruff_python_ast::{
    Comprehension, ExceptHandler, Expr, InterpolatedStringElement, Parameters, Pattern, Stmt,
    UnaryOp,
};
use ruff_text_size::{Ranged, TextRange};

use crate::const_sets::ConstSets;
use crate::control_flow::{ControlFlowGraph, NodeKind};
use crate::dispatch::{Dispatch, Tables, classify};
use crate::engine::MODULE_FUNCTION_NAME;
use crate::module::Module;
use crate::semantic::{BindingKind, SemanticModel};

/// Index of a value inside its [`FunctionIr`].
pub type ValueId = u32;
/// Index of a CFG block inside its [`FunctionIr`].
pub type BlockId = u32;

/// Work cap per function for the reaching-definition fixpoint, counted in
/// merged state entries.
pub const DEFAULT_MAX_WORK: usize = 2_000_000;
/// Deepest expression nesting lowered before the function is marked
/// incomplete.
const MAX_EXPR_DEPTH: usize = 400;
const RED_ZONE: usize = 128 * 1024;
const STACK_GROW: usize = 2 * 1024 * 1024;

/// Budgets of one lowering run.
#[derive(Clone, Copy, Debug)]
pub struct LowerOptions {
    /// Merged state entries the fixpoint of one function may process.
    pub max_work: usize,
}

impl Default for LowerOptions {
    fn default() -> Self {
        Self {
            max_work: DEFAULT_MAX_WORK,
        }
    }
}

/// The lowered form of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileIr {
    /// The file's source handle.
    pub source: SourceId,
    /// False when the parser reported syntax errors.
    pub parse_ok: bool,
    /// One entry per scope: `<module>` first, then in discovery order
    /// (breadth first). `FunctionIr::parent` indexes this list.
    pub functions: Vec<FunctionIr>,
    /// What each module-level name stands for after the file runs (the last binding wins): a
    /// `def`, or an import. Anything else (a class, a plain assignment) is absent.
    pub exports: BTreeMap<String, Export>,
    /// Module-level `NAME = {"k": "v", ..}` assigned once, with string literals only: the
    /// template strings a `NAME["k"].replace(..)` call reads.
    pub consts: BTreeMap<String, BTreeMap<String, String>>,
}

/// A string known statically at a `x.replace("old", new)` call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Template {
    /// `"..."`.
    Literal(String),
    /// `NAME["key"]` where `NAME` resolves to a module-level name.
    Item {
        /// The dictionary's name.
        root: String,
        /// The key.
        key: String,
    },
}

/// A module-level name another file can import.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Export {
    /// A `def`, by the span of its name.
    Function(Span),
    /// An import (a re-export): the qualified name it stands for, dots kept for relative ones.
    Import(String),
    /// A `@classmethod` exported as `Class.method`: a call through the class binds its first
    /// parameter.
    BoundMethod(Span),
}

/// What kind of scope a [`FunctionIr`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKindIr {
    /// The synthetic module scope.
    Module,
    /// A `def`.
    Function,
    /// A `class` body.
    Class,
}

/// Why a function is incomplete.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum IncompleteReason {
    /// The fixpoint work budget ran out.
    Budget,
    /// An expression nested deeper than the cap.
    DepthLimit,
    /// `global` or `nonlocal` inside a function.
    GlobalDeclaration,
    /// The file has syntax errors; the AST is partial.
    SyntaxError,
}

impl IncompleteReason {
    /// The label stored in the graph (`Function.incomplete_reason`).
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            IncompleteReason::Budget => "budget",
            IncompleteReason::DepthLimit => "depth-limit",
            IncompleteReason::GlobalDeclaration => "global-declaration",
            IncompleteReason::SyntaxError => "syntax-error",
        }
    }
}

/// One scope: module, function or class body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FunctionIr {
    /// Simple name (`<module>` for the module scope).
    pub name: String,
    /// Dotted path through the enclosing scopes (`Class.method`).
    pub qualname: String,
    /// What opened the scope.
    pub kind: ScopeKindIr,
    /// Index of the enclosing scope in [`FileIr::functions`].
    pub parent: Option<usize>,
    /// Byte range of the whole scope.
    pub span: Span,
    /// True for a `def` with decorators (a route, a tool: something else may call it).
    pub decorated: bool,
    /// For a class: its base expressions as dotted paths, import-qualified when imported.
    pub bases: Vec<String>,
    /// Parameters in declaration order.
    pub params: Vec<ParamIr>,
    /// Every value, indexed by [`ValueId`].
    pub values: Vec<ValueIr>,
    /// Every call in the scope's own body, in source order of lowering.
    pub calls: Vec<CallIr>,
    /// CFG blocks, indexed by [`BlockId`] (the CFG's node order).
    pub blocks: Vec<BlockIr>,
    /// CFG edges, sorted.
    pub edges: Vec<BlockEdge>,
    /// `FLOWS_TO` edges (from, to), sorted and deduplicated.
    pub flows: Vec<(ValueId, ValueId)>,
    /// `_DEF` edges (block, value).
    pub defs: Vec<(BlockId, ValueId)>,
    /// `_USE` edges (value, block).
    pub uses: Vec<(ValueId, BlockId)>,
    /// Values of the `return` expressions.
    pub returns: Vec<ValueId>,
    /// The `if`/`elif`/`while`/`assert` conditions, for sanitizer-by-validation.
    pub guards: Vec<GuardIr>,
    /// Names assigned a resolved path (`x = p.resolve()`, `x = os.path.realpath(p)`): only a
    /// resolved value can be confined by a prefix or ancestor check.
    pub resolved: Vec<String>,
    /// Blocks of `raise` statements.
    pub raises: Vec<BlockId>,
    /// Plain-name first targets of `x = ..` and `x: T = ..` statements: the binding and the
    /// statement span (secret reads bound to a name).
    pub assigns: Vec<(ValueId, Span)>,
    /// Calls in this scope whose callee is picked at run time and could not be resolved to
    /// candidates (`HANDLERS[name](x)` with an unknown table, `getattr(obj, name)(x)`).
    pub unresolved_dispatch: Vec<Span>,
    /// For a class: `attr: T` declarations of its body (pydantic fields, dataclass fields,
    /// annotated class attributes), attribute name to `T` as a dotted path, import-qualified.
    pub annotated: Vec<(String, String)>,
    /// False when the analysis of this scope is partial.
    pub complete: bool,
    /// Why, sorted; empty when `complete`.
    pub reasons: Vec<IncompleteReason>,
}

impl FunctionIr {
    /// The `Function.incomplete_reason` string: labels joined by `,`.
    #[must_use]
    pub fn incomplete_reason(&self) -> Option<String> {
        if self.reasons.is_empty() {
            return None;
        }
        let labels: Vec<&str> = self.reasons.iter().map(|r| r.label()).collect();
        Some(labels.join(","))
    }
}

/// The shape of a condition, reduced to what validation needs (the spec decides which calls
/// count). Names are plain names or dotted paths (`key`, `self.key`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuardExpr {
    /// `not e`.
    Not(Box<GuardExpr>),
    /// `a and b and ..`.
    And(Vec<GuardExpr>),
    /// `a or b or ..`.
    Or(Vec<GuardExpr>),
    /// `x in C` (`negated: false`) or `x not in C`.
    Member {
        /// The tested name.
        name: String,
        /// True for `not in`.
        negated: bool,
    },
    /// `x == "lit"` or `x != "lit"` against a literal.
    Equals {
        /// The tested name.
        name: String,
        /// True for `!=`.
        negated: bool,
    },
    /// A call used as a condition.
    Call {
        /// The resolved callee, else the callee as written.
        callee: Option<String>,
        /// The method name in `r.m(..)`.
        method: Option<String>,
        /// The name of the receiver `r`.
        receiver: Option<String>,
        /// The name of each positional argument, when it is one.
        args: Vec<Option<String>>,
        /// The names inside the second positional argument (`isinstance(x, (int, str))`).
        types: Vec<String>,
    },
    /// A check that the resolved path `name` stays under a root: `name.startswith(root)`,
    /// `os.path.commonpath([root, name]) == root`, `root in name.parents`, or either form on
    /// `name.resolve()` / `os.path.realpath(name)` inline. True means confined.
    Confined {
        /// The confined name.
        name: String,
    },
    /// Anything else.
    Other,
}

/// A condition block with the shape of its expression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardIr {
    /// The `Cond` block.
    pub block: BlockId,
    /// Its expression.
    pub expr: GuardExpr,
}

/// How a parameter is passed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    /// Positional (or positional-only): `pos` is its index.
    Positional,
    /// After `*`: keyword only (`pos` is -1).
    KeywordOnly,
    /// `*args` (`pos` is -1).
    VarArgs,
    /// `**kwargs` (`pos` is -1).
    VarKwargs,
}

/// One parameter, `PARAM_OF` Value→Function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamIr {
    /// The parameter's value.
    pub value: ValueId,
    /// Parameter name.
    pub name: String,
    /// Positional index, -1 when not positional.
    pub pos: i32,
    /// How it is passed.
    pub kind: ParamKind,
    /// True when the declaration gives it a default.
    pub has_default: bool,
    /// True when the annotation says the value is not free text (`Path`, `int`, `float`,
    /// `bool`): interpolating it cannot carry injected SQL or commands.
    pub non_text: bool,
    /// True when the annotation is `int`, `float` or `bool`: the value cannot be a path, so
    /// nothing a caller passes makes it a path origin.
    pub numeric: bool,
}

/// What a value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueKind {
    /// A function parameter.
    Param,
    /// A name or attribute path bound here (assignment, loop target, `def`).
    Binding,
    /// A read of a name or attribute path.
    Use,
    /// The result of a call (`RESULT_OF`).
    CallResult,
    /// Any other expression result (composition, attribute of a call...).
    Expr,
    /// A literal.
    Const,
}

/// One value node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueIr {
    /// What it is.
    pub kind: ValueKind,
    /// The bound or read name or dotted path, when it has one.
    pub name: Option<String>,
    /// Byte range of the expression or binding target.
    pub span: Span,
    /// The block that evaluates it, when the CFG has one.
    pub block: Option<BlockId>,
    /// True for an f-string or a binary operation (`a + b`, `"..." % b`): the value is built
    /// from its operands, whatever their origins.
    pub composed: bool,
    /// True for a conditional expression: the value is one of its branches unchanged.
    pub merge: bool,
    /// For `base[key]`: the base value and the key when it is a string literal.
    pub subscript: Option<(ValueId, Option<String>)>,
    /// A few edge characters of its base (`key[:4]`): hides a secret, not a command or path.
    pub masked: bool,
    /// A dict display or a keyed store, for per-key reads ([`dict_sources`]).
    pub shape: Option<Box<Shape>>,
}

fn elements(expr: &Expr) -> Option<&[Expr]> {
    match expr {
        Expr::Tuple(t) => Some(&t.elts),
        Expr::List(l) => Some(&l.elts),
        _ => None,
    }
}

/// The most entries of one dict display that are tracked per key.
/// shortcut: a larger display is read as one union, as before; raise it if a real
/// configuration table needs per-key reads.
pub const MAX_TRACKED_KEYS: usize = 64;

/// How one dict display entry is keyed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DictKey {
    /// A string literal key.
    Literal(String),
    /// Any other key expression: may be any key.
    Unknown,
    /// `**mapping`: the value is itself a mapping.
    Merge,
}

/// What a value is when a keyed read can look through it (the idea of pycg-rs
/// `ContainerFact::Mapping`, MIT, written here over this flow graph).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A dict display with its entries.
    Dict(Vec<(DictKey, ValueId)>),
    /// The binding of `d[key] = v`; `None` is a non-literal key.
    Store(Option<String>),
}

/// The values a read of `base[key]` (or `base.get(key)`) takes its origins from, when every
/// definition that reaches `base` is a dict display, a keyed store or a copy of one. `None`
/// when anything else (a parameter, a call result, `os.environ`, an update) can be in `base`:
/// the read then keeps the union of the whole mapping. `preds` is the flow predecessor table.
#[must_use]
pub fn dict_sources(
    function: &FunctionIr,
    preds: &[Vec<ValueId>],
    base: ValueId,
    key: &str,
) -> Option<Vec<ValueId>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![base];
    while let Some(node) = stack.pop() {
        if !seen.insert(node) {
            continue;
        }
        if seen.len() > 256 {
            return None;
        }
        let value = &function.values[node as usize];
        match value.shape.as_deref() {
            Some(Shape::Dict(entries)) => {
                for (entry_key, entry) in entries {
                    match entry_key {
                        DictKey::Literal(literal) if literal != key => {}
                        DictKey::Merge => stack.push(*entry),
                        _ => out.push(*entry),
                    }
                }
            }
            Some(Shape::Store(stored)) => {
                if stored.as_deref().is_none_or(|stored| stored == key) {
                    out.push(node);
                }
            }
            None if matches!(value.kind, ValueKind::Use | ValueKind::Binding)
                && !preds[node as usize].is_empty() =>
            {
                stack.extend(&preds[node as usize]);
            }
            None => return None,
        }
    }
    Some(out)
}

/// One call site.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallIr {
    /// Byte range of the whole call expression.
    pub span: Span,
    /// Qualified callee name through the semantic model (imports and
    /// aliases of them), `None` when it is not statically an import.
    pub callee: Option<String>,
    /// The callee as written when it is a dotted name (`client.chat.create`),
    /// for type-based resolution in the spec phase.
    pub callee_path: Option<String>,
    /// The span of the `def` name this call runs when it is a function of the same file
    /// (`helper(x)`, `self.method(x)`); the graph engine maps it to the function's node.
    pub target: Option<Span>,
    /// Loop context of the call.
    pub in_loop: LoopBound,
    /// The block that executes it.
    pub block: Option<BlockId>,
    /// Value of `x` in `x.m(..)`.
    pub receiver: Option<ValueId>,
    /// The method name `m` in `x.m(..)`, whatever `x` is (a literal, a call...).
    pub method: Option<String>,
    /// Arguments in source order.
    pub args: Vec<ArgIr>,
    /// The call's result value.
    pub result: ValueId,
    /// `x.replace("old", new)` with a statically known `x`: the receiver string and `old`. The
    /// new text flows into the result only then (an unknown receiver may be anything).
    pub replace: Option<(Template, String)>,
}

/// One argument of a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgIr {
    /// Positional index, -1 for a keyword argument.
    pub pos: i32,
    /// Keyword name; `None` for positional and for `**x`.
    pub keyword: Option<String>,
    /// True for `*x` and `**x`.
    pub unpack: bool,
    /// The argument expression's value.
    pub value: ValueId,
    /// When the argument names a function (`helper`, `mod.f`, `self.m`), resolved like a callee:
    /// its qualified import name and the span of a same-file `def`.
    pub function: Option<(Option<String>, Option<Span>)>,
    /// The element values of a keyword argument written as a tuple or list display, in order
    /// (`args=(code, result)`), so a spec invoker can bind them positionally.
    pub elements: Option<Vec<ValueId>>,
}

/// What a block is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockKind {
    /// Function entry.
    Entry,
    /// A statement (or compound-statement header).
    Stmt,
    /// A condition.
    Cond,
    /// A `try` junction.
    Junction,
    /// Function exit.
    Exit,
}

/// One CFG block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockIr {
    /// What it is.
    pub kind: BlockKind,
    /// Its source range; `None` for entry and exit.
    pub span: Option<Span>,
}

/// What an edge means.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EdgeKind {
    /// Ordinary flow.
    Normal,
    /// Condition true.
    True,
    /// Condition false.
    False,
    /// A statement raising into the `try` junction.
    Exception,
}

/// One CFG edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BlockEdge {
    /// Source block.
    pub from: BlockId,
    /// Target block.
    pub to: BlockId,
    /// Meaning.
    pub kind: EdgeKind,
}

/// Lowers `module` with the default budgets.
#[must_use]
pub fn lower_file(module: &Module) -> FileIr {
    lower_file_with(module, LowerOptions::default())
}

/// Lowers every module in parallel (phase 2: per file, no shared state), results in input order.
#[must_use]
pub fn lower_files(modules: &[&Module]) -> Vec<FileIr> {
    crate::par_map(modules, |module| lower_file(module))
}

/// Lowers `module`.
#[must_use]
pub fn lower_file_with(module: &Module, options: LowerOptions) -> FileIr {
    let model = SemanticModel::new(module.ast());
    let parse_ok = !module.has_syntax_errors();
    let mut jobs = vec![Job {
        kind: ScopeKindIr::Module,
        name: MODULE_FUNCTION_NAME.to_string(),
        qualname: MODULE_FUNCTION_NAME.to_string(),
        body: module.ast().body.as_slice(),
        params: None,
        parent: None,
        span: Span::new(0, usize::MAX),
        decorated: false,
        bases: Vec::new(),
    }];
    let mut functions = Vec::new();
    let sets = ConstSets::new(module.ast().body.as_slice());
    let tables = Tables::new(module.ast().body.as_slice(), &model);
    let mut next = 0;
    while next < jobs.len() {
        let job = jobs[next].clone();
        let mut function = Lowering::run(&job, next, &model, &sets, &tables, &mut jobs, options);
        if !parse_ok {
            function.reasons.push(IncompleteReason::SyntaxError);
            function.reasons.sort();
            function.reasons.dedup();
            function.complete = false;
        }
        functions.push(function);
        next += 1;
    }
    let mut exports = BTreeMap::new();
    for binding in model.scope_bindings(model.module_scope()) {
        let export = match &binding.kind {
            BindingKind::FunctionDef => Some(Export::Function(binding.span)),
            BindingKind::Import { qualified } | BindingKind::FromImport { qualified, .. } => {
                Some(Export::Import(qualified.clone()))
            }
            _ => None,
        };
        match export {
            Some(e) => exports.insert(binding.name.clone(), e),
            None => exports.remove(&binding.name),
        };
    }
    // A decorator can replace the function: another file does not follow calls into it.
    for stmt in &module.ast().body {
        if let Stmt::FunctionDef(function) = stmt
            && !function.decorator_list.is_empty()
            && matches!(
                exports.get(function.name.as_str()),
                Some(Export::Function(_))
            )
        {
            exports.remove(function.name.as_str());
        }
    }
    export_class_methods(module.ast().body.as_slice(), &mut exports);
    let mut consts: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for stmt in &module.ast().body {
        let Stmt::Assign(assign) = stmt else { continue };
        let ([Expr::Name(name)], Expr::Dict(dict)) = (assign.targets.as_slice(), &*assign.value)
        else {
            continue;
        };
        let once = model
            .bindings_of(model.module_scope(), name.id.as_str())
            .count()
            == 1;
        let items: Option<BTreeMap<String, String>> = dict
            .items
            .iter()
            .map(|item| match (&item.key, &item.value) {
                (Some(Expr::StringLiteral(k)), Expr::StringLiteral(v)) => {
                    Some((k.value.to_str().to_owned(), v.value.to_str().to_owned()))
                }
                _ => None,
            })
            .collect();
        if let (true, Some(items)) = (once, items) {
            consts.insert(name.id.to_string(), items);
        }
    }
    FileIr {
        source: module.source(),
        parse_ok,
        functions,
        exports,
        consts,
    }
}

/// `Class.method` of a module-level class, for a method callable through the class itself: a
/// `@staticmethod` (no implicit argument) or a `@classmethod` (its first parameter is bound).
fn export_class_methods(body: &[Stmt], exports: &mut BTreeMap<String, Export>) {
    for stmt in body {
        let Stmt::ClassDef(class) = stmt else {
            continue;
        };
        if exports.contains_key(class.name.as_str()) {
            continue;
        }
        for item in &class.body {
            let Stmt::FunctionDef(method) = item else {
                continue;
            };
            let [decorator] = method.decorator_list.as_slice() else {
                continue;
            };
            let span = span_of(method.name.range());
            let export = match &decorator.expression {
                Expr::Name(n) if n.id.as_str() == "staticmethod" => Export::Function(span),
                Expr::Name(n) if n.id.as_str() == "classmethod" => Export::BoundMethod(span),
                _ => continue,
            };
            exports.insert(format!("{}.{}", class.name, method.name), export);
        }
    }
}

/// One scope waiting to be lowered.
#[derive(Clone)]
struct Job<'a> {
    kind: ScopeKindIr,
    name: String,
    qualname: String,
    body: &'a [Stmt],
    params: Option<&'a Parameters>,
    parent: Option<usize>,
    span: Span,
    decorated: bool,
    bases: Vec<String>,
}

/// An annotation naming a path or a number (`Path`, `pathlib.Path`, `int`, `float`, `bool`).
fn non_text_annotation(annotation: Option<&Expr>) -> bool {
    let name = match annotation {
        Some(Expr::Name(name)) => name.id.as_str(),
        Some(Expr::Attribute(attribute)) => attribute.attr.as_str(),
        _ => return false,
    };
    matches!(name, "Path" | "PurePath" | "int" | "float" | "bool")
}

/// An annotation naming a number (`int`, `float`, `bool`): never a path or a name.
fn numeric_annotation(annotation: Option<&Expr>) -> bool {
    matches!(annotation, Some(Expr::Name(name)) if matches!(name.id.as_str(), "int" | "float" | "bool"))
}

fn span_of(range: TextRange) -> Span {
    Span::new(usize::from(range.start()), usize::from(range.end()))
}

fn idx(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// One event of a block, in evaluation order.
#[derive(Clone, Copy)]
enum Event {
    Use {
        key: u32,
        value: ValueId,
    },
    Def {
        key: u32,
        value: ValueId,
        kill: bool,
    },
}

type State = BTreeMap<u32, BTreeSet<ValueId>>;

/// The collection `expr` filters against an allowlist: `set(x) - A`, `x.keys() - A`,
/// `set(x).difference(A)` or `[k for k in x if k not in A]`; `None` for anything else.
fn outside_allowlist(expr: &Expr) -> Option<String> {
    fn collection(expr: &Expr) -> Option<String> {
        match expr {
            Expr::Call(call) => match &*call.func {
                Expr::Name(f)
                    if matches!(f.id.as_str(), "set" | "frozenset" | "list" | "sorted") =>
                {
                    collection(call.arguments.args.first()?)
                }
                Expr::Attribute(a) if a.attr.as_str() == "keys" => dotted_path(&a.value),
                _ => None,
            },
            other => dotted_path(other),
        }
    }
    match expr {
        Expr::BinOp(op) if op.op == ruff_python_ast::Operator::Sub => collection(&op.left),
        Expr::Call(call) => match &*call.func {
            Expr::Attribute(a) if a.attr.as_str() == "difference" => collection(&a.value),
            _ => None,
        },
        Expr::ListComp(comp) => {
            let ([generator], Expr::Name(elt)) = (comp.generators.as_slice(), &*comp.elt) else {
                return None;
            };
            let Expr::Name(target) = &generator.target else {
                return None;
            };
            let [Expr::Compare(test)] = generator.ifs.as_slice() else {
                return None;
            };
            (elt.id == target.id
                && test.ops.as_ref() == [ruff_python_ast::CmpOp::NotIn]
                && matches!(test.operands.first(), Some(Expr::Name(n)) if n.id == target.id))
            .then(|| collection(&generator.iter))
            .flatten()
        }
        _ => None,
    }
}

struct Lowering<'a, 'm> {
    model: &'m SemanticModel,
    sets: &'m ConstSets,
    tables: &'m Tables,
    jobs: &'m mut Vec<Job<'a>>,
    job: &'m Job<'a>,
    index: usize,
    ir: FunctionIr,
    cfg: ControlFlowGraph,
    stmt_blocks: HashMap<Span, BlockId>,
    junctions: HashMap<Span, BlockId>,
    /// (try span, span of the protected block) of every `try` with handlers.
    protected: Vec<(Span, Span)>,
    /// Per enclosing `try` with handlers, innermost last: the values a `raise`
    /// in its block carries (the exception and its constructor arguments).
    raised: Vec<Vec<ValueId>>,
    events: Vec<Vec<Event>>,
    keys: HashMap<String, u32>,
    key_names: Vec<String>,
    syntactic: BTreeSet<(ValueId, ValueId)>,
    cur: Option<BlockId>,
    loop_ctx: Option<LoopBound>,
    renames: Vec<HashMap<String, String>>,
    /// Names bound to what a collection holds outside an allowlist (`bad = set(x) - ALLOWED`),
    /// by the collection: `if bad: raise` then validates `x` like `x not in ALLOWED`.
    /// shortcut: flow-insensitive, a rebinding of the name drops it; upgrade with reaching defs.
    outside: HashMap<String, String>,
    depth: usize,
    reasons: BTreeSet<IncompleteReason>,
}

impl<'a, 'm> Lowering<'a, 'm> {
    fn run(
        job: &'m Job<'a>,
        index: usize,
        model: &'m SemanticModel,
        sets: &'m ConstSets,
        tables: &'m Tables,
        jobs: &'m mut Vec<Job<'a>>,
        options: LowerOptions,
    ) -> FunctionIr {
        let cfg = ControlFlowGraph::build(job.body);
        let mut blocks = Vec::with_capacity(cfg.len());
        let mut stmt_blocks = HashMap::new();
        let mut junctions = HashMap::new();
        for id in cfg.node_ids() {
            let kind = cfg.kind(id);
            let (block_kind, span) = match kind {
                Some(NodeKind::Entry) | None => (BlockKind::Entry, None),
                Some(NodeKind::Exit) => (BlockKind::Exit, None),
                Some(NodeKind::Stmt(span)) => (BlockKind::Stmt, Some(*span)),
                Some(NodeKind::Cond(condition)) => (BlockKind::Cond, Some(condition.text_span)),
                Some(NodeKind::Junction(span)) => (BlockKind::Junction, Some(*span)),
            };
            let block = idx(id.index());
            match (block_kind, span) {
                (BlockKind::Stmt | BlockKind::Cond, Some(span)) => {
                    stmt_blocks.entry(span).or_insert(block);
                }
                (BlockKind::Junction, Some(span)) => {
                    junctions.entry(span).or_insert(block);
                }
                _ => {}
            }
            blocks.push(BlockIr {
                kind: block_kind,
                span,
            });
        }
        let block_count = blocks.len();
        let mut lowering = Lowering {
            model,
            sets,
            tables,
            jobs,
            job,
            index,
            ir: FunctionIr {
                name: job.name.clone(),
                qualname: job.qualname.clone(),
                kind: job.kind,
                parent: job.parent,
                span: job.span,
                decorated: job.decorated,
                bases: job.bases.clone(),
                params: Vec::new(),
                values: Vec::new(),
                calls: Vec::new(),
                blocks,
                edges: Vec::new(),
                flows: Vec::new(),
                defs: Vec::new(),
                uses: Vec::new(),
                returns: Vec::new(),
                guards: Vec::new(),
                resolved: Vec::new(),
                raises: Vec::new(),
                assigns: Vec::new(),
                unresolved_dispatch: Vec::new(),
                annotated: Vec::new(),
                complete: true,
                reasons: Vec::new(),
            },
            cfg,
            stmt_blocks,
            junctions,
            protected: Vec::new(),
            raised: Vec::new(),
            events: vec![Vec::new(); block_count],
            keys: HashMap::new(),
            key_names: Vec::new(),
            syntactic: BTreeSet::new(),
            cur: None,
            loop_ctx: None,
            renames: Vec::new(),
            outside: HashMap::new(),
            depth: 0,
            reasons: BTreeSet::new(),
        };
        lowering.declare_params();
        lowering.stmts(job.body);
        lowering.finish(options)
    }

    // ---------- values and keys ----------

    fn value(&mut self, kind: ValueKind, name: Option<String>, span: Span) -> ValueId {
        let id = idx(self.ir.values.len());
        self.ir.values.push(ValueIr {
            kind,
            name,
            span,
            block: self.cur,
            composed: false,
            merge: false,
            subscript: None,
            masked: false,
            shape: None,
        });
        id
    }

    fn flow(&mut self, from: ValueId, to: ValueId) {
        if from != to {
            self.syntactic.insert((from, to));
        }
    }

    fn key(&mut self, name: &str) -> u32 {
        if let Some(key) = self.keys.get(name) {
            return *key;
        }
        let key = idx(self.key_names.len());
        self.keys.insert(name.to_string(), key);
        self.key_names.push(name.to_string());
        key
    }

    /// The key of the dotted `path`, with its root renamed when a lambda or
    /// comprehension scope declares it.
    fn path_key(&mut self, path: &str) -> u32 {
        let (root, rest) = path
            .split_once('.')
            .map_or((path, ""), |(r, _)| (r, &path[r.len()..]));
        let renamed = self
            .renames
            .iter()
            .rev()
            .find_map(|scope| scope.get(root))
            .cloned();
        match renamed {
            Some(root) => self.key(&format!("{root}{rest}")),
            None => self.key(path),
        }
    }

    fn event(&mut self, event: Event) {
        if let Some(block) = self.cur {
            self.events[block as usize].push(event);
        }
    }

    fn use_of(&mut self, path: &str, span: Span) -> ValueId {
        let key = self.path_key(path);
        let value = self.value(ValueKind::Use, Some(path.to_string()), span);
        self.event(Event::Use { key, value });
        value
    }

    fn def_of(&mut self, path: &str, span: Span, kill: bool) -> ValueId {
        let key = self.path_key(path);
        self.def_key(key, path, span, kill)
    }

    fn def_key(&mut self, key: u32, name: &str, span: Span, kill: bool) -> ValueId {
        let value = self.value(ValueKind::Binding, Some(name.to_string()), span);
        self.event(Event::Def { key, value, kill });
        value
    }

    fn compose(&mut self, span: Span, operands: &[ValueId]) -> ValueId {
        let result = self.value(ValueKind::Expr, None, span);
        for operand in operands {
            if self.ir.values[*operand as usize].kind != ValueKind::Const {
                self.flow(*operand, result);
            }
        }
        result
    }

    fn at(&mut self, span: Span) {
        self.cur = self.stmt_blocks.get(&span).copied();
    }

    // ---------- scope setup ----------

    fn declare_params(&mut self) {
        let entry = idx(self.cfg.entry().index());
        self.cur = Some(entry);
        let Some(parameters) = self.job.params else {
            return;
        };
        let mut pos = 0_i32;
        let mut declare = |this: &mut Self,
                           name: &str,
                           span: Span,
                           kind: ParamKind,
                           has_default: bool,
                           annotation: Option<&Expr>| {
            let value = this.value(ValueKind::Param, Some(name.to_string()), span);
            let key = this.key(name);
            this.event(Event::Def {
                key,
                value,
                kill: true,
            });
            let index = if kind == ParamKind::Positional {
                let current = pos;
                pos += 1;
                current
            } else {
                -1
            };
            this.ir.params.push(ParamIr {
                value,
                name: name.to_string(),
                pos: index,
                kind,
                has_default,
                non_text: non_text_annotation(annotation),
                numeric: numeric_annotation(annotation),
            });
        };
        for parameter in parameters.posonlyargs.iter().chain(&parameters.args) {
            declare(
                self,
                parameter.parameter.name.as_str(),
                span_of(parameter.parameter.name.range()),
                ParamKind::Positional,
                parameter.default.is_some(),
                parameter.parameter.annotation.as_deref(),
            );
        }
        if let Some(vararg) = &parameters.vararg {
            declare(
                self,
                vararg.name.as_str(),
                span_of(vararg.name.range()),
                ParamKind::VarArgs,
                false,
                None,
            );
        }
        for parameter in &parameters.kwonlyargs {
            declare(
                self,
                parameter.parameter.name.as_str(),
                span_of(parameter.parameter.name.range()),
                ParamKind::KeywordOnly,
                parameter.default.is_some(),
                parameter.parameter.annotation.as_deref(),
            );
        }
        if let Some(kwarg) = &parameters.kwarg {
            declare(
                self,
                kwarg.name.as_str(),
                span_of(kwarg.name.range()),
                ParamKind::VarKwargs,
                false,
                None,
            );
        }
        self.cur = None;
    }

    // ---------- statements ----------

    fn stmts(&mut self, body: &'a [Stmt]) {
        for stmt in body {
            stacker::maybe_grow(RED_ZONE, STACK_GROW, || self.stmt(stmt));
        }
    }

    #[allow(clippy::too_many_lines)]
    fn stmt(&mut self, stmt: &'a Stmt) {
        let span = span_of(stmt.range());
        match stmt {
            Stmt::Expr(statement) => {
                self.at(span);
                self.expr(&statement.value);
            }
            Stmt::Assign(assign) if Self::pairwise(&assign.targets, &assign.value) => {
                self.at(span);
                self.assign_pairwise(&assign.targets[0], &assign.value);
            }
            Stmt::Assign(assign) => {
                self.at(span);
                let value = self.expr(&assign.value);
                if let [Expr::Name(name)] = assign.targets.as_slice() {
                    match outside_allowlist(&assign.value) {
                        Some(source) => self.outside.insert(name.id.to_string(), source),
                        None => self.outside.remove(name.id.as_str()),
                    };
                }
                for (i, target) in assign.targets.iter().enumerate() {
                    let binding = idx(self.ir.values.len());
                    self.target(target, value);
                    if i == 0 && target.is_name_expr() {
                        self.ir.assigns.push((binding, span));
                    }
                    if let (Expr::Name(name), true) = (target, resolving_call(&assign.value)) {
                        self.ir.resolved.push(name.id.to_string());
                    }
                }
            }
            Stmt::AnnAssign(assign) => {
                self.at(span);
                if let (ScopeKindIr::Class, Expr::Name(name), Some(path)) = (
                    self.job.kind,
                    &*assign.target,
                    dotted_path(&assign.annotation),
                ) {
                    let ty = self.model.qualified_name(&path, span.start).unwrap_or(path);
                    self.ir.annotated.push((name.id.to_string(), ty));
                }
                if let Some(rhs) = &assign.value {
                    let value = self.expr(rhs);
                    let binding = idx(self.ir.values.len());
                    self.target(&assign.target, value);
                    if assign.target.is_name_expr() {
                        self.ir.assigns.push((binding, span));
                    }
                }
            }
            Stmt::AugAssign(assign) => {
                self.at(span);
                let old = self.expr(&assign.target);
                let operand = self.expr(&assign.value);
                let result = self.compose(span, &[old, operand]);
                self.target(&assign.target, result);
            }
            Stmt::Return(statement) => {
                self.at(span);
                if let Some(value) = &statement.value {
                    let value = self.expr(value);
                    self.ir.returns.push(value);
                }
            }
            Stmt::Raise(statement) => {
                self.at(span);
                self.ir.raises.extend(self.cur);
                if let Some(exc) = &statement.exc {
                    let value = self.expr(exc);
                    if !self.raised.is_empty() {
                        let range = span_of(exc.range());
                        let mut carried = vec![value];
                        carried.extend(
                            self.ir
                                .calls
                                .iter()
                                .filter(|call| call.span == range)
                                .flat_map(|call| call.args.iter().map(|arg| arg.value)),
                        );
                        if let Some(frame) = self.raised.last_mut() {
                            frame.extend(carried);
                        }
                    }
                }
                if let Some(cause) = &statement.cause {
                    self.expr(cause);
                }
            }
            Stmt::Delete(delete) => {
                self.at(span);
                for target in &delete.targets {
                    self.expr(target);
                }
            }
            Stmt::Assert(assert) => {
                self.at(span_of(assert.test.range()));
                self.guard(&assert.test);
                self.expr(&assert.test);
                if let Some(msg) = &assert.msg {
                    self.expr(msg);
                }
            }
            Stmt::If(if_stmt) => {
                self.at(span_of(if_stmt.test.range()));
                self.guard(&if_stmt.test);
                self.expr(&if_stmt.test);
                self.stmts(&if_stmt.body);
                for clause in &if_stmt.elif_else_clauses {
                    if let Some(test) = &clause.test {
                        self.at(span_of(test.range()));
                        self.guard(test);
                        self.expr(test);
                    }
                    self.stmts(&clause.body);
                }
            }
            Stmt::While(while_stmt) => {
                let bound = if has_own_break(&while_stmt.body) {
                    LoopBound::Bounded
                } else {
                    LoopBound::Unbounded
                };
                let parent = self.enter_loop(bound);
                self.at(span_of(while_stmt.test.range()));
                self.guard(&while_stmt.test);
                self.expr(&while_stmt.test);
                self.stmts(&while_stmt.body);
                self.loop_ctx = parent;
                self.stmts(&while_stmt.orelse);
            }
            Stmt::For(for_stmt) => {
                self.at(span);
                let iter = self.expr(&for_stmt.iter);
                let bound = if iter_is_bounded(&for_stmt.iter) || has_own_break(&for_stmt.body) {
                    LoopBound::Bounded
                } else {
                    LoopBound::Unbounded
                };
                let parent = self.enter_loop(bound);
                self.at(span);
                self.target(&for_stmt.target, iter);
                self.stmts(&for_stmt.body);
                self.loop_ctx = parent;
                self.stmts(&for_stmt.orelse);
            }
            Stmt::With(with_stmt) => {
                self.at(span);
                for item in &with_stmt.items {
                    let context = self.expr(&item.context_expr);
                    if let Some(vars) = &item.optional_vars {
                        self.target(vars, context);
                    }
                }
                self.stmts(&with_stmt.body);
            }
            Stmt::Match(match_stmt) => {
                self.at(span);
                let subject = self.expr(&match_stmt.subject);
                for case in &match_stmt.cases {
                    self.at(span);
                    let mut names = Vec::new();
                    pattern_names(&case.pattern, &mut names);
                    for (name, name_span) in names {
                        let binding = self.def_of(&name, name_span, true);
                        self.flow(subject, binding);
                    }
                    if let Some(guard) = &case.guard {
                        self.at(span_of(guard.range()));
                        self.expr(guard);
                    }
                    self.stmts(&case.body);
                }
            }
            Stmt::Try(try_stmt) => self.try_stmt(try_stmt, span),
            Stmt::FunctionDef(function) => {
                self.at(span);
                for decorator in &function.decorator_list {
                    self.expr(&decorator.expression);
                }
                for parameter in &*function.parameters {
                    if let Some(default) = parameter.default() {
                        self.expr(default);
                    }
                }
                self.def_of(function.name.as_str(), span_of(function.name.range()), true);
                self.jobs.push(Job {
                    kind: ScopeKindIr::Function,
                    name: function.name.to_string(),
                    qualname: join_qualname(
                        &self.job.qualname,
                        function.name.as_str(),
                        self.job.kind,
                    ),
                    body: function.body.as_slice(),
                    params: Some(&function.parameters),
                    parent: Some(self.index),
                    span,
                    decorated: !function.decorator_list.is_empty(),
                    bases: Vec::new(),
                });
            }
            Stmt::ClassDef(class) => {
                self.at(span);
                for decorator in &class.decorator_list {
                    self.expr(&decorator.expression);
                }
                if let Some(arguments) = &class.arguments {
                    for argument in &arguments.args {
                        self.expr(argument);
                    }
                    for keyword in &arguments.keywords {
                        self.expr(&keyword.value);
                    }
                }
                self.def_of(class.name.as_str(), span_of(class.name.range()), true);
                let bases = class
                    .arguments
                    .iter()
                    .flat_map(|a| &a.args)
                    .filter_map(|base| {
                        let path = dotted_path(base)?;
                        Some(self.model.qualified_name(&path, span.start).unwrap_or(path))
                    });
                let bases: Vec<String> = bases.collect();
                self.jobs.push(Job {
                    kind: ScopeKindIr::Class,
                    name: class.name.to_string(),
                    qualname: join_qualname(&self.job.qualname, class.name.as_str(), self.job.kind),
                    body: class.body.as_slice(),
                    params: None,
                    parent: Some(self.index),
                    span,
                    decorated: false,
                    bases,
                });
            }
            Stmt::Global(_) | Stmt::Nonlocal(_) => {
                if self.job.kind != ScopeKindIr::Module {
                    self.reasons.insert(IncompleteReason::GlobalDeclaration);
                }
            }
            Stmt::Import(_)
            | Stmt::ImportFrom(_)
            | Stmt::Pass(_)
            | Stmt::Break(_)
            | Stmt::Continue(_)
            | Stmt::TypeAlias(_)
            | Stmt::IpyEscapeCommand(_) => {}
        }
    }

    /// Records the shape of the condition the current block evaluates.
    fn guard(&mut self, test: &Expr) {
        if let Some(block) = self.cur {
            let expr = self.guard_expr(test, 0);
            self.ir.guards.push(GuardIr { block, expr });
        }
    }

    fn guard_expr(&self, expr: &Expr, depth: usize) -> GuardExpr {
        use ruff_python_ast::CmpOp;
        if depth > 32 {
            return GuardExpr::Other;
        }
        match expr {
            Expr::UnaryOp(op) if op.op == UnaryOp::Not => {
                GuardExpr::Not(Box::new(self.guard_expr(&op.operand, depth + 1)))
            }
            Expr::BoolOp(op) => self.bool_guard(op, depth),
            Expr::Compare(compare) if compare.ops.len() == 1 => {
                if let Some(guard) = self.confinement_compare(compare) {
                    return guard;
                }
                let Some(name) = dotted_path(&compare.operands[0]) else {
                    return GuardExpr::Other;
                };
                if matches!(compare.ops[0], CmpOp::In | CmpOp::NotIn)
                    && self.sets.is_denied(&compare.operands[1])
                {
                    return GuardExpr::Other;
                }
                let literal = matches!(
                    &compare.operands[1],
                    Expr::StringLiteral(_) | Expr::NumberLiteral(_) | Expr::BytesLiteral(_)
                );
                match compare.ops[0] {
                    CmpOp::In => GuardExpr::Member {
                        name,
                        negated: false,
                    },
                    CmpOp::NotIn => GuardExpr::Member {
                        name,
                        negated: true,
                    },
                    CmpOp::Eq if literal => GuardExpr::Equals {
                        name,
                        negated: false,
                    },
                    CmpOp::NotEq if literal => GuardExpr::Equals {
                        name,
                        negated: true,
                    },
                    _ => GuardExpr::Other,
                }
            }
            Expr::Name(name) if self.outside.contains_key(name.id.as_str()) => GuardExpr::Member {
                name: self.outside[name.id.as_str()].clone(),
                negated: true,
            },
            Expr::Call(call) => {
                if let Expr::Attribute(attribute) = &*call.func
                    && attribute.attr.as_str() == "startswith"
                    && call.arguments.args.first().is_some_and(ends_with_separator)
                    && let Some(name) = self.resolved_name(&attribute.value)
                {
                    return GuardExpr::Confined { name };
                }
                let callee_path = dotted_path(&call.func);
                let callee = callee_path
                    .as_deref()
                    .and_then(|path| {
                        self.model
                            .qualified_name(path, usize::from(call.func.range().start()))
                    })
                    .or(callee_path);
                let (method, receiver) = match &*call.func {
                    Expr::Attribute(attribute) => (
                        Some(attribute.attr.to_string()),
                        dotted_path(&attribute.value).or_else(|| resolved_base(&attribute.value)),
                    ),
                    _ => (None, None),
                };
                let args = call.arguments.args.iter().map(dotted_path).collect();
                let mut types = Vec::new();
                if let Some(second) = call.arguments.args.get(1) {
                    match second {
                        Expr::Tuple(tuple) => {
                            types.extend(tuple.elts.iter().filter_map(dotted_path));
                        }
                        other => types.extend(dotted_path(other)),
                    }
                }
                GuardExpr::Call {
                    callee,
                    method,
                    receiver,
                    args,
                    types,
                }
            }
            _ => GuardExpr::Other,
        }
    }

    fn bool_guard(&self, op: &ruff_python_ast::ExprBoolOp, depth: usize) -> GuardExpr {
        use ruff_python_ast::CmpOp;
        let mut parts: Vec<GuardExpr> = op
            .values
            .iter()
            .map(|v| self.guard_expr(v, depth + 1))
            .collect();
        // `target != root and root not in target.parents`: equal to the root is inside it, so
        // the equality completes the confinement check on `target`.
        let confined = parts.iter().filter_map(confined_name).collect::<Vec<_>>();
        for (part, value) in parts.iter_mut().zip(&op.values) {
            if let Expr::Compare(c) = value
                && c.ops.len() == 1
                && matches!(c.ops[0], CmpOp::Eq | CmpOp::NotEq)
                && let Some(name) = dotted_path(&c.operands[0])
                && confined.contains(&name)
            {
                let inner = GuardExpr::Confined { name };
                *part = if c.ops[0] == CmpOp::Eq {
                    inner
                } else {
                    GuardExpr::Not(Box::new(inner))
                };
            }
        }
        match op.op {
            ruff_python_ast::BoolOp::And => GuardExpr::And(parts),
            ruff_python_ast::BoolOp::Or => GuardExpr::Or(parts),
        }
    }

    /// The name of `expr` when it is a resolved path: a name assigned `x.resolve()` /
    /// `os.path.realpath(x)`, or that call inline (then the name of what it resolves).
    fn resolved_name(&self, expr: &Expr) -> Option<String> {
        match dotted_path(expr) {
            Some(name) => self.ir.resolved.contains(&name).then_some(name),
            None => resolved_base(expr),
        }
    }

    /// `os.path.commonpath([root, p]) == root` and `root in p.parents` (and their negations)
    /// on a resolved `p`.
    fn confinement_compare(&self, compare: &ruff_python_ast::ExprCompare) -> Option<GuardExpr> {
        use ruff_python_ast::CmpOp;
        let negated = matches!(compare.ops[0], CmpOp::NotIn | CmpOp::NotEq);
        let name = match compare.ops[0] {
            CmpOp::In | CmpOp::NotIn => {
                let Expr::Attribute(parents) = &compare.operands[1] else {
                    return None;
                };
                if parents.attr.as_str() != "parents" {
                    return None;
                }
                self.resolved_name(&parents.value)?
            }
            CmpOp::Eq | CmpOp::NotEq => {
                let Expr::Call(call) = &compare.operands[0] else {
                    return None;
                };
                let path = dotted_path(&call.func)?;
                let callee = self
                    .model
                    .qualified_name(&path, usize::from(call.func.range().start()))
                    .unwrap_or(path);
                if callee != "os.path.commonpath" {
                    return None;
                }
                let root = dotted_path(&compare.operands[1]);
                let Some(Expr::List(list)) = call.arguments.args.first() else {
                    return None;
                };
                list.elts
                    .iter()
                    .filter(|e| dotted_path(e) != root)
                    .find_map(|e| self.resolved_name(e))?
            }
            _ => return None,
        };
        let confined = GuardExpr::Confined { name };
        Some(if negated {
            GuardExpr::Not(Box::new(confined))
        } else {
            confined
        })
    }

    fn try_stmt(&mut self, try_stmt: &'a ruff_python_ast::StmtTry, span: Span) {
        if !try_stmt.handlers.is_empty()
            && let (Some(first), Some(last)) = (try_stmt.body.first(), try_stmt.body.last())
        {
            self.protected.push((
                span,
                Span::new(span_of(first.range()).start, span_of(last.range()).end),
            ));
        }
        let guarded = !try_stmt.handlers.is_empty();
        if guarded {
            self.raised.push(Vec::new());
        }
        self.stmts(&try_stmt.body);
        let raised = if guarded {
            self.raised.pop().unwrap_or_default()
        } else {
            Vec::new()
        };
        for handler in &try_stmt.handlers {
            let ExceptHandler::ExceptHandler(handler) = handler;
            self.cur = self.junctions.get(&span).copied();
            if let Some(type_) = &handler.type_ {
                self.expr(type_);
            }
            if let Some(name) = &handler.name {
                let bound = self.def_of(name.as_str(), span_of(name.range()), true);
                // `except E as e` binds what the block raised.
                for value in &raised {
                    self.flow(*value, bound);
                }
            }
            self.stmts(&handler.body);
        }
        self.stmts(&try_stmt.orelse);
        self.stmts(&try_stmt.finalbody);
    }

    fn enter_loop(&mut self, bound: LoopBound) -> Option<LoopBound> {
        let parent = self.loop_ctx;
        self.loop_ctx = Some(match (parent, bound) {
            (_, LoopBound::Unbounded) | (Some(LoopBound::Unbounded), _) => LoopBound::Unbounded,
            _ => LoopBound::Bounded,
        });
        parent
    }

    /// `a, b = x, y`: one target per element, equal lengths, no `*`.
    fn pairwise(targets: &[Expr], value: &Expr) -> bool {
        let [target] = targets else { return false };
        match (elements(target), elements(value)) {
            (Some(t), Some(v)) => {
                t.len() == v.len() && !t.iter().chain(v).any(|e| matches!(e, Expr::Starred(_)))
            }
            _ => false,
        }
    }

    /// Each target takes its own element, so `key, model = secret, "gpt"` keeps `model` clean.
    /// All right-hand sides are read before any target is bound (`a, b = b, a`).
    fn assign_pairwise(&mut self, target: &'a Expr, value: &'a Expr) {
        let (Some(targets), Some(values)) = (elements(target), elements(value)) else {
            return;
        };
        let rhs: Vec<ValueId> = values.iter().map(|v| self.expr(v)).collect();
        for (target, rhs) in targets.iter().zip(rhs) {
            self.target(target, rhs);
        }
    }

    /// Binds `target` to `rhs`.
    fn target(&mut self, target: &'a Expr, rhs: ValueId) {
        match target {
            Expr::Name(name) => {
                let binding = self.def_of(name.id.as_str(), span_of(name.range()), true);
                self.flow(rhs, binding);
            }
            Expr::Attribute(attribute) => {
                if let Some(path) = dotted_path(target) {
                    let binding = self.def_of(&path, span_of(attribute.range()), true);
                    self.flow(rhs, binding);
                } else {
                    self.expr(&attribute.value);
                }
            }
            Expr::Subscript(subscript) => {
                self.expr(&subscript.slice);
                if let Some(path) = dotted_path(&subscript.value) {
                    let binding = self.def_of(&path, span_of(subscript.range()), false);
                    self.flow(rhs, binding);
                    let key = match &*subscript.slice {
                        Expr::StringLiteral(key) => Some(key.value.to_str().to_owned()),
                        _ => None,
                    };
                    self.ir.values[binding as usize].shape = Some(Box::new(Shape::Store(key)));
                } else {
                    self.expr(&subscript.value);
                }
            }
            Expr::Tuple(tuple) => {
                for element in &tuple.elts {
                    self.target(element, rhs);
                }
            }
            Expr::List(list) => {
                for element in &list.elts {
                    self.target(element, rhs);
                }
            }
            Expr::Starred(starred) => self.target(&starred.value, rhs),
            other => {
                self.expr(other);
            }
        }
    }

    // ---------- expressions ----------

    fn expr(&mut self, expr: &'a Expr) -> ValueId {
        if self.depth >= MAX_EXPR_DEPTH {
            self.reasons.insert(IncompleteReason::DepthLimit);
            return self.value(ValueKind::Const, None, span_of(expr.range()));
        }
        self.depth += 1;
        let value = stacker::maybe_grow(RED_ZONE, STACK_GROW, || self.expr_inner(expr));
        self.depth -= 1;
        value
    }

    #[allow(clippy::too_many_lines)]
    fn expr_inner(&mut self, expr: &'a Expr) -> ValueId {
        let span = span_of(expr.range());
        match expr {
            Expr::Name(name) => self.use_of(name.id.as_str(), span),
            Expr::Attribute(attribute) => {
                if let Some(path) = dotted_path(expr) {
                    let root = path.split('.').next().unwrap_or(&path).to_string();
                    let root_value = self.use_of(&root, span);
                    let value = self.use_of(&path, span);
                    self.flow(root_value, value);
                    value
                } else {
                    let base = self.expr(&attribute.value);
                    let value = self.value(ValueKind::Expr, Some(attribute.attr.to_string()), span);
                    self.flow(base, value);
                    value
                }
            }
            Expr::Call(call) => self.call(call, span),
            Expr::BinOp(op) => {
                let left = self.expr(&op.left);
                let right = self.expr(&op.right);
                let result = self.compose(span, &[left, right]);
                self.ir.values[result as usize].composed = true;
                // Only `+` and `%` build a string that embeds a secret; `/` builds a path and
                // the rest are arithmetic, derived from it.
                self.ir.values[result as usize].masked = !matches!(
                    op.op,
                    ruff_python_ast::Operator::Add | ruff_python_ast::Operator::Mod
                );
                result
            }
            Expr::BoolOp(op) => {
                let operands: Vec<ValueId> = op.values.iter().map(|v| self.expr(v)).collect();
                self.compose(span, &operands)
            }
            Expr::UnaryOp(op) => {
                let operand = self.expr(&op.operand);
                // `not x` is a boolean: it carries no origin (boolean kill).
                if op.op == UnaryOp::Not {
                    self.compose(span, &[])
                } else {
                    self.compose(span, &[operand])
                }
            }
            Expr::Compare(compare) => {
                // A comparison (`==`, `in`, `is`, ...) is a boolean: operands are evaluated
                // for their calls but none flows to the result (boolean kill).
                for operand in &compare.operands {
                    self.expr(operand);
                }
                self.compose(span, &[])
            }
            Expr::If(if_expr) => {
                self.expr(&if_expr.test);
                let body = self.expr(&if_expr.body);
                let orelse = self.expr(&if_expr.orelse);
                let result = self.compose(span, &[body, orelse]);
                self.ir.values[result as usize].merge = true;
                result
            }
            Expr::Named(named) => {
                let value = self.expr(&named.value);
                let mut result = value;
                if let Expr::Name(name) = &*named.target {
                    result = self.def_of(name.id.as_str(), span_of(name.range()), true);
                    self.flow(value, result);
                }
                result
            }
            Expr::Await(inner) => {
                let value = self.expr(&inner.value);
                self.compose(span, &[value])
            }
            Expr::YieldFrom(inner) => {
                let value = self.expr(&inner.value);
                self.compose(span, &[value])
            }
            Expr::Yield(inner) => {
                let operands: Vec<ValueId> = inner.value.iter().map(|v| self.expr(v)).collect();
                self.compose(span, &operands)
            }
            Expr::Starred(inner) => {
                let value = self.expr(&inner.value);
                self.compose(span, &[value])
            }
            Expr::Subscript(subscript) => {
                let base = self.expr(&subscript.value);
                let slice = self.expr(&subscript.slice);
                let result = self.compose(span, &[base, slice]);
                // A short fixed prefix or suffix (`key[:4]`, `key[-4:]`) masks a secret only.
                self.ir.values[result as usize].masked = is_short_edge_slice(&subscript.slice);
                let key = match &*subscript.slice {
                    Expr::StringLiteral(key) => Some(key.value.to_str().to_owned()),
                    _ => None,
                };
                self.ir.values[result as usize].subscript = Some((base, key));
                if let Some(namespace) = self.namespace_builtin(&subscript.value) {
                    self.namespace_lookup(namespace, "__getitem__", base, slice, span);
                }
                result
            }
            Expr::Slice(slice) => {
                let operands: Vec<ValueId> = [&slice.lower, &slice.upper, &slice.step]
                    .into_iter()
                    .flatten()
                    .map(|v| self.expr(v))
                    .collect();
                self.compose(span, &operands)
            }
            Expr::List(list) => {
                let operands: Vec<ValueId> = list.elts.iter().map(|v| self.expr(v)).collect();
                self.compose(span, &operands)
            }
            Expr::Tuple(tuple) => {
                let operands: Vec<ValueId> = tuple.elts.iter().map(|v| self.expr(v)).collect();
                self.compose(span, &operands)
            }
            Expr::Set(set) => {
                let operands: Vec<ValueId> = set.elts.iter().map(|v| self.expr(v)).collect();
                self.compose(span, &operands)
            }
            Expr::Dict(dict) => {
                let mut operands = Vec::new();
                let mut entries = Vec::new();
                for item in &dict.items {
                    if let Some(key) = &item.key {
                        operands.push(self.expr(key));
                    }
                    let entry = self.expr(&item.value);
                    operands.push(entry);
                    entries.push((
                        match &item.key {
                            None => DictKey::Merge,
                            Some(Expr::StringLiteral(key)) => {
                                DictKey::Literal(key.value.to_str().to_owned())
                            }
                            Some(_) => DictKey::Unknown,
                        },
                        entry,
                    ));
                }
                let result = self.compose(span, &operands);
                if entries.len() <= MAX_TRACKED_KEYS {
                    self.ir.values[result as usize].shape = Some(Box::new(Shape::Dict(entries)));
                }
                // `{**a, **os.environ}` is the merged mapping itself: a later keyed read of it
                // is a read of the environment, as for a conditional expression.
                self.ir.values[result as usize].merge = dict.items.iter().any(|i| i.key.is_none());
                result
            }
            Expr::FString(fstring) => {
                let mut operands = Vec::new();
                for part in &fstring.value {
                    if let ruff_python_ast::FStringPartRef::FString(part) = part {
                        self.interpolations(&part.elements, &mut operands);
                    }
                }
                let result = self.compose(span, &operands);
                self.ir.values[result as usize].composed = true;
                result
            }
            Expr::TString(tstring) => {
                let mut operands = Vec::new();
                for part in tstring.value.as_slice() {
                    self.interpolations(&part.elements, &mut operands);
                }
                self.compose(span, &operands)
            }
            Expr::Lambda(lambda) => {
                self.renames.push(HashMap::new());
                if let Some(parameters) = &lambda.parameters {
                    let names: Vec<(String, Span)> = parameters
                        .posonlyargs
                        .iter()
                        .chain(&parameters.args)
                        .chain(&parameters.kwonlyargs)
                        .map(|p| &p.parameter)
                        .chain(parameters.vararg.as_deref())
                        .chain(parameters.kwarg.as_deref())
                        .map(|p| (p.name.to_string(), span_of(p.name.range())))
                        .collect();
                    for (name, name_span) in names {
                        self.declare_scoped(&name, name_span);
                    }
                }
                let body = self.expr(&lambda.body);
                self.renames.pop();
                self.compose(span, &[body])
            }
            Expr::ListComp(comp) => self.comprehension(span, &comp.generators, &[&comp.elt]),
            Expr::SetComp(comp) => self.comprehension(span, &comp.generators, &[&comp.elt]),
            Expr::Generator(comp) => self.comprehension(span, &comp.generators, &[&comp.elt]),
            Expr::DictComp(comp) => {
                let mut elements: Vec<&'a Expr> = comp.key.iter().map(|key| &**key).collect();
                elements.push(&comp.value);
                self.comprehension(span, &comp.generators, &elements)
            }
            Expr::StringLiteral(_)
            | Expr::BytesLiteral(_)
            | Expr::NumberLiteral(_)
            | Expr::BooleanLiteral(_)
            | Expr::NoneLiteral(_)
            | Expr::EllipsisLiteral(_)
            | Expr::IpyEscapeCommand(_) => self.value(ValueKind::Const, None, span),
        }
    }

    fn interpolations(
        &mut self,
        elements: &'a [InterpolatedStringElement],
        operands: &mut Vec<ValueId>,
    ) {
        for element in elements {
            if let InterpolatedStringElement::Interpolation(interpolation) = element {
                operands.push(self.expr(&interpolation.expression));
                if let Some(spec) = &interpolation.format_spec {
                    self.interpolations(&spec.elements, operands);
                }
            }
        }
    }

    /// Declares `name` as local to the innermost lambda or comprehension
    /// scope: a unique key, so it never kills an outer variable.
    fn declare_scoped(&mut self, name: &str, span: Span) -> ValueId {
        let unique = format!("{name}#{}", span.start);
        if let Some(scope) = self.renames.last_mut() {
            scope.insert(name.to_string(), unique.clone());
        }
        let key = self.key(&unique);
        self.def_key(key, name, span, true)
    }

    fn comprehension(
        &mut self,
        span: Span,
        generators: &'a [Comprehension],
        elements: &[&'a Expr],
    ) -> ValueId {
        self.renames.push(HashMap::new());
        let parent = self.loop_ctx;
        for generator in generators {
            // The first iterable runs once, in the enclosing loop context.
            let iter = self.expr(&generator.iter);
            let bound = if iter_is_bounded(&generator.iter) {
                LoopBound::Bounded
            } else {
                LoopBound::Unbounded
            };
            self.enter_loop(bound);
            let mut names = Vec::new();
            target_names(&generator.target, &mut names);
            for (name, name_span) in names {
                let binding = self.declare_scoped(&name, name_span);
                self.flow(iter, binding);
            }
            for condition in &generator.ifs {
                self.expr(condition);
            }
        }
        let operands: Vec<ValueId> = elements.iter().map(|e| self.expr(e)).collect();
        self.loop_ctx = parent;
        self.renames.pop();
        // shortcut: a filter on one key of a mapping (`item.get("k") in C`) cleans the whole
        // element, not only that key; upgrade with field-sensitive taint.
        if let [generator] = generators
            && self.allowlist_filter(generator)
        {
            return self.value(ValueKind::Const, None, span);
        }
        self.compose(span, &operands)
    }

    /// True when a filter of `generator` keeps only elements whose value (`x`, `x["k"]`,
    /// `x.get("k")`) is a member of a constant collection.
    fn allowlist_filter(&self, generator: &Comprehension) -> bool {
        let mut target = Vec::new();
        target_names(&generator.target, &mut target);
        let on_target = |expr: &Expr| {
            let mut base = expr;
            if let Expr::Subscript(s) = base {
                base = &s.value;
            } else if let Expr::Call(c) = base
                && let Expr::Attribute(a) = &*c.func
                && a.attr.as_str() == "get"
            {
                base = &a.value;
            }
            matches!(base, Expr::Name(n) if target.iter().any(|(t, _)| *t == n.id.as_str()))
        };
        let member = |expr: &Expr| {
            matches!(expr, Expr::Compare(c)
                if c.ops.as_ref() == [ruff_python_ast::CmpOp::In]
                    && on_target(&c.operands[0])
                    && self.sets.is_constant(&c.operands[1]))
        };
        generator.ifs.iter().any(|test| match test {
            Expr::BoolOp(op) if op.op == ruff_python_ast::BoolOp::And => {
                op.values.iter().any(member)
            }
            other => member(other),
        })
    }

    fn call(&mut self, call: &'a ruff_python_ast::ExprCall, span: Span) -> ValueId {
        let callee_path = dotted_path(&call.func);
        let callee = callee_path
            .as_deref()
            .and_then(|path| self.model.qualified_name(path, span.start));
        let target = callee_path
            .as_deref()
            .filter(|_| callee.is_none())
            .and_then(|path| self.model.local_callee(path, span.start));
        let method = match &*call.func {
            Expr::Attribute(attribute) => Some(attribute.attr.to_string()),
            _ => None,
        };
        let receiver = match &*call.func {
            Expr::Attribute(attribute) => Some(self.expr(&attribute.value)),
            Expr::Name(_) => None,
            other => {
                self.expr(other);
                None
            }
        };
        let mut args = Vec::new();
        for (position, argument) in call.arguments.args.iter().enumerate() {
            let (inner, unpack) = match argument {
                Expr::Starred(starred) => (&*starred.value, true),
                other => (other, false),
            };
            let value = self.expr(inner);
            args.push(ArgIr {
                pos: i32::try_from(position).unwrap_or(i32::MAX),
                keyword: None,
                unpack,
                value,
                function: (!unpack)
                    .then(|| self.function_ref(inner, span.start))
                    .flatten(),
                elements: None,
            });
        }
        for keyword in &call.arguments.keywords {
            let (value, elements) = match elements(&keyword.value) {
                Some(elts) if keyword.arg.is_some() => {
                    let operands: Vec<ValueId> = elts.iter().map(|e| self.expr(e)).collect();
                    let span = span_of(keyword.value.range());
                    (self.compose(span, &operands), Some(operands))
                }
                _ => (self.expr(&keyword.value), None),
            };
            args.push(ArgIr {
                elements,
                pos: -1,
                keyword: keyword.arg.as_ref().map(ToString::to_string),
                unpack: keyword.arg.is_none(),
                value,
                function: self.function_ref(&keyword.value, span.start),
            });
        }
        let targets = self.dispatch_targets(call, span, callee_path.is_none());
        if !targets.is_empty() {
            return self.dispatch_call(call, span, &targets, &args);
        }
        // `globals().get(name)`: the namespace lookup the spec knows as `globals.get`.
        let callee = callee.or_else(|| match &*call.func {
            Expr::Attribute(attribute) if attribute.attr.as_str() == "get" => self
                .namespace_builtin(&attribute.value)
                .map(|namespace| format!("{namespace}.get")),
            _ => None,
        });
        let result = self.value(ValueKind::CallResult, None, span);
        // `Path(base, x)`, `Path(f"{x}")` and `os.path.join(base, x)` build a path out of
        // segments: the result is a composition, not an opaque call's return value.
        if callee.as_deref().is_some_and(is_path_constructor)
            && (args.len() > 1
                || args
                    .iter()
                    .any(|a| self.ir.values[a.value as usize].composed))
        {
            self.ir.values[result as usize].composed = true;
        }
        let replace = self.replace_template(call, span.start);
        self.ir.calls.push(CallIr {
            span,
            callee,
            callee_path,
            target,
            in_loop: self.loop_ctx.unwrap_or(LoopBound::NotInLoop),
            block: self.cur,
            receiver,
            method,
            args,
            result,
            replace,
        });
        result
    }

    /// `globals()`, `locals()` or `vars(x)` calling the builtin (not a shadowing import or `def`).
    fn namespace_builtin(&self, expr: &Expr) -> Option<&'static str> {
        let Expr::Call(call) = expr else { return None };
        let Expr::Name(name) = &*call.func else {
            return None;
        };
        let namespace = ["globals", "locals", "vars"]
            .into_iter()
            .find(|n| *n == name.id.as_str())?;
        let at = name.range().start().to_usize();
        (self.model.qualified_name(namespace, at).is_none()
            && self.model.local_callee(namespace, at).is_none())
        .then_some(namespace)
    }

    /// Records `globals()[key]` as a call `globals.__getitem__(key)` so the spec's dispatch sink
    /// sees the key; the call's own result is unused (the subscript value carries the flow).
    fn namespace_lookup(
        &mut self,
        namespace: &str,
        method: &str,
        receiver: ValueId,
        key: ValueId,
        span: Span,
    ) {
        let result = self.value(ValueKind::CallResult, None, span);
        self.ir.calls.push(CallIr {
            span,
            callee: Some(format!("{namespace}.{method}")),
            callee_path: None,
            target: None,
            in_loop: self.loop_ctx.unwrap_or(LoopBound::NotInLoop),
            block: self.cur,
            receiver: Some(receiver),
            method: None,
            args: vec![ArgIr {
                pos: 0,
                keyword: None,
                unpack: false,
                value: key,
                function: None,
                elements: None,
            }],
            result,
            replace: None,
        });
    }

    /// A dotted name resolved as a callee would be: (qualified import name, same-file `def`).
    fn function_ref(&self, expr: &Expr, at: usize) -> Option<(Option<String>, Option<Span>)> {
        let path = dotted_path(expr)?;
        let callee = self.model.qualified_name(&path, at);
        let target = callee
            .is_none()
            .then(|| self.model.local_callee(&path, at))
            .flatten();
        (callee.is_some() || target.is_some()).then_some((callee, target))
    }

    /// The functions a statically-resolvable dynamic callee may run (see `dispatch`); records the
    /// call as unresolved when the callee is dynamic and not every candidate is known.
    fn dispatch_targets(
        &mut self,
        call: &ruff_python_ast::ExprCall,
        span: Span,
        dynamic: bool,
    ) -> Vec<Span> {
        let Some(dispatch) = dynamic.then(|| classify(&call.func)).flatten() else {
            return Vec::new();
        };
        let at = span.start;
        let (targets, complete) = match dispatch {
            Dispatch::Opaque => (Vec::new(), false),
            Dispatch::SelfPrefix { prefix, .. } => {
                let targets = self.model.methods_with_prefix(at, &prefix);
                let complete = !targets.is_empty();
                (targets, complete)
            }
            Dispatch::Table(name) => {
                let at_module = self
                    .model
                    .resolve(name, at)
                    .is_some_and(|b| self.model.binding(b).scope == self.model.module_scope());
                match self.tables.entries(name).filter(|_| at_module) {
                    Some(entries) => {
                        let targets: Vec<Span> = entries
                            .iter()
                            .filter_map(|e| self.model.local_callee(e.as_deref()?, at))
                            .collect();
                        let complete = targets.len() == entries.len() && !targets.is_empty();
                        (targets, complete)
                    }
                    None => (Vec::new(), false),
                }
            }
        };
        if !complete {
            self.ir.unresolved_dispatch.push(span);
        }
        targets
    }

    /// One call per candidate, all with the same arguments; the result is any candidate's.
    fn dispatch_call(
        &mut self,
        call: &'a ruff_python_ast::ExprCall,
        span: Span,
        targets: &[Span],
        args: &[ArgIr],
    ) -> ValueId {
        let receiver = match classify(&call.func) {
            Some(Dispatch::SelfPrefix { receiver, .. }) => Some(self.expr(receiver)),
            _ => None,
        };
        let result = self.value(ValueKind::Expr, None, span);
        self.ir.values[result as usize].merge = true;
        for target in targets {
            let own = self.value(ValueKind::CallResult, None, span);
            self.flow(own, result);
            self.ir.calls.push(CallIr {
                span,
                callee: None,
                callee_path: None,
                target: Some(*target),
                in_loop: self.loop_ctx.unwrap_or(LoopBound::NotInLoop),
                block: self.cur,
                receiver,
                method: None,
                args: args.to_vec(),
                result: own,
                replace: None,
            });
        }
        result
    }

    fn replace_template(
        &self,
        call: &ruff_python_ast::ExprCall,
        at: usize,
    ) -> Option<(Template, String)> {
        let Expr::Attribute(attribute) = &*call.func else {
            return None;
        };
        if attribute.attr.as_str() != "replace"
            || !call.arguments.keywords.is_empty()
            || call.arguments.args.len() != 2
            || call
                .arguments
                .args
                .iter()
                .any(|a| matches!(a, Expr::Starred(_)))
        {
            return None;
        }
        let Expr::StringLiteral(old) = &call.arguments.args[0] else {
            return None;
        };
        let template = match &*attribute.value {
            Expr::StringLiteral(text) => Template::Literal(text.value.to_str().to_owned()),
            Expr::Subscript(item) => {
                let (Expr::Name(root), Expr::StringLiteral(key)) = (&*item.value, &*item.slice)
                else {
                    return None;
                };
                // A local of the function that happens to share the name is not the module's.
                let binding = self.model.resolve(root.id.as_str(), at)?;
                if self.model.binding(binding).scope != self.model.module_scope() {
                    return None;
                }
                Template::Item {
                    root: root.id.to_string(),
                    key: key.value.to_str().to_owned(),
                }
            }
            _ => return None,
        };
        Some((template, old.value.to_str().to_owned()))
    }

    // ---------- dataflow ----------

    fn finish(mut self, options: LowerOptions) -> FunctionIr {
        self.build_edges();
        let flows = self.reaching_definitions(options);
        let mut all = self.syntactic.clone();
        all.extend(flows);
        self.ir.flows = all.into_iter().collect();
        for (block, events) in self.events.iter().enumerate() {
            let block = idx(block);
            for event in events {
                match event {
                    Event::Def { value, .. } => self.ir.defs.push((block, *value)),
                    Event::Use { value, .. } => self.ir.uses.push((*value, block)),
                }
            }
        }
        self.ir.reasons = self.reasons.iter().copied().collect();
        self.ir.complete = self.ir.reasons.is_empty();
        self.ir
    }

    /// CFG edges, plus an exception edge from every block inside a protected
    /// `try` body to its junction (the CFG routes only `raise` there).
    fn build_edges(&mut self) {
        let mut edges: BTreeSet<BlockEdge> = BTreeSet::new();
        for edge in self.cfg.edges() {
            let to_junction = self.ir.blocks[edge.to.index()].kind == BlockKind::Junction;
            let kind = match edge.condition {
                _ if to_junction => EdgeKind::Exception,
                Some(true) => EdgeKind::True,
                Some(false) => EdgeKind::False,
                None => EdgeKind::Normal,
            };
            edges.insert(BlockEdge {
                from: idx(edge.from.index()),
                to: idx(edge.to.index()),
                kind,
            });
        }
        for (try_span, body) in &self.protected {
            let Some(junction) = self.junctions.get(try_span).copied() else {
                continue;
            };
            for (index, block) in self.ir.blocks.iter().enumerate() {
                let inside = matches!(block.kind, BlockKind::Stmt | BlockKind::Cond)
                    && block
                        .span
                        .is_some_and(|s| body.start <= s.start && s.end <= body.end);
                if inside {
                    edges.insert(BlockEdge {
                        from: idx(index),
                        to: junction,
                        kind: EdgeKind::Exception,
                    });
                }
            }
        }
        self.ir.edges = edges.into_iter().collect();
    }

    /// Reaching definitions over the blocks: a bounded worklist fixpoint.
    fn reaching_definitions(&mut self, options: LowerOptions) -> BTreeSet<(ValueId, ValueId)> {
        let count = self.ir.blocks.len();
        let mut successors: Vec<Vec<(usize, EdgeKind)>> = vec![Vec::new(); count];
        for edge in &self.ir.edges {
            successors[edge.from as usize].push((edge.to as usize, edge.kind));
        }
        // Longer paths below a key die with it: `self = o()` kills `self.x`.
        let mut dependents: Vec<Vec<u32>> = vec![Vec::new(); self.key_names.len()];
        for (key, name) in self.key_names.iter().enumerate() {
            let mut prefix_end = 0;
            while let Some(dot) = name[prefix_end..].find('.') {
                prefix_end += dot;
                if let Some(parent) = self.keys.get(&name[..prefix_end]) {
                    dependents[*parent as usize].push(idx(key));
                }
                prefix_end += 1;
            }
        }
        let apply = |state: &mut State, event: &Event| {
            if let Event::Def { key, value, kill } = event {
                if *kill {
                    state.remove(key);
                    for dependent in &dependents[*key as usize] {
                        state.remove(dependent);
                    }
                }
                state.entry(*key).or_default().insert(*value);
            }
        };

        let mut incoming: Vec<Option<State>> = vec![None; count];
        let entry = self.cfg.entry().index();
        incoming[entry] = Some(State::new());
        let mut queue = VecDeque::from([entry]);
        let mut queued = vec![false; count];
        queued[entry] = true;
        let mut work = 0_usize;
        'fixpoint: while let Some(block) = queue.pop_front() {
            queued[block] = false;
            let before = incoming[block].clone().unwrap_or_default();
            let mut after = before.clone();
            for event in &self.events[block] {
                apply(&mut after, event);
            }
            for &(to, kind) in &successors[block] {
                let source = if kind == EdgeKind::Exception {
                    &before
                } else {
                    &after
                };
                work += source.values().map(BTreeSet::len).sum::<usize>() + 1;
                if work > options.max_work {
                    self.reasons.insert(IncompleteReason::Budget);
                    break 'fixpoint;
                }
                let changed = match &mut incoming[to] {
                    slot @ None => {
                        *slot = Some(source.clone());
                        true
                    }
                    Some(target) => merge(target, source),
                };
                if changed && !queued[to] {
                    queued[to] = true;
                    queue.push_back(to);
                }
            }
        }

        let mut flows = BTreeSet::new();
        for (block, events) in self.events.iter().enumerate() {
            let Some(mut state) = incoming[block].clone() else {
                continue;
            };
            for event in events {
                if let Event::Use { key, value } = event
                    && let Some(definitions) = state.get(key)
                {
                    for definition in definitions {
                        flows.insert((*definition, *value));
                    }
                }
                apply(&mut state, event);
            }
        }
        flows
    }
}

/// True for `x[:N]` and `x[-N:]` with a small integer literal `N`: a few edge characters, a mask.
/// A trimming slice such as `x[:-4]` keeps nearly the whole value and does not count.
fn is_short_edge_slice(slice: &Expr) -> bool {
    let Expr::Slice(slice) = slice else {
        return false;
    };
    let small = |e: &Expr| match e {
        Expr::NumberLiteral(n) => {
            matches!(&n.value, ruff_python_ast::Number::Int(i) if i.as_u8().is_some_and(|v| v <= 8))
        }
        _ => false,
    };
    slice.step.is_none()
        && match (&slice.lower, &slice.upper) {
            (None, Some(upper)) => small(upper),
            (Some(lower), None) => matches!(&**lower, Expr::UnaryOp(op)
                if op.op == ruff_python_ast::UnaryOp::USub && small(&op.operand)),
            _ => false,
        }
}

/// Unions `source` into `target`; true when `target` grew.
fn merge(target: &mut State, source: &State) -> bool {
    let mut changed = false;
    for (key, values) in source {
        let slot = target.entry(*key).or_default();
        let before = slot.len();
        slot.extend(values.iter().copied());
        changed |= slot.len() != before;
    }
    changed
}

fn join_qualname(parent: &str, name: &str, parent_kind: ScopeKindIr) -> String {
    if parent_kind == ScopeKindIr::Module {
        name.to_string()
    } else {
        format!("{parent}.{name}")
    }
}

/// `a.b.c` for a name or attribute chain rooted at a name.
fn dotted_path(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Name(name) => Some(name.id.to_string()),
        Expr::Attribute(attribute) => {
            let mut base = dotted_path(&attribute.value)?;
            base.push('.');
            base.push_str(attribute.attr.as_str());
            Some(base)
        }
        _ => None,
    }
}

/// True for a `startswith` prefix that ends at a directory boundary: `root + os.sep`,
/// `root + "/"`, `f"{root}/"` or a literal ending in a separator. A bare `root` also
/// accepts the sibling `/srv/data_evil` for `/srv/data`, so it does not confine.
fn ends_with_separator(expr: &Expr) -> bool {
    let literal_sep = |s: &str| s.ends_with('/') || s.ends_with('\\');
    match expr {
        Expr::StringLiteral(s) => literal_sep(s.value.to_str()),
        Expr::FString(f) => f.value.elements().last().is_some_and(|e| {
            matches!(e, ruff_python_ast::InterpolatedStringElement::Literal(l) if literal_sep(&l.value))
        }),
        Expr::BinOp(op) if op.op == ruff_python_ast::Operator::Add => match &*op.right {
            Expr::Attribute(a) => a.attr.as_str() == "sep",
            Expr::Name(n) => n.id.as_str() == "sep",
            right => ends_with_separator(right),
        },
        _ => false,
    }
}

/// `p.resolve()` or `os.path.realpath(p)`: the call yields a symlink-free, `..`-free path.
fn resolving_call(expr: &Expr) -> bool {
    let Expr::Call(call) = expr else {
        return false;
    };
    match &*call.func {
        Expr::Attribute(a) => a.attr.as_str() == "resolve" || a.attr.as_str() == "realpath",
        Expr::Name(n) => n.id.as_str() == "realpath",
        _ => false,
    }
}

/// The name a resolving call resolves: `p` in `p.resolve()` and `os.path.realpath(p)`.
fn resolved_base(expr: &Expr) -> Option<String> {
    let Expr::Call(call) = expr else {
        return None;
    };
    if !resolving_call(expr) {
        return None;
    }
    match &*call.func {
        Expr::Attribute(a) if a.attr.as_str() == "resolve" => dotted_path(&a.value),
        _ => call.arguments.args.first().and_then(dotted_path),
    }
}

/// The name a [`GuardExpr::Confined`] (possibly negated) is about.
fn confined_name(expr: &GuardExpr) -> Option<String> {
    match expr {
        GuardExpr::Confined { name } => Some(name.clone()),
        GuardExpr::Not(inner) => confined_name(inner),
        _ => None,
    }
}

/// The plain names bound by a comprehension target.
fn target_names(target: &Expr, out: &mut Vec<(String, Span)>) {
    match target {
        Expr::Name(name) => out.push((name.id.to_string(), span_of(name.range()))),
        Expr::Tuple(tuple) => tuple.elts.iter().for_each(|e| target_names(e, out)),
        Expr::List(list) => list.elts.iter().for_each(|e| target_names(e, out)),
        Expr::Starred(starred) => target_names(&starred.value, out),
        _ => {}
    }
}

/// The names a `match` pattern captures.
fn pattern_names(pattern: &Pattern, out: &mut Vec<(String, Span)>) {
    match pattern {
        Pattern::MatchValue(_) | Pattern::MatchSingleton(_) => {}
        Pattern::MatchStar(star) => {
            if let Some(name) = &star.name {
                out.push((name.to_string(), span_of(name.range())));
            }
        }
        Pattern::MatchAs(match_as) => {
            if let Some(name) = &match_as.name {
                out.push((name.to_string(), span_of(name.range())));
            }
            if let Some(inner) = &match_as.pattern {
                pattern_names(inner, out);
            }
        }
        Pattern::MatchSequence(sequence) => {
            sequence.patterns.iter().for_each(|p| pattern_names(p, out));
        }
        Pattern::MatchMapping(mapping) => {
            if let Some(rest) = &mapping.rest {
                out.push((rest.to_string(), span_of(rest.range())));
            }
            mapping.patterns.iter().for_each(|p| pattern_names(p, out));
        }
        Pattern::MatchClass(class) => {
            class
                .arguments
                .patterns
                .iter()
                .for_each(|p| pattern_names(p, out));
            class
                .arguments
                .keywords
                .iter()
                .for_each(|k| pattern_names(&k.pattern, out));
        }
        Pattern::MatchOr(or) => or.patterns.iter().for_each(|p| pattern_names(p, out)),
    }
}

/// True when the loop body contains a `break` that belongs to it (not to a
/// nested loop, `def` or `class`).
fn has_own_break(body: &[Stmt]) -> bool {
    body.iter().any(|stmt| match stmt {
        Stmt::Break(_) => true,
        Stmt::If(if_stmt) => {
            has_own_break(&if_stmt.body)
                || if_stmt
                    .elif_else_clauses
                    .iter()
                    .any(|clause| has_own_break(&clause.body))
        }
        Stmt::With(with_stmt) => has_own_break(&with_stmt.body),
        Stmt::Try(try_stmt) => {
            has_own_break(&try_stmt.body)
                || has_own_break(&try_stmt.orelse)
                || has_own_break(&try_stmt.finalbody)
                || try_stmt.handlers.iter().any(|handler| {
                    let ExceptHandler::ExceptHandler(handler) = handler;
                    has_own_break(&handler.body)
                })
        }
        Stmt::Match(match_stmt) => match_stmt
            .cases
            .iter()
            .any(|case| has_own_break(&case.body)),
        _ => false,
    })
}

/// True when the iterable is statically finite: `range` of literal numbers
/// or a literal collection or string.
fn iter_is_bounded(iter: &Expr) -> bool {
    match iter {
        Expr::Call(call) => {
            matches!(&*call.func, Expr::Name(name) if name.id.as_str() == "range")
                && call.arguments.keywords.is_empty()
                && call.arguments.args.iter().all(Expr::is_number_literal_expr)
        }
        Expr::List(_) | Expr::Tuple(_) | Expr::Set(_) | Expr::Dict(_) | Expr::StringLiteral(_) => {
            true
        }
        _ => false,
    }
}

/// Callables that join their arguments into one filesystem path.
fn is_path_constructor(qualified: &str) -> bool {
    matches!(
        qualified,
        "pathlib.Path"
            | "pathlib.PurePath"
            | "pathlib.PosixPath"
            | "pathlib.PurePosixPath"
            | "os.path.join"
            | "posixpath.join"
    )
}
