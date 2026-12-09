//! Unit tests for the lowering to `FileIr`. There is no end-to-end consumer
//! yet (the graph loader is the next step), so these check the IR itself.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ruff_python_ast::PySourceType;

use agentcanary_core::ir::LoopBound;
use agentcanary_core::model::SourceId;

use crate::ir_lower::{
    FileIr, FunctionIr, IncompleteReason, LowerOptions, ParamKind, ScopeKindIr, ValueId, ValueKind,
    lower_file, lower_file_with,
};
use crate::module::Module;

fn lower(code: &str) -> FileIr {
    lower_file(&Module::new(SourceId(1), code, PySourceType::Python))
}

fn func<'a>(ir: &'a FileIr, qualname: &str) -> &'a FunctionIr {
    ir.functions
        .iter()
        .find(|f| f.qualname == qualname)
        .unwrap_or_else(|| panic!("no function {qualname}"))
}

/// The `n`-th value (0-based, in creation order) of `kind` named `name`.
fn nth(f: &FunctionIr, kind: ValueKind, name: &str, n: usize) -> ValueId {
    let found: Vec<usize> = f
        .values
        .iter()
        .enumerate()
        .filter(|(_, v)| v.kind == kind && v.name.as_deref() == Some(name))
        .map(|(i, _)| i)
        .collect();
    u32::try_from(
        *found
            .get(n)
            .unwrap_or_else(|| panic!("no {kind:?} {name} #{n}")),
    )
    .unwrap()
}

fn direct(f: &FunctionIr, a: ValueId, b: ValueId) -> bool {
    f.flows.contains(&(a, b))
}

/// Transitive `FLOWS_TO` reachability.
fn reaches(f: &FunctionIr, from: ValueId, to: ValueId) -> bool {
    let mut seen = BTreeSet::from([from]);
    let mut stack = vec![from];
    while let Some(v) = stack.pop() {
        if v == to {
            return true;
        }
        for (a, b) in &f.flows {
            if *a == v && seen.insert(*b) {
                stack.push(*b);
            }
        }
    }
    false
}

/// The value of argument `arg` of the `call`-th call.
fn arg(f: &FunctionIr, call: usize, arg: usize) -> ValueId {
    f.calls[call].args[arg].value
}

#[test]
fn straight_line_def_use_and_kill() {
    let ir = lower("def f(p):\n    x = p\n    x = q()\n    y = x\n    sink(y)\n");
    let f = func(&ir, "f");
    assert!(f.complete);
    let param = f.params[0].value;
    let x1 = nth(f, ValueKind::Binding, "x", 0);
    let x2 = nth(f, ValueKind::Binding, "x", 1);
    let use_x = nth(f, ValueKind::Use, "x", 0);
    // The first definition is killed by the second.
    assert!(!direct(f, x1, use_x));
    assert!(direct(f, x2, use_x));
    // q() result -> x2 -> use x -> y -> sink arg.
    let q_result = f.calls[0].result;
    assert!(reaches(f, q_result, arg(f, 1, 0)));
    // The parameter reaches x1 but not the final argument.
    assert!(reaches(f, param, x1));
    assert!(!reaches(f, param, arg(f, 1, 0)));
    // Def/use edges exist, and the parameter is defined at the entry block.
    assert!(f.defs.iter().any(|(b, v)| *v == x2 && *b != 0));
    assert!(f.uses.iter().any(|(v, _)| *v == use_x));
    assert!(f.defs.contains(&(0, param)));
    assert_eq!(f.params[0].pos, 0);
}

#[test]
fn if_else_join_both_definitions_reach() {
    let ir =
        lower("def f(c, a, b):\n    if c:\n        x = a\n    else:\n        x = b\n    sink(x)\n");
    let f = func(&ir, "f");
    let x1 = nth(f, ValueKind::Binding, "x", 0);
    let x2 = nth(f, ValueKind::Binding, "x", 1);
    let use_x = nth(f, ValueKind::Use, "x", 0);
    assert!(direct(f, x1, use_x));
    assert!(direct(f, x2, use_x));
    assert!(reaches(f, f.params[1].value, arg(f, 0, 0)));
    assert!(reaches(f, f.params[2].value, arg(f, 0, 0)));
}

