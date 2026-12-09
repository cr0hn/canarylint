//! AGL307 — Request input composed into the system prompt.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::ir::{Origin, Sink};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::flow_rule;

pub(crate) struct Ag307UserInputInstruction;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL307"),
    name: Cow::Borrowed("Request input composed into the system prompt"),
    category: Category::TrustBoundary,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&[
        "openai",
        "anthropic",
        "openai-agents",
        "pydantic-ai",
        "langchain",
        "crewai",
    ]),
    description: Cow::Borrowed(
        "A value an HTTP client sent to the application (a route handler parameter or the \
         request object of FastAPI, Flask, Starlette or aiohttp) is placed in the system or \
         instructions field of a model or agent call instead of the user message.",
    ),
    rationale: Cow::Borrowed(
        "The system role outranks the user role in every supported provider: whoever sends the \
         request writes the standing instructions and can switch off the rules the application \
         relies on (OWASP LLM01, ASI01).",
    ),
    remediation: Cow::Borrowed(
        "Keep the system prompt static and send the request text as a user message; choose \
         among fixed system prompts when the request has to select one.",
    ),
    limitations: Cow::Borrowed(
        "Only request input recognised through the web framework's routes and request object \
         counts; a plain function parameter is not treated as user input, so a prompt built \
         from a CLI argument or a chat UI callback is not reported. Instruction fields are the \
         ones the framework adapters emit (`instructions=`, `system=`, `system_prompt=`, \
         system messages, CrewAI role/goal/backstory).",
    ),
};

impl Rule for Ag307UserInputInstruction {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        flow_rule::report_flow(
            cx.model,
            out,
            &flow_rule::FlowTarget {
                sink: Sink::Instruction,
                label: "the system prompt",
            },
            &flow_rule::FlowPolicy {
                // shortcut: a generic function parameter (`Origin::UserInput`) is any caller's
                // value, too noisy for prompt builders; widen when chat-UI sources are specced.
                strong_origins: &[Origin::HttpInput],
                weak_origins: &[],
                kinds: flow_rule::OPERAND_KINDS,
            },
            METADATA.severity,
        );
    }
}
