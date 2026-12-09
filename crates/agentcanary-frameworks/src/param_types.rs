//! Types an unannotated parameter from its callers: when every resolved call of a project function
//! passes, at one parameter, a value bound to the same recognized constructor (a `FastMCP()`
//! server, an `OpenAI()` client...), the calls written on that parameter inside the function
//! classify as calls on that constructor (`def register(mcp): @mcp.tool` registers tools).
//!
//! A call site resolves when its callee is a project function: a same-file `def`, an imported
//! one (`from pkg.mod import f`), or `m.f(..)` where `m` is a module, possibly the loop variable
//! of `for m in MODULES` over a list or tuple of imported modules. Typed parameters forward their
//! type to the calls they are passed to, to a fixpoint.
//!
//! shortcut: call sites that do not resolve (dynamic callees, `getattr`) are not seen, so a
//! parameter is typed from the resolved sites only; upgrade with whole-program call graphs.

use std::collections::{HashMap, HashSet};

use agentcanary_core::model::Span;
use agentcanary_python::semantic::BindingKind;
use ruff_python_ast::{Expr, Stmt, StmtFunctionDef};
use ruff_text_size::Ranged;

use crate::recognize::{FileContext, Tag, canonical_root};

const MAX_ROUNDS: usize = 8;

fn span_of(node: &impl Ranged) -> Span {
    Span::new(usize::from(node.start()), usize::from(node.end()))
}

/// A parameter: its file and the span of its name in the `def`.
type ParamKey = (usize, Span);

/// A function definition a call site runs.
struct Def<'a> {
    file: usize,
    def: &'a StmtFunctionDef,
}

/// `for NAME in ITER:` with the modules `ITER` names, and the loop's span.
struct ModuleLoop {
    var: String,
    body: Span,
    modules: Vec<String>,
}

/// The dotted module name each path may be imported as: every suffix of its components.
fn module_suffixes(path: &str) -> Vec<String> {
    let mut parts: Vec<&str> = path
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    let Some(last) = parts.pop() else {
        return Vec::new();
    };
    let Some(stem) = last.strip_suffix(".py") else {
        return Vec::new();
    };
    if stem != "__init__" {
        parts.push(stem);
    }
    (0..parts.len()).map(|i| parts[i..].join(".")).collect()
}

/// Rewrites the calls on parameters typed by their callers. `paths` are the files' paths.
pub fn apply(files: &mut [FileContext], paths: &[String]) {
    let mut modules: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, path) in paths.iter().enumerate() {
        for name in module_suffixes(path) {
            modules.entry(name).or_default().push(i);
        }
    }
    let module_file = |qualified: &str| -> Option<usize> {
        match modules.get(qualified).map(Vec::as_slice) {
            Some([one]) => Some(*one),
            _ => None,
        }
    };
    let top_defs = |file: usize, name: &str| -> Option<&StmtFunctionDef> {
        files[file]
            .module
            .ast()
            .body
            .iter()
            .rev()
            .find_map(|s| match s {
                Stmt::FunctionDef(f) if f.name.as_str() == name => Some(f),
                _ => None,
            })
    };
    // Every call site and the function it runs.
    let mut sites: Vec<(usize, usize, Def<'_>)> = Vec::new();
    for (fi, file) in files.iter().enumerate() {
        let loops = module_loops(file);
        for (ci, call) in file.calls.iter().enumerate() {
            let Some(path) = call.path.as_deref() else {
                continue;
            };
            let at = call.span.start;
            let mut targets: Vec<Def<'_>> = Vec::new();
            if let Some((root, name)) = path.split_once('.')
                && !name.contains('.')
                && let Some(lp) = loops
                    .iter()
                    .find(|l| l.var == root && l.body.start <= at && at < l.body.end)
            {
                for m in &lp.modules {
                    if let Some(t) = module_file(m)
                        && let Some(def) = top_defs(t, name)
                    {
                        targets.push(Def { file: t, def });
                    }
                }
            } else if let Some(resolved) = call.resolved.as_deref()
                && let Some((module, name)) = resolved.rsplit_once('.')
            {
                if let Some(t) = module_file(module)
                    && let Some(def) = top_defs(t, name)
                {
                    targets.push(Def { file: t, def });
                }
            } else if !path.contains('.')
                && let Some(id) = file.model.resolve(path, at)
                && file.model.binding(id).kind == BindingKind::FunctionDef
                && let Some(def) = top_defs(fi, path)
                && span_of(&def.name) == file.model.binding(id).span
            {
                targets.push(Def { file: fi, def });
            }
            for target in targets {
                sites.push((fi, ci, target));
            }
        }
    }
    let typed = solve(files, &sites);
    rewrite(files, &typed);
}