#[test]
fn loop_carried_definition_reaches_use_on_next_iteration() {
    // The case the current engine misses: `x = i` comes after the use.
    let ir = lower(
        "def f(items):\n    x = 'seed'\n    for i in items:\n        sink(x)\n        x = i\n",
    );
    let f = func(&ir, "f");
    let seed = nth(f, ValueKind::Binding, "x", 0);
    let later = nth(f, ValueKind::Binding, "x", 1);
    let use_x = nth(f, ValueKind::Use, "x", 0);
    assert!(direct(f, seed, use_x));
    assert!(
        direct(f, later, use_x),
        "loop-carried def must reach the use"
    );
    // And through the loop target all the way from the iterable.
    assert!(reaches(f, f.params[0].value, arg(f, 0, 0)));
    // Same for while.
    let ir = lower("def g(a):\n    x = 1\n    while a:\n        sink(x)\n        x = a\n");
    let g = func(&ir, "g");
    assert!(direct(
        g,
        nth(g, ValueKind::Binding, "x", 1),
        nth(g, ValueKind::Use, "x", 0)
    ));
}

#[test]
fn try_except_exception_edges() {
    let ir = lower(
        "def f(a):\n    x = a\n    try:\n        x = risky()\n        y = 1\n    except E as e:\n        sink(x)\n        sink(e)\n    sink(x)\n",
    );
    let f = func(&ir, "f");
    assert!(f.complete);
    assert!(
        f.edges
            .iter()
            .any(|e| e.kind == crate::ir_lower::EdgeKind::Exception)
    );
    let x1 = nth(f, ValueKind::Binding, "x", 0);
    let x2 = nth(f, ValueKind::Binding, "x", 1);
    let in_handler = nth(f, ValueKind::Use, "x", 0);
    // The handler may run before or after `x = risky()` finished.
    assert!(direct(f, x1, in_handler));
    assert!(
        direct(f, x2, in_handler),
        "def finished before `y = 1` raised"
    );
    // `e` is bound by the handler.
    assert!(direct(
        f,
        nth(f, ValueKind::Binding, "e", 0),
        nth(f, ValueKind::Use, "e", 0)
    ));

    // A definition made by the very statement that raises never reaches the
    // handler (exception edges carry the state before the statement).
    let ir = lower("def g():\n    try:\n        x = risky()\n    except E:\n        sink(x)\n");
    let g = func(&ir, "g");
    assert!(!direct(
        g,
        nth(g, ValueKind::Binding, "x", 0),
        nth(g, ValueKind::Use, "x", 0)
    ));
}

#[test]
fn composition_flows_from_both_operands() {
    let ir = lower("def f(a, b):\n    y = a + b\n    sink(y)\n");
    let f = func(&ir, "f");
    assert!(reaches(f, f.params[0].value, arg(f, 0, 0)));
    assert!(reaches(f, f.params[1].value, arg(f, 0, 0)));
}

#[test]
fn f_string_flows_from_every_interpolation() {
    let ir = lower("def f(a, b):\n    s = f'x {a} and {b!r:>{a}}'\n    sink(s)\n");
    let f = func(&ir, "f");
    assert!(reaches(f, f.params[0].value, arg(f, 0, 0)));
    assert!(reaches(f, f.params[1].value, arg(f, 0, 0)));
}

#[test]
fn augmented_assignment_reads_the_old_value() {
    let ir = lower("def f(a, b):\n    x = a\n    x += b\n    sink(x)\n");
    let f = func(&ir, "f");
    let x_new = nth(f, ValueKind::Binding, "x", 1);
    let old_use = nth(f, ValueKind::Use, "x", 0);
    assert!(direct(f, nth(f, ValueKind::Binding, "x", 0), old_use));
    assert!(direct(f, old_use, x_new) || reaches(f, old_use, x_new));
    assert!(reaches(f, f.params[0].value, arg(f, 0, 0)));
    assert!(reaches(f, f.params[1].value, arg(f, 0, 0)));
    // The final read sees only the augmented definition.
    assert!(!direct(
        f,
        nth(f, ValueKind::Binding, "x", 0),
        nth(f, ValueKind::Use, "x", 1)
    ));
}

#[test]
fn attribute_write_then_read_in_the_same_method() {
    let ir = lower(
        "class C:\n    def m(self, v, w):\n        self.x = v\n        sink(self.x)\n        self.x = w\n        sink(self.x)\n",
    );
    let f = func(&ir, "C.m");
    assert_eq!(f.kind, ScopeKindIr::Function);
    let first_read = arg(f, 0, 0);
    let second_read = arg(f, 1, 0);
    assert!(reaches(f, f.params[1].value, first_read));
    assert!(!reaches(f, f.params[2].value, first_read));
    assert!(reaches(f, f.params[2].value, second_read));
    // `self.x = w` killed `self.x = v`.
    assert!(!reaches(f, f.params[1].value, second_read));
    // Rebinding `self` kills `self.x` below it.
    let ir = lower("def g(self, v):\n    self.x = v\n    self = other()\n    sink(self.x)\n");
    let g = func(&ir, "g");
    assert!(!direct(
        g,
        nth(g, ValueKind::Binding, "self.x", 0),
        arg(g, 1, 0)
    ));
}

