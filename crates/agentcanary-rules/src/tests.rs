//! Cross-rule tests: ID format, uniqueness, metadata coverage.

use crate::all_rules;
use agentcanary_core::diagnostic::Category;

#[test]
fn rule_ids_are_unique_and_formatted() {
    let rules = all_rules();
    assert!(
        rules.len() >= 20,
        "expected at least 20 rules, got {}",
        rules.len()
    );
    let mut ids: Vec<&str> = rules
        .iter()
        .map(|rule| rule.metadata().id.as_ref())
        .collect();
    let total = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), total, "duplicate rule IDs in all_rules()");
    for id in &ids {
        assert_eq!(id.len(), 6, "rule ID {id} must be 6 characters");
        let bytes = id.as_bytes();
        assert_eq!(&bytes[..3], b"AGL", "rule ID {id} must start with AGL");
        let prefix = bytes[3];
        assert!(
            (b'1'..=b'6').contains(&prefix),
            "rule ID {id} category digit must be 1-6"
        );
        let unit = id.as_bytes()[4] as char;
        assert!(
            unit.is_ascii_digit(),
            "rule ID {id} must match AGL[1-6]0[0-9], found unit digit {unit:?}"
        );
        let index = id.as_bytes()[5] as char;
        assert!(
            index.is_ascii_digit(),
            "rule ID {id} must match AGL[1-6]0[0-9], found index digit {index:?}"
        );
    }
}

#[test]
fn rule_categories_match_id_prefixes() {
    for rule in all_rules() {
        let metadata = rule.metadata();
        assert_eq!(
            Category::from_rule_id(&metadata.id),
            Some(metadata.category),
            "rule {} category does not match its ID prefix",
            metadata.id
        );
    }
}

#[test]
fn every_rule_declares_documentation() {
    for rule in all_rules() {
        let metadata = rule.metadata();
        assert!(
            !metadata.description.is_empty(),
            "{} missing description",
            metadata.id
        );
        assert!(
            !metadata.rationale.is_empty(),
            "{} missing rationale",
            metadata.id
        );
        assert!(
            !metadata.remediation.is_empty(),
            "{} missing remediation",
            metadata.id
        );
        assert!(
            !metadata.limitations.is_empty(),
            "{} missing limitations",
            metadata.id
        );
        assert!(
            !metadata.frameworks.is_empty(),
            "{} missing frameworks",
            metadata.id
        );
    }
}

// ---------------------------------------------------------------------------
// Per-rule fixtures
// ---------------------------------------------------------------------------

mod per_rule {
    use crate::testutil::{self as t, SOURCE};
    use agentcanary_core::diagnostic::{Confidence, Lifecycle, Severity};
    use agentcanary_core::ir::{
        Approval, Fact, FlowKind, FunctionRef, LoopBound, McpServer, Origin, Sink, ToolParam,
    };
    use agentcanary_core::model::Span;
    use agentcanary_core::rule::Rule;

    /// Asserts a rule produces exactly one finding with the expected severity
    /// and confidence (its metadata defaults, unless overridden).
    fn assert_one(
        rule: &dyn Rule,
        model: &agentcanary_core::ir::Model,
        severity: Severity,
        confidence: Confidence,
    ) {
        let out = t::run(rule, model);
        assert_eq!(
            out.len(),
            1,
            "{} must report exactly one finding, got {:?}",
            rule.metadata().id,
            out
        );
        assert_eq!(
            out[0].severity,
            Some(severity),
            "{} severity mismatch",
            rule.metadata().id
        );
        assert_eq!(
            out[0].confidence,
            Some(confidence),
            "{} confidence mismatch",
            rule.metadata().id
        );
    }

    fn assert_none(rule: &dyn Rule, model: &agentcanary_core::ir::Model) {
        let out = t::run(rule, model);
        assert!(
            out.is_empty(),
            "{} must not report: {:?}",
            rule.metadata().id,
            out
        );
    }

