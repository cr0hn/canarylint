//! AGL609: HTTP route without authentication runs an agent that holds a powerful tool.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::diagnostic::{Evidence, EvidenceKind};
use agentcanary_core::ir::{AgentLink, Fact};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag609UnauthenticatedAgentRoute;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL609"),
    name: Cow::Borrowed("HTTP route without authentication runs an agent with a powerful tool"),
    category: Category::Persistence,
    severity: Severity::High,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["fastapi", "starlette", "flask", "aiohttp"]),
    description: Cow::Borrowed(
        "A `FastAPI`/`APIRouter` (`get`, `post`, ..., `api_route`, `websocket`), Starlette \
         (`route`, `websocket_route`), Flask/`Blueprint` (`route`, `get`, ...) or aiohttp \
         `RouteTableDef` route handler runs a model or agent call, and an agent built in the same \
         file holds a tool with a powerful capability (AGL418: processes, code, file writes or \
         deletes, writing SQL, package installs), while nothing on the route authenticates: no \
         other decorator, no `Depends`/`Security`/`Header`/`Cookie` parameter, no header or \
         cookie read, no auth library call, no route-level `dependencies`, and no app-wide \
         middleware, `before_request` hook or router dependency anywhere in the project. A \
         `host=\"0.0.0.0\"` bind in the same file is reported as evidence. Sources: FastAPI \
         `fastapi/routing.py` and `fastapi/param_functions.py` (`Depends`, `Security`, \
         `Header`, `Cookie`, `dependencies`), Starlette `starlette/applications.py` \
         (`add_middleware`, `middleware`), Flask `flask/sansio/scaffold.py` (`before_request`).",
    ),
    rationale: Cow::Borrowed(
        "Whoever can reach the URL drives the agent: the prompt comes from the request, and the \
         model then chooses to run commands, code or writes with the server's privileges. \
         Authentication is the only barrier between an anonymous request and those tools.",
    ),
    remediation: Cow::Borrowed(
        "Authenticate the route (a `Depends`/`Security` scheme, `login_required`, an \
         authenticating middleware) or remove the powerful tool from the agent it runs; bind \
         to 127.0.0.1 when the API is local only.",
    ),
    limitations: Cow::Borrowed(
        "Authentication at a gateway or reverse proxy is invisible. The agent must be built in \
         the handler's file; a route that reaches an agent defined in another module, a tool \
         chosen from a registry by name, and Django views are not checked. Any sign of \
         possible authentication silences the route.",
    ),
};

const ROUTE_CHECK: &str = "web.unauthenticated-route";
const POWERFUL_TOOL_CHECK: &str = "tool.capability-without-approval";

impl Rule for Ag609UnauthenticatedAgentRoute {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let model = cx.model;
        let powerful: Vec<(SourceId, Span, &str)> = model
            .facts
            .iter()
            .filter_map(|fact| match fact {
                Fact::FrameworkRisk {
                    span,
                    source,
                    check,
                    detail,
                    ..
                } if check == POWERFUL_TOOL_CHECK => Some((*source, *span, detail.as_str())),
                _ => None,
            })
            .collect();
        for fact in &model.facts {
            let Fact::FrameworkRisk {
                span: route,
                source,
                check,
                detail,
                ..
            } = fact
            else {
                continue;
            };
            if check != ROUTE_CHECK {
                continue;
            }
            // The web adapter only reports routes that run an agent or a model; the powerful
            // tool is a tool, linked to an agent of the same file, that carries an AGL418 fact.
            let tool = model
                .agents
                .iter()
                .filter(|agent| agent.source == *source)
                .flat_map(|agent| &agent.links)
                .find_map(|link| match link {
                    AgentLink::Tool { source: s, span } => powerful
                        .iter()
                        .find(|(ps, pspan, _)| ps == s && pspan == span),
                    _ => None,
                });
            let Some((tool_source, tool_span, tool_detail)) = tool else {
                continue;
            };
            let (route_text, host) = detail.split_once("; ").unwrap_or((detail, ""));
            let host = if host.is_empty() {
                String::new()
            } else {
                format!("; {host}")
            };
            out.push(Violation {
                source: *source,
                span: *route,
                message: format!(
                    "{route_text} and runs an agent whose {}{host}",
                    tool_detail.trim_end_matches(" and no human approval is configured for it")
                ),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Sink,
                    source: *tool_source,
                    span: *tool_span,
                    message: "powerful tool held by the agent".to_owned(),
                }],
                severity: None,
                confidence: None,
            });
        }
    }
}
