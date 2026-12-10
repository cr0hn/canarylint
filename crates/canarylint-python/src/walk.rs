//! Iterative AST traversal with an explicit heap work stack.
//!
//! Python expression nesting is driven by input: a hostile or generated
//! file can nest parentheses, boolean chains or container literals far
//! beyond what a thread stack survives. This module is the crate's one
//! traversal. Its work stack lives on the heap, so no input can overflow
//! the stack, and a fixed node cap keeps hostile files from running
//! unbounded time.

use std::ops::ControlFlow;

use ruff_python_ast::{Expr, InterpolatedStringElement, Stmt};

/// Hard cap on visited nodes for one traversal. Ordinary modules sit far
/// below this; past the cap the traversal stops notifying the visitor and
/// unwinds without recursing.
const WALK_NODE_CAP: usize = 1_000_000;

/// One visited node, in pre-order.
#[derive(Debug)]
pub(crate) enum Node<'a> {
    Stmt(&'a Stmt),
    Expr(&'a Expr),
}

/// What the traversal reports.
#[derive(Debug)]
pub(crate) enum Event<'a> {
    Node(Node<'a>),
    /// The walk finished every statement of the body of the most recently
    /// entered function or class. Scope-tracking visitors pop their
    /// context here.
    ExitScope,
}

/// Work pending in a traversal. A statement's child work is pushed when
/// the statement itself is visited, so continuations stack on the heap.
#[derive(Debug)]
enum Task<'a> {
    Stmt(&'a Stmt),
    Expr(&'a Expr),
    /// All interpolation expressions of one f-string or t-string part,
    /// visited in source order.
    Interpolations(&'a [InterpolatedStringElement]),
    /// Ends the body of the function or class being left.
    ExitScope,
}

/// Visits every statement and expression of `body` in pre-order, source
/// order inside each construct, reporting [`Event::ExitScope`] each time
/// the walk climbs back out of a function or class body it descended
/// into. The visitor returns `ControlFlow::Break` to stop early.
pub(crate) fn walk<'a, F>(body: &'a [Stmt], visit: &mut F) -> ControlFlow<()>
where
    F: FnMut(Event<'a>) -> ControlFlow<()>,
{
    let mut stack: Vec<Task<'a>> = body.iter().rev().map(Task::Stmt).collect();
    let mut budget = WALK_NODE_CAP;
    while let Some(task) = stack.pop() {
        budget -= 1;
        if budget == 0 {
            return ControlFlow::Continue(());
        }
        match task {
            Task::ExitScope => visit(Event::ExitScope)?,
            Task::Stmt(stmt) => {
                if visit(Event::Node(Node::Stmt(stmt))).is_break() {
                    return ControlFlow::Break(());
                }
                push_stmt_children(&mut stack, stmt);
            }
            Task::Expr(expr) => {
                if visit(Event::Node(Node::Expr(expr))).is_break() {
                    return ControlFlow::Break(());
                }
                push_expr_children(&mut stack, expr);
            }
            Task::Interpolations(elements) => {
                for element in elements.iter().rev() {
                    let ruff_python_ast::InterpolatedStringElement::Interpolation(interpolation) =
                        element
                    else {
                        continue;
                    };
                    stack.push(Task::Expr(&interpolation.expression));
                }
            }
        }
    }
    ControlFlow::Continue(())
}

/// Pushes expressions so they pop in given order. Items must be `&Expr`:
/// boxed children are dereferenced at the call site (`&*node.field`).
fn push_exprs<'a, I>(stack: &mut Vec<Task<'a>>, exprs: I)
where
    I: IntoIterator<Item = &'a Expr>,
    I::IntoIter: DoubleEndedIterator,
{
    for expr in exprs.into_iter().rev() {
        stack.push(Task::Expr(expr));
    }
}

/// The child work of `stmt`: header expressions before bodies, bodies in
/// source order, function/class bodies closed by [`Task::ExitScope`].
#[allow(clippy::too_many_lines)]
fn push_stmt_children<'a>(stack: &mut Vec<Task<'a>>, stmt: &'a Stmt) {
    match stmt {
        Stmt::Expr(statement) => stack.push(Task::Expr(&statement.value)),
        Stmt::Return(statement) => {
            if let Some(value) = &statement.value {
                stack.push(Task::Expr(value));
            }
        }
        Stmt::Assign(assign) => {
            // Evaluation order: the value first, then the targets.
            push_exprs(stack, assign.targets.iter());
            stack.push(Task::Expr(&assign.value));
        }
        Stmt::AnnAssign(assign) => {
            push_exprs(stack, [&*assign.target, &assign.annotation]);
            if let Some(value) = &assign.value {
                stack.push(Task::Expr(value));
            }
        }
        Stmt::AugAssign(assign) => {
            push_exprs(stack, [&*assign.target]);
            stack.push(Task::Expr(&assign.value));
        }
        Stmt::Delete(delete) => push_exprs(stack, delete.targets.iter()),
        Stmt::TypeAlias(alias) => {
            push_exprs(stack, [&*alias.name]);
            stack.push(Task::Expr(&alias.value));
        }
        Stmt::If(if_stmt) => {
            let mut work: Vec<Task<'a>> = vec![Task::Expr(&if_stmt.test)];
            for stmt in &if_stmt.body {
                work.push(Task::Stmt(stmt));
            }
            for clause in &if_stmt.elif_else_clauses {
                if let Some(test) = &clause.test {
                    work.push(Task::Expr(test));
                }
                for stmt in &clause.body {
                    work.push(Task::Stmt(stmt));
                }
            }
            stack.extend(work.into_iter().rev());
        }
        Stmt::While(while_stmt) => {
            push_stmt_run(
                stack,
                [&*while_stmt.test],
                &while_stmt.body,
                &while_stmt.orelse,
            );
        }
        Stmt::For(for_stmt) => {
            push_stmt_run(
                stack,
                [&*for_stmt.iter, &*for_stmt.target],
                &for_stmt.body,
                &for_stmt.orelse,
            );
        }
        Stmt::With(with_stmt) => {
            let mut work: Vec<Task<'a>> = Vec::new();
            for stmt in &with_stmt.body {
                work.push(Task::Stmt(stmt));
            }
            for item in with_stmt.items.iter().rev() {
                if let Some(vars) = &item.optional_vars {
                    work.push(Task::Expr(vars));
                }
                work.push(Task::Expr(&item.context_expr));
            }
            stack.extend(work.into_iter().rev());
        }
        Stmt::Match(match_stmt) => {
            let mut headers: Vec<Task<'a>> = vec![Task::Expr(&match_stmt.subject)];
            for case in &match_stmt.cases {
                if let Some(guard) = &case.guard {
                    headers.push(Task::Expr(guard));
                }
            }
            // Case bodies and their patterns follow their header run.
            let mut work = headers;
            for case in &match_stmt.cases {
                push_pattern(stack_tasks(&mut work), &case.pattern);
                for stmt in &case.body {
                    work.push(Task::Stmt(stmt));
                }
            }
            stack.extend(work.into_iter().rev());
        }
        Stmt::Assert(assert) => {
            if let Some(msg) = &assert.msg {
                stack.push(Task::Expr(msg.as_ref()));
            }
            stack.push(Task::Expr(&assert.test));
        }
        Stmt::Raise(raise) => {
            if let Some(cause) = &raise.cause {
                stack.push(Task::Expr(cause.as_ref()));
            }
            if let Some(exc) = &raise.exc {
                stack.push(Task::Expr(exc));
            }
        }
        Stmt::Try(try_stmt) => {
            // No scope is entered here: an `ExitScope` would pop the
            // enclosing function or class of scope-tracking visitors.
            let mut work: Vec<Task<'a>> = Vec::new();
            for stmt in &try_stmt.finalbody {
                work.push(Task::Stmt(stmt));
            }
            for stmt in &try_stmt.orelse {
                work.push(Task::Stmt(stmt));
            }
            for handler in &try_stmt.handlers {
                let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                if let Some(type_expr) = &handler.type_ {
                    work.push(Task::Expr(type_expr));
                }
                for stmt in &handler.body {
                    work.push(Task::Stmt(stmt));
                }
            }
            for stmt in &try_stmt.body {
                work.push(Task::Stmt(stmt));
            }
            stack.extend(work.into_iter().rev());
        }
        Stmt::FunctionDef(function) => {
            // Pop order: decorators, annotations and defaults, the body
            // statements in source order, then ExitScope closing the body.
            // The scope must close after the body, or an import written
            // inside the function resolves outside it.
            let mut body: Vec<Task<'a>> = Vec::new();
            for stmt in &function.body {
                body.push(Task::Stmt(stmt));
            }
            stack.push(Task::ExitScope);
            stack.extend(body.into_iter().rev());
            let mut head: Vec<Task<'a>> = Vec::new();
            if let Some(returns) = &function.returns {
                head.push(Task::Expr(returns));
            }
            for parameter in &function.parameters {
                if let Some(default) = parameter.default() {
                    head.push(Task::Expr(default));
                }
                if let Some(annotation) = parameter.annotation() {
                    head.push(Task::Expr(annotation));
                }
            }
            for decorator in &function.decorator_list {
                head.push(Task::Expr(&decorator.expression));
            }
            stack.extend(head);
        }
        Stmt::ClassDef(class) => {
            // Pop order: decorators, class arguments, body statements,
            // then the ExitScope closing the class body.
            let mut work: Vec<Task<'a>> = Vec::new();
            work.push(Task::ExitScope);
            for stmt in &class.body {
                work.push(Task::Stmt(stmt));
            }
            if let Some(arguments) = &class.arguments {
                let args: Vec<&Expr> = arguments
                    .args
                    .iter()
                    .chain(arguments.keywords.iter().map(|kw| &kw.value))
                    .collect();
                push_exprs(&mut work, args);
            }
            for decorator in &class.decorator_list {
                work.push(Task::Expr(&decorator.expression));
            }
            stack.extend(work);
        }
        Stmt::Import(_)
        | Stmt::ImportFrom(_)
        | Stmt::Global(_)
        | Stmt::Nonlocal(_)
        | Stmt::Pass(_)
        | Stmt::Break(_)
        | Stmt::Continue(_)
        | Stmt::IpyEscapeCommand(_) => {}
    }
}

/// Pushes one loop-like statement: one or more header expressions, then
/// the body suite, then the else suite (pop order).
fn push_stmt_run<'a>(
    stack: &mut Vec<Task<'a>>,
    headers: impl IntoIterator<Item = &'a Expr>,
    body: &'a [Stmt],
    orelse: &'a [Stmt],
) {
    let mut work: Vec<Task<'a>> = Vec::new();
    for stmt in orelse {
        work.push(Task::Stmt(stmt));
    }
    for stmt in body {
        work.push(Task::Stmt(stmt));
    }
    for header in headers {
        work.push(Task::Expr(header));
    }
    stack.extend(work.into_iter().rev());
}

