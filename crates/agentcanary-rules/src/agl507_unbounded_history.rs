//! AGL507: Conversation memory that keeps and resends the whole history.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag507UnboundedHistory;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL507"),
    name: Cow::Borrowed("Conversation memory that keeps and resends the whole history"),
    category: Category::Operational,
    severity: Severity::Medium,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["langchain"]),
    description: Cow::Borrowed(
        "A LangChain `ConversationBufferMemory`, or a `ConversationChain` without `memory` (whose default is `ConversationBufferMemory`, langchain-classic 1.1 `chains/conversation/base.py`), stores every message and sends the whole conversation to the model on each turn, while the framework offers bounded alternatives.",
    ),
    rationale: Cow::Borrowed(
        "The prompt grows with every turn until it hits the context window and fails, and cost grows quadratically with conversation length. A long or adversarial conversation turns into a denial of service or of wallet.",
    ),
    remediation: Cow::Borrowed(
        "Use a bounded memory: `ConversationBufferWindowMemory(k=...)`, `ConversationTokenBufferMemory(max_token_limit=...)` or `ConversationSummaryBufferMemory`, or trim with `trim_messages` before the model in LCEL or LangGraph.",
    ),
    limitations: Cow::Borrowed(
        "Only the legacy LangChain memory classes are recognised. LangGraph state and `RunnableWithMessageHistory` without `trim_messages` are not checked, because whether a trim step exists is not visible from one call.",
    ),
};

impl Rule for Ag507UnboundedHistory {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "memory.unbounded-history",
            Severity::Medium,
            Confidence::High,
            out,
        );
    }
}
