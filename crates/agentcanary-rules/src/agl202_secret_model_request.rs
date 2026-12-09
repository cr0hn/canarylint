//! AGL202 — Sensitive data in model requests.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::ir::{Origin, Sink};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::flow_rule;

pub(crate) struct Ag202SecretModelRequest;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL202"),
    name: Cow::Borrowed("Sensitive data in model requests"),
    category: Category::SensitiveData,
    severity: Severity::Critical,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Stable,
    frameworks: Cow::Borrowed(&[
        "openai",
        "anthropic",
        "openai-agents",
        "pydantic-ai",
        "langchain",
        "crewai",
        "mcp",
        "nvidia-nim",
        "nemo-guardrails",
        "nat",
    ]),
    description: Cow::Borrowed(
        "A value with a secret origin reaches a model request or an instruction field \
                  (system or developer prompt, agent instructions), so the secret is sent to \
                  the model provider.",
    ),
    rationale: Cow::Borrowed(
        "Model requests leave the trust boundary entirely: the provider, its logging \
                and any downstream retention receive the secret verbatim. A secret in \
                instructions is also extractable by prompt injection, which can make the \
                model repeat its own system prompt.",
    ),
    remediation: Cow::Borrowed(
        "Keep secrets in server-side configuration and reference them by handle or \
                  identifier in anything sent to a model.",
    ),
    limitations: Cow::Borrowed(
        "Only recognized secret sources produce the `Secret` origin: secret-shaped \
                  environment reads, secret-store reads and string literals with a \
                  model-provider key prefix (the AGL201 shape); an unknown value that merely \
                  looks sensitive produces no flow and no finding. Instruction sinks are \
                  reported only where an adapter emits them, from the origins of the value \
                  written at that call: a secret passed as an argument to a helper whose \
                  parameter reaches the instruction field is not followed back to the caller, \
                  in the same file or across files, because function summaries carry engine \
                  sinks only (not adapter-emitted instruction fields) and resolve same-file \
                  callees only. A value reaching both sinks in one call is reported once.",
    ),
};

impl Rule for Ag202SecretModelRequest {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let policy = flow_rule::FlowPolicy {
            strong_origins: &[Origin::Secret],
            weak_origins: &[],
            kinds: flow_rule::OPERAND_KINDS,
        };
        let start = out.len();
        let report = |sink, label, out: &mut Vec<Violation>| {
            flow_rule::report_flow(
                cx.model,
                out,
                &flow_rule::FlowTarget { sink, label },
                &policy,
                METADATA.severity,
            );
        };
        report(Sink::ModelRequest, "a model request", out);
        let mut instruction = Vec::new();
        report(Sink::Instruction, "an instruction field", &mut instruction);
        // One value reaching both sinks in the same call is one finding; the
        // model-request report wins.
        let site = |v: &Violation| (v.source, v.span, v.evidence.first().map(|e| e.span));
        let seen: Vec<_> = out[start..].iter().map(site).collect();
        out.extend(instruction.into_iter().filter(|v| !seen.contains(&site(v))));
    }
}
