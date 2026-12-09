//! AGL308 — Model output picks the function to call without an allowlist.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::ir::{FlowKind, Origin, Sink};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::flow_rule;

pub(crate) struct Ag308ModelChosenDispatch;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL308"),
    name: Cow::Borrowed("Model output picks the function to call without an allowlist"),
    category: Category::TrustBoundary,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["openai", "anthropic"]),
    description: Cow::Borrowed(
        "A name the model returned (the tool call's function name, or a field of its output) \
         is used to look up the code to run with `getattr(obj, name)`, `globals()[name]`, \
         `globals().get(name)`, `locals()` or `vars()`, with no check against a fixed set of \
         names first.",
    ),
    rationale: Cow::Borrowed(
        "The tool list sent to the model is only a suggestion: the model, or an injected \
         instruction, can return any name, and a lookup by that name reaches every function \
         and attribute of the module or object, not only the declared tools (OWASP ASI02, \
         LLM05).",
    ),
    remediation: Cow::Borrowed(
        "Dispatch through a dict literal of the declared tools (`TOOLS[name]`), or check the \
         name against a constant set (`if name not in ALLOWED: raise`) before the lookup.",
    ),
    limitations: Cow::Borrowed(
        "Model output is recognised from the OpenAI (`chat.completions.create`, \
         `responses.create`) and Anthropic (`messages.create`, `messages.stream`) clients; the \
         name fields are `Function.name` of a chat tool call \
         (openai 3.66.0 `types/chat/chat_completion_message_function_tool_call.py`), \
         `ResponseFunctionToolCall.name` (`types/responses/response_function_tool_call.py`) and \
         `ToolUseBlock.name` (anthropic 2.18.0 `types/tool_use_block.py`). \
         `importlib.import_module` and `__import__` on a model-chosen name are reported as \
         dynamic code, not here. A dict built from every function of a module \
         (`dict(inspect.getmembers(m))`) and a lookup through a helper in another file are \
         not followed. A membership test counts as the allowlist only against a literal \
         collection that the file never mutates. A name composed with literal text \
         (`getattr(self, f\"handle_{name}\")`) is taken as a fixed family of functions and \
         not reported.",
    ),
};

impl Rule for Ag308ModelChosenDispatch {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        // A name composed with literal text (`getattr(self, f"handle_{name}")`) reaches only the
        // functions with that prefix: the dispatch lowering resolves it to that fixed set.
        flow_rule::report_flow_where(
            cx.model,
            out,
            &flow_rule::FlowTarget {
                sink: Sink::Dispatch,
                label: "a lookup of the function to call",
            },
            &flow_rule::FlowPolicy {
                strong_origins: &[Origin::ModelOutput],
                weak_origins: &[],
                kinds: flow_rule::OPERAND_KINDS,
            },
            METADATA.severity,
            &|flow| flow.kind != FlowKind::Composed,
        );
    }
}