/// The parameters every resolved site passes the same constructor type, to a fixpoint.
fn solve(files: &[FileContext], sites: &[(usize, usize, Def<'_>)]) -> HashMap<ParamKey, Tag> {
    let mut typed: HashMap<ParamKey, Tag> = HashMap::new();
    for _ in 0..MAX_ROUNDS {
        // Per parameter, the types its sites pass; `None` once a site passes something else.
        let mut seen: HashMap<ParamKey, Option<Tag>> = HashMap::new();
        for (fi, ci, target) in sites {
            let file = &files[*fi];
            let call = &file.calls[*ci];
            let params = &target.def.parameters;
            let positional: Vec<_> = params.posonlyargs.iter().chain(&params.args).collect();
            let mut bound: Vec<(Span, Span)> = call
                .args
                .iter()
                .zip(&positional)
                .map(|(arg, p)| (*arg, span_of(&p.parameter.name)))
                .collect();
            for kwarg in &call.kwargs {
                if let Some(p) = positional
                    .iter()
                    .copied()
                    .chain(&params.kwonlyargs)
                    .find(|p| p.parameter.name.as_str() == kwarg.name)
                {
                    bound.push((kwarg.span, span_of(&p.parameter.name)));
                }
            }
            for (arg, param) in bound {
                let tag = value_tag(file, *fi, arg, &typed);
                let key = (target.file, param);
                let entry = seen.entry(key).or_insert(tag);
                if *entry != tag {
                    *entry = None;
                }
            }
        }
        let next: HashMap<ParamKey, Tag> = seen
            .into_iter()
            .filter_map(|(k, t)| t.map(|t| (k, t)))
            .collect();
        if next == typed {
            break;
        }
        typed = next;
    }
    typed
}

/// Re-roots the calls written on a typed parameter at its constructor's canonical path.
fn rewrite(files: &mut [FileContext], typed: &HashMap<ParamKey, Tag>) {
    let keys: HashSet<usize> = typed.keys().map(|(f, _)| *f).collect();
    for fi in keys {
        let file = &mut files[fi];
        for i in 0..file.calls.len() {
            let call = &file.calls[i];
            let Some(path) = call.path.as_deref() else {
                continue;
            };
            let root = path.split('.').next().unwrap_or(path);
            let Some(tag) = param_tag(file, fi, root, call.span.start, typed) else {
                continue;
            };
            let mut effective = canonical_root(tag).to_owned();
            effective.push_str(&path[root.len()..]);
            let call = &mut file.calls[i];
            call.effective = Some(effective);
            call.tag = Some(tag);
        }
    }
}

/// The type of a typed parameter `name` resolves to at `at`.
fn param_tag(
    file: &FileContext,
    fi: usize,
    name: &str,
    at: usize,
    typed: &HashMap<ParamKey, Tag>,
) -> Option<Tag> {
    let id = file.model.resolve(name, at)?;
    let binding = file.model.binding(id);
    if binding.kind != BindingKind::Parameter {
        return None;
    }
    typed.get(&(fi, binding.span)).copied()
}

/// The constructor type of the argument at `span`: a name bound to a recognized constructor, or a
/// typed parameter.
fn value_tag(
    file: &FileContext,
    fi: usize,
    span: Span,
    typed: &HashMap<ParamKey, Tag>,
) -> Option<Tag> {
    let text = file.text_of(span)?;
    if text.is_empty() || !text.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return None;
    }
    file.ctor_tag_at(text, span.start)
        .or_else(|| param_tag(file, fi, text, span.start, typed))
}

/// The `for m in MODULES:` loops of `file` whose iterable is a list or tuple of imported modules,
/// written in place or as a module-level name assigned once.
fn module_loops(file: &FileContext) -> Vec<ModuleLoop> {
    let body = &file.module.ast().body;
    let mut assigned: HashMap<&str, Vec<&Expr>> = HashMap::new();
    for stmt in body {
        if let Stmt::Assign(a) = stmt
            && let [Expr::Name(n)] = a.targets.as_slice()
        {
            assigned.entry(n.id.as_str()).or_default().push(&a.value);
        }
    }
    let mut out = Vec::new();
    let mut stack: Vec<&Stmt> = body.iter().collect();
    while let Some(stmt) = stack.pop() {
        match stmt {
            Stmt::For(f) => {
                stack.extend(&f.body);
                stack.extend(&f.orelse);
                let Expr::Name(var) = &*f.target else {
                    continue;
                };
                let iter: &Expr = match &*f.iter {
                    Expr::Name(n) => match assigned.get(n.id.as_str()).map(Vec::as_slice) {
                        Some([one]) => one,
                        _ => continue,
                    },
                    other => other,
                };
                let elts = match iter {
                    Expr::List(l) => &l.elts,
                    Expr::Tuple(t) => &t.elts,
                    _ => continue,
                };
                let modules: Option<Vec<String>> = elts
                    .iter()
                    .map(|e| {
                        let Expr::Name(n) = e else { return None };
                        let id = file.model.resolve(n.id.as_str(), usize::from(e.start()))?;
                        match &file.model.binding(id).kind {
                            BindingKind::Import { qualified }
                            | BindingKind::FromImport { qualified, .. } => Some(qualified.clone()),
                            _ => None,
                        }
                    })
                    .collect();
                if let (Some(modules), Some(first), Some(last)) =
                    (modules, f.body.first(), f.body.last())
                {
                    out.push(ModuleLoop {
                        var: var.id.to_string(),
                        body: Span::new(usize::from(first.start()), usize::from(last.end())),
                        modules,
                    });
                }
            }
            Stmt::FunctionDef(f) => stack.extend(&f.body),
            Stmt::ClassDef(c) => stack.extend(&c.body),
            Stmt::If(i) => {
                stack.extend(&i.body);
                for clause in &i.elif_else_clauses {
                    stack.extend(&clause.body);
                }
            }
            Stmt::While(w) => stack.extend(&w.body),
            Stmt::With(w) => stack.extend(&w.body),
            Stmt::Try(t) => {
                stack.extend(&t.body);
                stack.extend(&t.orelse);
                stack.extend(&t.finalbody);
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::module_suffixes;

    #[test]
    fn a_path_is_importable_by_each_suffix() {
        assert_eq!(
            module_suffixes("src/pkg/tools/__init__.py"),
            vec!["src.pkg.tools", "pkg.tools", "tools"]
        );
        assert_eq!(module_suffixes("pkg/a.py"), vec!["pkg.a", "a"]);
        assert_eq!(module_suffixes("pkg/a.txt"), Vec::<String>::new());
    }
}
