//! AGL608 — External content written to agent memory without validation.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::ir::{Origin, Sink};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::flow_rule;

pub(crate) struct Ag608MemoryPoisoning;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL608"),
    name: Cow::Borrowed("External content written to agent memory without validation"),
    category: Category::Persistence,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["mem0", "langgraph"]),
    description: Cow::Borrowed(
        "Content fetched from the web, a file or another external source, or a tool result, \
         is saved into the agent's long-term memory (mem0 `add`, LangGraph store `put`/`aput`) \
         with no validation call in between.",
    ),
    rationale: Cow::Borrowed(
        "Long-term memory is read back into later runs and other users' sessions as trusted \
         context: one poisoned page or tool result becomes a standing instruction the agent \
         keeps obeying (OWASP ASI06, LLM04).",
    ),
    remediation: Cow::Borrowed(
        "Validate or filter external content before storing it (a schema, an allowlist of \
         facts, a moderation or injection check), or store only what the user stated.",
    ),
    limitations: Cow::Borrowed(
        "Covers mem0 (`Memory`, `AsyncMemory`, `MemoryClient`, `AsyncMemoryClient` `.add`, \
         mem0ai 2.2.1) and the LangGraph store (`BaseStore`/`InMemoryStore` `.put`/`.aput`, \
         `value` argument, langgraph-checkpoint 4.3.2; a store reached only through a \
         `store: BaseStore` annotation needs the ty type oracle); Letta and other memory APIs are not \
         modelled. Model output and user messages written to memory are the normal use and \
         are not reported. A validation step counts only when it is a recognised sanitizer.",
    ),
};

impl Rule for Ag608MemoryPoisoning {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        flow_rule::report_flow(
            cx.model,
            out,
            &flow_rule::FlowTarget {
                sink: Sink::Persistence,
                label: "the agent's long-term memory",
            },
            &flow_rule::FlowPolicy {
                strong_origins: &[Origin::ExternalContent, Origin::ToolResult],
                weak_origins: &[],
                kinds: flow_rule::OPERAND_KINDS,
            },
            METADATA.severity,
        );
    }
}
