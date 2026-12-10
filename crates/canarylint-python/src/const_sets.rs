//! Constant collections: module- or class-level names bound once to a literal collection of
//! strings (or an Enum class), never mutated in the file. `x in CONST` is an allowlist test;
//! `x in built_from_input` or a mutated set is not.
//!
//! shortcut: file-local and by last path segment (`self.ALLOWED`, `Cls.ALLOWED`, `ALLOWED`),
//! any store of the same name anywhere in the file disqualifies it; imported constants are not
//! known, upgrade by resolving them across files.

use std::collections::{HashMap, HashSet};
use std::ops::ControlFlow;

use ruff_python_ast::{Comprehension, Expr, ExprContext, Stmt, StmtClassDef};

use crate::walk::{Event, Node, walk};

const MUTATORS: [&str; 11] = [
    "add",
    "append",
    "extend",
    "insert",
    "update",
    "setdefault",
    "remove",
    "discard",
    "pop",
    "popitem",
    "clear",
];

/// What the file says about its collection constants.
#[derive(Debug, Default)]
pub struct ConstSets {
    constant: HashSet<String>,
    /// Module- or class-level names that are collections but not constant (mutated, rebound
    /// or built from a non-literal): a membership test against them proves nothing.
    denied: HashSet<String>,
}

fn last_segment(path: &str) -> &str {
    path.rsplit('.').next().unwrap_or(path)
}

fn path(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Name(n) => Some(n.id.to_string()),
        Expr::Attribute(a) => Some(format!("{}.{}", path(&a.value)?, a.attr)),
        _ => None,
    }
}

fn literal_collection(expr: &Expr) -> bool {
    let strings = |elts: &[Expr]| elts.iter().all(|e| matches!(e, Expr::StringLiteral(_)));
    match expr {
        Expr::Tuple(t) => strings(&t.elts),
        Expr::List(l) => strings(&l.elts),
        Expr::Set(s) => strings(&s.elts),
        Expr::Dict(d) => d
            .items
            .iter()
            .all(|i| matches!(i.key, Some(Expr::StringLiteral(_)))),
        Expr::Call(c) => {
            matches!(&*c.func, Expr::Name(f)
                if matches!(f.id.as_str(), "frozenset" | "set" | "tuple" | "list" | "sorted"))
                && c.arguments.keywords.is_empty()
                && matches!(c.arguments.args.as_ref(), [a] if literal_collection(a))
        }
        _ => false,
    }
}

fn is_enum_class(class: &StmtClassDef) -> bool {
    let named = class.bases().iter().any(|b| {
        matches!(
            path(b).as_deref().map(last_segment),
            Some("Enum" | "StrEnum")
        )
    });
    named
        && class.body.iter().all(|s| match s {
            Stmt::Assign(a) => matches!(&*a.value, Expr::StringLiteral(_)),
            Stmt::Expr(_) | Stmt::Pass(_) => true,
            _ => false,
        })
}

fn collection_like(expr: &Expr) -> bool {
    literal_collection(expr)
        || matches!(
            expr,
            Expr::Call(_)
                | Expr::ListComp(_)
                | Expr::SetComp(_)
                | Expr::DictComp(_)
                | Expr::BinOp(_)
                | Expr::List(_)
                | Expr::Set(_)
                | Expr::Dict(_)
                | Expr::Tuple(_)
        )
}

impl ConstSets {
    /// Scans `body` (a whole module).
    #[must_use]
    pub fn new(body: &[Stmt]) -> Self {
        let mut stores: HashMap<String, usize> = HashMap::new();
        let mut mutated: HashSet<String> = HashSet::new();
        let tail = |expr: &Expr| path(expr).map(|p| last_segment(&p).to_owned());
        let _ = walk(body, &mut |event| {
            let Event::Node(node) = event else {
                return ControlFlow::Continue(());
            };
            match node {
                Node::Expr(Expr::Name(n)) if n.ctx == ExprContext::Store => {
                    *stores.entry(n.id.to_string()).or_default() += 1;
                }
                Node::Expr(Expr::Subscript(s)) if s.ctx != ExprContext::Load => {
                    mutated.extend(tail(&s.value));
                }
                Node::Expr(Expr::Call(c)) => {
                    if let Expr::Attribute(a) = &*c.func
                        && MUTATORS.contains(&a.attr.as_str())
                    {
                        mutated.extend(tail(&a.value));
                    }
                }
                Node::Stmt(Stmt::AugAssign(a)) => mutated.extend(tail(&a.target)),
                Node::Stmt(Stmt::ClassDef(c)) => {
                    *stores.entry(c.name.to_string()).or_default() += 1;
                }
                _ => {}
            }
            ControlFlow::Continue(())
        });
        let mut sets = ConstSets::default();
        sets.collect(body, &stores, &mutated);
        sets
    }

    fn collect(
        &mut self,
        body: &[Stmt],
        stores: &HashMap<String, usize>,
        mutated: &HashSet<String>,
    ) {
        for stmt in body {
            let (name, value) = match stmt {
                Stmt::Assign(a) => match a.targets.as_slice() {
                    [Expr::Name(n)] => (n.id.to_string(), &*a.value),
                    _ => continue,
                },
                Stmt::AnnAssign(a) => match (&*a.target, a.value.as_deref()) {
                    (Expr::Name(n), Some(v)) => (n.id.to_string(), v),
                    _ => continue,
                },
                Stmt::ClassDef(c) => {
                    if is_enum_class(c) && stores.get(c.name.as_str()) == Some(&1) {
                        self.constant.insert(c.name.to_string());
                    } else {
                        self.collect(&c.body, stores, mutated);
                    }
                    continue;
                }
                _ => continue,
            };
            if literal_collection(value)
                && stores.get(&name) == Some(&1)
                && !mutated.contains(&name)
            {
                self.constant.insert(name);
            } else if collection_like(value) {
                self.denied.insert(name);
            }
        }
    }

    /// A literal collection of strings, or a name bound to a constant one.
    #[must_use]
    pub fn is_constant(&self, expr: &Expr) -> bool {
        match expr {
            Expr::Name(_) | Expr::Attribute(_) => path(expr).is_some_and(|p| {
                let tail = last_segment(&p);
                self.constant.contains(tail) && !self.denied.contains(tail)
            }),
            // `{m.value for m in Color}`: the values of a constant Enum.
            Expr::SetComp(c) => self.enum_values(&c.elt, &c.generators),
            Expr::ListComp(c) => self.enum_values(&c.elt, &c.generators),
            other => literal_collection(other),
        }
    }

    fn enum_values(&self, elt: &Expr, generators: &[Comprehension]) -> bool {
        let [g] = generators else { return false };
        matches!((elt, &g.target),
            (Expr::Attribute(a), Expr::Name(t)) if a.attr.as_str() == "value"
                && matches!(&*a.value, Expr::Name(v) if v.id == t.id))
            && g.ifs.is_empty()
            && matches!(&g.iter, Expr::Name(_))
            && self.is_constant(&g.iter)
    }

    /// A name known to be a mutated or non-literal collection.
    #[must_use]
    pub fn is_denied(&self, expr: &Expr) -> bool {
        path(expr).is_some_and(|p| self.denied.contains(last_segment(&p)))
    }
}
