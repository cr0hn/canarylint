//! AGL607: Remote prompt pulled without a pinned commit.

use std::borrow::Cow;

use agentcanary_core::diagnostic::{Category, Confidence, Lifecycle, Severity};
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};

use crate::framework_risk;

pub(crate) struct Ag607UnpinnedRemotePrompt;

static METADATA: RuleMetadata = RuleMetadata {
    id: Cow::Borrowed("AGL607"),
    name: Cow::Borrowed("Remote prompt pulled without a pinned commit"),
    category: Category::Persistence,
    severity: Severity::Medium,
    confidence: Confidence::High,
    lifecycle: Lifecycle::Preview,
    frameworks: Cow::Borrowed(&["langchain"]),
    description: Cow::Borrowed(
        "A prompt is pulled from LangChain Hub by name with no `:commit_hash` (`langchain.hub.pull(\"owner/name\")`, `langchain_classic.hub.pull`). Source: langchain-classic 1.1 `hub.py`, whose `pull` docstring recommends pinning the commit hash.",
    ),
    rationale: Cow::Borrowed(
        "The agent's instructions then change whenever anyone with write access to the prompt, or an attacker who compromises that account, pushes a new commit. `pull` also deserialises the manifest, which can configure models, base URLs and headers.",
    ),
    remediation: Cow::Borrowed(
        "Pin the commit: `hub.pull(\"owner/name:<commit_hash>\")`, or keep the prompt in the repository.",
    ),
    limitations: Cow::Borrowed(
        "Only literal prompt names are read. LangSmith `Client.pull_prompt` is not recognised yet (the client is not a tracked constructor). A tag after the colon (`name:prod`) counts as pinned, although a tag can move.",
    ),
};

impl Rule for Ag607UnpinnedRemotePrompt {
    fn metadata(&self) -> &RuleMetadata {
        &METADATA
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        framework_risk::report(
            cx,
            "prompt.unpinned-remote",
            Severity::Medium,
            Confidence::High,
            out,
        );
    }
}
