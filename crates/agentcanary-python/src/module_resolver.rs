//! Resolves an imported name to a function of another scanned file (engine-architecture.md
//! step 18).
//!
//! Input: the display paths of the scanned files and what each exports at module level. A path
//! becomes a dotted module through the `__init__.py` files above it (a regular package), or
//! through the directory it sits in or the common root of the scan (namespace packages and
//! scripts). A qualified name that does not land on exactly one `def` is unresolved: nothing is
//! guessed.
//!
//! shortcut: only top-level functions and the static and class methods of top-level classes
//! (`Class.method`) are targets. Upgrade with class summaries if instance methods matter.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use agentcanary_core::model::Span;

use crate::ir_lower::{Export, FileIr};

/// A resolved function: its file, the span of its `def` name and whether the call binds `cls`.
type Bound = Option<(usize, Span, bool)>;

/// Re-export hops followed before giving up (guards import cycles).
const MAX_HOPS: usize = 8;

#[derive(Debug)]
struct Entry<'a> {
    /// Directory components.
    dir: Vec<String>,
    /// Consecutive `__init__.py` directories from `dir` upwards.
    depth: usize,
    exports: &'a BTreeMap<String, Export>,
}

/// The resolver over one scanned set.
#[derive(Debug)]
pub struct ModuleResolver<'a> {
    entries: Vec<Entry<'a>>,
    by_path: HashMap<String, usize>,
    /// Common directory of every scanned file.
    root: Vec<String>,
    /// [`Self::resolve_bound`] answers per calling file, keyed by qualified name.
    bound: Vec<RefCell<HashMap<String, Bound>>>,
}

fn components(path: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." if out.last().is_some_and(|l| l != "..") => {
                out.pop();
            }
            other => out.push(other.to_owned()),
        }
    }
    out
}

fn key(dir: &[String], file: &str) -> String {
    let mut parts = dir.to_vec();
    parts.push(file.to_owned());
    parts.join("/")
}

