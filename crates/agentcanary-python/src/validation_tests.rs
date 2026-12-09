//! Unit tests of sanitizer-by-validation over the lowered IR of small functions.

use agentcanary_core::model::SourceId;
use agentcanary_core::spec;
use ruff_python_ast::PySourceType;

use crate::ir_lower::{CallIr, FunctionIr, ValueKind, lower_file};
use crate::module::Module;
use crate::validation::{validated_params, validated_reads};

fn function(code: &str) -> FunctionIr {
    let ir = lower_file(&Module::new(SourceId(1), code, PySourceType::Python));
    ir.functions
        .into_iter()
        .find(|f| f.name == "f")
        .expect("function f")
}

/// For each read of `name` (source order): is it validated?
fn reads(code: &str, name: &str) -> Vec<bool> {
    let f = function(code);
    let clean = validated_reads(&f, &spec::python(), &|_| Vec::new());
    f.values
        .iter()
        .enumerate()
        .filter(|(_, v)| v.kind == ValueKind::Use && v.name.as_deref() == Some(name))
        .map(|(i, _)| clean.contains(&u32::try_from(i).unwrap()))
        .collect()
}

/// The validation of the last read of `x`: the one at the "sink".
fn last(code: &str) -> bool {
    *reads(code, "x").last().expect("a read of x")
}

#[test]
fn guard_that_raises_dominates_later_reads() {
    assert!(last(
        "def f(x):\n    if x not in A:\n        raise V()\n    sink(x)\n"
    ));
}

#[test]
fn true_branch_guard_covers_only_its_body() {
    let r = reads(
        "def f(x):\n    if x in A:\n        sink(x)\n    sink(x)\n",
        "x",
    );
    assert_eq!(r, vec![false, true, false]);
}

#[test]
fn guard_on_one_branch_does_not_dominate() {
    assert!(!last(
        "def f(x, c):\n    if c:\n        if x not in A:\n            raise V()\n    sink(x)\n"
    ));
}

#[test]
fn reassignment_after_guard_unvalidates() {
    assert!(!last(
        "def f(x):\n    if x not in A:\n        raise V()\n    x = x + g()\n    sink(x)\n"
    ));
}

#[test]
fn assert_equality_and_boolean_composition() {
    assert!(last("def f(x):\n    assert x in A\n    sink(x)\n"));
    assert!(last(
        "def f(x):\n    if x != 'a':\n        return\n    sink(x)\n"
    ));
    assert!(last(
        "def f(x, y):\n    if x not in A or y not in A:\n        raise V()\n    sink(x)\n"
    ));
    assert!(!last(
        "def f(x, y):\n    if x not in A and y:\n        raise V()\n    sink(x)\n"
    ));
}

#[test]
fn spec_call_guards_and_unknown_functions() {
    assert!(last(
        "import re\ndef f(x):\n    if not re.fullmatch('a+', x):\n        raise V()\n    sink(x)\n"
    ));
    assert!(last(
        "def f(x):\n    if not P.match(x):\n        raise V()\n    sink(x)\n"
    ));
    assert!(last(
        "def f(x):\n    if not x.isdigit():\n        raise V()\n    sink(x)\n"
    ));
    assert!(last(
        "def f(x):\n    if not isinstance(x, int):\n        raise V()\n    sink(x)\n"
    ));
    assert!(!last(
        "def f(x):\n    if not isinstance(x, str):\n        raise V()\n    sink(x)\n"
    ));
    assert!(!last(
        "def f(x):\n    if not is_ok(x):\n        raise V()\n    sink(x)\n"
    ));
}

#[test]
fn function_validating_its_parameter_on_every_normal_return() {
    let f = function("def f(a, b):\n    if a not in A:\n        raise V()\n    return b\n");
    assert_eq!(params(&f, &|_| false), vec![true, false]);
    let g = function("def f(a, c):\n    if c:\n        if a not in A:\n            raise V()\n");
    assert_eq!(params(&g, &|_| false), vec![false, false]);
}

fn params(f: &crate::ir_lower::FunctionIr, project: &dyn Fn(&CallIr) -> bool) -> Vec<bool> {
    validated_params(f, &spec::python(), project, &|_| Vec::new())
}

#[test]
fn conditional_denial_through_a_project_predicate() {
    let project = |c: &CallIr| c.callee.as_deref().or(c.callee_path.as_deref()) == Some("allowed");
    // Raise under a condition over the parameter: a denial of `x`, not of `y`.
    let f = function(
        "def f(x, y):\n    if not allowed(x):\n        raise PermissionError(x)\n    return y\n",
    );
    assert_eq!(params(&f, &project), vec![true, false]);
    let f = function("def f(x):\n    assert allowed(x)\n");
    assert_eq!(params(&f, &project), vec![true]);
    // An unknown (library) predicate is not trusted.
    assert_eq!(params(&f, &|_| false), vec![false]);
    // Unconditional raise and a re-raise in a handler test nothing about `x`.
    let f = function("def f(x):\n    log(x)\n    raise NotImplementedError()\n");
    assert_eq!(params(&f, &project), vec![false]);
    let f = function(
        "def f(x):\n    try:\n        lib(x)\n    except E as e:\n        raise V() from e\n",
    );
    assert_eq!(params(&f, &project), vec![false]);
    // Denial on one branch only.
    let f =
        function("def f(x, c):\n    if c:\n        if not allowed(x):\n            raise V()\n");
    assert_eq!(params(&f, &project), vec![false, false]);
}

#[test]
fn wrapper_around_a_validator_validates() {
    let f = function("def f(x):\n    check(x)\n");
    let check = |c: &CallIr| {
        if c.callee.as_deref().or(c.callee_path.as_deref()) == Some("check") {
            c.args.iter().map(|a| a.value).collect()
        } else {
            Vec::new()
        }
    };
    assert_eq!(
        validated_params(&f, &spec::python(), &|_| false, &check),
        vec![true]
    );
    assert_eq!(
        validated_params(&f, &spec::python(), &|_| false, &|_| Vec::new()),
        vec![false]
    );
}

/// Whether the last read of `x` in `f` is validated.
fn last_read_clean(code: &str) -> bool {
    let f = function(code);
    let clean = validated_reads(&f, &spec::python(), &|_| Vec::new());
    f.values
        .iter()
        .enumerate()
        .filter(|(_, v)| v.kind == ValueKind::Use && v.name.as_deref() == Some("x"))
        .map(|(i, _)| clean.contains(&u32::try_from(i).unwrap()))
        .next_back()
        .expect("a read of x")
}

#[test]
fn membership_in_a_constant_collection_validates() {
    assert!(last_read_clean(
        "A = ('a', 'b')\ndef f(x):\n    if x not in A:\n        raise V()\n    sink(x)\n"
    ));
}

#[test]
fn membership_in_a_mutated_or_built_collection_does_not_validate() {
    for code in [
        "A = ['a']\nA.append(input())\ndef f(x):\n    if x not in A:\n        raise V()\n    sink(x)\n",
        "A = ['a']\ndef g(v):\n    A.append(v)\ndef f(x):\n    if x not in A:\n        raise V()\n    sink(x)\n",
        "A = [p for p in os.listdir('.')]\ndef f(x):\n    if x not in A:\n        raise V()\n    sink(x)\n",
        "A = ('a',)\nA = A + (input(),)\ndef f(x):\n    if x not in A:\n        raise V()\n    sink(x)\n",
    ] {
        assert!(!last_read_clean(code), "{code}");
    }
}
