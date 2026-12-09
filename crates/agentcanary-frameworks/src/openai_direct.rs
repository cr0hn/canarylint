//! Adapter for the `OpenAI` and Anthropic direct Python SDKs.
//!
//! Verified against `docs/frameworks/research-direct-sdk.md` (verification
//! date 2026-12-06): `OpenAI` Python SDK **3.65.0**, Anthropic Python SDK
//! **2.17.0** (both read from the installed package sources). The modeled
//! surface:
//!
//! - Model requests: `client.chat.completions.create`,
//!   `client.responses.create` and `client.messages.create`, reached
//!   through attribute chains on a name bound by a recognized client
//!   constructor (`openai.OpenAI`, `anthropic.Anthropic`,
//!   `anthropic.AsyncAnthropic`) or its import binding. Each request call
//!   is marked `Origin::ModelOutput` and produces a `ModelInvocation`.
//! - Instruction fields: `messages=[{"role": "system"|"developer", ...}]`
//!   (`OpenAI` Chat), `instructions=` (`OpenAI` Responses) and `system=`
//!   (Anthropic). A tracked origin in such a value emits one `Flow` per
//!   origin to `Sink::Instruction`; a value with no tracked origin emits
//!   nothing. The request content (`messages=` non-system items, `input=`,
//!   `prompt=`, Anthropic `messages=`) emits to `Sink::ModelRequest`.
//! - Tool declarations through `tools=`; the declared parameter list comes
//!   from the JSON-schema `parameters` object and every parameter is
//!   schema-constrained when that object is present.
//! - `timeout=None` on a request call becomes `Fact::TimeoutDisabled`; a
//!   missing `timeout` argument is never a fact.
//! - Neither SDK exposes a run- or iteration-limit option, so this adapter
//!   never emits `LimitFact` or `Fact::LimitDisabled`.
//!
//! `openai.AsyncOpenAI` is not in the verified constructor table; its use
//! stays unrecognized and emits a `CoverageNote` with no entity.
//!
//! The AST helpers at the bottom are shared with `openai_agents`, the other
//! adapter of the `OpenAI` family in this crate.

use ruff_python_ast::{self as ast};
use ruff_text_size::Ranged;

use agentcanary_core::diagnostic::Confidence;
use agentcanary_core::ir::{
    CoverageNote, Fact, Flow, FlowKind, LoopBound, Model, ModelInvocation, Origin, Sink, Tool,
    ToolParam,
};
use agentcanary_core::model::Span;
use agentcanary_python::Engine;

use crate::recognize::{self, FileContext, Role, SeenCall};
use crate::{Adapter, AdapterInput, MarkMaps};

/// Adapter id for the `OpenAI` and Anthropic direct SDKs.
#[derive(Debug)]
pub struct OpenAiDirectAdapter;

/// Verified request paths (`OpenAI` SDK 3.65.0, Anthropic SDK 2.17.0, both
/// verified locally): the attribute chain each `create` call classifies to
/// through a bound client root.
const CHAT_CREATE: &str = "openai.OpenAI.chat.completions.create";
const RESPONSES_CREATE: &str = "openai.OpenAI.responses.create";
const ANTHROPIC_ROOT: &str = "anthropic.Anthropic.";

/// A verified SDK symbol this adapter does not model: the async client
/// binds no tag, so its chains stay unrecognized (see `AsyncOpenAI` below).
const ASYNC_OPENAI: &str = "openai.AsyncOpenAI";

/// Hard cap on AST nodes visited while locating one expression node.
const LOCATE_NODE_CAP: usize = 60_000;

/// A tool declaration, extracted from one `tools=` list element.
enum Declaration {
    /// A literal declaration with its optional name and parameters.
    Tool {
        /// The declared tool name, when written as a literal.
        name: Option<String>,
        /// Parameters from the JSON-schema object, in declaration order.
        params: Vec<ToolParam>,
    },
    /// A verified-shaped declaration whose literal shape is resolvable but
    /// carries no name or schema fields this adapter models.
    Unmodeled,
}

/// The `tools=` shape of one verified request path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolShape {
    /// `OpenAI` Chat: `{"type": "function", "function": {...}}` nested.
    ChatNested,
    /// `OpenAI` Responses: flat `{"name": ..., "parameters": {...}}`.
    FlatParameters,
    /// Anthropic: flat `{"name": ..., "input_schema": {...}}`.
    FlatInputSchema,
}

