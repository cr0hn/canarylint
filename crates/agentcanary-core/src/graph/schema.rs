//! Names of the analysis graph: the only label, relationship and property
//! names the code uses. Names that start with `_` are internal: Cypher rules
//! may read them but get no stability promise. See
//! `docs/development/engine-architecture.md` section 1.

/// Node labels.
pub mod label {
    pub const FILE: &str = "File";
    pub const FUNCTION: &str = "Function";
    pub const CALL: &str = "Call";
    pub const ARG: &str = "Arg";
    pub const VALUE: &str = "Value";
    pub const SOURCE: &str = "Source";
    pub const SINK: &str = "Sink";
    pub const AGENT: &str = "Agent";
    pub const TOOL: &str = "Tool";
    pub const MODEL_INVOCATION: &str = "ModelInvocation";
    pub const MCP_SERVER: &str = "McpServer";
    pub const GUARDRAIL: &str = "Guardrail";
    pub const FLOW: &str = "Flow";
    pub const FACT: &str = "Fact";
}

/// Relationship types.
pub mod rel {
    pub const CONTAINS: &str = "CONTAINS";
    pub const CALLS: &str = "CALLS";
    pub const ARG_OF: &str = "ARG_OF";
    pub const PARAM_OF: &str = "PARAM_OF";
    pub const RESULT_OF: &str = "RESULT_OF";
    pub const FLOWS_TO: &str = "FLOWS_TO";
    pub const FLOW_SOURCE: &str = "FLOW_SOURCE";
    pub const FLOW_SINK: &str = "FLOW_SINK";
    pub const USES_TOOL: &str = "USES_TOOL";
    pub const HAS_GUARDRAIL: &str = "HAS_GUARDRAIL";
    pub const INVOKES: &str = "INVOKES";
    pub const IMPLEMENTED_BY: &str = "IMPLEMENTED_BY";
    /// Internal: control flow.
    pub const CFG: &str = "_CFG";
}

/// Property names.
pub mod prop {
    // Location, on every located node.
    pub const FILE: &str = "file";
    pub const LINE: &str = "line";
    pub const COL: &str = "col";
    pub const END_LINE: &str = "end_line";
    pub const END_COL: &str = "end_col";
    // Internal location.
    pub const SRC: &str = "_src";
    pub const START: &str = "_start";
    pub const END: &str = "_end";
    // Public.
    pub const PATH: &str = "path";
    pub const PARSE_OK: &str = "parse_ok";
    pub const NAME: &str = "name";
    pub const QUALNAME: &str = "qualname";
    pub const IS_MODULE: &str = "is_module";
    pub const IS_TOOL: &str = "is_tool";
    pub const COMPLETE: &str = "complete";
    pub const CALLEE: &str = "callee";
    pub const RESOLVED: &str = "resolved";
    pub const IN_LOOP: &str = "in_loop";
    pub const POS: &str = "pos";
    /// List of origin labels, e.g. `["model-output"]`; `'model-output' IN v.origins` works in Cypher.
    pub const ORIGINS: &str = "origins";
    pub const ORIGIN: &str = "origin";
    pub const KIND: &str = "kind";
    pub const ARG: &str = "arg";
    pub const SINK: &str = "sink";
    pub const CONFIDENCE: &str = "confidence";
    pub const FRAMEWORK: &str = "framework";
    pub const TRANSPORT: &str = "transport";
    pub const DESTRUCTIVE: &str = "destructive";
    /// First origin label of each argument of a `Call`, in argument order.
    pub const ARG_ORIGINS: &str = "arg_origins";
    // Internal.
    /// Insertion ordinal of a node, for stable ordering in queries.
    pub const ORD: &str = "_ord";
}