/// Adapter used while assembling pattern work in place.
fn stack_tasks<'a, 'b>(work: &'b mut Vec<Task<'a>>) -> &'b mut Vec<Task<'a>> {
    work
}

/// Pushes the expressions of a match pattern so they pop in source order.
#[allow(clippy::too_many_lines)]
fn push_pattern<'a>(work: &mut Vec<Task<'a>>, pattern: &'a ruff_python_ast::Pattern) {
    match pattern {
        ruff_python_ast::Pattern::MatchValue(value) => work.push(Task::Expr(&value.value)),
        ruff_python_ast::Pattern::MatchSingleton(_) | ruff_python_ast::Pattern::MatchStar(_) => {}
        ruff_python_ast::Pattern::MatchSequence(sequence) => {
            for sub in &sequence.patterns {
                push_pattern(work, sub);
            }
        }
        ruff_python_ast::Pattern::MatchMapping(mapping) => {
            for key in &mapping.keys {
                work.push(Task::Expr(key));
            }
            for sub in &mapping.patterns {
                push_pattern(work, sub);
            }
        }
        ruff_python_ast::Pattern::MatchClass(class) => {
            work.push(Task::Expr(&class.cls));
            for sub in &class.arguments.patterns {
                push_pattern(work, sub);
            }
            for keyword in &class.arguments.keywords {
                push_pattern(work, &keyword.pattern);
            }
        }
        ruff_python_ast::Pattern::MatchAs(match_as) => {
            if let Some(sub) = &match_as.pattern {
                push_pattern(work, sub);
            }
        }
        ruff_python_ast::Pattern::MatchOr(match_or) => {
            for sub in &match_or.patterns {
                push_pattern(work, sub);
            }
        }
    }
}

