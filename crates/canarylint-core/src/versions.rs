//! Installed versions of the scanned project's Python distributions, read from files only (no
//! Python, no network), and the gating of spec entries by `package:` / `versions:`.
//!
//! Precedence per package: venv `*.dist-info/METADATA`, then `uv.lock`, `poetry.lock`,
//! `pdm.lock`, `Pipfile.lock`, pinned `requirements*.txt`, last `pyproject.toml` specifiers.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use pep440_rs::{Operator, Version, VersionSpecifiers};

/// What is known of one package's version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Known {
    Exact(Version),
    /// A declared range (`pyproject.toml`); too loose to gate an entry, so it counts as unknown.
    Range(VersionSpecifiers),
}

impl std::fmt::Display for Known {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exact(version) => write!(f, "{version}"),
            Self::Range(range) => write!(f, "{range}"),
        }
    }
}

/// A detected package and where the answer came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detected {
    pub known: Known,
    pub origin: String,
}

/// Whether an entry applies, given the detected version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applies {
    Yes,
    No,
    /// Version not pinned: the entry applies (union of versions) and the finding says so.
    Unknown,
}

/// Detected versions by PEP 503 normalised name.
#[derive(Clone, Debug, Default)]
pub struct Versions {
    packages: BTreeMap<String, Detected>,
}

/// PEP 503 name normalisation.
#[must_use]
pub fn normalize(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.trim().chars() {
        if matches!(ch, '-' | '_' | '.') {
            dash = true;
        } else {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(ch.to_ascii_lowercase());
        }
    }
    out
}

impl Versions {
    /// Records `name` unless a higher-precedence source already did.
    pub fn record(&mut self, name: &str, known: Known, origin: &str) {
        self.packages
            .entry(normalize(name))
            .or_insert_with(|| Detected {
                known,
                origin: origin.to_owned(),
            });
    }

    #[must_use]
    pub fn get(&self, package: &str) -> Option<&Detected> {
        self.packages.get(&normalize(package))
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Detected)> {
        self.packages.iter()
    }

    /// Does an entry gated by `package` + `specifier` apply?
    #[must_use]
    pub fn applies(&self, package: &str, specifier: &VersionSpecifiers) -> Applies {
        match self.get(package).map(|d| &d.known) {
            Some(Known::Exact(version)) => {
                if specifier.contains(version) {
                    Applies::Yes
                } else {
                    Applies::No
                }
            }
            _ => Applies::Unknown,
        }
    }

    /// Reads every source under `root` (the scan root); `env` is the Python environment.
    #[must_use]
    pub fn detect(root: &Path, env: Option<&Path>) -> Self {
        let mut found = Self::default();
        if let Some(env) = env {
            found.read_site_packages(env);
        }
        for name in ["uv.lock", "poetry.lock", "pdm.lock"] {
            if let Ok(text) = fs::read_to_string(root.join(name)) {
                found.read_toml_lock(&text, name);
            }
        }
        if let Ok(text) = fs::read_to_string(root.join("Pipfile.lock")) {
            found.read_pipfile_lock(&text);
        }
        for path in requirements_files(root) {
            if let Ok(text) = fs::read_to_string(&path) {
                let origin = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned();
                found.read_requirements(&text, &origin);
            }
        }
        if let Ok(text) = fs::read_to_string(root.join("pyproject.toml")) {
            found.read_pyproject(&text);
        }
        found
    }

