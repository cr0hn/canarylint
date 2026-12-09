//! AGL606: A2A agent card declares no security scheme.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag606A2aCardNoSecurity;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL606"),
    name: Cow::Borrowed("A2A agent card declares no security scheme"),
    category: Category::Persistence,
    severity: Severity::Medium,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["a2a"]),
    description: Cow::Borrowed(
        "An A2A `AgentCard` (a2a-sdk `a2a.types.AgentCard`, and `a2a.compat.v0_3.types.AgentCard`) is built without `security_schemes` and without a security requirement (`security` in 0.3, `security_requirements` in 1.x). Sources: a2a-sdk 1.4 `types/a2a_pb2.pyi` and `compat/v0_3/types.py`.",
    ),
    rationale: Cow::Borrowed(
        "The card is what other agents read to learn how to call this one. With no security scheme it tells every client the agent takes requests without authentication, so any agent that can reach it can send it tasks.",
    ),
    remediation: Cow::Borrowed(
        "Declare the scheme the server enforces in `security_schemes` (bearer, OAuth2, API key, mTLS), require it with `security` or `security_requirements`, and enforce it in the server.",
    ),
    limitations: Cow::Borrowed(
        "Only the card is read; a server that enforces authentication without declaring it on the card is still reported. A card built with `**` is not checked.",
    ),
};

impl Rule for Ag606A2aCardNoSecurity {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "a2a.card-no-security",
            Severity::Medium,
            Confidence::High,
            out,
        );
    }
}
