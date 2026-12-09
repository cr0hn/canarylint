//! The rule registry: every rule a scan runs, built-in or added by an
//! extension crate, plus the listing rows `rules` and `explain` print.
//!
//! An extension (for example a separate binary crate with extra rules)
//! builds a registry with [`RuleRegistry::builtin`], adds its own rules and
//! packs, and hands it to [`crate::app::main_with`]. User rule files
//! (`agentcanary-rules.yaml`) load on top of the registry at scan time.

use agentcanary_core::diagnostic::Category;
use agentcanary_core::rule::Rule;
use agentcanary_core::spec::{Spec, SpecLayer};

use crate::render::RuleLine;
use crate::rules_file::load_pack;

/// Every rule of one scan, in run order.
#[derive(Default)]
pub struct RuleRegistry {
    rules: Vec<Box<dyn Rule>>,
    /// `spec:` extensions of the added packs, in the order they were added.
    spec_layers: Vec<SpecLayer>,
}

impl std::fmt::Debug for RuleRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let ids: Vec<&str> = self
            .rules
            .iter()
            .map(|r| r.metadata().id.as_ref())
            .collect();
        f.debug_struct("RuleRegistry").field("rules", &ids).finish()
    }
}

impl RuleRegistry {
    /// The rules shipped by `agentcanary-rules`, in id order.
    #[must_use]
    pub fn builtin() -> Self {
        let mut rules = agentcanary_rules::all_rules();
        rules.extend(crate::agent_config::rules());
        Self {
            rules,
            spec_layers: Vec::new(),
        }
    }

    /// Adds one rule.
    ///
    /// # Errors
    ///
    /// Returns an error when a rule with the same id (case-insensitive) is
    /// already registered.
    pub fn add_rule(&mut self, rule: Box<dyn Rule>) -> Result<(), String> {
        let id = rule.metadata().id.to_string();
        if self
            .rules
            .iter()
            .any(|known| known.metadata().id.eq_ignore_ascii_case(&id))
        {
            return Err(format!("rule {id} is already registered"));
        }
        self.rules.push(rule);
        Ok(())
    }

    /// Adds the pattern and query rules of a YAML pack, loaded by the same
    /// loader as the user rule files. `name` is the file name in errors.
    /// All-or-nothing: on an error no rule of the pack is added.
    ///
    /// # Errors
    ///
    /// Returns the loader's error, or a duplicate-id error.
    pub fn add_pack(&mut self, name: &str, yaml: &str) -> Result<(), String> {
        let pack = load_pack(name, yaml)?;
        if let Some(layer) = &pack.spec {
            // Fail now, not at scan time: the layer must merge on top of the packs before it.
            let mut layers = self.spec_layers.clone();
            layers.push(layer.clone());
            Spec::with_layers(&layers).map_err(|error| error.to_string())?;
        }
        let before = self.rules.len();
        for rule in pack.rules {
            if let Err(error) = self.add_rule(rule) {
                self.rules.truncate(before);
                return Err(format!("{name}: {error}"));
            }
        }
        self.spec_layers.extend(pack.spec);
        Ok(())
    }

    /// The `spec:` extensions of the added packs, in the order they were added.
    #[must_use]
    pub fn spec_layers(&self) -> &[SpecLayer] {
        &self.spec_layers
    }

    /// The registered rules, in run order.
    #[must_use]
    pub fn rules(&self) -> &[Box<dyn Rule>] {
        &self.rules
    }

    /// Listing rows of the registered rules.
    #[must_use]
    pub fn lines(&self) -> Vec<RuleLine> {
        rule_lines(&self.rules)
    }
}

/// The category label printed by the listings.
fn category_label(category: Category) -> &'static str {
    match category {
        Category::DangerousOperation => "dangerous-operation",
        Category::SensitiveData => "sensitive-data",
        Category::TrustBoundary => "trust-boundary",
        Category::Capability => "capability",
        Category::Operational => "operational",
        Category::Persistence => "persistence",
        Category::AgentConfig => "agent-config",
        Category::Custom => "custom",
    }
}