    /// `env` is a venv directory, or its interpreter (`<venv>/bin/python`).
    pub fn read_site_packages(&mut self, env: &Path) {
        let base = if env.is_file() {
            env.parent().and_then(Path::parent).unwrap_or(env)
        } else {
            env
        };
        let mut dirs = vec![base.join("Lib").join("site-packages")];
        if let Ok(lib) = fs::read_dir(base.join("lib")) {
            dirs.extend(lib.flatten().map(|e| e.path().join("site-packages")));
        }
        for dir in dirs {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let mut metas: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "dist-info"))
                .map(|p| p.join("METADATA"))
                .collect();
            metas.sort();
            for meta in metas {
                let Ok(text) = fs::read_to_string(&meta) else {
                    continue;
                };
                let header = |key: &str| {
                    text.lines()
                        .take_while(|l| !l.is_empty())
                        .find_map(|l| l.strip_prefix(key))
                        .map(|v| v.trim().to_owned())
                };
                if let (Some(name), Some(version)) = (header("Name:"), header("Version:"))
                    && let Ok(version) = Version::from_str(&version)
                {
                    self.record(&name, Known::Exact(version), "venv site-packages");
                }
            }
        }
    }

    /// `uv.lock`, `poetry.lock` and `pdm.lock` all list `[[package]]` with `name` and `version`.
    pub fn read_toml_lock(&mut self, text: &str, origin: &str) {
        let Ok(doc) = toml::from_str::<toml::Table>(text) else {
            return;
        };
        let Some(packages) = doc.get("package").and_then(toml::Value::as_array) else {
            return;
        };
        for package in packages {
            if let (Some(name), Some(version)) = (
                package.get("name").and_then(toml::Value::as_str),
                package.get("version").and_then(toml::Value::as_str),
            ) && let Ok(version) = Version::from_str(version)
            {
                self.record(name, Known::Exact(version), origin);
            }
        }
    }

    pub fn read_pipfile_lock(&mut self, text: &str) {
        let Ok(doc) = serde_json::from_str::<serde_json::Value>(text) else {
            return;
        };
        for section in ["default", "develop"] {
            let Some(map) = doc.get(section).and_then(serde_json::Value::as_object) else {
                continue;
            };
            for (name, entry) in map {
                let pinned = entry.get("version").and_then(serde_json::Value::as_str);
                if let Some(version) = pinned.and_then(|v| v.strip_prefix("=="))
                    && let Ok(version) = Version::from_str(version)
                {
                    self.record(name, Known::Exact(version), "Pipfile.lock");
                }
            }
        }
    }

    pub fn read_requirements(&mut self, text: &str, origin: &str) {
        for line in text.lines() {
            let line = line.split(" #").next().unwrap_or("").trim();
            if let Some((name, spec)) = split_requirement(line)
                && let Some(version) = exact_pin(&spec)
            {
                self.record(&name, Known::Exact(version), origin);
            }
        }
    }

    /// PEP 621 `dependencies`, `optional-dependencies` and PEP 735 `dependency-groups`.
    /// shortcut: `[tool.poetry.dependencies]` (caret syntax) is not read; `poetry.lock` is.
    pub fn read_pyproject(&mut self, text: &str) {
        let Ok(doc) = toml::from_str::<toml::Table>(text) else {
            return;
        };
        let project = doc.get("project");
        let mut groups: Vec<&toml::Value> = Vec::new();
        groups.extend(project.and_then(|p| p.get("dependencies")));
        for table in [
            project.and_then(|p| p.get("optional-dependencies")),
            doc.get("dependency-groups"),
        ] {
            groups.extend(
                table
                    .and_then(toml::Value::as_table)
                    .into_iter()
                    .flat_map(toml::map::Map::values),
            );
        }
        let lines = groups
            .into_iter()
            .filter_map(toml::Value::as_array)
            .flatten()
            .filter_map(toml::Value::as_str);
        for line in lines {
            let Some((name, spec)) = split_requirement(line) else {
                continue;
            };
            let known = exact_pin(&spec).map_or_else(
                || VersionSpecifiers::from_str(&spec).ok().map(Known::Range),
                |v| Some(Known::Exact(v)),
            );
            if let Some(known) = known {
                self.record(&name, known, "pyproject.toml");
            }
        }
    }
}

