//! AGL417: Agent creates sub-agents from model-chosen values without limits or approval.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag417SubagentCreation;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL417"),
    name: Cow::Borrowed(
        "Agent creates sub-agents from model-chosen values without limits or approval",
    ),
    category: Category::Capability,
    severity: Severity::High,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&[
        "openai-agents",
        "pydantic-ai",
        "langchain",
        "crewai",
        "autogen",
    ]),
    description: Cow::Borrowed(
        "An agent is constructed from values the model chose (its instructions, name, tools or model), inside a tool that has no approval or inside an unbounded loop.",
    ),
    rationale: Cow::Borrowed(
        "A model that can define new agents can fan out cost, widen its own tool access and launder instructions through a child that has no guardrails. Each child is a new place for injected text to take effect.",
    ),
    remediation: Cow::Borrowed(
        "Create child agents from a fixed set of templates, cap how many can exist, give them fewer tools than the parent, or put a human approval in front of the creating tool.",
    ),
    limitations: Cow::Borrowed(
        "Preview. Constructors of OpenAI Agents, Pydantic AI, LangChain, CrewAI and AutoGen agents are recognized; creation through a factory function, a depth or count limit enforced elsewhere, and children built from fixed values are not judged. Only arguments the engine tracks to the model are considered.",
    ),
};

impl Rule for Ag417SubagentCreation {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "agent.model-defined-subagent",
            Severity::High,
            Confidence::Medium,
            out,
        );
    }
}
