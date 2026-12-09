//! AGL205: Persistent chat memory keyed by a constant, shared across users.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag205MemoryIsolation;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL205"),
    name: Cow::Borrowed("Persistent chat memory keyed by a constant, shared across users"),
    category: Category::SensitiveData,
    severity: Severity::High,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["langchain"]),
    description: Cow::Borrowed(
        "A LangChain persistent chat-message-history store (Redis, SQL, MongoDB and similar) is constructed with a string literal as its `session_id`, so every user of the application reads and writes the same stored conversation.",
    ),
    rationale: Cow::Borrowed(
        "Persistent agent memory is replayed into the model context on every turn. When all users share one key, one user's messages, and anything the agent learned from them, are shown to the next user and can be extracted by prompting.",
    ),
    remediation: Cow::Borrowed(
        "Derive the session id from the authenticated user (and tenant), for example an f-string of the tenant id and the user id, and never share one history across users.",
    ),
    limitations: Cow::Borrowed(
        "Preview. Only the LangChain chat-message-history classes with a literal `session_id` are recognized; a constant held in a variable, a LangGraph store with a constant namespace, vector stores and checkpointers are not checked. A single-user script legitimately uses one session.",
    ),
};

impl Rule for Ag205MemoryIsolation {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "memory.constant-session",
            Severity::High,
            Confidence::Medium,
            out,
        );
    }
}