impl<'a> ModuleResolver<'a> {
    /// Builds the resolver; `files` are `(display path, lowered file)` in scan order.
    #[must_use]
    pub fn new(files: &[(&str, &'a FileIr)]) -> Self {
        let mut by_path = HashMap::new();
        let mut dirs = Vec::new();
        for (i, (path, _)) in files.iter().enumerate() {
            let mut comps = components(path);
            by_path.entry(comps.join("/")).or_insert(i);
            comps.pop();
            dirs.push(comps);
        }
        let mut root = dirs.first().cloned().unwrap_or_default();
        for dir in &dirs {
            let common = root.iter().zip(dir).take_while(|(a, b)| a == b).count();
            root.truncate(common);
        }
        let entries = dirs
            .into_iter()
            .zip(files)
            .map(|(dir, (_, ir))| {
                let mut depth = 0;
                while depth < dir.len()
                    && by_path.contains_key(&key(&dir[..dir.len() - depth], "__init__.py"))
                {
                    depth += 1;
                }
                Entry {
                    dir,
                    depth,
                    exports: &ir.exports,
                }
            })
            .collect::<Vec<_>>();
        Self {
            bound: entries.iter().map(|_| RefCell::default()).collect(),
            entries,
            by_path,
            root,
        }
    }

    /// The function `qualified` (as `ir_lower` writes it: `a.b.f`, `.x.f`, `..pkg.g`) names when
    /// called from file `from`: the file it lives in and the span of its `def` name.
    #[must_use]
    pub fn resolve(&self, from: usize, qualified: &str) -> Option<(usize, Span)> {
        self.resolve_bound(from, qualified)
            .map(|(target, span, _)| (target, span))
    }

    /// [`Self::resolve`], plus whether a call through the name binds the first parameter (a
    /// `@classmethod` named through its class).
    #[must_use]
    pub fn resolve_bound(&self, from: usize, qualified: &str) -> Option<(usize, Span, bool)> {
        if let Some(hit) = self.bound[from].borrow().get(qualified) {
            return *hit;
        }
        let answer = self.resolve_uncached(from, qualified);
        self.bound[from]
            .borrow_mut()
            .insert(qualified.to_owned(), answer);
        answer
    }

    fn resolve_uncached(&self, from: usize, qualified: &str) -> Option<(usize, Span, bool)> {
        let (target, name) = self.follow(from, qualified, 0)?;
        match self.entries[target].exports.get(&name)? {
            Export::Function(span) => Some((target, *span, false)),
            Export::BoundMethod(span) => Some((target, *span, true)),
            Export::Import(_) => None,
        }
    }

    /// The file and name a dictionary imported as `qualified` is defined under.
    #[must_use]
    pub fn resolve_const(&self, from: usize, qualified: &str) -> Option<(usize, String)> {
        self.follow(from, qualified, 0)
    }

    /// The file and name `qualified` ends at after following re-exports.
    fn follow(&self, from: usize, qualified: &str, hops: usize) -> Option<(usize, String)> {
        if hops > MAX_HOPS {
            return None;
        }
        let level = qualified.len() - qualified.trim_start_matches('.').len();
        let segments: Vec<&str> = qualified[level..].split('.').collect();
        let (name, module) = segments.split_last()?;
        let entry = self.entries.get(from)?;
        let roots: Vec<Vec<String>> = if level == 0 {
            if module.is_empty() {
                return None;
            }
            let first = entry.dir[..entry.dir.len() - entry.depth].to_vec();
            let mut roots = vec![first];
            if !roots.contains(&self.root) {
                roots.push(self.root.clone());
            }
            roots
        } else {
            let ups = level - 1;
            // In a regular package the dots may not leave it; elsewhere they may not leave the
            // scanned tree.
            let allowed = if entry.depth > 0 {
                level <= entry.depth
            } else {
                entry.dir.len() >= self.root.len() + ups
            };
            if !allowed {
                return None;
            }
            vec![entry.dir[..entry.dir.len() - ups].to_vec()]
        };
        if let Some(target) = roots.iter().find_map(|root| self.locate(root, module)) {
            return match self.entries[target].exports.get(*name) {
                Some(Export::Import(next)) => self.follow(target, next, hops + 1),
                _ => Some((target, (*name).to_owned())),
            };
        }
        // `pkg.mod.Class.method`: the last module segment is a class of `pkg.mod`, defined there
        // or re-exported.
        let (class, module) = module.split_last()?;
        if level == 0 && module.is_empty() {
            return None;
        }
        let target = roots.iter().find_map(|root| self.locate(root, module))?;
        match self.entries[target].exports.get(*class) {
            Some(Export::Import(next)) => self.follow(target, &format!("{next}.{name}"), hops + 1),
            _ => Some((target, format!("{class}.{name}"))),
        }
    }

    /// The file of module `segments` under `root`: a package's `__init__.py` or a module.
    fn locate(&self, root: &[String], segments: &[&str]) -> Option<usize> {
        let mut base = root.to_vec();
        base.extend(segments.iter().map(|s| (*s).to_owned()));
        self.by_path
            .get(&key(&base, "__init__.py"))
            .or_else(|| {
                let (last, parent) = base.split_last().filter(|_| !segments.is_empty())?;
                self.by_path.get(&key(parent, &format!("{last}.py")))
            })
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use agentcanary_core::model::SourceId;
    use ruff_python_ast::PySourceType;

    use super::*;
    use crate::ir_lower::lower_file;
    use crate::module::Module;

    /// Resolves `qualified` as written in `from`; the answer is `(file path, function name)`.
    fn resolve(files: &[(&str, &str)], from: &str, qualified: &str) -> Option<(String, String)> {
        let irs: Vec<FileIr> = files
            .iter()
            .enumerate()
            .map(|(i, (_, code))| {
                lower_file(&Module::new(
                    SourceId(u32::try_from(i).unwrap_or(0)),
                    code,
                    PySourceType::Python,
                ))
            })
            .collect();
        let pairs: Vec<(&str, &FileIr)> = files.iter().map(|(p, _)| *p).zip(&irs).collect();
        let resolver = ModuleResolver::new(&pairs);
        let from = files.iter().position(|(p, _)| *p == from)?;
        let (file, span) = resolver.resolve(from, qualified)?;
        let name = irs[file]
            .functions
            .iter()
            .find(|f| f.span.start <= span.start && span.end <= f.span.end && f.parent.is_some())?
            .name
            .clone();
        Some((files[file].0.to_owned(), name))
    }

    const F: &str = "def f(x):\n    return x\n";

    #[allow(clippy::unnecessary_wraps)] // mirrors the resolver's `Option` answer
    fn hit(path: &str, name: &str) -> Option<(String, String)> {
        Some((path.to_owned(), name.to_owned()))
    }

    #[test]
    fn plain_import_and_from_import_of_a_sibling() {
        let files = [("app/main.py", ""), ("app/util.py", F)];
        assert_eq!(
            resolve(&files, "app/main.py", "util.f"),
            hit("app/util.py", "f")
        );
        assert_eq!(resolve(&files, "app/main.py", "util.g"), None);
        assert_eq!(resolve(&files, "app/main.py", "other.f"), None);
    }

    #[test]
    fn dotted_import_through_a_namespace_package() {
        let files = [("src/main.py", ""), ("src/pkg/sub/mod.py", F)];
        assert_eq!(
            resolve(&files, "src/main.py", "pkg.sub.mod.f"),
            hit("src/pkg/sub/mod.py", "f")
        );
        // A module is not a function.
        assert_eq!(resolve(&files, "src/main.py", "pkg.sub.mod"), None);
    }

    #[test]
    fn relative_imports_within_a_package() {
        let files = [
            ("p/__init__.py", ""),
            ("p/a.py", ""),
            ("p/b.py", F),
            ("p/q/__init__.py", ""),
            ("p/q/c.py", ""),
        ];
        // `from . import b` then `b.f()` is `.b.f`, like `from .b import f`.
        assert_eq!(resolve(&files, "p/a.py", ".b.f"), hit("p/b.py", "f"));
        assert_eq!(resolve(&files, "p/q/c.py", "..b.f"), hit("p/b.py", "f"));
        assert_eq!(resolve(&files, "p/q/c.py", ".b.f"), None);
    }

    #[test]
    fn relative_import_beyond_the_top_level_is_unresolved() {
        let files = [("p/__init__.py", ""), ("p/a.py", ""), ("top.py", F)];
        assert_eq!(resolve(&files, "p/a.py", "..top.f"), None);
        assert_eq!(resolve(&files, "p/a.py", "...top.f"), None);
        // A script outside any package cannot climb out of the scanned tree either.
        assert_eq!(resolve(&[("s.py", ""), ("t.py", F)], "s.py", "..t.f"), None);
    }

    #[test]
    fn package_re_export_through_init() {
        let files = [
            ("app.py", ""),
            ("lib/__init__.py", "from .impl import f\n"),
            ("lib/impl.py", F),
        ];
        assert_eq!(resolve(&files, "app.py", "lib.f"), hit("lib/impl.py", "f"));
    }

    #[test]
    fn re_export_alias_and_cycle() {
        let files = [
            ("app.py", ""),
            ("a.py", "from b import g as f\n"),
            ("b.py", "def g(x):\n    return x\n"),
            ("c.py", "from d import h\n"),
            ("d.py", "from c import h\n"),
        ];
        assert_eq!(resolve(&files, "app.py", "a.f"), hit("b.py", "g"));
        // An import cycle gives up instead of looping.
        assert_eq!(resolve(&files, "app.py", "c.h"), None);
    }

    #[test]
    fn a_local_def_shadows_an_import_and_a_rebinding_hides_the_def() {
        let files = [
            ("app.py", ""),
            ("m.py", "from n import f\ndef f(x):\n    return x\n"),
            ("n.py", "def f(x):\n    return 1\n"),
            ("k.py", "def f(x):\n    return x\nf = 3\n"),
        ];
        assert_eq!(resolve(&files, "app.py", "m.f"), hit("m.py", "f"));
        assert_eq!(resolve(&files, "app.py", "k.f"), None);
    }

    #[test]
    fn same_name_in_two_modules_goes_to_the_importing_files_own() {
        let files = [
            ("one/main.py", ""),
            ("one/util.py", F),
            ("two/main.py", ""),
            ("two/util.py", F),
        ];
        assert_eq!(
            resolve(&files, "one/main.py", "util.f"),
            hit("one/util.py", "f")
        );
        assert_eq!(
            resolve(&files, "two/main.py", "util.f"),
            hit("two/util.py", "f")
        );
    }
}