impl Adapter for OpenAiDirectAdapter {
    fn id(&self) -> &'static str {
        "openai_direct"
    }

    fn mark(&self, engine: &mut Engine, context: &recognize::Context, marks: &MarkMaps) {
        for file in &context.files {
            for call in &file.calls {
                if !matches!(call.role, Role::Plain | Role::BareExpr) {
                    continue;
                }
                let Some(effective) = call.effective_path() else {
                    continue;
                };
                if recognize::in_paths("openai-direct.requests", effective) {
                    marks.mark_call_origin(engine, file.source, call.span, Origin::ModelOutput);
                }
            }
        }
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        for file in &input.context.files {
            for call in &file.calls {
                if !matches!(call.role, Role::Plain | Role::BareExpr) {
                    continue;
                }
                let Some(effective) = call.effective_path() else {
                    continue;
                };
                if recognize::in_paths("openai-direct.requests", effective) {
                    Self::model_request(file, call, effective, input, model);
                } else if effective == ASYNC_OPENAI {
                    model.coverage.push(CoverageNote {
                        source: file.source,
                        span: Some(call.span),
                        framework: Some("openai".to_owned()),
                        message: "unsupported construct: openai.AsyncOpenAI is not in the \
                                  verified constructor table, so its attribute chains are \
                                  not recognized and no entity is produced."
                            .to_owned(),
                    });
                }
            }
        }
    }
}

impl OpenAiDirectAdapter {
    /// One model request call: the invocation, the timeout fact, the tool
    /// declarations and the instruction flows.
    fn model_request(
        file: &FileContext,
        call: &SeenCall,
        effective: &str,
        input: &AdapterInput,
        model: &mut Model,
    ) {
        let in_loop = input
            .calls
            .get(&(file.source, call.span))
            .map_or(LoopBound::NotInLoop, |facts| facts.in_loop);
        model.model_invocations.push(ModelInvocation {
            span: call.span,
            source: file.source,
            framework: framework_of(effective).to_owned(),
            provider: Some(
                crate::nvidia::openai_provider(file, call)
                    .unwrap_or_else(|| framework_of(effective))
                    .to_owned(),
            ),
            in_loop,
            limit: None,
        });
        // `timeout=None` disables the per-request timeout on every verified
        // create call; a missing `timeout` argument is not a fact.
        if let Some(span) = call
            .kwarg_span("timeout")
            .filter(|span| file.text_of(*span) == Some("None"))
        {
            model.facts.push(Fact::TimeoutDisabled {
                span,
                source: file.source,
                call: effective.to_owned(),
            });
        }
        if let Some(shape) = tool_shape(effective) {
            Self::tool_declarations(file, call, effective, shape, model);
        }
        match effective {
            CHAT_CREATE => message_flows(input, file, call, model),
            RESPONSES_CREATE => {
                kwarg_origin_flows(input, file, call, "instructions", Sink::Instruction, model);
                for name in ["input", "prompt"] {
                    kwarg_origin_flows(input, file, call, name, Sink::ModelRequest, model);
                }
            }
            // Anthropic carries its system instruction as a top-level kwarg;
            // its `messages` items have no system role, so no role scan.
            _ => {
                kwarg_origin_flows(input, file, call, "system", Sink::Instruction, model);
                kwarg_origin_flows(input, file, call, "messages", Sink::ModelRequest, model);
            }
        }
    }

    /// The `tools=` argument: one entity per literal declaration.
    fn tool_declarations(
        file: &FileContext,
        call: &SeenCall,
        effective: &str,
        shape: ToolShape,
        model: &mut Model,
    ) {
        let Some(span) = call.kwarg_span("tools") else {
            return;
        };
        let Some(node) = locate_expr(file.module.ast(), span) else {
            return;
        };
        let elements: Vec<&ast::Expr> = match node {
            ast::Expr::List(list) => list.elts.iter().collect(),
            ast::Expr::Tuple(tuple) => tuple.elts.iter().collect(),
            _ => {
                model.coverage.push(CoverageNote {
                    source: file.source,
                    span: Some(span),
                    framework: Some(framework_of(effective).to_owned()),
                    message: "unsupported construct: the tools argument is not a literal \
                              list, so its declared tools are not modeled."
                        .to_owned(),
                });
                return;
            }
        };
        for element in elements {
            match declarative_tool(shape, element) {
                Declaration::Tool { name, params } => model.tools.push(Tool {
                    span: ranged_span(element),
                    source: file.source,
                    framework: framework_of(effective).to_owned(),
                    name,
                    function: None,
                    params,
                    approval: None,
                    destructive: false,
                }),
                Declaration::Unmodeled => model.coverage.push(CoverageNote {
                    source: file.source,
                    span: Some(ranged_span(element)),
                    framework: Some(framework_of(effective).to_owned()),
                    message: "unsupported construct: the tool declaration does not carry a \
                              literal function definition, so no entity is produced."
                        .to_owned(),
                }),
            }
        }
    }
}

/// The framework a request path belongs to.
fn framework_of(effective: &str) -> &'static str {
    if effective.starts_with(ANTHROPIC_ROOT) {
        "anthropic"
    } else {
        "openai"
    }
}

/// The verified `tools=` shape of one request path.
fn tool_shape(effective: &str) -> Option<ToolShape> {
    match effective {
        CHAT_CREATE => Some(ToolShape::ChatNested),
        RESPONSES_CREATE => Some(ToolShape::FlatParameters),
        _ if effective.starts_with(ANTHROPIC_ROOT) => Some(ToolShape::FlatInputSchema),
        _ => None,
    }
}