/// One listing row per rule, in the given order.
#[must_use]
pub fn rule_lines(rules: &[Box<dyn Rule>]) -> Vec<RuleLine> {
    rules
        .iter()
        .map(|rule| {
            let metadata = rule.metadata();
            RuleLine {
                id: metadata.id.clone(),
                name: metadata.name.clone(),
                category: category_label(metadata.category).into(),
                severity: metadata.severity.as_str().into(),
                confidence: metadata.confidence.as_str().into(),
                lifecycle: metadata.lifecycle.as_str().into(),
                frameworks: metadata.frameworks.clone(),
                description: metadata.description.clone(),
                rationale: metadata.rationale.clone(),
                remediation: metadata.remediation.clone(),
                limitations: metadata.limitations.clone(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use agentcanary_core::rule::{RuleContext, Violation};

    use super::*;

    const PACK: &str = "rules:\n  - id: X001\n    name: any shell flow\n    severity: high\n    confidence: high\n    message: m\n    match:\n      sinks: [shell]\n";

    /// A rule that reports nothing, with a chosen id.
    struct Named(agentcanary_core::rule::RuleMetadata);

    impl Rule for Named {
        fn metadata(&self) -> &agentcanary_core::rule::RuleMetadata {
            &self.0
        }
        fn check(&self, _cx: &RuleContext<'_>, _out: &mut Vec<Violation>) {}
    }

    fn named(id: &str) -> Box<dyn Rule> {
        Box::new(Named(crate::custom_rules::custom_metadata(
            id,
            "n",
            "d",
            agentcanary_core::Severity::Low,
            agentcanary_core::Confidence::Low,
            agentcanary_core::Lifecycle::Stable,
            "r",
        )))
    }

    #[test]
    fn builtin_has_every_rule_with_its_lifecycle() {
        let lines = RuleRegistry::builtin().lines();
        let lifecycle = |id: &str| {
            lines
                .iter()
                .find(|r| r.id == id)
                .map(|r| r.lifecycle.to_string())
        };
        assert_eq!(lines.len(), 52);
        assert_eq!(lifecycle("AGL107").as_deref(), Some("preview"));
        assert_eq!(lifecycle("AGL202").as_deref(), Some("stable"));
        assert_eq!(lifecycle("AGL418").as_deref(), Some("stable"));
        assert_eq!(lifecycle("AGL703").as_deref(), Some("stable"));
        assert_eq!(lifecycle("AGL506").as_deref(), Some("stable"));
    }

    #[test]
    fn duplicate_rule_id_is_an_error() {
        let mut registry = RuleRegistry::builtin();
        assert!(registry.add_rule(named("X900")).is_ok());
        let error = registry.add_rule(named("x900")).unwrap_err();
        assert!(error.contains("already registered"), "{error}");
        let error = registry.add_rule(named("AGL202")).unwrap_err();
        assert!(error.contains("AGL202"), "{error}");
    }

    #[test]
    fn pack_adds_its_rules_to_the_listing() {
        let mut registry = RuleRegistry::builtin();
        registry.add_pack("pack.yaml", PACK).unwrap();
        let lines = registry.lines();
        let row = lines.iter().find(|r| r.id == "X001").unwrap();
        assert_eq!(row.category, "custom");
        assert_eq!(row.description, "Custom pattern rule");
    }

    #[test]
    fn pack_errors_name_the_file_and_add_nothing() {
        let mut registry = RuleRegistry::builtin();
        let error = registry.add_pack("bad.yaml", "rules: 3").unwrap_err();
        assert!(error.contains("bad.yaml"), "{error}");
        let error = registry.add_pack("bad.yaml", "not: [valid").unwrap_err();
        assert!(error.contains("bad.yaml"), "{error}");
        assert_eq!(registry.rules().len(), 52);
    }

    #[test]
    fn pack_with_a_duplicate_id_is_rejected_whole() {
        let mut registry = RuleRegistry::builtin();
        registry.add_pack("one.yaml", PACK).unwrap();
        let error = registry.add_pack("two.yaml", PACK).unwrap_err();
        assert!(error.contains("X001"), "{error}");
        assert_eq!(registry.rules().len(), 53);
    }
}
