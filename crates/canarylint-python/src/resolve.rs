//! Static resolution of call targets to qualified names.

use ruff_python_ast::ExprCall;
use ruff_text_size::Ranged;

use crate::module::{Module, join_path};

/// Resolves the qualified name a call target refers to.
///
/// Handles `import x.y as z`, `from a.b import c as d`, relative imports,
/// attribute chains (`x.y.z(...)`) and re-exports through simple assignments
/// (`x = imported_name`). A name lexically rebound to something that is not
/// an import (shadowing) resolves to `None`; so do dynamic targets such as
/// `funcs[name]` or `get_handler()()`.
#[must_use]
pub fn resolve_call_target(module: &Module, call: &ExprCall) -> Option<String> {
    let path = dotted_path(&call.func)?;
    let root = path.split('.').next().unwrap_or(&path);
    let offset = usize::from(call.func.range().start());
    let qualified = module.binding_at(root, offset)?;
    // `import a.b.c` binds `a` to the `a.b.c` module namespace: a source
    // path continuing inside that namespace is already the final name.
    if path == qualified
        || path
            .strip_prefix(qualified)
            .is_some_and(|rest| rest.starts_with('.'))
    {
        return Some(path);
    }
    Some(join_path(qualified, &path[root.len()..]))
}

/// The dotted path a callee expression denotes, restricted to names and
/// attribute chains rooted at a plain name, e.g. `a.b.c`. Any other callee
/// shape (calls, subscripts, literals) is dynamic and gives `None`.
pub(crate) fn dotted_path(expr: &ruff_python_ast::Expr) -> Option<String> {
    match expr {
        ruff_python_ast::Expr::Name(name) => Some(name.id.as_str().to_owned()),
        ruff_python_ast::Expr::Attribute(attribute) => {
            let mut path = dotted_path(&attribute.value)?;
            path.push('.');
            path.push_str(attribute.attr.as_str());
            Some(path)
        }
        _ => None,
    }
}
