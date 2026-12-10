//! Calls whose callee is picked at run time: `HANDLERS[name](x)`, `HANDLERS.get(name)(x)` and
//! `getattr(self, f"handle_{op}")(x)`.
//!
//! A module-level dict literal assigned once whose values are plain names, and a `getattr` on
//! `self` with a literal prefix, name their candidates statically: the lowering emits one call
//! per candidate (a union). Any other dynamic callee is opaque: it is reported as a coverage note
//! when it sits inside a tool.
//!
//! shortcut: the call must be written inline (`HANDLERS[k](x)`); `h = HANDLERS[k]; h(x)`, tables
//! built in a function or a class body, and imported handler names stay opaque. Upgrade by
//! resolving the callee through reaching definitions.

use std::collections::HashMap;

use ruff_python_ast::{Expr, InterpolatedStringElement, Operator, Stmt};

use crate::semantic::SemanticModel;

/// Module-level dict literals assigned once: name to the value names (`None` for a value that is
/// not a plain name, or a `**spread`).
#[derive(Default)]
pub struct Tables(HashMap<String, Vec<Option<String>>>);

impl Tables {
    pub fn new(body: &[Stmt], model: &SemanticModel) -> Self {
        let mut tables = HashMap::new();
        for stmt in body {
            let (name, value) = match stmt {
                Stmt::Assign(a) => match a.targets.as_slice() {
                    [Expr::Name(name)] => (name, &*a.value),
                    _ => continue,
                },
                Stmt::AnnAssign(a) => match (&*a.target, a.value.as_deref()) {
                    (Expr::Name(name), Some(value)) => (name, value),
                    _ => continue,
                },
                _ => continue,
            };
            let Expr::Dict(dict) = value else { continue };
            let once = model
                .bindings_of(model.module_scope(), name.id.as_str())
                .count()
                == 1;
            if once {
                let entries = dict
                    .items
                    .iter()
                    .map(|item| match (&item.key, &item.value) {
                        (Some(_), Expr::Name(handler)) => Some(handler.id.to_string()),
                        _ => None,
                    })
                    .collect();
                tables.insert(name.id.to_string(), entries);
            }
        }
        Tables(tables)
    }

    pub fn entries(&self, name: &str) -> Option<&[Option<String>]> {
        self.0.get(name).map(Vec::as_slice)
    }
}

/// What a dynamic callee names.
pub enum Dispatch<'a> {
    /// `NAME[key]` or `NAME.get(key)`: the table is looked up by name.
    Table(&'a str),
    /// `getattr(self, f"prefix{x}")`.
    SelfPrefix { receiver: &'a Expr, prefix: String },
    /// Any other dynamic callee.
    Opaque,
}

/// The dispatch shape of the callee expression of a call, `None` for a static callee.
pub fn classify(func: &Expr) -> Option<Dispatch<'_>> {
    match func {
        Expr::Subscript(sub) => match (&*sub.value, &*sub.slice) {
            (_, Expr::NumberLiteral(_)) => None,
            (Expr::Name(name), _) => Some(Dispatch::Table(name.id.as_str())),
            _ => Some(Dispatch::Opaque),
        },
        Expr::Call(call) => match &*call.func {
            Expr::Name(name) if name.id.as_str() == "getattr" => {
                let [receiver, attr, ..] = &*call.arguments.args else {
                    return None;
                };
                if matches!(attr, Expr::StringLiteral(_)) {
                    return None;
                }
                match (receiver, literal_prefix(attr)) {
                    (Expr::Name(me), Some(prefix)) if me.id.as_str() == "self" => {
                        Some(Dispatch::SelfPrefix { receiver, prefix })
                    }
                    _ => Some(Dispatch::Opaque),
                }
            }
            Expr::Attribute(attribute) if attribute.attr.as_str() == "get" => {
                match &*attribute.value {
                    Expr::Name(name) => Some(Dispatch::Table(name.id.as_str())),
                    _ => Some(Dispatch::Opaque),
                }
            }
            _ => None,
        },
        _ => None,
    }
}

/// The literal text an f-string or a `"lit" + x` concatenation starts with, when not empty.
fn literal_prefix(expr: &Expr) -> Option<String> {
    let prefix = match expr {
        Expr::FString(fstring) => {
            let ruff_python_ast::FStringPartRef::FString(first) = fstring.value.iter().next()?
            else {
                return None;
            };
            match first.elements.iter().next()? {
                InterpolatedStringElement::Literal(lit) => lit.value.to_string(),
                InterpolatedStringElement::Interpolation(_) => return None,
            }
        }
        Expr::BinOp(bin) if matches!(bin.op, Operator::Add) => match &*bin.left {
            Expr::StringLiteral(lit) => lit.value.to_str().to_owned(),
            _ => return None,
        },
        _ => return None,
    };
    (!prefix.is_empty()).then_some(prefix)
}
