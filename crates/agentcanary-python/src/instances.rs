//! Calls to project methods on instances other than the literal `self.m(..)`: `T().run(x)`,
//! `t = T(); t.run(x)`, `self.helper.run(x)` with `self.helper = T()` in another method, and
//! `self.m(x)` where `m` lives on a project base class. The receiver is resolved to a project
//! class (constructor call, `self.<attr> = Class()`), then the method is looked up on the class
//! and its project bases, across files through the module resolver. The answer is a map from a
//! call to its callee, which the graph engine treats like any other resolved call.
//!
//! A receiver returned by a project function or method (`self._get_operator().write(x)`) has the
//! classes its `return` values construct; when they differ, the call reaches every candidate.
//!
//! shortcut: only module-level classes; an attribute whose definitions disagree, a decorated method
//! or a type known only to the type oracle stays unresolved; no override dispatch. Upgrade by
//! asking the oracle's `call_targets` for the calls left over.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use agentcanary_core::model::Span;

use crate::graph_engine::local_function;
use crate::ir_lower::{CallIr, FileIr, FunctionIr, ScopeKindIr, ValueId, ValueKind};
use crate::module_resolver::ModuleResolver;

/// (file, index of the class scope in `FileIr::functions`).
type Class = (usize, usize);
/// (file, function index).
type Target = (usize, usize);

const MAX_DEPTH: usize = 8;
const MAX_VISITS: usize = 256;

/// Every call of the scan whose callee is a project method found through its receiver, by
/// (file, call span).
#[must_use]
pub fn resolve(
    files: &[&FileIr],
    resolver: &ModuleResolver<'_>,
    skip: &dyn Fn(usize, &CallIr) -> bool,
) -> HashMap<(usize, Span), Vec<Target>> {
    let mut methods: HashSet<&str> = HashSet::new();
    for file in files {
        for f in &file.functions {
            if f.kind == ScopeKindIr::Function
                && f.parent
                    .is_some_and(|p| file.functions[p].kind == ScopeKindIr::Class)
            {
                methods.insert(f.name.as_str());
            }
        }
    }
    let index = Index {
        files,
        resolver,
        attrs: RefCell::default(),
    };
    let mut out = HashMap::new();
    for (f, file) in files.iter().enumerate() {
        for function in &file.functions {
            let mut tables: Option<Tables> = None;
            for call in &function.calls {
                let (Some(method), Some(receiver)) = (call.method.as_deref(), call.receiver) else {
                    continue;
                };
                if !methods.contains(method) || skip(f, call) {
                    continue;
                }
                let tables = tables.get_or_insert_with(|| Tables::of(function));
                let Some(classes) = index.receiver_classes(f, function, tables, receiver, true, 0)
                else {
                    continue;
                };
                let mut targets: Vec<Target> = classes
                    .into_iter()
                    .filter_map(|class| index.method(class, method, 0))
                    .collect();
                targets.sort_unstable();
                targets.dedup();
                if !targets.is_empty() {
                    out.insert((f, call.span), targets);
                }
            }
        }
    }
    out
}

/// Methods that a call on an instance of unknown class may dispatch to, by method name: the
/// method of a project class that has a project subclass, and every redefinition of it in a
/// subclass. A tool registry of own `BaseTool` subclasses calling `tool.execute(**args)` reaches
/// every `execute` of the hierarchy.
#[must_use]
pub fn override_families(
    files: &[&FileIr],
    resolver: &ModuleResolver<'_>,
) -> HashMap<String, HashSet<Target>> {
    let index = &Index {
        files,
        resolver,
        attrs: RefCell::default(),
    };
    let own = |(file, c): Class, name: &str| {
        files[file]
            .functions
            .iter()
            .rposition(|f| f.kind == ScopeKindIr::Function && f.parent == Some(c) && f.name == name)
            .map(|found| (file, found))
    };
    let mut families: HashMap<String, HashSet<Target>> = HashMap::new();
    for (file, ir) in files.iter().enumerate() {
        for (c, class) in ir.functions.iter().enumerate() {
            if class.kind != ScopeKindIr::Class || class.parent != Some(0) {
                continue;
            }
            // Every project ancestor, nearest first.
            let mut ancestors: Vec<Class> = Vec::new();
            let mut frontier = vec![(file, c)];
            for _ in 0..MAX_DEPTH {
                let next: Vec<Class> = frontier
                    .iter()
                    .flat_map(|&(f, k)| {
                        files[f].functions[k]
                            .bases
                            .iter()
                            .filter_map(move |base| index.class_named(f, base))
                    })
                    .filter(|a| !ancestors.contains(a) && *a != (file, c))
                    .collect();
                if next.is_empty() {
                    break;
                }
                ancestors.extend(&next);
                frontier = next;
            }
            for &ancestor in &ancestors {
                let (af, ak) = ancestor;
                for method in &files[af].functions {
                    if method.kind != ScopeKindIr::Function || method.parent != Some(ak) {
                        continue;
                    }
                    let name = method.name.as_str();
                    let family = families.entry(name.to_owned()).or_default();
                    family.extend(own(ancestor, name));
                    family.extend(own((file, c), name));
                }
            }
        }
    }
    families
}

