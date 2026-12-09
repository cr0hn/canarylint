//! AGL107 — Framework component that executes model-written code.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{
    Category, Confidence, Evidence, EvidenceKind, Lifecycle, Severity,
};
use agentcanary_core::ir::Fact;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

pub(crate) struct Ag107CodeExecutingComponent;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL107"),
    name: Cow::Borrowed("Framework component that executes model-written code"),
    category: Category::DangerousOperation,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["llamaindex"]),
    description: Cow::Borrowed(
        "A framework component that asks the model for Python and runs it with `eval` or \
                  `exec` (LlamaIndex `PandasQueryEngine`, `PolarsQueryEngine`) is constructed. \
                  The component has no sandbox or approval option, so any question that reaches \
                  it can become code.",
    ),
    rationale: Cow::Borrowed(
        "The component's own documentation says arbitrary code execution is possible. Its \
                `exec_utils` checks are a denylist over real `eval`, not a sandbox, so a \
                prompt-injected question (or a poisoned data frame) reaches the interpreter.",
    ),
    remediation: Cow::Borrowed(
        "Replace the engine with fixed, parameterised data access, or run it only inside a \
                  container or process sandbox with no credentials and no network, and never \
                  feed it text from users, retrieved documents or tool results.",
    ),
    limitations: Cow::Borrowed(
        "Construction is the finding: the rule does not check what reaches `query`. The component is matched by the import path of \
                  its constructor, gated by the detected package version; on `llama-index-core` \
                  0.10.30 and later the core class is a stub that raises, so only the \
                  `llama_index.experimental` and legacy paths count.",
    ),
};

impl Rule for Ag107CodeExecutingComponent {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        for fact in &cx.model.facts {
            let Fact::CodeExecutingComponent {
                span,
                source,
                component,
            } = fact
            else {
                continue;
            };
            out.push(Violation {
                source: *source,
                span: *span,
                message: format!(
                    "`{component}` runs Python written by the model with `eval`/`exec` \
                     and offers no sandbox or approval"
                ),
                evidence: vec![Evidence {
                    kind: EvidenceKind::Primary,
                    source: *source,
                    span: *span,
                    message: format!("`{component}` constructed here"),
                }],
                severity: Some(Severity::High),
                confidence: Some(Confidence::High),
            });
        }
    }
}