/// One `tools=` element in the shape the path prescribes. Only literal
/// dicts with the verified keys produce a declaration; a named or dynamic
/// element is recognized but not modeled.
fn declarative_tool(shape: ToolShape, element: &ast::Expr) -> Declaration {
    let ast::Expr::Dict(dict) = element else {
        return Declaration::Unmodeled;
    };
    let (name, schema): (Option<&ast::Expr>, Option<&ast::Expr>) = match shape {
        ToolShape::ChatNested => {
            let Some(ast::Expr::Dict(function)) = dict_item(dict, "function") else {
                return Declaration::Unmodeled;
            };
            (
                dict_item(function, "name"),
                dict_item(function, "parameters"),
            )
        }
        ToolShape::FlatParameters => (dict_item(dict, "name"), dict_item(dict, "parameters")),
        ToolShape::FlatInputSchema => (dict_item(dict, "name"), dict_item(dict, "input_schema")),
    };
    if name.is_none() {
        return Declaration::Tool {
            name: None,
            params: schema.map_or_else(Vec::new, schema_params),
        };
    }
    let name = string_value(name.unwrap_or(element)).map(str::to_owned);
    Declaration::Tool {
        name,
        params: schema.map_or_else(Vec::new, schema_params),
    }
}

/// Tool parameters from a JSON-schema object: the keys of its `properties`
/// entry, every one schema-constrained.
pub(crate) fn schema_params(schema: &ast::Expr) -> Vec<ToolParam> {
    let ast::Expr::Dict(dict) = schema else {
        return Vec::new();
    };
    let Some(ast::Expr::Dict(properties)) = dict_item(dict, "properties") else {
        return Vec::new();
    };
    properties
        .items
        .iter()
        .filter_map(|item| {
            let Some(item_key) = &item.key else {
                return None;
            };
            let literal = item_key.as_string_literal_expr()?;
            Some(ToolParam {
                name: literal.value.to_str().to_owned(),
                annotation: None,
                schema_constrained: true,
            })
        })
        .collect()
}

/// One `Flow` per tracked-origin leaf of one keyword argument value.
fn kwarg_origin_flows(
    input: &AdapterInput,
    file: &FileContext,
    call: &SeenCall,
    name: &str,
    sink: Sink,
    model: &mut Model,
) {
    let Some(kwarg) = call.kwargs.iter().find(|kwarg| kwarg.name == name) else {
        return;
    };
    leaf_flows(input, file, call.span, &kwarg.leaves, sink, model);
}

/// One `Flow` per tracked origin among the given leaf spans.
fn leaf_flows(
    input: &AdapterInput,
    file: &FileContext,
    call_span: Span,
    leaves: &[Span],
    sink: Sink,
    model: &mut Model,
) {
    for leaf in leaves {
        if let Some(origins) = input.engine.leaf_origins(file.source, *leaf) {
            for origin in origins.origins() {
                model.flows.push(Flow::new(
                    origin,
                    FlowKind::Direct,
                    sink,
                    call_span,
                    *leaf,
                    file.source,
                    Confidence::High,
                    None,
                ));
            }
        }
    }
}

/// Flows of an `OpenAI` Chat `messages=` argument: the content of
/// literally-written system or developer role dicts goes to
/// `Sink::Instruction`, every other message (and a non-literal list) to
/// `Sink::ModelRequest`. The Anthropic `MessageParam` shape has no system
/// role, so role scanning applies to the `OpenAI` Chat surface alone.
fn message_flows(input: &AdapterInput, file: &FileContext, call: &SeenCall, model: &mut Model) {
    let Some(span) = call.kwarg_span("messages") else {
        return;
    };
    let Some(node) = locate_expr(file.module.ast(), span) else {
        return;
    };
    let elements: Vec<&ast::Expr> = match node {
        ast::Expr::List(list) => list.elts.iter().collect(),
        ast::Expr::Tuple(tuple) => tuple.elts.iter().collect(),
        _ => {
            kwarg_origin_flows(input, file, call, "messages", Sink::ModelRequest, model);
            return;
        }
    };
    for element in elements {
        let role = match element {
            ast::Expr::Dict(dict) => dict_item(dict, "role").and_then(string_value),
            _ => None,
        };
        let instruction = role == Some("system") || role == Some("developer");
        let (ast::Expr::Dict(dict), true) = (element, instruction) else {
            let leaves = recognize::leaf_spans(element);
            leaf_flows(input, file, call.span, &leaves, Sink::ModelRequest, model);
            continue;
        };
        let Some(content) = dict_item(dict, "content") else {
            continue;
        };
        let leaves = recognize::leaf_spans(content);
        leaf_flows(input, file, call.span, &leaves, Sink::Instruction, model);
    }
}

// ---- AST helpers shared with the openai_agents adapter ----

/// Locates the syntax node at `target` in the module, by byte span.
/// Bounded by [`LOCATE_NODE_CAP`] so hostile nesting cannot run unbounded.
pub(crate) fn locate_expr<'a>(module: &'a ast::ModModule, target: Span) -> Option<&'a ast::Expr> {
    let mut stack: Vec<LocateTask<'a>> = module.body.iter().rev().map(LocateTask::Stmt).collect();
    let mut budget = LOCATE_NODE_CAP;
    while let Some(task) = stack.pop() {
        budget -= 1;
        if budget == 0 {
            return None;
        }
        match task {
            LocateTask::Stmt(stmt) => push_stmt_work(stmt, &mut stack),
            LocateTask::Expr(expr) => {
                if ranged_span(expr) == target {
                    return Some(expr);
                }
                push_expr_work(expr, &mut stack);
            }
        }
    }
    None
}