/// The child work of `expr`, pushed so they pop in evaluation order: for a
/// call, the callee first, then its arguments; for a binary operation,
/// left before right; for containers, source order. The evaluator walks
/// the same expression shapes, and the call-id collector relies on this
/// order matching its own.
#[allow(clippy::too_many_lines)]
fn push_expr_children<'a>(stack: &mut Vec<Task<'a>>, expr: &'a Expr) {
    match expr {
        Expr::BoolOp(bool_op) => push_exprs(stack, bool_op.values.iter()),
        Expr::Named(named) => push_exprs(stack, [&*named.value, &*named.target]),
        Expr::BinOp(bin_op) => push_exprs(stack, [&*bin_op.left, &*bin_op.right]),
        Expr::UnaryOp(unary_op) => push_exprs(stack, std::iter::once(&*unary_op.operand)),
        Expr::Lambda(lambda) => push_exprs(stack, std::iter::once(&*lambda.body)),
        Expr::If(if_expr) => push_exprs(stack, [&*if_expr.test, &*if_expr.body, &*if_expr.orelse]),
        Expr::Dict(dict) => {
            for item in dict.items.iter().rev() {
                if let Some(key) = &item.key {
                    stack.push(Task::Expr(key));
                }
                stack.push(Task::Expr(&item.value));
            }
        }
        Expr::Set(set) => push_exprs(stack, set.elts.iter()),
        Expr::ListComp(comp) => {
            push_exprs(stack, std::iter::once(&*comp.elt));
            push_comprehensions(stack, &comp.generators);
        }
        Expr::SetComp(comp) => {
            push_exprs(stack, std::iter::once(&*comp.elt));
            push_comprehensions(stack, &comp.generators);
        }
        Expr::DictComp(comp) => {
            if let Some(key) = &comp.key {
                push_exprs(stack, [&*comp.value, key]);
            } else {
                push_exprs(stack, std::iter::once(&*comp.value));
            }
            push_comprehensions(stack, &comp.generators);
        }
        Expr::Generator(generator) => {
            push_exprs(stack, std::iter::once(&*generator.elt));
            push_comprehensions(stack, &generator.generators);
        }
        Expr::Await(await_expr) => push_exprs(stack, std::iter::once(&*await_expr.value)),
        Expr::Yield(yield_expr) => {
            if let Some(value) = &yield_expr.value {
                stack.push(Task::Expr(value));
            }
        }
        Expr::YieldFrom(yield_from) => push_exprs(stack, std::iter::once(&*yield_from.value)),
        Expr::Compare(compare) => push_exprs(stack, compare.operands.iter()),
        Expr::Call(call) => {
            let args: Vec<&Expr> = call
                .arguments
                .args
                .iter()
                .chain(call.arguments.keywords.iter().map(|kw| &kw.value))
                .collect();
            push_exprs(stack, args);
            stack.push(Task::Expr(&call.func));
        }
        Expr::FString(fstring) => {
            for part in &fstring.value {
                let ruff_python_ast::FStringPartRef::FString(part) = part else {
                    continue;
                };
                stack.push(Task::Interpolations(&part.elements));
            }
        }
        Expr::TString(tstring) => {
            for part in tstring.value.as_slice() {
                stack.push(Task::Interpolations(&part.elements));
            }
        }
        Expr::StringLiteral(_)
        | Expr::BytesLiteral(_)
        | Expr::NumberLiteral(_)
        | Expr::BooleanLiteral(_)
        | Expr::NoneLiteral(_)
        | Expr::EllipsisLiteral(_)
        | Expr::IpyEscapeCommand(_)
        | Expr::Name(_) => {}
        Expr::Attribute(attribute) => stack.push(Task::Expr(&attribute.value)),
        Expr::Subscript(subscript) => {
            stack.push(Task::Expr(&subscript.slice));
            stack.push(Task::Expr(&subscript.value));
        }
        Expr::Starred(starred) => stack.push(Task::Expr(&starred.value)),
        Expr::Slice(slice) => {
            if let Some(step) = &slice.step {
                stack.push(Task::Expr(step));
            }
            if let Some(upper) = &slice.upper {
                stack.push(Task::Expr(upper));
            }
            if let Some(lower) = &slice.lower {
                stack.push(Task::Expr(lower));
            }
        }
        Expr::List(list) => push_exprs(stack, list.elts.iter()),
        Expr::Tuple(tuple) => push_exprs(stack, tuple.elts.iter()),
    }
}

/// Pushes comprehension parts so they pop, per generator in source order:
/// the iterable, then the target, then the conditions.
fn push_comprehensions<'a>(
    stack: &mut Vec<Task<'a>>,
    generators: &'a [ruff_python_ast::Comprehension],
) {
    for generator in generators.iter().rev() {
        for condition in generator.ifs.iter().rev() {
            stack.push(Task::Expr(condition));
            stack.push(Task::Expr(&generator.iter));
        }
    }
}
