//! [`TypeOracle`] backed by Astral's ty (ruff tag 0.17.6).
//!
//! Every ty call lives in this file: ty has no stable API and breaks on most tag bumps, so a bump
//! touches only here. The engine never sees a ty type; it gets qualified names as strings.

use agentcanary_python::types::TypeOracle;
use ruff_db::files::system_path_to_file;
use ruff_db::parsed::parsed_module;
use ruff_db::system::{OsSystem, SystemPath, SystemPathBuf};
use ruff_python_ast::find_node::covering_node;
use ruff_python_ast::{self as ast, Stmt};
use ruff_text_size::{Ranged, TextRange, TextSize};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use ty_project::metadata::options::{AnalysisOptions, EnvironmentOptions, Options};
use ty_project::metadata::value::RelativePathBuf;
use ty_project::{ProjectDatabase, ProjectMetadata};
use ty_python_core::ProgramFile;
use ty_python_semantic::{
    Db as _, HasType, ReturnTypeInference, SemanticModel, type_hierarchy_prepare,
};

/// Bases deeper than this are not followed (a guard against pathological hierarchies).
const MAX_BASES: usize = 32;

/// A ty project database over one scan root. Queries run on clones of the database (one per
/// concurrent caller), which share ty's memoized results.
pub struct TyOracle {
    root: PathBuf,
    pool: Mutex<Vec<ProjectDatabase>>,
    // The master is not `Sync` (salsa's per-handle state): clones are taken under the lock.
    master: Mutex<ProjectDatabase>,
}

impl std::fmt::Debug for TyOracle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TyOracle")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl TyOracle {
    /// Opens ty over `root`. `python` is a virtual environment directory or interpreter path whose
    /// site-packages are read (never executed); without it only the bundled typeshed resolves,
    /// plus whatever environment ty itself finds (`VIRTUAL_ENV`, conda, `python3` on `PATH`).
    ///
    /// # Errors
    /// ty rejects the project or the environment.
    pub fn open(root: &Path, python: Option<&Path>) -> Result<TyOracle, String> {
        let root = std::path::absolute(root).map_err(|e| e.to_string())?;
        let sys_root = SystemPathBuf::from_path_buf(root.clone())
            .map_err(|p| format!("non UTF-8 path {}", p.display()))?;
        let system = OsSystem::new(&sys_root);
        // `new`, not `discover`: no parent pyproject, user config or uv call changes the result.
        let mut metadata =
            ProjectMetadata::new("agentcanary-scan", sys_root).with_uv_workspace_discovery(false);
        let python = python
            .and_then(|p| p.to_str())
            .map(|p| RelativePathBuf::cli(SystemPath::new(p)));
        metadata.set_override_options(Options {
            environment: Some(EnvironmentOptions {
                python,
                ..EnvironmentOptions::default()
            }),
            // Unannotated functions return `Unknown` otherwise (ty's default is `never`).
            analysis: Some(AnalysisOptions {
                return_type_inference: Some(ReturnTypeInference::Always),
                ..AnalysisOptions::default()
            }),
            ..Options::default()
        });
        let master = ProjectDatabase::fallible(metadata, system).map_err(|e| format!("{e:#}"))?;
        Ok(TyOracle {
            root,
            pool: Mutex::new(Vec::new()),
            master: Mutex::new(master),
        })
    }

    /// Runs `f` on a database clone of its own, returned to the pool afterwards.
    fn with_db<R>(&self, f: impl FnOnce(&ProjectDatabase) -> R) -> R {
        let pooled = self
            .pool
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        let db = pooled.unwrap_or_else(|| {
            self.master
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone()
        });
        let out = f(&db);
        self.pool
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(db);
        out
    }

    fn program_file<'db>(&self, db: &'db ProjectDatabase, path: &str) -> Option<ProgramFile<'db>> {
        let joined = self.root.join(path);
        let full = if joined.exists() {
            joined
        } else {
            std::path::absolute(path).ok()?
        };
        let file = system_path_to_file(db, SystemPath::from_std_path(&full)?).ok()?;
        Some(db.program_file(file))
    }
}