/// One work item of the span locator.
enum LocateTask<'a> {
    Stmt(&'a ast::Stmt),
    Expr(&'a ast::Expr),
}

/// Pushes the expression-bearing children of `stmt`.
fn push_stmt_work<'a>(stmt: &'a ast::Stmt, stack: &mut Vec<LocateTask<'a>>) {
    match stmt {
        ast::Stmt::Expr(statement) => stack.push(LocateTask::Expr(&statement.value)),
        ast::Stmt::Assign(assign) => {
            for target in &assign.targets {
                stack.push(LocateTask::Expr(target));
            }
            stack.push(LocateTask::Expr(&assign.value));
        }
        ast::Stmt::AnnAssign(assign) => {
            stack.push(LocateTask::Expr(&assign.target));
            if let Some(value) = &assign.value {
                stack.push(LocateTask::Expr(value));
            }
        }
        ast::Stmt::AugAssign(assign) => stack.push(LocateTask::Expr(&assign.value)),
        ast::Stmt::Return(statement) => {
            if let Some(value) = &statement.value {
                stack.push(LocateTask::Expr(value));
            }
        }
        ast::Stmt::If(if_stmt) => {
            push_all(stack, if_stmt.body.as_slice());
            for clause in &if_stmt.elif_else_clauses {
                if let Some(test) = &clause.test {
                    stack.push(LocateTask::Expr(test));
                }
                push_all(stack, clause.body.as_slice());
            }
            stack.push(LocateTask::Expr(&if_stmt.test));
        }
        ast::Stmt::While(while_stmt) => {
            push_all(stack, while_stmt.orelse.as_slice());
            push_all(stack, while_stmt.body.as_slice());
            stack.push(LocateTask::Expr(&while_stmt.test));
        }
        ast::Stmt::For(for_stmt) => {
            push_all(stack, for_stmt.orelse.as_slice());
            push_all(stack, for_stmt.body.as_slice());
            stack.push(LocateTask::Expr(&for_stmt.iter));
        }
        ast::Stmt::With(with_stmt) => {
            push_all(stack, with_stmt.body.as_slice());
            for item in &with_stmt.items {
                stack.push(LocateTask::Expr(&item.context_expr));
                if let Some(vars) = &item.optional_vars {
                    stack.push(LocateTask::Expr(vars));
                }
            }
        }
        ast::Stmt::Try(try_stmt) => {
            push_all(stack, try_stmt.finalbody.as_slice());
            push_all(stack, try_stmt.orelse.as_slice());
            for handler in &try_stmt.handlers {
                let ast::ExceptHandler::ExceptHandler(handler) = handler;
                push_all(stack, handler.body.as_slice());
            }
            push_all(stack, try_stmt.body.as_slice());
        }
        ast::Stmt::Raise(raise) => {
            if let Some(exc) = &raise.exc {
                stack.push(LocateTask::Expr(exc));
            }
        }
        ast::Stmt::Assert(assert) => stack.push(LocateTask::Expr(&assert.test)),
        ast::Stmt::FunctionDef(function) => {
            push_all(stack, function.body.as_slice());
            for decorator in &function.decorator_list {
                stack.push(LocateTask::Expr(&decorator.expression));
            }
        }
        ast::Stmt::ClassDef(class) => {
            push_all(stack, class.body.as_slice());
            for decorator in &class.decorator_list {
                stack.push(LocateTask::Expr(&decorator.expression));
            }
            if let Some(arguments) = &class.arguments {
                for base in &arguments.args {
                    stack.push(LocateTask::Expr(base));
                }
                for keyword in &arguments.keywords {
                    stack.push(LocateTask::Expr(&keyword.value));
                }
            }
        }
        // Import, Pass, Break, Continue, Global, Nonlocal, Delete, Match,
        // TypeAlias and I/O command statements carry no framework call
        // keyword values on the modelled surface.
        _ => {}
    }
}

