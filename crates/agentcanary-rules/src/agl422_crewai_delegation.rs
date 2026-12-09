//! AGL422: `CrewAI` agent delegates to a co-worker whose tool has a powerful capability.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag422CrewaiDelegation;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL422"),
    name: Cow::Borrowed("CrewAI agent delegates to a co-worker with an unapproved powerful tool"),
    category: Category::Capability,
    severity: Severity::Medium,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["crewai"]),
    description: Cow::Borrowed(
        "A CrewAI `Agent` with delegation on (`allow_delegation=True`, or the argument left out \
         with crewai pinned below 0.60, where it defaulted to `True`) shares its file with a \
         co-worker agent whose tool runs commands, executes code, writes or deletes files, \
         installs packages or writes to a database with no human approval (the AGL418 \
         capability). Sources: crewai 0.55.2 `agents/agent_builder/base_agent.py` \
         (`allow_delegation: bool = Field(default=True)`), crewai 0.60.0 and 1.6.0 same file \
         (`default=False`), crewai 0.60.0 `crew.py` `_add_delegation_tools` (delegation targets \
         are every crew agent except the delegating one).",
    ),
    rationale: Cow::Borrowed(
        "Delegation gives the agent the `Delegate work to co-worker` and `Ask question to \
         co-worker` tools: whatever the delegating agent read (a web page, an email, a \
         document) becomes a task for the co-worker, which then uses its command, code or \
         write tool with no person in the loop. Splitting the work between agents does not \
         separate the privileges when any of them can hand work to the privileged one.",
    ),
    remediation: Cow::Borrowed(
        "Set `allow_delegation=False` on agents that do not need to delegate, or gate the \
         co-worker's tool with `tools_requiring_approval=[\"tool_name\"]`, or move the \
         powerful tool to a crew the delegating agent is not part of.",
    ),
    limitations: Cow::Borrowed(
        "The crew is approximated by the agents built in the same file (`Agent(...)` calls); \
         `Crew(agents=...)` membership, agents from YAML config only, a hierarchical manager \
         (`Process.hierarchical`) and agents built in other modules are not followed. The \
         co-worker's tools are the `tools=[...]` elements that name a tool function or class \
         defined in this file or in the module the element's import points at, judged by \
         AGL418. With no crewai version pin, a missing `allow_delegation` counts as off.",
    ),
};

impl Rule for Ag422CrewaiDelegation {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "crewai.delegation-to-capability",
            Severity::Medium,
            Confidence::Medium,
            out,
        );
    }
}
