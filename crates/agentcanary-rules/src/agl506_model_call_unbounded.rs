//! AGL506: Model call with no output-token ceiling or no timeout.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag506ModelCallUnbounded;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL506"),
    name: Cow::Borrowed("Model call with no output-token ceiling or no timeout"),
    category: Category::Operational,
    severity: Severity::Medium,
    confidence: Confidence::Medium,
    lifecycle: Lifecycle::Stable,
    frameworks: Cow::Borrowed(&["openai", "langchain"]),
    description: Cow::Borrowed(
        "An OpenAI request (`chat.completions.create` without `max_tokens` or `max_completion_tokens`, `responses.create` without `max_output_tokens`) or a LangChain `ChatOpenAI`/`AzureChatOpenAI` without `max_tokens` or without `timeout` sets a ceiling the SDK does not set either. Sources: openai 3.66 `resources/chat/completions/completions.py` and `resources/responses/responses.py` (the token parameters default to omitted); langchain-openai 1.8 `chat_models/base.py` (`max_tokens` and `request_timeout`, alias `timeout`, default to `None`, and `timeout=None` is passed to the OpenAI client, whose `_base_client.py` applies its 600 s default only when no timeout is given).",
    ),
    rationale: Cow::Borrowed(
        "Without an output ceiling one looping or injected response can use the model's whole output window on every call; without a timeout a stalled connection blocks the agent forever. Anthropic is not reported: `messages.create` requires `max_tokens`, the client defaults to a 600 s timeout and `ChatAnthropic` fills `max_tokens` from the model profile.",
    ),
    remediation: Cow::Borrowed(
        "Pass `max_completion_tokens` (or `max_output_tokens` for the Responses API) on each request, and `max_tokens` plus `timeout` to `ChatOpenAI`.",
    ),
    limitations: Cow::Borrowed(
        "Only keyword arguments written in the call are read; a call that forwards `**kwargs`, or a client wrapped in `with_options(...)`, is not reported. The rule does not know whether an OpenAI-compatible server behind `base_url` caps output itself.",
    ),
};

impl Rule for Ag506ModelCallUnbounded {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "model.unbounded-call",
            Severity::Medium,
            Confidence::Medium,
            out,
        );
    }
}