/// Pushes the child expressions of `expr`.
#[allow(clippy::too_many_lines)]
fn push_expr_work<'a>(expr: &'a ast::Expr, stack: &mut Vec<LocateTask<'a>>) {
    match expr {
        ast::Expr::Attribute(attribute) => stack.push(LocateTask::Expr(&attribute.value)),
        ast::Expr::Await(awaited) => stack.push(LocateTask::Expr(&awaited.value)),
        ast::Expr::BinOp(bin_op) => {
            stack.push(LocateTask::Expr(&bin_op.left));
            stack.push(LocateTask::Expr(&bin_op.right));
        }
        ast::Expr::BoolOp(bool_op) => {
            for value in &bool_op.values {
                stack.push(LocateTask::Expr(value));
            }
        }
        ast::Expr::Call(call) => {
            stack.push(LocateTask::Expr(&call.func));
            for argument in &call.arguments.args {
                stack.push(LocateTask::Expr(argument));
            }
            for keyword in &call.arguments.keywords {
                stack.push(LocateTask::Expr(&keyword.value));
            }
        }
        ast::Expr::Compare(compare) => {
            stack.push(LocateTask::Expr(&compare.operands[0]));
            for operand in &compare.operands[1..] {
                stack.push(LocateTask::Expr(operand));
            }
        }
        ast::Expr::ListComp(comp) => {
            stack.push(LocateTask::Expr(&comp.elt));
            push_comprehensions(stack, &comp.generators);
        }
        ast::Expr::SetComp(comp) => {
            stack.push(LocateTask::Expr(&comp.elt));
            push_comprehensions(stack, &comp.generators);
        }
        ast::Expr::Generator(comp) => {
            stack.push(LocateTask::Expr(&comp.elt));
            push_comprehensions(stack, &comp.generators);
        }
        ast::Expr::DictComp(comp) => {
            if let Some(key) = &comp.key {
                stack.push(LocateTask::Expr(key.as_ref()));
            }
            stack.push(LocateTask::Expr(&comp.value));
            push_comprehensions(stack, &comp.generators);
        }
        ast::Expr::Dict(dict) => {
            for item in &dict.items {
                if let Some(key) = &item.key {
                    stack.push(LocateTask::Expr(key));
                }
                stack.push(LocateTask::Expr(&item.value));
            }
        }
        ast::Expr::If(if_exp) => {
            stack.push(LocateTask::Expr(&if_exp.test));
            stack.push(LocateTask::Expr(&if_exp.body));
            stack.push(LocateTask::Expr(&if_exp.orelse));
        }
        ast::Expr::Lambda(lambda) => stack.push(LocateTask::Expr(&lambda.body)),
        ast::Expr::List(list) => {
            for element in &list.elts {
                stack.push(LocateTask::Expr(element));
            }
        }
        ast::Expr::Set(set) => {
            for element in &set.elts {
                stack.push(LocateTask::Expr(element));
            }
        }
        ast::Expr::Tuple(tuple) => {
            for element in &tuple.elts {
                stack.push(LocateTask::Expr(element));
            }
        }
        ast::Expr::Named(named) => stack.push(LocateTask::Expr(&named.value)),
        ast::Expr::Starred(starred) => stack.push(LocateTask::Expr(&starred.value)),
        ast::Expr::Subscript(subscript) => {
            stack.push(LocateTask::Expr(&subscript.value));
            stack.push(LocateTask::Expr(&subscript.slice));
        }
        ast::Expr::UnaryOp(unary_op) => stack.push(LocateTask::Expr(&unary_op.operand)),
        ast::Expr::Yield(yielded) => {
            if let Some(value) = &yielded.value {
                stack.push(LocateTask::Expr(value));
            }
        }
        ast::Expr::YieldFrom(yielded) => stack.push(LocateTask::Expr(&yielded.value)),
        ast::Expr::FString(fstring) => {
            for part in &fstring.value {
                let ast::FStringPartRef::FString(part) = part else {
                    continue;
                };
                for element in &part.elements {
                    let Some(interpolation) = element.as_interpolation() else {
                        continue;
                    };
                    stack.push(LocateTask::Expr(&interpolation.expression));
                }
            }
        }
        // Literals and names have no child expressions.
        _ => {}
    }
}

/// Pushes the iterables of comprehension generators.
fn push_comprehensions<'a>(stack: &mut Vec<LocateTask<'a>>, generators: &'a [ast::Comprehension]) {
    for generator in generators {
        stack.push(LocateTask::Expr(&generator.iter));
        for condition in &generator.ifs {
            stack.push(LocateTask::Expr(condition));
        }
    }
}

/// Pushes every statement of `suite` as a work item.
fn push_all<'a>(stack: &mut Vec<LocateTask<'a>>, suite: &'a [ast::Stmt]) {
    for stmt in suite {
        stack.push(LocateTask::Stmt(stmt));
    }
}

/// The [`Span`] of any syntax node carrying a source range.
pub(crate) fn ranged_span<T: Ranged>(node: &T) -> Span {
    Span::new(
        usize::from(node.range().start()),
        usize::from(node.range().end()),
    )
}

/// The value entry of a string-keyed dict literal.
pub(crate) fn dict_item<'a>(dict: &'a ast::ExprDict, key: &str) -> Option<&'a ast::Expr> {
    for item in &dict.items {
        let Some(item_key) = &item.key else {
            continue;
        };
        let Some(literal) = item_key.as_string_literal_expr() else {
            continue;
        };
        if literal.value.to_str() == key {
            return Some(&item.value);
        }
    }
    None
}

/// The string content of a string-literal expression.
pub(crate) fn string_value(expr: &ast::Expr) -> Option<&str> {
    let ast::Expr::StringLiteral(literal) = expr else {
        return None;
    };
    Some(literal.value.to_str())
}

