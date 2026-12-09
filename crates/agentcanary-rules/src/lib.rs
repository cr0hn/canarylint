//! Static analysis rules over the `agentcanary` normalized IR.
//!
//! Every rule reads only [`agentcanary_core::ir::Model`]; no rule walks Python
//! syntax. Each rule declares one [`RuleMetadata`] constant, and
//! [`all_rules`] returns every rule in ID order.

use agentcanary_core::rule::Rule;

mod flow_rule;
mod framework_risk;
mod poisoning_markers;

mod agl107_code_executing_component;
mod agl201_hardcoded_credential;
mod agl202_secret_model_request;
mod agl204_secret_tool_result;
mod agl205_memory_isolation;
mod agl206_token_passthrough;
mod agl301_privileged_instruction;
mod agl303_tool_schema;
mod agl304_validation_discarded;
mod agl305_fail_open;
mod agl306_tool_poisoning;
mod agl307_user_input_instruction;
mod agl308_model_chosen_dispatch;
mod agl401_destructive_approval;
mod agl402_policy_conflict;
mod agl403_tls_verification;
mod agl404_mcp_executable;
mod agl405_permission_bypass;
mod agl406_code_exec_host;
mod agl407_code_exec_fallback;
mod agl408_file_tool_unconfined;
mod agl409_nl2sql_dml;
mod agl412_mcp_env_leak;
mod agl413_approval_unroutable;
mod agl414_unsafe_tool_option;
mod agl415_host_code_execution;
mod agl416_lethal_trifecta;
mod agl417_subagent_creation;
mod agl418_tool_capability_approval;
mod agl419_load_all_tools;
mod agl420_subagent_inherits_tools;
mod agl421_remote_code_unpinned;
mod agl422_crewai_delegation;
mod agl425_guardrail_write;
mod agl501_limit_disabled;
mod agl502_unbounded_retry;
mod agl503_missing_run_limit;
mod agl505_unbounded_by_default;
mod agl506_model_call_unbounded;
mod agl507_unbounded_history;
mod agl604_safety_filter;
mod agl605_remote_mcp_insecure;
mod agl606_a2a_card_no_security;
mod agl607_unpinned_remote_prompt;
mod agl608_memory_poisoning;
mod agl609_unauthenticated_agent_route;

#[cfg(test)]
mod testutil;

#[cfg(test)]
mod tests;

/// All rules shipped by this crate, in rule-ID order.
#[must_use]
pub fn all_rules() -> Vec<Box<dyn Rule>> {
    vec![
        Box::new(agl107_code_executing_component::Ag107CodeExecutingComponent),
        Box::new(agl201_hardcoded_credential::Ag201HardcodedCredential),
        Box::new(agl202_secret_model_request::Ag202SecretModelRequest),
        Box::new(agl204_secret_tool_result::Ag204SecretToolResult),
        Box::new(agl205_memory_isolation::Ag205MemoryIsolation),
        Box::new(agl206_token_passthrough::Ag206TokenPassthrough),
        Box::new(agl301_privileged_instruction::Ag301PrivilegedInstruction),
        Box::new(agl303_tool_schema::Ag303ToolSchema),
        Box::new(agl304_validation_discarded::Ag304ValidationDiscarded),
        Box::new(agl305_fail_open::Ag305FailOpen),
        Box::new(agl306_tool_poisoning::Ag306ToolPoisoning),
        Box::new(agl307_user_input_instruction::Ag307UserInputInstruction),
        Box::new(agl308_model_chosen_dispatch::Ag308ModelChosenDispatch),
        Box::new(agl401_destructive_approval::Ag401DestructiveApproval),
        Box::new(agl402_policy_conflict::Ag402PolicyConflict),
        Box::new(agl403_tls_verification::Ag403TlsVerification),
        Box::new(agl404_mcp_executable::Ag404McpExecutable),
        Box::new(agl405_permission_bypass::Ag405PermissionBypass),
        Box::new(agl406_code_exec_host::Ag406CodeExecHost),
        Box::new(agl407_code_exec_fallback::Ag407CodeExecFallback),
        Box::new(agl408_file_tool_unconfined::Ag408FileToolUnconfined),
        Box::new(agl409_nl2sql_dml::Ag409Nl2sqlDml),
        Box::new(agl412_mcp_env_leak::Ag412McpEnvLeak),
        Box::new(agl413_approval_unroutable::Ag413ApprovalUnroutable),
        Box::new(agl414_unsafe_tool_option::Ag414UnsafeToolOption),
        Box::new(agl415_host_code_execution::Ag415HostCodeExecution),
        Box::new(agl416_lethal_trifecta::Ag416LethalTrifecta),
        Box::new(agl417_subagent_creation::Ag417SubagentCreation),
        Box::new(agl418_tool_capability_approval::Ag418ToolCapabilityApproval),
        Box::new(agl419_load_all_tools::Ag419LoadAllTools),
        Box::new(agl420_subagent_inherits_tools::Ag420SubagentInheritsTools),
        Box::new(agl421_remote_code_unpinned::Ag421RemoteCodeUnpinned),
        Box::new(agl422_crewai_delegation::Ag422CrewaiDelegation),
        Box::new(agl425_guardrail_write::Ag425GuardrailWrite),
        Box::new(agl501_limit_disabled::Ag501LimitDisabled),
        Box::new(agl502_unbounded_retry::Ag502UnboundedRetry),
        Box::new(agl503_missing_run_limit::Ag503MissingRunLimit),
        Box::new(agl505_unbounded_by_default::Ag505UnboundedByDefault),
        Box::new(agl506_model_call_unbounded::Ag506ModelCallUnbounded),
        Box::new(agl507_unbounded_history::Ag507UnboundedHistory),
        Box::new(agl604_safety_filter::Ag604SafetyFilter),
        Box::new(agl605_remote_mcp_insecure::Ag605RemoteMcpInsecure),
        Box::new(agl606_a2a_card_no_security::Ag606A2aCardNoSecurity),
        Box::new(agl607_unpinned_remote_prompt::Ag607UnpinnedRemotePrompt),
        Box::new(agl608_memory_poisoning::Ag608MemoryPoisoning),
        Box::new(agl609_unauthenticated_agent_route::Ag609UnauthenticatedAgentRoute),
    ]
}
