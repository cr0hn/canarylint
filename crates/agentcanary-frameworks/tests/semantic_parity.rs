//! Regression tests for the semantic model as the recognition resolver,
//! over every Python fixture under `tests/`.
//!
//! `ImportTable` (through `resolve_call_target`) still serves the engine, so
//! the model is compared against it on every call site. The recognition
//! walker no longer has its own resolver: its `resolved` and `effective`
//! paths come from the model, and the test checks they stay consistent.
//!
//! Intended differences from the former walker resolver (documented, not
//! failures any more):
//!
//! - Dotted paths (`client.chat.create`) now resolve: the root is resolved
//!   and the rest joined, instead of looking the whole path up as a name.
//! - Position, shadowing and scopes are honoured, instead of "the last
//!   import of a name anywhere in the file".
//! - `ImportTable`: for `import a.b` a bare use of `a` gives `a.b`; the
//!   model says `a` (paths continuing inside, `a.b.f`, are identical).

#![allow(clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};

use ruff_python_ast::visitor::{self, Visitor};
use ruff_python_ast::{Expr, ExprCall, PySourceType};
use ruff_text_size::Ranged;

use agentcanary_core::model::SourceId;
use agentcanary_frameworks::recognize::Recognition;
use agentcanary_python::resolve::resolve_call_target;
use agentcanary_python::semantic::SemanticModel;
use agentcanary_python::{Engine, Module};

fn python_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .expect("read dir")
        .map(|entry| entry.expect("entry").path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            python_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "py") {
            out.push(path);
        }
    }
}

fn dotted(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Name(name) => Some(name.id.as_str().to_owned()),
        Expr::Attribute(attribute) => {
            Some(format!("{}.{}", dotted(&attribute.value)?, attribute.attr))
        }
        _ => None,
    }
}

#[derive(Default)]
struct Calls<'a>(Vec<&'a ExprCall>);

impl<'a> Visitor<'a> for Calls<'a> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Call(call) = expr {
            self.0.push(call);
        }
        visitor::walk_expr(self, expr);
    }
}

#[test]
fn semantic_model_matches_import_table_and_drives_recognition() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
    let mut files = Vec::new();
    python_files(&root, &mut files);
    assert!(files.len() > 50, "fixtures not found under {root:?}");

    let mut sites = 0;
    let mut resolved_sites = 0;
    let mut walker_sites = 0;
    let mut walker_dotted_resolved = 0;
    let mut unexplained: Vec<String> = Vec::new();

    for file in &files {
        let text = fs::read_to_string(file).expect("read fixture");
        let label = file.display().to_string();
        let module = Module::new(SourceId(0), &text, PySourceType::Python);
        let model = SemanticModel::new(module.ast());

        let mut engine = Engine::new();
        let (source, _) = engine.add_file(&label, &text);
        let context = Recognition::recognize(&engine);

        // Old resolver 1: ImportTable through resolve_call_target.
        let mut calls = Calls::default();
        calls.visit_body(&module.ast().body);
        for call in &calls.0 {
            let Some(path) = dotted(&call.func) else {
                continue;
            };
            let at = usize::from(call.func.range().start());
            let old = resolve_call_target(&module, call);
            let new = model.qualified_name(&path, at);
            sites += 1;
            if new.is_some() {
                resolved_sites += 1;
            }
            if old != new {
                unexplained.push(format!(
                    "{label}@{at} `{path}`: table={old:?} model={new:?}"
                ));
            }
        }

        // The recognition walker resolves through the same model.
        let Some(seen) = context.file(source) else {
            continue;
        };
        for call in &seen.calls {
            let Some(path) = &call.path else { continue };
            let at = call.span.start;
            let new = model.qualified_name(path, at);
            walker_sites += 1;
            if call.resolved != new {
                unexplained.push(format!(
                    "{label}@{at} `{path}`: walker={:?} model={new:?}",
                    call.resolved
                ));
            }
            // An import-resolved call is classified by its qualified name
            // unless a constructor binding re-roots it.
            if new.is_some() && call.tag.is_none() && call.effective != new {
                unexplained.push(format!(
                    "{label}@{at} `{path}`: effective={:?} model={new:?}",
                    call.effective
                ));
            }
            if new.is_some() && path.contains('.') {
                walker_dotted_resolved += 1;
            }
        }
    }

    println!(
        "files={} table sites={sites} resolved={resolved_sites}; walker sites={walker_sites} \
         dotted-resolved={walker_dotted_resolved}",
        files.len()
    );
    assert!(resolved_sites > 20, "fixtures should exercise imports");
    assert!(
        walker_dotted_resolved > 20,
        "the walker should resolve dotted paths through the model"
    );
    assert!(
        unexplained.is_empty(),
        "differences not covered by the documented ones:\n{}",
        unexplained.join("\n")
    );
}
