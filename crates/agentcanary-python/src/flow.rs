//! Classification of resolved call targets and secret reads.

use agentcanary_core::ir::Sink;
use agentcanary_core::spec;

/// Classifies a resolved call target by its exact qualified name, from the
/// embedded spec (`spec/python.yaml`).
#[must_use]
pub fn sink_of(qualname: &str) -> Option<Sink> {
    spec::python().sink_of(qualname)
}

/// Classifies a call on a resolved, recognized base object by its method
/// name. The base's qualified name names the library object, so the method
/// name alone pins the operation.
#[must_use]
pub(crate) fn sink_of_method(method: &str) -> Option<Sink> {
    spec::python().sink_of_method(method)
}

/// Top-level modules of database drivers and query libraries. A method named `execute` is SQL
/// only on an object that came from one of these (a connection, cursor, engine or session); the
/// same name on a task runner or a command object is not.
const DB_LIBRARIES: &[&str] = &[
    "sqlite3",
    "psycopg",
    "psycopg2",
    "psycopg_pool",
    "pymysql",
    "MySQLdb",
    "mysql",
    "mariadb",
    "asyncpg",
    "aiosqlite",
    "aiomysql",
    "aiopg",
    "pg8000",
    "duckdb",
    "sqlalchemy",
    "sqlmodel",
    "databases",
    "pyodbc",
    "pymssql",
    "cx_Oracle",
    "oracledb",
    "snowflake",
    "clickhouse_driver",
    "clickhouse_connect",
    "psycopg2cffi",
    "records",
    "peewee",
    "django",
];

/// True when `qualified` names an object of a known database library.
#[must_use]
pub(crate) fn is_db_library(qualified: &str) -> bool {
    let root = qualified.split('.').next().unwrap_or(qualified);
    DB_LIBRARIES.contains(&root)
}

/// True when `root` is a top-level module the spec knows (sinks, typed constructors, adapters).
fn is_spec_library(root: &str) -> bool {
    static ROOTS: std::sync::OnceLock<std::collections::HashSet<String>> =
        std::sync::OnceLock::new();
    ROOTS
        .get_or_init(|| {
            let spec = spec::python();
            spec.sinks
                .iter()
                .flat_map(|s| &s.call)
                .chain(spec.types.iter().flat_map(|t| &t.ctor))
                .chain(spec.adapter_paths.values().flatten())
                .filter_map(|name| name.split_once('.').map(|(root, _)| root.to_owned()))
                .collect()
        })
        .contains(root)
}

/// [`sink_of_method`] for a call on an object named by `base`: only an opened file or an object
/// of a library the spec knows counts (a builtin container's `remove`, `typing.Set` or a project
/// module's `cache.put` is not `os.remove` or `requests.put`), and a SQL method name needs a
/// database library.
#[must_use]
pub(crate) fn sink_of_method_on(method: &str, base: &str) -> Option<Sink> {
    let root = base.split('.').next().unwrap_or(base);
    sink_of_method(method)
        .filter(|kind| *kind != Sink::Sql || is_db_library(base))
        .filter(|_| base == "open" || is_db_library(base) || is_spec_library(root))
}

/// Classifies a method call whose callee did not resolve to a known
/// object: conservative, matching only when the method name belongs to
/// exactly one sink kind across the whole method table.
#[must_use]
pub(crate) fn sink_of_unambiguous_method(method: &str) -> Option<Sink> {
    spec::python().sink_of_unambiguous_method(method)
}

/// Maximum expressions examined in one analysis. Past this budget the
/// analysis reports [`Origin::Unknown`] instead of running unbounded time.
pub const NODE_BUDGET: usize = 4096;

/// Maximum expression nesting depth for one analysis. Past this depth the
/// analysis reports [`Origin::Unknown`] instead of overflowing the stack.
pub const MAX_DEPTH: usize = 64;

/// Qualified suffixes of environment accessors and secret stores whose
/// result is a [`Origin::Secret`]. Longer entries win because the slice is
/// scanned with suffix-segment matching in order.
const SECRET_SOURCE_TABLE: &[&str] = &[
    "os.environ",
    "os.environ.get",
    "os.getenv",
    "keyring.get_password",
    "vaultclient.read",
];

/// True when a resolved qualified name reads the environment or a
/// recognized secret store.
#[must_use]
pub(crate) fn is_secret_read(qualname: &str) -> bool {
    qualname == "os.environ" || is_table_suffix_match(SECRET_SOURCE_TABLE, qualname)
}

/// True when `qualname` ends with one of `entries` aligned on a dot
/// segment boundary; the last matching entry wins.
#[must_use]
fn is_table_suffix_match(entries: &[&str], qualname: &str) -> bool {
    entries.iter().any(|entry| {
        let entry_len = entry.len();
        if qualname.len() < entry_len || !qualname.ends_with(entry) {
            return false;
        }
        match qualname.len() - entry_len {
            0 => true,
            boundary => qualname.as_bytes().get(boundary) == Some(&b'.'),
        }
    })
}

/// Programs that run their other arguments as code: a fixed `["bash", "-c", out]` is
/// still model-controlled execution.
const INTERPRETERS: [&str; 12] = [
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "cmd",
    "cmd.exe",
    "powershell",
    "pwsh",
    "python",
    "python3",
    "node",
];

/// True when `text` is a list or tuple literal whose first element is a plain string
/// literal naming a fixed program (`["ls", out]`) that does not interpret its arguments as
/// code. shortcut: only the first element's syntax is checked, not its origin; upgrade with
/// per-element origins in the graph engine.
#[must_use]
pub fn argv_head_is_literal(text: &str) -> bool {
    argv_literal_program(text).is_some_and(|name| !is_interpreter(&name))
}

/// True when the argv is a list or tuple display whose first element is a literal
/// interpreter (`["python", "-c", code]`): the program is proven to run its arguments as code.
#[must_use]
pub fn argv_head_is_interpreter(text: &str) -> bool {
    argv_literal_program(text).is_some_and(|name| is_interpreter(&name))
}

fn is_interpreter(name: &str) -> bool {
    INTERPRETERS.contains(&name.to_ascii_lowercase().as_str())
}

/// The program name of a list or tuple display whose first element is a string literal.
fn argv_literal_program(text: &str) -> Option<String> {
    let text = text.trim();
    let inner = text.strip_prefix('[').or_else(|| text.strip_prefix('('))?;
    let inner = inner.trim_start();
    // `sys.executable` is the running Python interpreter (stdlib `sys` docs).
    if let Some(rest) = inner.strip_prefix("sys.executable")
        && rest.trim_start().starts_with([',', ']', ')'])
    {
        return Some("python".to_owned());
    }
    let inner = inner.trim_start_matches(['r', 'R', 'b', 'B', 'u', 'U']);
    let quote = inner.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let program = inner[1..].split(quote).next().unwrap_or("");
    Some(
        program
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(program)
            .to_owned(),
    )
}
