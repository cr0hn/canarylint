//! `agentcanary` command line interface.
//!
//! Scans AI-agent Python code with the rules shipped by `agentcanary-rules`,
//! operating only on file text: the scanned project is never executed,
//! imported or installed, and no network call is made.

pub mod agent_config;
pub mod app;
pub mod cli;
pub mod custom_rules;
pub mod cypher_rules;
pub mod exit;
pub mod facts_graph;
pub mod position;
pub mod query_rules;
pub mod registry;
pub mod render;
pub mod rules_file;
pub mod scan;
pub mod suppress;
pub mod testing;

pub use cli::Command;
pub use exit::ExitCode;
pub use registry::RuleRegistry;
pub use render::OutputFormat;
pub use scan::{OperationalError, Report, ScanOptions};