/// The dotted path a name or attribute chain denotes.
pub(crate) fn dotted_path_of(expr: &ast::Expr) -> Option<String> {
    match expr {
        ast::Expr::Name(name) => Some(name.id.as_str().to_owned()),
        ast::Expr::Attribute(attribute) => {
            let mut path = dotted_path_of(&attribute.value)?;
            path.push('.');
            path.push_str(attribute.attr.as_str());
            Some(path)
        }
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::{Fact, FlowKind, LoopBound, Origin, Sink};
    use agentcanary_python::Engine;

    use crate::run_all;

    fn analyze(code: &str) -> agentcanary_core::ir::Model {
        let mut engine = Engine::new();
        engine.add_file("app.py", code);
        run_all(&mut engine, &[])
    }

    #[test]
    fn aliased_import_is_recognized() {
        let model = analyze(
            "from openai import OpenAI as OAI\n\n\
             client = OAI()\n\n\
             def ask():\n    \
                 return client.chat.completions.create(\n        \
                     model=\"gpt-4o\",\n        \
                     messages=[{\"role\": \"user\", \"content\": \"hi\"}])\n",
        );
        assert_eq!(model.model_invocations.len(), 1, "{model:?}");
        let invocation = model.model_invocations.first().unwrap();
        assert_eq!(invocation.framework, "openai");
        assert_eq!(invocation.provider.as_deref(), Some("openai"));
        assert_eq!(invocation.in_loop, LoopBound::NotInLoop);
        // Neither SDK has a run limit: no limit fact is attached.
        assert!(invocation.limit.is_none());
        assert!(
            !model
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::LimitDisabled { .. })),
            "{model:?}"
        );
    }

    #[test]
    fn shadowed_import_is_not_recognized() {
        let model = analyze(
            "from openai import OpenAI\n\n\
             OpenAI = dict\n\n\
             client = OpenAI()\n\n\
             def ask():\n    \
                 return client.chat.completions.create(\n        \
                     model=\"gpt-4o\",\n        \
                     messages=[{\"role\": \"user\", \"content\": \"hi\"}])\n",
        );
        assert!(model.model_invocations.is_empty(), "{model:?}");
        assert!(model.tools.is_empty(), "{model:?}");
        assert!(model.flows.is_empty(), "{model:?}");
        assert!(
            !model
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::TimeoutDisabled { .. })),
            "{model:?}"
        );
    }

    #[test]
    fn async_openai_is_unsupported_and_has_no_entity() {
        let model = analyze(
            "from openai import AsyncOpenAI\n\n\
             client = AsyncOpenAI()\n\n\
             def ask():\n    \
                 return client.chat.completions.create(\n        \
                     model=\"gpt-4o\",\n        \
                     messages=[{\"role\": \"user\", \"content\": \"hi\"}])\n",
        );
        assert!(model.model_invocations.is_empty(), "{model:?}");
        assert!(model.tools.is_empty(), "{model:?}");
        assert!(model.agents.is_empty(), "{model:?}");
        assert!(
            model.coverage.iter().any(|note| {
                note.framework.as_deref() == Some("openai") && note.message.contains("AsyncOpenAI")
            }),
            "{model:?}"
        );
    }

    #[test]
    fn request_in_unbounded_loop_is_unbounded() {
        let model = analyze(
            "from openai import OpenAI\n\n\
             client = OpenAI()\n\n\
             def ask():\n    \
                 while True:\n        \
                     client.chat.completions.create(\n        \
                         model=\"gpt-4o\",\n        \
                         messages=[{\"role\": \"user\", \"content\": \"hi\"}])\n",
        );
        let invocation = model.model_invocations.first().unwrap();
        assert_eq!(invocation.in_loop, LoopBound::Unbounded, "{model:?}");
    }

    #[test]
    fn timeout_none_gives_timeout_disabled() {
        let model = analyze(
            "from openai import OpenAI\n\n\
             client = OpenAI()\n\n\
             def ask():\n    \
                 return client.chat.completions.create(\n        \
                     model=\"gpt-4o\",\n        \
                     messages=[{\"role\": \"user\", \"content\": \"hi\"}],\n        \
                     timeout=None)\n",
        );
        let disabled: Vec<_> = model
            .facts
            .iter()
            .filter(|fact| matches!(fact, Fact::TimeoutDisabled { .. }))
            .collect();
        assert_eq!(disabled.len(), 1, "{model:?}");
        let Fact::TimeoutDisabled { call, .. } = disabled.first().unwrap() else {
            unreachable!("filtered above");
        };
        assert_eq!(call, "openai.OpenAI.chat.completions.create");
    }

    #[test]
    fn timeout_is_detected_when_response_attribute_is_read() {
        let model = analyze(
            "from anthropic import Anthropic\n\n\
             client = Anthropic()\n\n\
             def ask():\n    \
                 return client.messages.create(model='test', max_tokens=64, \
                     timeout=None, messages=[]).content[0].text\n",
        );
        assert_eq!(
            model
                .facts
                .iter()
                .filter(|fact| matches!(fact, Fact::TimeoutDisabled { .. }))
                .count(),
            1,
            "{model:?}"
        );
        assert_eq!(model.model_invocations.len(), 1, "{model:?}");
    }

    #[test]
    fn finite_timeout_on_response_attribute_is_not_reported() {
        let model = analyze(
            "from anthropic import Anthropic\n\n\
             client = Anthropic()\n\n\
             def ask():\n    \
                 return client.messages.create(model='test', max_tokens=64, \
                     timeout=30.0, messages=[]).content[0].text\n",
        );
        assert!(
            !model
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::TimeoutDisabled { .. })),
            "{model:?}"
        );
        assert_eq!(model.model_invocations.len(), 1, "{model:?}");
    }

    #[test]
    fn missing_timeout_gives_no_fact() {
        let model = analyze(
            "from openai import OpenAI\n\n\
             client = OpenAI()\n\n\
             def ask():\n    \
                 return client.chat.completions.create(\n        \
                     model=\"gpt-4o\",\n        \
                     messages=[{\"role\": \"user\", \"content\": \"hi\"}])\n",
        );
        assert!(
            !model
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::TimeoutDisabled { .. })),
            "{model:?}"
        );
    }

    fn request_origins(model: &agentcanary_core::ir::Model) -> Vec<Origin> {
        model
            .flows
            .iter()
            .filter(|flow| flow.sink == Sink::ModelRequest)
            .map(|flow| flow.origin)
            .collect()
    }

    #[test]
    fn user_message_content_gives_model_request_flow() {
        let model = analyze(
            "import os\n\
             from openai import OpenAI\n\n\
             client = OpenAI()\n\n\
             def ask():\n    \
                 key = os.getenv(\"API_KEY\")\n    \
                 return client.chat.completions.create(\n        \
                     model=\"gpt-4o\",\n        \
                     messages=[{\"role\": \"system\", \"content\": \"be brief\"},\n        \
                         {\"role\": \"user\", \"content\": key}])\n",
        );
        assert_eq!(request_origins(&model), vec![Origin::Secret], "{model:?}");
    }

    #[test]
    fn system_content_stays_instruction_only() {
        let model = analyze(
            "import os\n\
             from openai import OpenAI\n\n\
             client = OpenAI()\n\n\
             def ask():\n    \
                 key = os.getenv(\"API_KEY\")\n    \
                 return client.chat.completions.create(\n        \
                     model=\"gpt-4o\",\n        \
                     messages=[{\"role\": \"system\", \"content\": key}])\n",
        );
        assert!(request_origins(&model).is_empty(), "{model:?}");
    }

    #[test]
    fn responses_input_and_anthropic_messages_give_model_request_flow() {
        let responses = analyze(
            "import os\n\
             from openai import OpenAI\n\n\
             client = OpenAI()\n\n\
             def go():\n    \
                 key = os.getenv(\"API_KEY\")\n    \
                 return client.responses.create(model=\"m\", input=key)\n",
        );
        assert_eq!(request_origins(&responses), vec![Origin::Secret]);
        let anthropic = analyze(
            "import os\n\
             from anthropic import AnthropicBedrock\n\n\
             client = AnthropicBedrock()\n\n\
             def go():\n    \
                 key = os.getenv(\"API_KEY\")\n    \
                 return client.messages.create(model=\"m\", max_tokens=1,\n        \
                     messages=[{\"role\": \"user\", \"content\": key}])\n",
        );
        assert_eq!(request_origins(&anthropic), vec![Origin::Secret]);
    }

    #[test]
    fn untracked_request_content_gives_no_flow() {
        let model = analyze(
            "from openai import OpenAI\n\n\
             client = OpenAI()\n\n\
             def go():\n    \
                 return client.responses.create(model=\"m\", input=\"hello\")\n",
        );
        assert!(request_origins(&model).is_empty(), "{model:?}");
    }

    #[test]
    fn developer_message_content_gives_instruction_flow() {
        let model = analyze(
            "import os\n\
             from openai import OpenAI\n\n\
             client = OpenAI()\n\n\
             def ask():\n    \
                 developer = os.getenv(\"API_KEY\")\n    \
                 return client.chat.completions.create(\n        \
                     model=\"gpt-4o\",\n        \
                     messages=[\n        \
                         {\"role\": \"developer\", \"content\": developer},\n        \
                         {\"role\": \"user\", \"content\": \"hi\"}])\n",
        );
        // One flow: the developer content; the user content carries none.
        let instruction: Vec<_> = model
            .flows
            .iter()
            .filter(|flow| flow.sink == Sink::Instruction)
            .collect();
        assert_eq!(instruction.len(), 1, "{model:?}");
        let flow = instruction.first().unwrap();
        assert_eq!(flow.origin, Origin::Secret);
        assert_eq!(flow.kind, FlowKind::Direct);
    }

    #[test]
    fn one_flow_per_origin() {
        let model = analyze(
            "import os\n\
             from openai import OpenAI\n\n\
             client = OpenAI()\n\n\
             def ask(user_text):\n    \
                 secret = os.getenv(\"API_KEY\")\n    \
                 return client.chat.completions.create(\n        \
                     model=\"gpt-4o\",\n        \
                     messages=[{\"role\": \"developer\", \"content\": user_text + secret}])\n",
        );
        let mut origins: Vec<_> = model
            .flows
            .iter()
            .filter(|flow| flow.sink == Sink::Instruction)
            .map(|flow| flow.origin)
            .collect();
        origins.sort();
        assert_eq!(
            origins,
            vec![Origin::Secret, Origin::UserInput],
            "{model:?}"
        );
    }

    #[test]
    fn responses_instructions_give_instruction_flow() {
        let model = analyze(
            "import os\n\
             from openai import OpenAI\n\n\
             client = OpenAI()\n\n\
             def go():\n    \
                 policy = os.getenv(\"API_KEY\")\n    \
                 return client.responses.create(\n        \
                     model=\"gpt-4o\",\n        \
                     instructions=policy,\n        \
                     input=\"go\")\n",
        );
        let instruction: Vec<_> = model
            .flows
            .iter()
            .filter(|flow| flow.sink == Sink::Instruction)
            .collect();
        assert_eq!(instruction.len(), 1, "{model:?}");
        assert_eq!(instruction.first().unwrap().origin, Origin::Secret);
    }

    #[test]
    fn chat_tools_give_declared_tool() {
        let model = analyze(
            "from openai import OpenAI\n\n\
             client = OpenAI()\n\n\
             def ask():\n    \
                 return client.chat.completions.create(\n        \
                     model=\"gpt-4o\",\n        \
                     messages=[{\"role\": \"user\", \"content\": \"hi\"}],\n        \
                     tools=[{\"type\": \"function\", \"function\": {\"name\": \"fetch\",\n        \
                          \"parameters\": {\"type\": \"object\",\n        \
                              \"properties\": {\"url\": {\"type\": \"string\"}}}}}])\n",
        );
        assert_eq!(model.tools.len(), 1, "{model:?}");
        let tool = model.tools.first().unwrap();
        assert_eq!(tool.framework, "openai");
        assert_eq!(tool.name.as_deref(), Some("fetch"));
        assert_eq!(tool.params.len(), 1, "{model:?}");
        let param = tool.params.first().unwrap();
        assert_eq!(param.name, "url");
        assert!(param.schema_constrained);
    }

    #[test]
    fn anthropic_messages_create_is_recognized_with_system_and_tools() {
        let model = analyze(
            "import os\n\
             from anthropic import Anthropic as Client\n\n\
             client = Client()\n\n\
             def answer():\n    \
                 policy = os.getenv(\"API_KEY\")\n    \
                 return client.messages.create(\n        \
                     model=\"claude-sonnet-4-5\",\n        \
                     max_tokens=1024,\n        \
                     system=policy,\n        \
                     tools=[{\"name\": \"lookup\",\n        \
                          \"input_schema\": {\"type\": \"object\",\n        \
                              \"properties\": {\"key\": {\"type\": \"string\"}}}}],\n        \
                     timeout=None)\n",
        );
        assert_eq!(model.model_invocations.len(), 1, "{model:?}");
        let invocation = model.model_invocations.first().unwrap();
        assert_eq!(invocation.framework, "anthropic");
        assert_eq!(invocation.provider.as_deref(), Some("anthropic"));
        // Anthropic `system=` is an instruction field.
        let instruction: Vec<_> = model
            .flows
            .iter()
            .filter(|flow| flow.sink == Sink::Instruction)
            .collect();
        assert_eq!(instruction.len(), 1, "{model:?}");
        assert_eq!(instruction.first().unwrap().origin, Origin::Secret);
        // Flat input_schema declaration.
        assert_eq!(model.tools.len(), 1, "{model:?}");
        let tool = model.tools.first().unwrap();
        assert_eq!(tool.name.as_deref(), Some("lookup"));
        assert_eq!(
            tool.params.first().map(|param| param.name.as_str()),
            Some("key")
        );
        // timeout=None disables the request timeout.
        let disabled: Vec<_> = model
            .facts
            .iter()
            .filter(|fact| matches!(fact, Fact::TimeoutDisabled { .. }))
            .collect();
        assert_eq!(disabled.len(), 1, "{model:?}");
        let Fact::TimeoutDisabled { call, .. } = disabled.first().unwrap() else {
            unreachable!("filtered above");
        };
        assert_eq!(call, "anthropic.Anthropic.messages.create");
    }

    #[test]
    fn non_literal_tools_argument_gives_coverage_note() {
        let model = analyze(
            "from openai import OpenAI\n\n\
             client = OpenAI()\n\n\
             def ask(tools):\n    \
                 return client.chat.completions.create(\n        \
                     model=\"gpt-4o\",\n        \
                     messages=[{\"role\": \"user\", \"content\": \"hi\"}],\n        \
                     tools=tools)\n",
        );
        assert!(model.tools.is_empty(), "{model:?}");
        assert!(
            model
                .coverage
                .iter()
                .any(|note| note.framework.as_deref() == Some("openai")),
            "{model:?}"
        );
    }
}
