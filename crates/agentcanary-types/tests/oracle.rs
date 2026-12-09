//! Golden answers of the ty oracle on `tests/types/` (a fixture project and a tiny fake venv).
#![allow(clippy::expect_used)] // a failed fixture lookup should abort the test

use agentcanary_python::types::TypeOracle;
use agentcanary_types::TyOracle;
use std::path::PathBuf;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/types")
}

fn oracle() -> TyOracle {
    let root = fixture();
    TyOracle::open(&root.join("project"), Some(&root.join("env"))).expect("ty opens the fixture")
}

fn text() -> String {
    std::fs::read_to_string(fixture().join("project/app.py")).expect("fixture")
}

/// Byte range of `needle` (the `nth` occurrence) in app.py.
fn range(needle: &str) -> (usize, usize) {
    let start = text().find(needle).expect("needle in fixture");
    (start, start + needle.len())
}

#[test]
fn self_attribute_from_stdlib_factory_is_typed_across_methods() {
    let (s, e) = range("self.conn");
    let o = oracle();
    // The first `self.conn` is the assignment target in `__init__`; the read is in `find`.
    let read = text()[e..].find("self.conn").expect("second") + e;
    assert_eq!(o.receiver_types("app.py", s, e), vec!["sqlite3.Connection"]);
    assert_eq!(
        o.receiver_types("app.py", read, read + "self.conn".len()),
        vec!["sqlite3.Connection"]
    );
}

#[test]
fn cursor_and_its_execute_resolve_to_typeshed() {
    let o = oracle();
    let (s, e) = range("cur.execute");
    assert_eq!(o.receiver_types("app.py", s, s + 3), vec!["sqlite3.Cursor"]);
    assert_eq!(
        o.call_targets("app.py", e - 2),
        vec!["sqlite3.Cursor.execute"]
    );
}

#[test]
fn llm_attribute_carries_its_bases_and_inherited_method() {
    let o = oracle();
    let (s, e) = range("self.llm.invoke");
    assert_eq!(
        o.receiver_types("app.py", s, s + "self.llm".len()),
        vec![
            "fakellm.chat_models.ChatFake",
            "fakellm.chat_models.BaseChatModel",
            "fakellm.chat_models.BaseLLM",
        ]
    );
    assert_eq!(
        o.call_targets("app.py", e - 1),
        vec!["fakellm.chat_models.BaseLLM.invoke"]
    );
}

#[test]
fn unannotated_return_is_inferred_through_a_helper() {
    let o = oracle();
    let (s, e) = range("completions.create");
    assert_eq!(
        o.call_targets("app.py", e - 1),
        vec!["openai.resources.chat.completions.completions.Completions.create"]
    );
    let chain = range("client.chat.completions").0;
    assert_eq!(
        o.receiver_types("app.py", chain, s + "completions".len()),
        vec!["openai.resources.chat.completions.completions.Completions"]
    );
    // `r = ask(OpenAI(), "hi")`: ask has no return annotation.
    let (r, _) = range("r = ask");
    assert_eq!(
        o.receiver_types("app.py", r, r + 1),
        vec!["openai.resources.chat.completions.completions.ChatCompletion"]
    );
}

#[test]
fn unknown_is_empty_not_a_guess() {
    let o = oracle();
    let (s, _) = range("unknown =");
    let none: Vec<String> = Vec::new();
    assert_eq!(o.receiver_types("app.py", s, s + "unknown".len()), none);
    assert_eq!(o.receiver_types("missing.py", 0, 1), none);
}

#[test]
fn without_a_venv_stdlib_still_resolves() {
    let o = TyOracle::open(&fixture().join("project"), None).expect("ty opens");
    let (s, _) = range("cur.execute");
    assert_eq!(o.receiver_types("app.py", s, s + 3), vec!["sqlite3.Cursor"]);
}
