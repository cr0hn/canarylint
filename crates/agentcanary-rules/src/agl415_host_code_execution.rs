//! AGL415 — Model-written code executes on the host with no sandbox.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::Fact;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag415HostCodeExecution;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL415"),
    name: Cow::Borrowed("Model-written code executes on the host with no sandbox"),
    category: Category::Capability,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["autogen"]),
    description: Cow::Borrowed(
        "An agent framework is configured to run the code blocks the model writes on the \
                  host or in the application process: AutoGen `use_docker=False`, \
                  `executor=\"commandline-local\"`, `LocalCommandLineCodeExecutor`, \
                  `JupyterCodeExecutor`, an AG2 1.x shell or code tool with no sandboxed \
                  environment, or (pyautogen below 0.2.8 only) a `code_execution_config` with \
                  no `use_docker`, which falls back to native execution.",
    ),
    rationale: Cow::Borrowed(
        "Whatever the model emits, including text injected through a tool result or a \
                web page, runs with the application's privileges. The command filters these \
                executors ship are not a security boundary.",
    ),
    remediation: Cow::Borrowed(
        "Use `DockerCommandLineCodeExecutor` (or `use_docker=True`), a remote sandbox such \
                  as Azure Container Apps sessions, or an AG2 1.x `DockerEnvironment`, and keep a \
                  human approval step for the generated code.",
    ),
    limitations: Cow::Borrowed(
        "Reported where the executor or option is written, not where the agent that uses it \
                  runs, so an executor that is built and never used still counts. Options read \
                  from variables, `AUTOGEN_USE_DOCKER` and defaults of an agent that sets no \
                  `code_execution_config` are not seen. The version-gated case needs a pinned \
                  pyautogen version.",
    ),
};

impl Rule for Ag415HostCodeExecution {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        for fact in &cx.model.facts {
            let Fact::HostCodeExecution {
                span,
                source,
                mechanism,
            } = fact
            else {
                continue;
            };
            out.push(Violation {
                source: *source,
                span: *span,
                message: format!(
                    "code written by the model is executed on the host without a \
                     sandbox (`{mechanism}`)"
                ),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Control,
                    source: *source,
                    span: *span,
                    message: format!("unsandboxed code execution configured here ({mechanism})"),
                }],
                severity: Some(Severity::High),
                confidence: Some(Confidence::High),
            });
        }
    }
}
