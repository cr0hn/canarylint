//! Loop bounds: which `while` and `for` loops are statically finite.

use agentcanary_core::ir::LoopBound;
use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{Expr, Stmt};

/// The bound of a `while` loop: a literal `True` test is unbounded unless
/// the body can observably break; a non-literal test, which the engine
/// cannot bound statically, is unbounded unless there is an observable
/// break.
pub(crate) fn while_bound(loop_stmt: &ruff_python_ast::StmtWhile) -> LoopBound {
    let literal_true = matches!(
        loop_stmt.test.as_boolean_literal_expr(),
        Some(literal) if literal.value
    );
    if has_own_break(loop_stmt.body.as_slice()) || blocks_on_human(loop_stmt.body.as_slice()) {
        return LoopBound::Bounded;
    }
    if literal_true {
        return LoopBound::Unbounded;
    }
    LoopBound::Unbounded
}

/// The bound of a `for` loop: a `range` with literal bounds, a finite
/// literal iterable, or an observable break gives `Bounded`; anything
/// else is unbounded for this engine.
pub(crate) fn for_bound(loop_stmt: &ruff_python_ast::StmtFor) -> LoopBound {
    if iter_is_bounded(&loop_stmt.iter)
        || has_own_break(loop_stmt.body.as_slice())
        || blocks_on_human(loop_stmt.body.as_slice())
    {
        return LoopBound::Bounded;
    }
    LoopBound::Unbounded
}

/// True when the iterable is statically finite: a `range` call whose
/// bounds are all literal numbers, or a literal list, tuple, set, dict or
/// string.
fn iter_is_bounded(iter: &Expr) -> bool {
    match iter {
        Expr::Call(call) => {
            let is_range = matches!(&*call.func, Expr::Name(name) if name.id.as_str() == "range");
            is_range
                && !call.arguments.args.is_empty()
                && call
                    .arguments
                    .args
                    .iter()
                    .all(|argument| argument.as_number_literal_expr().is_some())
        }
        Expr::List(_) | Expr::Tuple(_) | Expr::Set(_) | Expr::Dict(_) | Expr::StringLiteral(_) => {
            true
        }
        _ => false,
    }
}

/// True when the suite contains a `break` at this loop's level: recursion
/// crosses `if`, `try`, `with` and `match` bodies but stops at nested
/// loops and nested function or class definitions.
fn has_own_break(suite: &[Stmt]) -> bool {
    suite.iter().any(|stmt| match stmt {
        Stmt::Break(_) => true,
        Stmt::If(if_stmt) => {
            has_own_break(if_stmt.body.as_slice())
                || if_stmt
                    .elif_else_clauses
                    .iter()
                    .any(|clause| has_own_break(clause.body.as_slice()))
        }
        Stmt::Try(try_stmt) => {
            has_own_break(try_stmt.body.as_slice())
                || try_stmt.handlers.iter().any(|handler| {
                    let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                    has_own_break(handler.body.as_slice())
                })
                || has_own_break(try_stmt.orelse.as_slice())
                || has_own_break(try_stmt.finalbody.as_slice())
        }
        Stmt::With(with_stmt) => has_own_break(with_stmt.body.as_slice()),
        Stmt::Match(match_stmt) => match_stmt
            .cases
            .iter()
            .any(|case| has_own_break(case.body.as_slice())),
        _ => false,
    })
}

/// True when the body blocks on a human each iteration (`input()`, `click.prompt`, a
/// `prompt_toolkit` prompt, a stdin read): the person gates the loop, it does not run away.
/// shortcut: any such call in the body counts, even one on a branch that may be skipped;
/// nested function and class bodies are not inspected.
fn blocks_on_human(suite: &[Stmt]) -> bool {
    struct Finder(bool);
    impl<'a> Visitor<'a> for Finder {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            if !matches!(stmt, Stmt::FunctionDef(_) | Stmt::ClassDef(_)) {
                visitor::walk_stmt(self, stmt);
            }
        }
        fn visit_expr(&mut self, expr: &'a Expr) {
            if let Expr::Call(call) = expr
                && is_human_prompt(&call.func)
            {
                self.0 = true;
            }
            visitor::walk_expr(self, expr);
        }
    }
    let mut finder = Finder(false);
    finder.visit_body(suite);
    finder.0
}

/// A callee that waits for a person: `input`, `click.prompt` / `click.confirm`, a bare
/// `prompt` / `prompt_async` (`from prompt_toolkit import prompt`), `sys.stdin.readline` /
/// `read`. A `.prompt(..)` method on any other object (a template) does not count.
/// shortcut: imports are not resolved here, so a local function named `prompt` counts; upgrade
/// by passing the semantic model into the loop-bound pass.
fn is_human_prompt(func: &Expr) -> bool {
    match func {
        Expr::Name(name) => matches!(
            name.id.as_str(),
            "input" | "raw_input" | "prompt" | "prompt_async"
        ),
        Expr::Attribute(attr) => match attr.attr.as_str() {
            "prompt" | "confirm" => {
                matches!(&*attr.value, Expr::Name(base) if base.id.as_str() == "click")
            }
            "readline" | "read" => matches!(
                &*attr.value,
                Expr::Attribute(inner)
                    if inner.attr.as_str() == "stdin"
            ),
            _ => false,
        },
        _ => false,
    }
}
