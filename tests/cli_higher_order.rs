//! End-to-end checks of a tool parameter handed to a project function through a call that runs
//! it (`asyncio.to_thread(fn, x)`, `loop.run_in_executor`, `functools.partial`,
//! `Executor.submit`, `map`, and project helpers that call their callable parameter), through the
//! real binary over `tests/frameworks/higher_order/`. Each form reaches its own shell sink in
//! `app/execs.py`: lines 5, 9, ..., 29 in form order.

mod common;
use std::process::Command;

fn shell_lines(fixture: &str) -> Vec<u64> {
    rule_lines(fixture, "ORG101")
}

fn rule_lines(fixture: &str, rule: &str) -> Vec<u64> {
    let path = format!(
        "{}/../../tests/frameworks/higher_order/{fixture}",
        env!("CARGO_MANIFEST_DIR")
    );
    let staged = common::stage(std::path::Path::new(&path));
    let path = staged.path().to_string_lossy().into_owned();
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json", &path])
        .output()
        .expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    let mut lines: Vec<u64> = report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["rule_id"] == rule && f["path"] == "app/execs.py")
        .map(|f| f["start"]["line"].as_u64().expect("line"))
        .collect();
    lines.sort_unstable();
    lines
}

#[test]
fn tool_parameter_forwarded_to_a_passed_function_reaches_its_shell_sink() {
    // helper with asyncio.to_thread(func, *args), helper with func(*args), run_in_executor,
    // to_thread, partial, submit, map.
    assert_eq!(shell_lines("positive"), vec![5, 9, 13, 17, 21, 25, 29]);
}

#[test]
fn constant_forwarded_to_a_passed_function_is_not_reported() {
    assert_eq!(shell_lines("negative"), Vec::<u64>::new());
}

#[test]
fn static_and_class_methods_of_an_imported_class_are_resolved() {
    // Called through the class (static, class, re-exported class) and passed to
    // asyncio.to_thread (static, class).
    assert_eq!(
        shell_lines("class_methods_positive"),
        vec![7, 11, 15, 19, 23]
    );
}

#[test]
fn class_method_calls_bind_cls_and_static_calls_bind_nothing() {
    assert_eq!(shell_lines("class_methods_negative"), Vec::<u64>::new());
}

#[test]
fn process_and_thread_targets_receive_their_args_tuple() {
    // Process(target=f, args=(code, ..)), Thread(target=f, args=[code]), and
    // Process(target=self._run_code, args=(code, ..)).
    assert_eq!(rule_lines("process_positive", "ORG102"), vec![5, 9, 14]);
}

#[test]
fn process_args_bind_by_position() {
    assert_eq!(rule_lines("process_negative", "ORG102"), Vec::<u64>::new());
}