impl TypeOracle for TyOracle {
    fn receiver_types(&self, path: &str, start: usize, end: usize) -> Vec<String> {
        self.with_db(|db| {
            let Some(pf) = self.program_file(db, path) else {
                return Vec::new();
            };
            let (Ok(start), Ok(end)) = (u32::try_from(start), u32::try_from(end)) else {
                return Vec::new();
            };
            let parsed = parsed_module(db, pf.python_file(db)).load(db);
            let model = SemanticModel::new(db, pf);
            let range = TextRange::new(TextSize::new(start), TextSize::new(end));
            let Some(ty) = covering_node(parsed.syntax().into(), range)
                .find_first(ruff_python_ast::AnyNodeRef::is_expression)
                .ok()
                .and_then(|n| n.node().as_expr_ref())
                .and_then(|e| e.inferred_type(&model))
            else {
                return Vec::new();
            };
            let env = model.program_environment();
            let Some(class) = type_hierarchy_prepare(db, &env, ty) else {
                return Vec::new();
            };
            // Breadth-first over the bases: the class itself first, `object` never.
            let mut out = Vec::new();
            let mut queue = vec![(
                class.file.file(db),
                class.name.to_string(),
                class.selection_range,
            )];
            let mut i = 0;
            while i < queue.len() && out.len() < MAX_BASES {
                let (file, name, selection) = queue[i].clone();
                i += 1;
                let program = db.program_file(file);
                let Some(module) = module_name(db, program) else {
                    continue;
                };
                let qualified = format!("{module}.{name}");
                if qualified == "builtins.object" || out.contains(&qualified) {
                    continue;
                }
                out.push(qualified);
                for base in ty_ide::type_hierarchy_supertypes(db, program, selection.start()) {
                    queue.push((base.file, base.name.to_string(), base.selection_range));
                }
            }
            out
        })
    }

    fn call_targets(&self, path: &str, offset: usize) -> Vec<String> {
        self.with_db(|db| {
            let Some(pf) = self.program_file(db, path) else {
                return Vec::new();
            };
            let Ok(offset) = u32::try_from(offset) else {
                return Vec::new();
            };
            let Some(targets) = ty_ide::goto_definition(db, pf, TextSize::new(offset)) else {
                return Vec::new();
            };
            let mut out = Vec::new();
            for target in targets.value {
                let program = db.program_file(target.file());
                let Some(module) = module_name(db, program) else {
                    continue;
                };
                let parsed = parsed_module(db, program.python_file(db)).load(db);
                let body: Vec<&Stmt> = parsed.suite().iter().collect();
                let qualname = qualname_at(&body, target.focus_range());
                let name = format!("{module}.{}", qualname.join("."));
                if !qualname.is_empty() && !out.contains(&name) {
                    out.push(name);
                }
            }
            out
        })
    }
}

/// The module a file is imported as (`sqlite3`, `openai._client`), through ty's search paths.
fn module_name(db: &ProjectDatabase, file: ProgramFile<'_>) -> Option<String> {
    ty_module_resolver::file_to_module(db, file.resolver_file(db))
        .map(|module| module.name(db).to_string())
}

/// Class and function names enclosing `focus` (the definition name), outermost first.
fn qualname_at(body: &[&Stmt], focus: TextRange) -> Vec<String> {
    let Some(stmt) = body.iter().find(|s| s.range().contains_range(focus)) else {
        return Vec::new();
    };
    let (name, inner) = match stmt {
        Stmt::ClassDef(ast::StmtClassDef { name, body, .. })
        | Stmt::FunctionDef(ast::StmtFunctionDef { name, body, .. }) => (name, body),
        // Definitions under `if TYPE_CHECKING:`/`try:` keep their enclosing scope's qualname.
        Stmt::If(s) => {
            let nested: Vec<&Stmt> = s
                .body
                .iter()
                .chain(s.elif_else_clauses.iter().flat_map(|c| &c.body))
                .collect();
            return qualname_at(&nested, focus);
        }
        Stmt::Try(s) => {
            let nested: Vec<&Stmt> = s.body.iter().chain(&s.orelse).collect();
            return qualname_at(&nested, focus);
        }
        _ => return Vec::new(),
    };
    if name.range() == focus {
        return vec![name.to_string()];
    }
    let inner: Vec<&Stmt> = inner.iter().collect();
    let mut rest = qualname_at(&inner, focus);
    if !rest.is_empty() {
        rest.insert(0, name.to_string());
    }
    rest
}
