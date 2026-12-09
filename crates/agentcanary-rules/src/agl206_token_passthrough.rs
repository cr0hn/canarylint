//! AGL206: Inbound bearer token forwarded to another service.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag206TokenPassthrough;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL206"),
    name: Cow::Borrowed("Inbound bearer token forwarded to another service"),
    category: Category::SensitiveData,
    severity: Severity::High,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["web"]),
    description: Cow::Borrowed(
        "A route handler passes an `Authorization` header (or the whole inbound header set) taken from the request it received to an outbound HTTP call, so the caller's token is replayed against another service.",
    ),
    rationale: Cow::Borrowed(
        "A token issued for this application is accepted by the downstream service as if the caller had presented it there. This is the confused-deputy token passthrough that the MCP authorization specification forbids; it lets the application, or an injected agent, act with the caller's full rights.",
    ),
    remediation: Cow::Borrowed(
        "Exchange the inbound token for a downstream credential with its own audience (OAuth token exchange or a service credential), and drop the inbound `Authorization` header before calling out.",
    ),
    limitations: Cow::Borrowed(
        "Preview. Only values the engine marks as HTTP input are followed (FastAPI, Starlette and aiohttp route parameters and Flask `request` reads; FastAPI `Depends(...)` and `Security(...)` parameters are not seeded). The downstream host is not compared with the application's own, so a deliberate gateway is reported too.",
    ),
};

impl Rule for Ag206TokenPassthrough {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "network.token-forwarded",
            Severity::High,
            Confidence::Medium,
            out,
        );
    }
}