    /// Positive, negative and metadata-consistency test for one rule.
    macro_rules! rule_cases {
        ($mod_name:ident, $rule_type:expr, $severity:expr, $confidence:expr, $lifecycle:expr,
         positive: $positive:expr, negative: $negative:expr $(,)?
        ) => {
            #[allow(non_snake_case)]
            mod $mod_name {
                use super::*;

                fn rule() -> Box<dyn Rule> {
                    Box::new($rule_type)
                }

                #[test]
                fn positive() {
                    let model = $positive();
                    assert_one(rule().as_ref(), &model, $severity, $confidence);
                }

                #[test]
                fn negative() {
                    let model = $negative();
                    assert_none(rule().as_ref(), &model);
                }

                #[test]
                fn metadata_severity_and_confidence() {
                    let rule = rule();
                    let metadata = rule.metadata();
                    assert_eq!(metadata.severity, $severity);
                    assert_eq!(metadata.confidence, $confidence);
                    assert_eq!(metadata.lifecycle, $lifecycle);
                }
            }
        };
    }

    use crate::agl107_code_executing_component::Ag107CodeExecutingComponent;
    use crate::agl201_hardcoded_credential::Ag201HardcodedCredential;
    use crate::agl202_secret_model_request::Ag202SecretModelRequest;
    use crate::agl204_secret_tool_result::Ag204SecretToolResult;
    use crate::agl301_privileged_instruction::Ag301PrivilegedInstruction;
    use crate::agl303_tool_schema::Ag303ToolSchema;
    use crate::agl304_validation_discarded::Ag304ValidationDiscarded;
    use crate::agl305_fail_open::Ag305FailOpen;
    use crate::agl307_user_input_instruction::Ag307UserInputInstruction;
    use crate::agl308_model_chosen_dispatch::Ag308ModelChosenDispatch;
    use crate::agl401_destructive_approval::Ag401DestructiveApproval;
    use crate::agl402_policy_conflict::Ag402PolicyConflict;
    use crate::agl403_tls_verification::Ag403TlsVerification;
    use crate::agl404_mcp_executable::Ag404McpExecutable;
    use crate::agl405_permission_bypass::Ag405PermissionBypass;
    use crate::agl406_code_exec_host::Ag406CodeExecHost;
    use crate::agl407_code_exec_fallback::Ag407CodeExecFallback;
    use crate::agl408_file_tool_unconfined::Ag408FileToolUnconfined;
    use crate::agl409_nl2sql_dml::Ag409Nl2sqlDml;
    use crate::agl413_approval_unroutable::Ag413ApprovalUnroutable;
    use crate::agl414_unsafe_tool_option::Ag414UnsafeToolOption;
    use crate::agl425_guardrail_write::Ag425GuardrailWrite;
    use crate::agl501_limit_disabled::Ag501LimitDisabled;
    use crate::agl502_unbounded_retry::Ag502UnboundedRetry;
    use crate::agl503_missing_run_limit::Ag503MissingRunLimit;
    use crate::agl505_unbounded_by_default::Ag505UnboundedByDefault;
    use crate::agl604_safety_filter::Ag604SafetyFilter;
    use crate::agl608_memory_poisoning::Ag608MemoryPoisoning;

    // ----- 1xx: dangerous operations -------------------------------------

    fn empty() -> agentcanary_core::ir::Model {
        t::empty_model()
    }

