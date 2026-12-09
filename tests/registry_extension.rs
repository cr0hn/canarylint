//! End to end: an extension builds a registry with an extra Rust rule and an
//! extra YAML pack, and one scan reports findings of both, next to the
//! built-in rules. This is what a separate `agentcanary-pro` crate does.

use std::borrow::Cow;

use agentcanary_cli::registry::RuleRegistry;
use agentcanary_cli::testing::scan_with;
use agentcanary_core::graph::schema::label;
use agentcanary_core::rule::{Rule, RuleContext, RuleMetadata, Violation};
use agentcanary_core::{Category, Confidence, Lifecycle, Severity};

const FIXTURE: &str = r#"
import subprocess

from agents import Agent, Runner

research_agent = Agent(name="researcher")


async def run(topic: str) -> None:
    result = await Runner.run(research_agent, topic)
    subprocess.run(["bash", "-c", f"grep {result.final_output} /var/log/app.log"], check=True)
"#;

const PACK: &str = r#"rules:
  - id: PACK001
    name: Any shell flow
    severity: high
    confidence: high
    message: "shell flow at {location}"
    match:
      sinks: [shell]
"#;

/// A Rust rule that reads the model and the graph: one finding per agent,
/// only when the graph also holds a `Call` node.
struct AgentWithCalls(RuleMetadata);

impl AgentWithCalls {
    fn new() -> Self {
        Self(RuleMetadata {
            id: Cow::Borrowed("EXT001"),
            name: Cow::Borrowed("Agent in a file with calls"),
            category: Category::Custom,
            severity: Severity::Low,
            confidence: Confidence::High,
            lifecycle: Lifecycle::Stable,
            frameworks: Cow::Borrowed(&[]),
            description: Cow::Borrowed("test rule"),
            rationale: Cow::Borrowed(""),
            remediation: Cow::Borrowed("none"),
            limitations: Cow::Borrowed(""),
        })
    }
}

impl Rule for AgentWithCalls {
    fn metadata(&self) -> &RuleMetadata {
        &self.0
    }

    fn check(&self, cx: &RuleContext<'_>, out: &mut Vec<Violation>) {
        let query = format!("MATCH (c:{}) RETURN count(c)", label::CALL);
        let calls = cx.graph.query(&query, 1).is_ok_and(|rows| {
            matches!(
                rows.rows.first().and_then(|row| row.first()),
                Some(agentcanary_core::graph::PropValue::Int(n)) if *n > 0
            )
        });
        if !calls {
            return;
        }
        for agent in &cx.model.agents {
            out.push(Violation {
                source: agent.source,
                span: agent.span,
                message: "agent found".to_owned(),
                evidence: Vec::new(),
                severity: None,
                confidence: None,
            });
        }
    }
}

fn extended() -> RuleRegistry {
    let mut registry = RuleRegistry::builtin();
    registry
        .add_rule(Box::new(AgentWithCalls::new()))
        .expect("unique id");
    registry.add_pack("pack.yaml", PACK).expect("valid pack");
    registry
}

#[test]
fn rust_rule_yaml_pack_and_builtin_all_report() {
    let report = scan_with(&extended(), &[("app.py", FIXTURE)]);
    let ids: Vec<&str> = report.findings.iter().map(|f| f.rule_id.as_str()).collect();
    for expected in ["EXT001", "PACK001"] {
        assert!(ids.contains(&expected), "{expected} missing from {ids:?}");
    }
    let pack = report
        .findings
        .iter()
        .find(|f| f.rule_id == "PACK001")
        .expect("pack finding");
    assert!(
        pack.message.starts_with("shell flow at app.py:"),
        "{}",
        pack.message
    );
}

#[test]
fn builtin_registry_reports_no_extension_findings() {
    let report = scan_with(&RuleRegistry::builtin(), &[("app.py", FIXTURE)]);
    let ids: Vec<&str> = report.findings.iter().map(|f| f.rule_id.as_str()).collect();
    assert!(
        !ids.contains(&"EXT001") && !ids.contains(&"PACK001"),
        "{ids:?}"
    );
}

#[test]
fn spec_only_pack_extends_the_spec_for_scan_with() {
    const CODE: &str = "import os\nfrom agents import Agent, Runner\n\nagent = Agent(name='a')\n\n\n\
async def run(t):\n    out = (await Runner.run(agent, t)).final_output\n    os.system(out)\n";
    let ids = |registry: &RuleRegistry| -> Vec<String> {
        scan_with(registry, &[("app.py", CODE)])
            .findings
            .iter()
            .map(|f| f.rule_id.clone())
            .collect()
    };
    let mut registry = RuleRegistry::builtin();
    registry.add_pack("pack.yaml", PACK).expect("pack");
    assert!(ids(&registry).contains(&"PACK001".to_owned()));
    registry
        .add_pack("spec-pack.yaml", "spec:\n  disable: [shell.os]\n")
        .expect("spec-only pack");
    assert!(!ids(&registry).contains(&"PACK001".to_owned()));
    let bad = registry.add_pack("bad.yaml", "spec:\n  disable: [ghost]\n");
    assert!(bad.is_err());
}