/// `requirements*.txt` in the scan root and any `*.txt` in `requirements/`.
fn requirements_files(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for dir in [root.to_path_buf(), root.join("requirements")] {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for path in entries.flatten().map(|e| e.path()) {
            let name = path
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().to_ascii_lowercase());
            let top = dir == root;
            if path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("txt"))
                && (!top || name.starts_with("requirements"))
                && path.is_file()
            {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

/// `name[extras] >=1,<2 ; marker` into the name and the specifier text.
fn split_requirement(line: &str) -> Option<(String, String)> {
    let line = line.split(';').next()?.split(" @ ").next()?.trim();
    if line.is_empty() || line.starts_with('-') || line.starts_with('#') {
        return None;
    }
    let end = line
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .unwrap_or(line.len());
    let name = &line[..end];
    if name.is_empty() {
        return None;
    }
    let mut rest = line[end..].trim_start();
    if rest.starts_with('[') {
        rest = rest[rest.find(']')? + 1..].trim_start();
    }
    let spec = rest.trim_matches(['(', ')']).trim();
    (!spec.is_empty()).then(|| (name.to_owned(), spec.to_owned()))
}

/// The version of a lone `==X` (no wildcard) specifier.
fn exact_pin(spec: &str) -> Option<Version> {
    let specs = VersionSpecifiers::from_str(spec).ok()?;
    let mut all = specs.iter();
    let one = all.next()?;
    (all.next().is_none() && matches!(one.operator(), Operator::Equal | Operator::ExactEqual))
        .then(|| one.version().clone())
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn exact(v: &Versions, name: &str) -> String {
        v.get(name).expect("detected").known.to_string()
    }

    #[test]
    fn names_are_pep503() {
        assert_eq!(normalize("Open_AI.Agents"), "open-ai-agents");
    }

    #[test]
    fn uv_lock() {
        let mut v = Versions::default();
        v.read_toml_lock(include_str!("../../../tests/versions/uv.lock"), "uv.lock");
        assert_eq!(exact(&v, "openai"), "0.28.1");
        assert_eq!(exact(&v, "OpenAI_Agents"), "0.8.0");
    }

    #[test]
    fn poetry_and_pdm_locks() {
        let mut v = Versions::default();
        v.read_toml_lock(
            include_str!("../../../tests/versions/poetry.lock"),
            "poetry.lock",
        );
        assert_eq!(exact(&v, "openai"), "1.40.0");
        let mut v = Versions::default();
        v.read_toml_lock(include_str!("../../../tests/versions/pdm.lock"), "pdm.lock");
        assert_eq!(exact(&v, "openai"), "1.50.2");
    }

    #[test]
    fn pipfile_lock() {
        let mut v = Versions::default();
        v.read_pipfile_lock(include_str!("../../../tests/versions/Pipfile.lock"));
        assert_eq!(exact(&v, "openai"), "0.27.0");
        assert_eq!(v.get("openai").expect("d").origin, "Pipfile.lock");
    }

    #[test]
    fn requirements_pins_only() {
        let mut v = Versions::default();
        v.read_requirements(
            include_str!("../../../tests/versions/requirements.txt"),
            "requirements.txt",
        );
        assert_eq!(exact(&v, "openai"), "1.5.0");
        assert_eq!(exact(&v, "mcp"), "1.2.0");
        assert!(v.get("anthropic").is_none());
    }

    #[test]
    fn pyproject_records_ranges_and_pins() {
        let mut v = Versions::default();
        v.read_pyproject(include_str!("../../../tests/versions/pyproject.toml"));
        assert_eq!(exact(&v, "openai"), ">=1.0, <2");
        assert_eq!(exact(&v, "mcp"), "1.2");
        assert!(matches!(
            v.get("anthropic").expect("d").known,
            Known::Range(_)
        ));
        assert!(v.get("pytest").is_some());
    }

    #[test]
    fn venv_dist_info() {
        let mut v = Versions::default();
        let env = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/versions/env");
        v.read_site_packages(&env);
        assert_eq!(exact(&v, "openai"), "0.28.1");
        assert_eq!(v.get("openai").expect("d").origin, "venv site-packages");
    }

    #[test]
    fn specifier_matching() {
        let mut v = Versions::default();
        v.record(
            "openai",
            Known::Exact(Version::from_str("0.28.1").expect("v")),
            "t",
        );
        v.record(
            "mcp",
            Known::Range(VersionSpecifiers::from_str(">=1").expect("s")),
            "t",
        );
        let old = VersionSpecifiers::from_str("<1.0").expect("s");
        let new = VersionSpecifiers::from_str(">=1.0").expect("s");
        assert_eq!(v.applies("OpenAI", &old), Applies::Yes);
        assert_eq!(v.applies("openai", &new), Applies::No);
        assert_eq!(v.applies("other", &new), Applies::Unknown);
        assert_eq!(v.applies("mcp", &new), Applies::Unknown);
    }

    #[test]
    fn precedence_venv_lock_requirements_pyproject() {
        let mut v = Versions::default();
        // The same order `detect` reads them in.
        v.record(
            "a",
            Known::Exact(Version::from_str("1").expect("v")),
            "venv site-packages",
        );
        v.read_toml_lock("[[package]]\nname = \"a\"\nversion = \"2\"\n", "uv.lock");
        v.read_toml_lock("[[package]]\nname = \"b\"\nversion = \"2\"\n", "uv.lock");
        v.read_requirements("b==3\nc==3\n", "requirements.txt");
        v.read_pyproject("[project]\ndependencies = [\"a>=0\", \"c>=0\", \"d>=0\"]\n");
        assert_eq!(exact(&v, "a"), "1");
        assert_eq!(exact(&v, "b"), "2");
        assert_eq!(exact(&v, "c"), "3");
        assert_eq!(exact(&v, "d"), ">=0");
    }
}