#[test]
fn subscript_store_is_a_weak_definition() {
    let ir = lower("def f(a, k, v):\n    d = a\n    d[k] = v\n    sink(d)\n");
    let f = func(&ir, "f");
    assert!(
        reaches(f, f.params[0].value, arg(f, 0, 0)),
        "old value survives"
    );
    assert!(
        reaches(f, f.params[2].value, arg(f, 0, 0)),
        "stored value joins"
    );
}

#[test]
fn comprehension_and_lambda_do_not_kill_outer_names() {
    let ir = lower(
        "def f(xs, x):\n    ys = [x for x in xs]\n    h = lambda x: x\n    sink(x)\n    sink(ys)\n",
    );
    let f = func(&ir, "f");
    // The outer `x` parameter still reaches its read after the comprehension.
    assert!(reaches(f, f.params[1].value, arg(f, 0, 0)));
    assert!(!reaches(f, f.params[1].value, arg(f, 1, 0)));
    assert!(reaches(f, f.params[0].value, arg(f, 1, 0)));
}

#[test]
fn calls_args_receiver_results_and_loops() {
    let ir = lower(
        "import subprocess\nfrom os import system as run\n\ndef f(cmd, items):\n    subprocess.run(cmd, shell=True)\n    run(cmd)\n    for i in items:\n        a.b.go(i)\n    for j in range(3):\n        z(j)\n    while True:\n        w()\n        break\n    s.join(*items, **cmd)\n",
    );
    let f = func(&ir, "f");
    let c = &f.calls;
    assert_eq!(c[0].callee.as_deref(), Some("subprocess.run"));
    assert_eq!(c[0].args.len(), 2);
    assert_eq!(
        (c[0].args[0].pos, c[0].args[0].keyword.as_deref()),
        (0, None)
    );
    assert_eq!(
        (c[0].args[1].pos, c[0].args[1].keyword.as_deref()),
        (-1, Some("shell"))
    );
    assert_eq!(c[0].in_loop, LoopBound::NotInLoop);
    assert_eq!(c[1].callee.as_deref(), Some("os.system"));
    assert_eq!(c[2].callee, None);
    assert_eq!(c[2].callee_path.as_deref(), Some("a.b.go"));
    assert!(c[2].receiver.is_some());
    assert_eq!(c[2].in_loop, LoopBound::Unbounded);
    assert_eq!(
        c[3].in_loop,
        LoopBound::NotInLoop,
        "range() is the iterable, outside the loop"
    );
    assert_eq!(c[4].in_loop, LoopBound::Bounded);
    assert_eq!(c[5].in_loop, LoopBound::Bounded, "while with a break");
    assert!(c[6].args[0].unpack && c[6].args[1].unpack);
    // The call result is a CallResult value.
    assert_eq!(f.values[c[0].result as usize].kind, ValueKind::CallResult);
    // No argument-to-result flow: propagators come from the spec.
    assert!(!direct(f, c[0].args[0].value, c[0].result));
}

#[test]
fn scopes_params_and_nesting() {
    let ir = lower(
        "def outer(a, /, b, *args, c=1, **kw):\n    def inner(x):\n        return x\n    return inner(a)\n\nclass K:\n    attr = make()\n    def m(self):\n        pass\n",
    );
    assert_eq!(ir.functions[0].qualname, "<module>");
    assert_eq!(ir.functions[0].kind, ScopeKindIr::Module);
    let outer = func(&ir, "outer");
    let kinds: Vec<(&str, i32, ParamKind)> = outer
        .params
        .iter()
        .map(|p| (p.name.as_str(), p.pos, p.kind))
        .collect();
    assert_eq!(
        kinds,
        vec![
            ("a", 0, ParamKind::Positional),
            ("b", 1, ParamKind::Positional),
            ("args", -1, ParamKind::VarArgs),
            ("c", -1, ParamKind::KeywordOnly),
            ("kw", -1, ParamKind::VarKwargs),
        ]
    );
    let inner = func(&ir, "outer.inner");
    assert_eq!(ir.functions[inner.parent.unwrap()].qualname, "outer");
    assert_eq!(inner.returns.len(), 1);
    assert!(reaches(inner, inner.params[0].value, inner.returns[0]));
    assert_eq!(func(&ir, "K").kind, ScopeKindIr::Class);
    assert_eq!(func(&ir, "K").calls.len(), 1);
    assert_eq!(
        func(&ir, "K.m")
            .parent
            .map(|p| ir.functions[p].qualname.as_str()),
        Some("K")
    );
}

#[test]
fn match_patterns_bind_names() {
    let ir = lower(
        "def f(s):\n    match s:\n        case [a, *rest]:\n            sink(a)\n            sink(rest)\n        case _:\n            pass\n",
    );
    let f = func(&ir, "f");
    assert!(reaches(f, f.params[0].value, arg(f, 0, 0)));
    assert!(reaches(f, f.params[0].value, arg(f, 1, 0)));
}