/// Per-function lookups: predecessors of each value and the call that made each result.
struct Tables {
    preds: Vec<Vec<ValueId>>,
    call_of: HashMap<ValueId, usize>,
}

impl Tables {
    fn of(function: &FunctionIr) -> Self {
        let mut preds = vec![Vec::new(); function.values.len()];
        for &(from, to) in &function.flows {
            preds[to as usize].push(from);
        }
        let call_of = function
            .calls
            .iter()
            .enumerate()
            .map(|(i, c)| (c.result, i))
            .collect();
        Self { preds, call_of }
    }
}

struct Index<'a> {
    files: &'a [&'a FileIr],
    resolver: &'a ModuleResolver<'a>,
    /// Attribute types per class, computed on first use.
    attrs: RefCell<HashMap<Class, HashMap<String, Option<Class>>>>,
}

impl Index<'_> {
    /// The module-level class `qualified` names when written in file `from`.
    fn class_named(&self, from: usize, qualified: &str) -> Option<Class> {
        let (file, name) = match self.resolver.resolve_const(from, qualified) {
            Some(found) => found,
            None if !qualified.contains('.') => (from, qualified.to_owned()),
            None => return None,
        };
        let functions = &self.files[file].functions;
        let found = functions
            .iter()
            .rposition(|f| f.kind == ScopeKindIr::Class && f.parent == Some(0) && f.name == name)?;
        Some((file, found))
    }

    /// The method `name` of `class` or its project bases (first base first).
    fn method(&self, class: Class, name: &str, depth: usize) -> Option<Target> {
        let (file, c) = class;
        let functions = &self.files[file].functions;
        if let Some(found) = functions
            .iter()
            .rposition(|f| f.kind == ScopeKindIr::Function && f.parent == Some(c) && f.name == name)
        {
            return (!functions[found].decorated).then_some((file, found));
        }
        if depth >= MAX_DEPTH {
            return None;
        }
        functions[c]
            .bases
            .iter()
            .filter_map(|base| self.class_named(file, base))
            .find_map(|base| self.method(base, name, depth + 1))
    }

    /// The class of the value `v` of `function` when every definition agrees on one.
    fn receiver_class(
        &self,
        file: usize,
        function: &FunctionIr,
        tables: &Tables,
        v: ValueId,
        allow_attrs: bool,
    ) -> Option<Class> {
        match self.receiver_classes(file, function, tables, v, allow_attrs, 0)?[..] {
            [one] => Some(one),
            _ => None,
        }
    }

    /// The classes the value `v` of `function` may hold: `self` of a method, what its
    /// definitions construct, or what the project function or method that made it returns.
    /// `None` when any definition is something else.
    fn receiver_classes(
        &self,
        file: usize,
        function: &FunctionIr,
        tables: &Tables,
        v: ValueId,
        allow_attrs: bool,
        depth: usize,
    ) -> Option<Vec<Class>> {
        let value = &function.values[v as usize];
        if let (Some(parent), Some(first), Some(name)) =
            (function.parent, function.params.first(), &value.name)
            // A decorated method only when its first parameter is `self`: a `@staticmethod`
            // that names it so still reads as one, a `cls` or other decorator is not guessed.
            && (!function.decorated || first.name == "self")
            && self.files[file].functions[parent].kind == ScopeKindIr::Class
            && *name == first.name
        {
            return Some(vec![(file, parent)]);
        }
        let mut seen = HashSet::new();
        let mut found: Vec<Class> = Vec::new();
        let mut stack = vec![v];
        while let Some(id) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            if seen.len() > MAX_VISITS {
                return None;
            }
            let item = &function.values[id as usize];
            match item.kind {
                ValueKind::CallResult => {
                    let call = &function.calls[*tables.call_of.get(&id)?];
                    found.extend(self.call_classes(
                        file,
                        function,
                        tables,
                        call,
                        allow_attrs,
                        depth,
                    )?);
                }
                ValueKind::Use | ValueKind::Binding => {
                    // `a.b` also receives its root `a`: that is not a definition of `a.b`.
                    let defs: Vec<ValueId> = tables.preds[id as usize]
                        .iter()
                        .copied()
                        .filter(|&p| {
                            let root = function.values[p as usize].name.as_deref();
                            !(root.is_some()
                                && item.name.as_deref().is_some_and(|n| {
                                    n.split_once('.').is_some_and(|(r, _)| Some(r) == root)
                                }))
                        })
                        .collect();
                    if !defs.is_empty() {
                        stack.extend(defs);
                        continue;
                    }
                    let attr = item.name.as_deref()?.split_once('.')?;
                    let owner = function.parent?;
                    if !allow_attrs
                        || attr.1.contains('.')
                        || attr.0 != function.params.first()?.name
                        || self.files[file].functions[owner].kind != ScopeKindIr::Class
                    {
                        return None;
                    }
                    found.push(self.attr_class((file, owner), attr.1, 0)?);
                }
                // `a if c else b`: one of its branches, unchanged.
                ValueKind::Expr if item.merge => stack.extend(&tables.preds[id as usize]),
                _ => return None,
            }
        }
        found.sort_unstable();
        found.dedup();
        (!found.is_empty()).then_some(found)
    }

    /// The classes a call's result holds: the class it constructs, or the union of what the
    /// project function or method it runs returns.
    fn call_classes(
        &self,
        file: usize,
        function: &FunctionIr,
        tables: &Tables,
        call: &CallIr,
        allow_attrs: bool,
        depth: usize,
    ) -> Option<Vec<Class>> {
        let written = call.callee.as_deref().or(call.callee_path.as_deref());
        if let Some(class) = written.and_then(|w| self.class_named(file, w)) {
            return Some(vec![class]);
        }
        if depth >= MAX_DEPTH {
            return None;
        }
        let callees: Vec<Target> = if let Some(span) = call.target {
            vec![(file, local_function(self.files[file], span)?)]
        } else if let Some((other, span)) = written.and_then(|w| self.resolver.resolve(file, w)) {
            vec![(other, local_function(self.files[other], span)?)]
        } else {
            let (method, receiver) = (call.method.as_deref()?, call.receiver?);
            self.receiver_classes(file, function, tables, receiver, allow_attrs, depth + 1)?
                .into_iter()
                .map(|class| self.method(class, method, 0))
                .collect::<Option<_>>()?
        };
        let mut out = Vec::new();
        for (cf, cl) in callees {
            let callee = &self.files[cf].functions[cl];
            if callee.returns.is_empty() {
                return None;
            }
            let callee_tables = Tables::of(callee);
            for &r in &callee.returns {
                out.extend(self.receiver_classes(
                    cf,
                    callee,
                    &callee_tables,
                    r,
                    allow_attrs,
                    depth + 1,
                )?);
            }
        }
        Some(out)
    }

    /// The class `self.attr` holds in `class` or its bases: every `self.attr = ..` in its methods
    /// must construct the same class.
    fn attr_class(&self, class: Class, attr: &str, depth: usize) -> Option<Class> {
        if !self.attrs.borrow().contains_key(&class) {
            let map = self.attr_types(class);
            self.attrs.borrow_mut().insert(class, map);
        }
        if let Some(known) = self.attrs.borrow().get(&class).and_then(|m| m.get(attr)) {
            return *known;
        }
        if depth >= MAX_DEPTH {
            return None;
        }
        let (file, c) = class;
        self.files[file].functions[c]
            .bases
            .iter()
            .filter_map(|base| self.class_named(file, base))
            .find_map(|base| self.attr_class(base, attr, depth + 1))
    }

    /// Attribute name to its class (`None` when definitions disagree or are not constructors).
    fn attr_types(&self, class: Class) -> HashMap<String, Option<Class>> {
        let (file, c) = class;
        let mut map: HashMap<String, Option<Class>> = HashMap::new();
        for function in &self.files[file].functions {
            let Some(first) = function.params.first() else {
                continue;
            };
            if function.kind != ScopeKindIr::Function || function.parent != Some(c) {
                continue;
            }
            let tables = Tables::of(function);
            for (id, value) in function.values.iter().enumerate() {
                let Some(attr) = value
                    .name
                    .as_deref()
                    .and_then(|n| n.strip_prefix(first.name.as_str()))
                    .and_then(|n| n.strip_prefix('.'))
                    .filter(|a| !a.contains('.') && value.kind == ValueKind::Binding)
                else {
                    continue;
                };
                // Definitions only: no recursion into other attributes.
                let typed = u32::try_from(id)
                    .ok()
                    .and_then(|id| self.receiver_class(file, function, &tables, id, false));
                map.entry(attr.to_owned())
                    .and_modify(|old| {
                        if *old != typed {
                            *old = None;
                        }
                    })
                    .or_insert(typed);
            }
        }
        // A declared `attr: T` in the class body is the type every assignment must respect.
        for (attr, ty) in &self.files[file].functions[c].annotated {
            if let Some(declared) = self.class_named(file, ty) {
                map.insert(attr.clone(), Some(declared));
            }
        }
        map
    }
}