    fn model_with_code_executing_component() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.facts = vec![Fact::CodeExecutingComponent {
            span: Span::new(10, 50),
            source: SOURCE,
            component: "PandasQueryEngine".to_owned(),
        }];
        model
    }

    rule_cases!(agl107, Ag107CodeExecutingComponent, Severity::High, Confidence::High, Lifecycle::Preview,
        positive: model_with_code_executing_component, negative: empty);

    // ----- 2xx: sensitive data --------------------------------------------

    fn model_with_credential() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.facts = vec![Fact::HardcodedCredential {
            span: Span::new(40, 60),
            source: SOURCE,
            parameter: "api_key".to_owned(),
        }];
        model
    }

    rule_cases!(agl201, Ag201HardcodedCredential, Severity::High, Confidence::High, Lifecycle::Stable,
        positive: model_with_credential, negative: empty);

    fn model_with_secret_to_model() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.flows = vec![t::flow(
            Origin::Secret,
            Sink::ModelRequest,
            FlowKind::Composed,
        )];
        model
    }

    #[test]
    fn agl202_reports_instruction_sink_once() {
        let mut model = t::empty_model();
        model.flows = vec![t::flow(Origin::Secret, Sink::Instruction, FlowKind::Direct)];
        let rule = Ag202SecretModelRequest;
        assert_one(&rule, &model, Severity::Critical, Confidence::High);
        // The same value reaching both sinks of one call is one finding.
        model.flows.push(t::flow(
            Origin::Secret,
            Sink::ModelRequest,
            FlowKind::Direct,
        ));
        assert_one(&rule, &model, Severity::Critical, Confidence::High);
    }

    rule_cases!(agl202, Ag202SecretModelRequest, Severity::Critical, Confidence::High, Lifecycle::Stable,
        positive: model_with_secret_to_model, negative: empty);

    fn model_with_secret_to_tool_return() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.flows = vec![t::flow(Origin::Secret, Sink::ToolReturn, FlowKind::Direct)];
        model
    }

    rule_cases!(agl204, Ag204SecretToolResult, Severity::High, Confidence::High, Lifecycle::Stable,
        positive: model_with_secret_to_tool_return, negative: empty);

    // ----- 3xx: trust boundaries ------------------------------------------

    fn model_with_instruction_flow() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.flows = vec![t::flow(
            Origin::ToolResult,
            Sink::Instruction,
            FlowKind::Composed,
        )];
        model
    }

    rule_cases!(agl301, Ag301PrivilegedInstruction, Severity::High, Confidence::High, Lifecycle::Stable,
        positive: model_with_instruction_flow, negative: empty);

    fn model_with_unconstrained_sensitive_tool() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.tools = vec![t::tool(
            vec![ToolParam {
                name: "path".to_owned(),
                annotation: None,
                schema_constrained: false,
            }],
            Some(FunctionRef {
                source: SOURCE,
                span: Span::new(250, 280),
                name: "run_query".to_owned(),
            }),
            None,
        )];
        model.flows = vec![agentcanary_core::ir::Flow::new(
            Origin::UserInput,
            FlowKind::FunctionArgument,
            Sink::Sql,
            Span::new(270, 280),
            Span::new(260, 265),
            SOURCE,
            Confidence::High,
            Some(FunctionRef {
                source: SOURCE,
                span: Span::new(250, 280),
                name: "run_query".to_owned(),
            }),
        )];
        model
    }

    fn model_with_constrained_sensitive_tool() -> agentcanary_core::ir::Model {
        let mut model = model_with_unconstrained_sensitive_tool();
        if let Some(tool) = model.tools.first_mut() {
            tool.params[0].schema_constrained = true;
        }
        model
    }

    rule_cases!(agl303, Ag303ToolSchema, Severity::High, Confidence::Medium, Lifecycle::Stable,
        positive: model_with_unconstrained_sensitive_tool, negative: model_with_constrained_sensitive_tool);

    fn model_with_discarded_validation() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.facts = vec![Fact::ValidationDiscarded {
            span: Span::new(70, 90),
            source: SOURCE,
            function: None,
        }];
        model
    }

    rule_cases!(agl304, Ag304ValidationDiscarded, Severity::High, Confidence::High, Lifecycle::Preview,
        positive: model_with_discarded_validation, negative: empty);

    fn model_with_fail_open() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.facts = vec![Fact::FailOpen {
            span: Span::new(70, 90),
            source: SOURCE,
            guarded_span: Span::new(95, 120),
            structural: true,
        }];
        model
    }

    rule_cases!(agl305, Ag305FailOpen, Severity::High, Confidence::High, Lifecycle::Preview,
        positive: model_with_fail_open, negative: empty);

    // ----- 4xx: capabilities and MCP --------------------------------------

    fn model_with_unapproved_destructive_tool() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        let mut tool = t::tool(Vec::new(), None, None);
        tool.destructive = true;
        model.tools = vec![tool];
        model
    }

    fn model_with_approved_destructive_tool() -> agentcanary_core::ir::Model {
        let mut model = model_with_unapproved_destructive_tool();
        if let Some(tool) = model.tools.first_mut() {
            tool.approval = Some(Approval {
                span: Span::new(210, 220),
                source: SOURCE,
                mechanism: "human-in-the-loop".to_owned(),
            });
        }
        model
    }

    rule_cases!(agl401, Ag401DestructiveApproval, Severity::High, Confidence::Medium, Lifecycle::Preview,
        positive: model_with_unapproved_destructive_tool, negative: model_with_approved_destructive_tool);

    fn model_with_unallowed_executable() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.policy.allowed_mcp_executables = vec!["uvx".to_owned()];
        let server = McpServer {
            span: Span::new(10, 40),
            source: SOURCE,
            framework: "mcp".to_owned(),
            transport: Some("stdio".to_owned()),
            executable: Some("npx".to_owned()),
            tls_verify_disabled: false,
        };
        model.mcp_servers = vec![server];
        model
    }

    fn model_with_allowed_executable() -> agentcanary_core::ir::Model {
        let mut model = model_with_unallowed_executable();
        if let Some(server) = model.mcp_servers.first_mut() {
            server.executable = Some("uvx".to_owned());
        }
        model
    }

    rule_cases!(agl402, Ag402PolicyConflict, Severity::High, Confidence::High, Lifecycle::Stable,
        positive: model_with_unallowed_executable, negative: model_with_allowed_executable);

    fn model_with_tls_disabled() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.facts = vec![Fact::TlsVerificationDisabled {
            span: Span::new(30, 55),
            source: SOURCE,
            client: "fastmcp.Client".to_owned(),
        }];
        model
    }

    rule_cases!(agl403, Ag403TlsVerification, Severity::High, Confidence::High, Lifecycle::Stable,
        positive: model_with_tls_disabled, negative: empty);

    fn model_with_stdio_executable_violation() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.policy.allowed_mcp_executables = vec!["uvx".to_owned()];
        model.mcp_servers = vec![McpServer {
            span: Span::new(10, 40),
            source: SOURCE,
            framework: "mcp".to_owned(),
            transport: Some("stdio".to_owned()),
            executable: Some("python".to_owned()),
            tls_verify_disabled: false,
        }];
        model
    }

    fn model_with_http_executable_violation() -> agentcanary_core::ir::Model {
        // A remote (non-stdio) server with an unallowed URL is AGL402's case,
        // not a local process launch: AGL404 stays silent.
        let mut model = model_with_stdio_executable_violation();
        if let Some(server) = model.mcp_servers.first_mut() {
            server.transport = Some("streamable-http".to_owned());
        }
        model
    }

    rule_cases!(agl404, Ag404McpExecutable, Severity::High, Confidence::High, Lifecycle::Stable,
        positive: model_with_stdio_executable_violation, negative: model_with_http_executable_violation);

    // ----- 5xx: operational limits -----------------------------------------

    fn model_with_disabled_limit() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.facts = vec![Fact::LimitDisabled {
            span: Span::new(120, 135),
            source: SOURCE,
            limit: "max_turns".to_owned(),
        }];
        model
    }

    rule_cases!(agl501, Ag501LimitDisabled, Severity::Medium, Confidence::High, Lifecycle::Stable,
        positive: model_with_disabled_limit, negative: empty);

    fn model_with_unbounded_invocation() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.model_invocations = vec![t::invocation(LoopBound::Unbounded, None)];
        model
    }

    fn model_with_bounded_invocation() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.model_invocations = vec![t::invocation(LoopBound::Bounded, Some(t::numeric_bound()))];
        model
    }

    rule_cases!(agl502, Ag502UnboundedRetry, Severity::Medium, Confidence::Low, Lifecycle::Preview,
        positive: model_with_unbounded_invocation, negative: model_with_bounded_invocation);

    fn model_missing_required_limit() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.policy.require_explicit_run_limit = true;
        model.model_invocations = vec![t::invocation(LoopBound::NotInLoop, None)];
        model
    }

    fn model_with_explicit_limit() -> agentcanary_core::ir::Model {
        let mut model = model_missing_required_limit();
        if let Some(invocation) = model.model_invocations.first_mut() {
            invocation.limit = Some(t::numeric_bound());
        }
        model
    }

    rule_cases!(agl503, Ag503MissingRunLimit, Severity::Medium, Confidence::High, Lifecycle::Stable,
        positive: model_missing_required_limit, negative: model_with_explicit_limit);

    fn model_with_unbounded_tool_runner() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        let mut invocation = t::invocation(LoopBound::NotInLoop, None);
        invocation.framework = "anthropic-tool-runner".to_owned();
        model.model_invocations = vec![invocation];
        model
    }

    fn model_with_bounded_tool_runner() -> agentcanary_core::ir::Model {
        let mut model = model_with_unbounded_tool_runner();
        model.model_invocations[0].limit = Some(t::numeric_bound());
        model
    }

    rule_cases!(agl505, Ag505UnboundedByDefault, Severity::Medium, Confidence::Medium, Lifecycle::Stable,
        positive: model_with_unbounded_tool_runner, negative: model_with_bounded_tool_runner);

    fn model_with_bypass_fact() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.facts = vec![Fact::PermissionChecksBypassed {
            span: Span::new(10, 50),
            source: SOURCE,
            mechanism: "permission_mode=bypassPermissions".to_owned(),
        }];
        model
    }

    rule_cases!(agl405, Ag405PermissionBypass, Severity::High, Confidence::High, Lifecycle::Preview,
        positive: model_with_bypass_fact, negative: empty);

    fn risk_model(check: &str) -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.facts = vec![Fact::FrameworkRisk {
            span: Span::new(10, 50),
            source: SOURCE,
            framework: "crewai".to_owned(),
            check: check.to_owned(),
            detail: "detail".to_owned(),
        }];
        model
    }

    fn model_with_unroutable_approval() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.facts = vec![Fact::ApprovalUnroutable {
            span: Span::new(10, 50),
            source: SOURCE,
            framework: "pydantic-ai".to_owned(),
        }];
        model
    }

    fn model_agl406() -> agentcanary_core::ir::Model {
        risk_model("crewai.code-exec-host")
    }

    fn model_agl406_other() -> agentcanary_core::ir::Model {
        risk_model("other")
    }

    rule_cases!(agl406, Ag406CodeExecHost, Severity::High, Confidence::High, Lifecycle::Preview,
        positive: model_agl406, negative: model_agl406_other);

    fn model_agl407() -> agentcanary_core::ir::Model {
        risk_model("crewai.code-exec-fallback")
    }

    fn model_agl407_other() -> agentcanary_core::ir::Model {
        risk_model("other")
    }

    rule_cases!(agl407, Ag407CodeExecFallback, Severity::Medium, Confidence::Medium, Lifecycle::Preview,
        positive: model_agl407, negative: model_agl407_other);

    fn model_agl408() -> agentcanary_core::ir::Model {
        risk_model("crewai.file-tool-unconfined")
    }

    fn model_agl408_other() -> agentcanary_core::ir::Model {
        risk_model("other")
    }

    rule_cases!(agl408, Ag408FileToolUnconfined, Severity::Medium, Confidence::Medium, Lifecycle::Preview,
        positive: model_agl408, negative: model_agl408_other);

    fn model_agl425() -> agentcanary_core::ir::Model {
        risk_model("app.guardrail-file-write")
    }

    fn model_agl425_other() -> agentcanary_core::ir::Model {
        risk_model("other")
    }

    rule_cases!(agl425, Ag425GuardrailWrite, Severity::High, Confidence::Medium, Lifecycle::Preview,
        positive: model_agl425, negative: model_agl425_other);

    fn model_agl604() -> agentcanary_core::ir::Model {
        risk_model("app.safety-filter-disabled")
    }

    fn model_agl604_other() -> agentcanary_core::ir::Model {
        risk_model("other")
    }

    rule_cases!(agl604, Ag604SafetyFilter, Severity::Medium, Confidence::High, Lifecycle::Preview,
        positive: model_agl604, negative: model_agl604_other);

    fn model_agl409() -> agentcanary_core::ir::Model {
        risk_model("crewai.nl2sql-dml")
    }

    fn model_agl409_other() -> agentcanary_core::ir::Model {
        risk_model("other")
    }

    rule_cases!(agl409, Ag409Nl2sqlDml, Severity::High, Confidence::High, Lifecycle::Preview,
        positive: model_agl409, negative: model_agl409_other);

    rule_cases!(agl413, Ag413ApprovalUnroutable, Severity::Medium, Confidence::Medium, Lifecycle::Preview,
        positive: model_with_unroutable_approval, negative: empty);

    fn model_with_http_input_instruction() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.flows = vec![t::flow(
            Origin::HttpInput,
            Sink::Instruction,
            FlowKind::Composed,
        )];
        model
    }

    /// A plain parameter, model output or HTTP input reaching the user turn is not AGL307.
    fn model_with_other_instruction_origins() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.flows = vec![
            t::flow(Origin::UserInput, Sink::Instruction, FlowKind::Composed),
            t::flow(Origin::ModelOutput, Sink::Instruction, FlowKind::Direct),
            t::flow(Origin::HttpInput, Sink::ModelRequest, FlowKind::Direct),
        ];
        model
    }

    fn model_with_model_chosen_dispatch() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.flows = vec![t::flow(
            Origin::ModelOutput,
            Sink::Dispatch,
            FlowKind::Direct,
        )];
        model
    }

    /// A prefixed name, a non-model origin or model output elsewhere is not AGL308.
    fn model_with_other_dispatch_flows() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.flows = vec![
            t::flow(Origin::ModelOutput, Sink::Dispatch, FlowKind::Composed),
            t::flow(Origin::UserInput, Sink::Dispatch, FlowKind::Direct),
            t::flow(Origin::ModelOutput, Sink::DynamicCode, FlowKind::Direct),
        ];
        model
    }

    rule_cases!(agl308, Ag308ModelChosenDispatch, Severity::High, Confidence::High, Lifecycle::Preview,
        positive: model_with_model_chosen_dispatch, negative: model_with_other_dispatch_flows);

    rule_cases!(agl307, Ag307UserInputInstruction, Severity::High, Confidence::High, Lifecycle::Preview,
        positive: model_with_http_input_instruction, negative: model_with_other_instruction_origins);

    fn model_with_external_memory_write() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.flows = vec![t::flow(
            Origin::ExternalContent,
            Sink::Persistence,
            FlowKind::Direct,
        )];
        model
    }

    /// Model output and user messages saved to memory are the normal use, not AGL608.
    fn model_with_conversation_memory_write() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.flows = vec![
            t::flow(Origin::ModelOutput, Sink::Persistence, FlowKind::Composed),
            t::flow(Origin::UserInput, Sink::Persistence, FlowKind::Direct),
            t::flow(
                Origin::ExternalContent,
                Sink::ModelRequest,
                FlowKind::Direct,
            ),
        ];
        model
    }

    rule_cases!(agl608, Ag608MemoryPoisoning, Severity::High, Confidence::High, Lifecycle::Preview,
        positive: model_with_external_memory_write, negative: model_with_conversation_memory_write);

    fn model_with_unsafe_option() -> agentcanary_core::ir::Model {
        let mut model = t::empty_model();
        model.facts = vec![Fact::UnsafeToolOption {
            span: Span::new(10, 50),
            source: SOURCE,
            framework: "pydantic-ai".to_owned(),
            option: "env=os.environ".to_owned(),
            effect: "the subprocess inherits the environment".to_owned(),
        }];
        model
    }

    rule_cases!(agl414, Ag414UnsafeToolOption, Severity::High, Confidence::Medium, Lifecycle::Preview,
        positive: model_with_unsafe_option, negative: empty);
}