#[test]
fn budget_hit_marks_incomplete_with_reason() {
    let code = "def f(items):\n    x = 'a'\n    for i in items:\n        sink(x)\n        x = i\n";
    let module = Module::new(SourceId(1), code, PySourceType::Python);
    let tight = lower_file_with(&module, LowerOptions { max_work: 2 });
    let f = func(&tight, "f");
    assert!(!f.complete);
    assert_eq!(f.reasons, vec![IncompleteReason::Budget]);
    assert_eq!(f.incomplete_reason().as_deref(), Some("budget"));
    assert!(func(&lower(code), "f").complete);
}

#[test]
fn unsupported_constructs_and_syntax_errors_are_explicit() {
    let ir = lower("def f():\n    global g\n    g = 1\n");
    let f = func(&ir, "f");
    assert_eq!(f.reasons, vec![IncompleteReason::GlobalDeclaration]);
    assert!(func(&lower("global g\n"), "<module>").complete);

    let broken = lower("def f(:\n    x = 1\n");
    assert!(!broken.parse_ok);
    assert!(broken.functions.iter().all(|f| !f.complete));

    let deep = format!("x = {}1{}\n", "(-".repeat(450), ")".repeat(450));
    let ir = lower(&deep);
    assert!(
        func(&ir, "<module>")
            .reasons
            .contains(&IncompleteReason::DepthLimit)
    );
}

#[test]
fn lowering_is_deterministic_and_send() {
    fn assert_send<T: Send>() {}
    assert_send::<FileIr>();
    let code = "import os\ndef f(a, b):\n    try:\n        x = a + b\n        for i in x:\n            y = os.path.join(i, a)\n    except E as e:\n        y = e\n    finally:\n        z = y\n    return [m for m in z if m]\n";
    assert_eq!(lower(code), lower(code));
}

fn collect_python(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            collect_python(&path, out);
        } else if path.extension().is_some_and(|e| e == "py") {
            out.push(path);
        }
    }
}

#[test]
fn every_python_fixture_lowers_without_panic() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
    let mut files = Vec::new();
    collect_python(&root, &mut files);
    assert!(files.len() > 50, "fixtures found: {}", files.len());
    let mut functions = 0_usize;
    let mut incomplete = 0_usize;
    let mut why: BTreeMap<&'static str, usize> = BTreeMap::new();
    for path in &files {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let ir = lower(&text);
        for f in &ir.functions {
            functions += 1;
            if !f.complete {
                incomplete += 1;
                for reason in &f.reasons {
                    *why.entry(reason.label()).or_default() += 1;
                }
            }
            for (from, to) in &f.flows {
                assert!((*from as usize) < f.values.len() && (*to as usize) < f.values.len());
            }
        }
    }
    eprintln!(
        "ir_lower fixtures: {} files, {functions} scopes, {incomplete} incomplete, reasons {why:?}",
        files.len()
    );
}

#[test]
fn literal_dict_dispatch_lowers_to_one_call_per_candidate() {
    let ir = lower(
        "def a(x):\n    pass\ndef b(x):\n    pass\nH = {'a': a, 'b': b}\ndef f(op, x):\n    return H[op](x)\n",
    );
    let f = func(&ir, "f");
    assert_eq!(f.calls.len(), 2);
    assert!(
        f.calls
            .iter()
            .all(|c| c.target.is_some() && c.args.len() == 1)
    );
    assert_eq!(f.unresolved_dispatch, vec![]);
    let result = f.returns[0];
    assert_eq!(f.flows.iter().filter(|(_, to)| *to == result).count(), 2);
}

#[test]
fn getattr_self_prefix_lowers_to_the_prefixed_methods() {
    let ir = lower(
        "class C:\n    def run(self, op, x):\n        return getattr(self, f'do_{op}')(x)\n    def do_a(self, x):\n        pass\n    def do_b(self, x):\n        pass\n    def other(self, x):\n        pass\n",
    );
    let f = func(&ir, "C.run");
    let dispatched: Vec<_> = f.calls.iter().filter(|c| c.target.is_some()).collect();
    assert_eq!(dispatched.len(), 2);
    assert!(dispatched.iter().all(|c| c.receiver.is_some()));
}

#[test]
fn unknown_table_and_dynamic_getattr_are_unresolved() {
    let ir = lower(
        "import m\nH = {'a': m.a}\ndef f(op, x):\n    H[op](x)\n    getattr(m, op)(x)\n    other[op](x)\n    getattr(m, 'fixed')(x)\n    items[0](x)\n",
    );
    assert_eq!(func(&ir, "f").unresolved_dispatch.len(), 3);
}
