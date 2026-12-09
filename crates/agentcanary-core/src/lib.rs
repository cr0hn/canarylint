//! `agentcanary` core: source-neutral IR, diagnostics and rule contracts.
//!
//! This crate knows nothing about Python syntax or any specific framework.
//! Language frontends and framework adapters produce facts of the types
//! defined here; rules consume them and produce findings.

pub mod diagnostic;
pub mod fingerprint;
pub mod graph;
pub mod ir;
mod labels;
pub mod model;
mod proofs;
pub mod rule;
pub mod spec;
pub mod versions;

pub use diagnostic::{
    Category, Confidence, Diagnostic, Evidence, EvidenceKind, Lifecycle, Severity,
};
pub use model::*;
pub use rule::{Rule, RuleContext, RuleMetadata, Violation};