/// Regression tests: one guardrail in a different file must not silence a
/// finding, and two matching flows must produce two findings.
mod integration_defects {
    use agentcanary_core::diagnostic::Confidence;
    use agentcanary_core::ir::{FlowKind, FunctionRef, Origin, Sink, ToolParam};
    use agentcanary_core::model::Span;

    use crate::testutil::{self as t, SOURCE};

    /// AGL303 never fires: the IR marks every `@mcp.tool` parameter
    /// schema-constrained but gives no fact distinguishing a real Pydantic
    /// schema from a bare `str` annotation, so no finding case can be hit.
    #[test]
    fn agl303_cannot_fire_because_schema_constrained_lacks_annotation_granularity() {
        // Mirror of tests/eval/cases/AGL303/schema_enforcement_finding.py in
        // IR terms: an MCP tool with annotated `str` parameters.
        let mut model = t::empty_model();
        model.tools = vec![t::tool(
            vec![
                ToolParam {
                    name: "path".to_owned(),
                    annotation: Some("str".to_owned()),
                    schema_constrained: true,
                },
                ToolParam {
                    name: "body".to_owned(),
                    annotation: Some("str".to_owned()),
                    schema_constrained: true,
                },
            ],
            Some(FunctionRef {
                source: SOURCE,
                span: Span::new(250, 280),
                name: "write_report".to_owned(),
            }),
            None,
        )];
        // Its implementation reaches a sensitive filesystem operation.
        model.flows = vec![agentcanary_core::ir::Flow::new(
            Origin::UserInput,
            FlowKind::FunctionArgument,
            Sink::Filesystem,
            Span::new(270, 280),
            Span::new(260, 265),
            SOURCE,
            Confidence::High,
            Some(FunctionRef {
                source: SOURCE,
                span: Span::new(250, 280),
                name: "write_report".to_owned(),
            }),
        )];
        let out = t::run(&crate::agl303_tool_schema::Ag303ToolSchema, &model);
        assert!(
            out.is_empty(),
            "AGL303 cannot fire while the adapter marks bare `str` \
             parameters schema_constrained: {out:?}"
        );
    }
}
