//! AGL421: Model loaded with remote code and no pinned revision.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag421RemoteCodeUnpinned;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL421"),
    name: Cow::Borrowed("Model loaded with remote code and no pinned revision"),
    category: Category::Capability,
    severity: Severity::High,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Stable,
    frameworks: Cow::Borrowed(&["transformers", "sentence-transformers"]),
    description: Cow::Borrowed(
        "A Hugging Face loader runs with `trust_remote_code=True` and no `revision`: `transformers` `from_pretrained` and `pipeline`, `sentence_transformers.SentenceTransformer` and `CrossEncoder`. Sources: transformers 5.27 `models/auto/auto_factory.py` and `pipelines/__init__.py`, sentence-transformers 6.3 `base/model.py` (`trust_remote_code`, `revision`).",
    ),
    rationale: Cow::Borrowed(
        "`trust_remote_code=True` executes the Python files of the model repository on the host. With no pinned revision, the code that runs is whatever the repository holds at load time, so a compromised or changed repository runs new code in the agent's process.",
    ),
    remediation: Cow::Borrowed(
        "Pin the reviewed commit: `revision=\"<commit sha>\"`, or use a model that needs no remote code.",
    ),
    limitations: Cow::Borrowed(
        "Only a literal `trust_remote_code=True` is read. A branch or tag in `revision` counts as pinned although it can move. `from_pretrained` without `revision` and without remote code is not reported: it loads weights, not code.",
    ),
};

impl Rule for Ag421RemoteCodeUnpinned {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "model.remote-code-unpinned",
            Severity::High,
            Confidence::High,
            out,
        );
    }
}
