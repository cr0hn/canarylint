//! Declarative analysis spec: the call tables the engine and the framework adapters read.
//!
//! The embedded `spec/python.yaml` is parsed once ([`python`]). Callee matching is the exact
//! qualified name (sinks) or a dot-aligned suffix ([`boundary_suffix`]). The sink `arg` and
//! `when` fields are applied by the framework layer; `sanitizers` and `propagators` are applied
//! by the Python engine; `unknown_calls: propagate` is parsed and validated but not applied yet.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::str::FromStr;
use std::sync::{Arc, LazyLock};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_yaml::Value;
use thiserror::Error;

use pep440_rs::VersionSpecifiers;

use crate::diagnostic::Confidence;
use crate::ir::{Origin, Sink};
use crate::versions::{Applies, Versions};

/// The embedded spec files, merged as one layer in this order: the generic file first, then
/// one file per framework. Ids must be unique across files (a duplicate is a validation
/// error naming the id). A new framework file is added here, nowhere else.
const EMBEDDED_FILES: [(&str, &str); 12] = [
    ("spec/python.yaml", include_str!("../spec/python.yaml")),
    (
        "spec/frameworks/openai.yaml",
        include_str!("../spec/frameworks/openai.yaml"),
    ),
    (
        "spec/frameworks/anthropic.yaml",
        include_str!("../spec/frameworks/anthropic.yaml"),
    ),
    (
        "spec/frameworks/langchain.yaml",
        include_str!("../spec/frameworks/langchain.yaml"),
    ),
    (
        "spec/frameworks/crewai.yaml",
        include_str!("../spec/frameworks/crewai.yaml"),
    ),
    (
        "spec/frameworks/llamaindex.yaml",
        include_str!("../spec/frameworks/llamaindex.yaml"),
    ),
    (
        "spec/frameworks/mcp.yaml",
        include_str!("../spec/frameworks/mcp.yaml"),
    ),
    (
        "spec/frameworks/pydantic-ai.yaml",
        include_str!("../spec/frameworks/pydantic-ai.yaml"),
    ),
    (
        "spec/frameworks/nvidia.yaml",
        include_str!("../spec/frameworks/nvidia.yaml"),
    ),
    (
        "spec/frameworks/web.yaml",
        include_str!("../spec/frameworks/web.yaml"),
    ),
    (
        "spec/frameworks/autogen-sk.yaml",
        include_str!("../spec/frameworks/autogen-sk.yaml"),
    ),
    (
        "spec/frameworks/memory.yaml",
        include_str!("../spec/frameworks/memory.yaml"),
    ),
];

/// A spec that does not parse or validate. The message names the section and entry id.
#[derive(Debug, Error)]
#[error("{0}")]
pub struct SpecError(String);

/// One string or a list of strings in the YAML (`call: eval` or `call: [eval, exec]`).
fn one_or_many<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<T>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany<T> {
        One(T),
        Many(Vec<T>),
    }
    Ok(match OneOrMany::<T>::deserialize(deserializer)? {
        OneOrMany::One(one) => vec![one],
        OneOrMany::Many(many) => many,
    })
}

/// Which call arguments carry the dangerous data. An entry without `arg` takes every
/// argument; an `arg` with no `pos` and no `kw` takes none.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArgSpec {
    /// Positional indexes (counting positional arguments only).
    #[serde(default, deserialize_with = "one_or_many")]
    pub pos: Vec<usize>,
    /// Keyword names that carry the same data.
    #[serde(default, deserialize_with = "one_or_many")]
    pub kw: Vec<String>,
    /// When the argument is a list or tuple literal (an argv), only its first element counts.
    #[serde(default)]
    pub head: bool,
    /// The receiver of a method call carries the data (`path.unlink()`, `repo.index.add(..)`).
    #[serde(default)]
    pub receiver: bool,
}

impl ArgSpec {
    /// True when the argument at positional index `pos` (or named `name`) is selected.
    #[must_use]
    pub fn selects(&self, pos: Option<usize>, name: Option<&str>) -> bool {
        pos.is_some_and(|index| self.pos.contains(&index))
            || name.is_some_and(|name| self.kw.iter().any(|kw| kw == name))
    }
}

/// A keyword condition on the call.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WhenSpec {
    pub kw: String,
    /// Holds when the keyword is the literal given here; a dynamic value counts as
    /// possibly `True`, so `equals: true` holds for it.
    pub equals: Option<bool>,
    /// Holds when the keyword is absent or the literal given here; a dynamic value does not.
    pub absent_or: Option<bool>,
}

/// What a call says about a keyword: absent, a dynamic expression, or a literal's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KwValue<'a> {
    Absent,
    Dynamic,
    Literal(&'a str),
}

impl WhenSpec {
    /// Evaluates the condition against the keyword's value in the call.
    #[must_use]
    pub fn holds(&self, value: KwValue<'_>) -> bool {
        let boolean = |text: &str| match text {
            "True" => Some(true),
            "False" => Some(false),
            _ => None,
        };
        if let Some(want) = self.equals {
            return match value {
                KwValue::Absent => false,
                KwValue::Dynamic => want,
                KwValue::Literal(text) => boolean(text).map_or(want, |got| got == want),
            };
        }
        if let Some(want) = self.absent_or {
            return match value {
                KwValue::Absent => true,
                KwValue::Dynamic => false,
                KwValue::Literal(text) => boolean(text) == Some(want),
            };
        }
        true
    }
}

/// The argument selection, condition and confidence of one sink or method entry.
#[derive(Debug, Clone, Copy)]
pub struct SinkRule<'a> {
    pub arg: Option<&'a ArgSpec>,
    pub when: Option<&'a WhenSpec>,
    pub confidence: Option<Confidence>,
}

/// A constructor class and the canonical type it binds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypeSpec {
    #[serde(deserialize_with = "one_or_many")]
    pub ctor: Vec<String>,
    #[serde(rename = "type")]
    pub type_path: String,
    /// True when an adapter reads the type through `Spec::ctor_type` only and no recognizer
    /// `Tag` binds it; the frameworks test checks every other type has a tag.
    #[serde(default)]
    pub ctor_only: bool,
    #[serde(default)]
    pub attrs: BTreeMap<String, String>,
}

/// A call whose result has an origin; `model_call` marks model requests and agent runs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceSpec {
    pub id: String,
    #[serde(deserialize_with = "one_or_many")]
    pub call: Vec<String>,
    pub origin: Option<Origin>,
    #[serde(default)]
    pub model_call: bool,
}

/// A dangerous call target.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SinkSpec {
    pub id: String,
    #[serde(deserialize_with = "one_or_many")]
    pub call: Vec<String>,
    pub kind: Sink,
    pub arg: Option<ArgSpec>,
    pub when: Option<WhenSpec>,
    #[serde(default)]
    pub destructive: bool,
    pub confidence: Option<Confidence>,
}

/// A version-gated fact about a framework (an API exists, a default has a value in a version
/// range). Adapters and rules query it by `id`; the engine never sees it as a sink, a source or
/// a type. `call` lists the paths the adapter recognizes the fact on (optional); `note` is free text.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureSpec {
    pub id: String,
    #[serde(default, deserialize_with = "one_or_many")]
    pub call: Vec<String>,
    pub note: Option<String>,
}

/// Whether a [`FeatureSpec`] holds for the scanned project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeatureStatus {
    /// The package is pinned inside the range, or the feature has no version gate.
    Applies,
    /// The package is pinned outside the range, or no such feature exists.
    DoesNotApply,
    /// The package version is unknown, so the feature is assumed; carries the evidence note.
    Assumed(String),
}

impl FeatureStatus {
    /// True for `Applies` and `Assumed`: the feature is kept by the version gate.
    #[must_use]
    pub fn holds(&self) -> bool {
        !matches!(self, Self::DoesNotApply)
    }
}

/// Method names that classify as a sink kind.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MethodSpec {
    pub id: String,
    #[serde(deserialize_with = "one_or_many")]
    pub method: Vec<String>,
    pub kind: Sink,
    /// A call to the method is a destructive operation (see `Spec::is_destructive_method`).
    #[serde(default)]
    pub destructive: bool,
    pub arg: Option<ArgSpec>,
    pub when: Option<WhenSpec>,
    pub confidence: Option<Confidence>,
}

/// A name hint: applies only to a call whose callee did not resolve, never over an exact
/// entry. The receiver matches when any `_`-delimited word of its last segment is listed.
/// `origin` makes the call a source, `kind` a sink (with `arg`/`when`/`confidence`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HintSpec {
    pub id: String,
    #[serde(deserialize_with = "one_or_many")]
    pub receiver: Vec<String>,
    #[serde(deserialize_with = "one_or_many")]
    pub method: Vec<String>,
    pub origin: Option<Origin>,
    pub kind: Option<Sink>,
    pub arg: Option<ArgSpec>,
    pub confidence: Option<Confidence>,
}

impl HintSpec {
    fn matches(&self, path: &str) -> bool {
        let mut parts = path.rsplit('.');
        let (Some(method), Some(receiver)) = (parts.next(), parts.next()) else {
            return false;
        };
        self.method.iter().any(|m| m == method)
            && receiver
                .to_ascii_lowercase()
                .split('_')
                .any(|word| self.receiver.iter().any(|r| r == word))
    }
}

/// What a sanitizer clears: the literal `all` or a list of sink kinds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Clears {
    All(String),
    Kinds(Vec<Sink>),
}

/// A call that clears taint.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SanitizerSpec {
    pub id: String,
    #[serde(deserialize_with = "one_or_many")]
    pub call: Vec<String>,
    pub clears: Clears,
}

/// A guard that constrains a value: when the guard passes (or, with `raises`, when the call
/// returns) the validated value is clean for every sink on that path.
///
/// `call` matches the resolved or written callee exactly; `method` matches a method name on a
/// receiver whose type is unknown. `arg` is the positional argument that is validated; without
/// it the receiver is (`x.isdigit()`). `raises` marks a call statement that raises on bad input
/// (`validate(x)`): every path after it is validated. `except_types` lists names of a second
/// argument that do not constrain (`isinstance(x, str)`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidatorSpec {
    pub id: String,
    #[serde(default, deserialize_with = "one_or_many")]
    pub call: Vec<String>,
    #[serde(default, deserialize_with = "one_or_many")]
    pub method: Vec<String>,
    pub arg: Option<usize>,
    #[serde(default)]
    pub raises: bool,
    #[serde(default, deserialize_with = "one_or_many")]
    pub except_types: Vec<String>,
}

/// A call whose result carries the listed inputs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PropagatorSpec {
    #[serde(deserialize_with = "one_or_many")]
    pub call: Vec<String>,
    pub from: Vec<String>,
    /// The result is derived from the inputs (a path, a decoded object) rather than a string
    /// that embeds them, so a secret input does not reach it.
    #[serde(default)]
    pub drops_secret: bool,
}

/// A call that runs a callable argument with other arguments of the same call
/// (`asyncio.to_thread(fn, x)`): position `callable` is the callable, and the positional
/// arguments from `forward_from` on become its positional arguments, in order.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InvokerSpec {
    pub id: String,
    /// Qualified or written callee names.
    #[serde(default, deserialize_with = "one_or_many")]
    pub call: Vec<String>,
    /// Method names on any receiver (`loop.run_in_executor`).
    #[serde(default, deserialize_with = "one_or_many")]
    pub method: Vec<String>,
    pub callable: usize,
    pub forward_from: usize,
    /// Keyword that names the callable instead (`Process(target=f, args=(x,))`).
    #[serde(default)]
    pub callable_keyword: Option<String>,
    /// Keyword whose tuple or list display holds the callable's positional arguments.
    #[serde(default)]
    pub args_keyword: Option<String>,
}

/// What an unresolved call does to taint (not applied yet).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UnknownCalls {
    #[default]
    Kill,
    Propagate,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
struct Raw {
    #[serde(default = "default_version")]
    version: u32,
    /// Ids removed from the spec built so far; only meaningful in an extension layer.
    #[serde(default)]
    disable: Vec<String>,
    #[serde(default)]
    types: Vec<Value>,
    #[serde(default)]
    sources: Vec<Value>,
    #[serde(default)]
    sinks: Vec<Value>,
    #[serde(default)]
    features: Vec<Value>,
    #[serde(default)]
    known_base_methods: Vec<Value>,
    #[serde(default)]
    hints: Vec<Value>,
    #[serde(default)]
    unambiguous_methods: Vec<Value>,
    #[serde(default)]
    adapter_paths: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    sanitizers: Vec<Value>,
    #[serde(default)]
    propagators: Vec<Value>,
    #[serde(default)]
    validators: Vec<Value>,
    #[serde(default)]
    invokers: Vec<Value>,
    unknown_calls: Option<UnknownCalls>,
}

fn default_version() -> u32 {
    1
}

/// A version-gated entry that applies only because the package version is unknown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssumedEntry {
    pub package: String,
    pub range: String,
    /// The `call`, `ctor` and `method` names of the entry.
    pub names: Vec<String>,
}

/// Applies the `package:` / `versions:` gate of each entry and strips both keys. An entry whose
/// package version is pinned outside the range is dropped; an unpinned one is kept and recorded.
fn gate(
    section: &str,
    values: Vec<Value>,
    versions: &Versions,
    assumed: &mut Vec<AssumedEntry>,
) -> Result<Vec<Value>, SpecError> {
    let mut kept = Vec::with_capacity(values.len());
    for mut value in values {
        let id = entry_id(&value).unwrap_or("?").to_owned();
        let fail = |what: String| SpecError(format!("spec {section} entry '{id}': {what}"));
        let Some(map) = value.as_mapping_mut() else {
            kept.push(value);
            continue;
        };
        let package = map.remove("package");
        let range = map.remove("versions");
        let (package, range) = match (package, range) {
            // `package:` alone gates nothing.
            (None | Some(Value::String(_)), None) => {
                kept.push(value);
                continue;
            }
            (Some(Value::String(package)), Some(Value::String(range))) => (package, range),
            _ => {
                return Err(fail(
                    "`versions` needs a string `package` and a string range".into(),
                ));
            }
        };
        let specifier = VersionSpecifiers::from_str(&range)
            .map_err(|err| fail(format!("bad `versions` '{range}': {err}")))?;
        match versions.applies(&package, &specifier) {
            Applies::No => continue,
            Applies::Yes => {}
            Applies::Unknown => {
                let names = ["call", "ctor", "method"]
                    .iter()
                    .filter_map(|key| value.get(key))
                    .flat_map(|names| match names {
                        Value::String(one) => vec![one.clone()],
                        Value::Sequence(many) => many
                            .iter()
                            .filter_map(|n| n.as_str().map(str::to_owned))
                            .collect(),
                        _ => Vec::new(),
                    })
                    .collect();
                assumed.push(AssumedEntry {
                    package,
                    range,
                    names,
                });
            }
        }
        kept.push(value);
    }
    Ok(kept)
}

/// The parsed, validated spec with its lookup indexes.
#[derive(Debug)]
pub struct Spec {
    pub types: Vec<TypeSpec>,
    pub sources: Vec<SourceSpec>,
    pub sinks: Vec<SinkSpec>,
    /// Version-gated facts that survived the gate; never indexed as sinks.
    pub features: Vec<FeatureSpec>,
    pub known_base_methods: Vec<MethodSpec>,
    pub unambiguous_methods: Vec<MethodSpec>,
    pub hints: Vec<HintSpec>,
    pub adapter_paths: BTreeMap<String, Vec<String>>,
    pub sanitizers: Vec<SanitizerSpec>,
    pub propagators: Vec<PropagatorSpec>,
    pub validators: Vec<ValidatorSpec>,
    pub invokers: Vec<InvokerSpec>,
    pub unknown_calls: UnknownCalls,
    /// Version-gated entries kept because the package version is not pinned.
    pub assumed: Vec<AssumedEntry>,
    /// Evidence note of each feature kept only because its package version is unknown.
    feature_assumed: HashMap<String, String>,
    sink_by_name: HashMap<String, Sink>,
    destructive: Vec<String>,
    destructive_methods: Vec<String>,
    model_call_suffixes: Vec<String>,
    ctor_type: HashMap<String, String>,
    known_base_method: HashMap<String, Sink>,
    unambiguous_method: HashMap<String, Sink>,
}

/// Deserializes each entry of a section; an error names the section and the entry id.
fn entries<T: DeserializeOwned>(section: &str, values: Vec<Value>) -> Result<Vec<T>, SpecError> {
    values
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            let id = value
                .get("id")
                .and_then(Value::as_str)
                .map_or_else(|| format!("#{index}"), str::to_owned);
            serde_yaml::from_value(value)
                .map_err(|err| SpecError(format!("spec {section} entry '{id}': {err}")))
        })
        .collect()
}

fn check_ids<'a>(section: &str, ids: impl Iterator<Item = &'a str>) -> Result<(), SpecError> {
    let mut seen = HashSet::new();
    for id in ids {
        if id.is_empty() {
            return Err(SpecError(format!("spec {section}: entry with an empty id")));
        }
        if !seen.insert(id) {
            return Err(SpecError(format!("spec {section}: duplicate id '{id}'")));
        }
    }
    Ok(())
}

fn check_names(section: &str, id: &str, names: &[String]) -> Result<(), SpecError> {
    if names.is_empty() || names.iter().any(|name| name.trim().is_empty()) {
        return Err(SpecError(format!(
            "spec {section} entry '{id}': needs at least one non-empty name"
        )));
    }
    Ok(())
}

impl Spec {
    /// Parses and validates a spec document.
    pub fn parse(text: &str) -> Result<Self, SpecError> {
        let raw: Raw =
            serde_yaml::from_str(text).map_err(|err| SpecError(format!("spec: {err}")))?;
        Self::from_raw(raw, &Versions::default())
    }

    /// Builds the embedded spec with `layers` merged on top, in order. An entry with an
    /// existing `id` replaces it; `disable` removes entries. Errors name the layer's file.
    pub fn with_layers(layers: &[SpecLayer]) -> Result<Self, SpecError> {
        Self::with_layers_for(layers, &Versions::default())
    }

    /// Like [`Spec::with_layers`], keeping only the entries whose `package`/`versions` gate
    /// holds for the detected `versions` (an unpinned package keeps them).
    pub fn with_layers_for(layers: &[SpecLayer], versions: &Versions) -> Result<Self, SpecError> {
        let mut raw = embedded_raw()?;
        for layer in layers {
            raw = merge(raw, layer.raw.clone(), &layer.file)?;
        }
        Self::from_raw(raw, versions)
    }

    #[allow(clippy::too_many_lines)] // one flat list of per-section checks
    fn from_raw(mut raw: Raw, versions: &Versions) -> Result<Self, SpecError> {
        if raw.version != 1 {
            return Err(SpecError(format!(
                "spec: unsupported version {} (expected 1)",
                raw.version
            )));
        }
        let mut assumed = Vec::new();
        for (name, list) in [
            ("types", &mut raw.types),
            ("sources", &mut raw.sources),
            ("sinks", &mut raw.sinks),
            ("known_base_methods", &mut raw.known_base_methods),
            ("unambiguous_methods", &mut raw.unambiguous_methods),
            ("hints", &mut raw.hints),
            ("sanitizers", &mut raw.sanitizers),
            ("propagators", &mut raw.propagators),
            ("validators", &mut raw.validators),
        ] {
            *list = gate(name, std::mem::take(list), versions, &mut assumed)?;
        }
        // One feature at a time, so each assumed one is known by id.
        let mut feature_assumed = HashMap::new();
        let mut features_kept = Vec::new();
        for value in std::mem::take(&mut raw.features) {
            let id = entry_id(&value).unwrap_or("?").to_owned();
            let mut here = Vec::new();
            let kept = gate("features", vec![value], versions, &mut here)?;
            if let Some(entry) = here.first() {
                feature_assumed.insert(id, assumed_text(entry));
            }
            features_kept.extend(kept);
            assumed.extend(here);
        }
        let features: Vec<FeatureSpec> = entries("features", features_kept)?;
        check_ids("features", features.iter().map(|s| s.id.as_str()))?;
        for entry in &features {
            if entry.call.iter().any(|name| name.trim().is_empty()) {
                return Err(SpecError(format!(
                    "spec features entry '{}': empty name",
                    entry.id
                )));
            }
        }
        let types: Vec<TypeSpec> = entries("types", raw.types)?;
        let sources: Vec<SourceSpec> = entries("sources", raw.sources)?;
        let sinks: Vec<SinkSpec> = entries("sinks", raw.sinks)?;
        let known_base_methods: Vec<MethodSpec> =
            entries("known_base_methods", raw.known_base_methods)?;
        let unambiguous_methods: Vec<MethodSpec> =
            entries("unambiguous_methods", raw.unambiguous_methods)?;
        let hints: Vec<HintSpec> = entries("hints", raw.hints)?;
        check_ids("hints", hints.iter().map(|s| s.id.as_str()))?;
        if let Some(bad) = hints
            .iter()
            .find(|h| h.origin.is_some() == h.kind.is_some())
        {
            return Err(SpecError(format!(
                "spec hints entry '{}': set exactly one of `origin` and `kind`",
                bad.id
            )));
        }
        let sanitizers: Vec<SanitizerSpec> = entries("sanitizers", raw.sanitizers)?;
        let propagators: Vec<PropagatorSpec> = entries("propagators", raw.propagators)?;
        let validators: Vec<ValidatorSpec> = entries("validators", raw.validators)?;
        check_ids("validators", validators.iter().map(|s| s.id.as_str()))?;
        let invokers: Vec<InvokerSpec> = entries("invokers", raw.invokers)?;
        check_ids("invokers", invokers.iter().map(|s| s.id.as_str()))?;
        for entry in &validators {
            if entry.call.is_empty() == entry.method.is_empty() {
                return Err(SpecError(format!(
                    "spec validators entry '{}': needs exactly one of `call` and `method`",
                    entry.id
                )));
            }
            if entry
                .call
                .iter()
                .chain(&entry.method)
                .any(|n| n.trim().is_empty())
            {
                return Err(SpecError(format!(
                    "spec validators entry '{}': empty name",
                    entry.id
                )));
            }
        }

        check_ids("sources", sources.iter().map(|s| s.id.as_str()))?;
        check_ids("sinks", sinks.iter().map(|s| s.id.as_str()))?;
        check_ids(
            "known_base_methods",
            known_base_methods.iter().map(|s| s.id.as_str()),
        )?;
        check_ids(
            "unambiguous_methods",
            unambiguous_methods.iter().map(|s| s.id.as_str()),
        )?;
        check_ids("sanitizers", sanitizers.iter().map(|s| s.id.as_str()))?;
        for entry in &types {
            check_names("types", &entry.type_path, &entry.ctor)?;
        }
        for entry in &sources {
            check_names("sources", &entry.id, &entry.call)?;
        }
        for entry in &sinks {
            check_names("sinks", &entry.id, &entry.call)?;
        }
        for entry in known_base_methods.iter().chain(&unambiguous_methods) {
            check_names("methods", &entry.id, &entry.method)?;
        }
        for entry in &sanitizers {
            check_names("sanitizers", &entry.id, &entry.call)?;
            if matches!(&entry.clears, Clears::All(word) if word != "all") {
                return Err(SpecError(format!(
                    "spec sanitizers entry '{}': `clears` must be `all` or a list of sink kinds",
                    entry.id
                )));
            }
        }
        for (index, entry) in propagators.iter().enumerate() {
            check_names("propagators", &format!("#{index}"), &entry.call)?;
            if let Some(bad) = entry.from.iter().find(|item| !valid_input(item)) {
                return Err(SpecError(format!(
                    "spec propagators entry #{index}: unknown input '{bad}' \
                     (receiver, args, kwargs or argN)"
                )));
            }
        }
        for (group, paths) in &raw.adapter_paths {
            check_names("adapter_paths", group, paths)?;
        }

        // Sinks match the exact qualified name; a later entry for a name wins.
        let mut sink_by_name = HashMap::new();
        let mut destructive = Vec::new();
        for entry in &sinks {
            for name in &entry.call {
                sink_by_name.insert(name.clone(), entry.kind);
                if entry.destructive && !destructive.contains(name) {
                    destructive.push(name.clone());
                }
            }
        }
        let destructive_methods = unambiguous_methods
            .iter()
            .filter(|entry| entry.destructive)
            .flat_map(|entry| entry.method.iter().cloned())
            .collect();
        let model_call_suffixes = sources
            .iter()
            .filter(|entry| entry.model_call)
            .flat_map(|entry| entry.call.iter().cloned())
            .collect();
        let ctor_type = types
            .iter()
            .flat_map(|entry| {
                entry
                    .ctor
                    .iter()
                    .map(|ctor| (ctor.clone(), entry.type_path.clone()))
            })
            .collect();
        let by_method = |list: &[MethodSpec]| {
            list.iter()
                .flat_map(|entry| entry.method.iter().map(|name| (name.clone(), entry.kind)))
                .collect()
        };
        Ok(Self {
            known_base_method: by_method(&known_base_methods),
            unambiguous_method: by_method(&unambiguous_methods),
            types,
            sources,
            sinks,
            features,
            known_base_methods,
            unambiguous_methods,
            hints,
            adapter_paths: raw.adapter_paths,
            sanitizers,
            propagators,
            validators,
            invokers,
            unknown_calls: raw.unknown_calls.unwrap_or_default(),
            assumed,
            feature_assumed,
            sink_by_name,
            destructive,
            destructive_methods,
            model_call_suffixes,
            ctor_type,
        })
    }

    /// The source hint for the written path of an unresolved call (`self.llm.predict`).
    #[must_use]
    pub fn hint_source(&self, path: &str) -> Option<(&HintSpec, Origin)> {
        self.hints
            .iter()
            .find_map(|h| h.origin.filter(|_| h.matches(path)).map(|o| (h, o)))
    }

    /// The sink hint for the written path of an unresolved call (`cur.execute`).
    #[must_use]
    pub fn hint_sink(&self, path: &str) -> Option<(&HintSpec, Sink)> {
        self.hints
            .iter()
            .find_map(|h| h.kind.filter(|_| h.matches(path)).map(|k| (h, k)))
    }

    /// Sink kind of an exact resolved qualified name (`os.system`, `eval`).
    #[must_use]
    pub fn sink_of(&self, qualname: &str) -> Option<Sink> {
        self.sink_by_name.get(qualname).copied()
    }

    /// Sink kind of a method called on a resolved, recognized base object.
    #[must_use]
    pub fn sink_of_method(&self, method: &str) -> Option<Sink> {
        self.known_base_method.get(method).copied()
    }

    /// Sink kind of a method whose callee did not resolve.
    #[must_use]
    pub fn sink_of_unambiguous_method(&self, method: &str) -> Option<Sink> {
        self.unambiguous_method.get(method).copied()
    }

    /// True when the sink entry `id` is in the spec (its version gate, if any, held).
    #[must_use]
    pub fn has_sink(&self, id: &str) -> bool {
        self.sinks.iter().any(|entry| entry.id == id)
    }

    /// Does the version-gated feature `id` hold? The gate dropped it when its package is pinned
    /// outside its range, so an absent id is `DoesNotApply`.
    #[must_use]
    pub fn feature_applies(&self, id: &str) -> FeatureStatus {
        if !self.features.iter().any(|f| f.id == id) {
            FeatureStatus::DoesNotApply
        } else if let Some(note) = self.feature_assumed.get(id) {
            FeatureStatus::Assumed(note.clone())
        } else {
            FeatureStatus::Applies
        }
    }

    /// The feature that lists `path` in its `call`, when it survived the version gate.
    #[must_use]
    pub fn feature_at(&self, path: &str) -> Option<&FeatureSpec> {
        self.features
            .iter()
            .find(|feature| feature.call.iter().any(|call| call == path))
    }

    /// Every spec entry for an exact qualified sink name, in file order.
    pub fn sink_rules<'a>(&'a self, qualname: &'a str) -> impl Iterator<Item = SinkRule<'a>> {
        self.sinks
            .iter()
            .filter(move |entry| entry.call.iter().any(|name| name == qualname))
            .map(|entry| SinkRule {
                arg: entry.arg.as_ref(),
                when: entry.when.as_ref(),
                confidence: entry.confidence,
            })
    }

    /// Every method entry of kind `kind` for `method`.
    pub fn method_rules<'a>(
        &'a self,
        method: &'a str,
        kind: Sink,
    ) -> impl Iterator<Item = SinkRule<'a>> {
        self.known_base_methods
            .iter()
            .chain(&self.unambiguous_methods)
            .filter(move |entry| entry.kind == kind && entry.method.iter().any(|m| m == method))
            .map(|entry| SinkRule {
                arg: entry.arg.as_ref(),
                when: entry.when.as_ref(),
                confidence: entry.confidence,
            })
    }

    /// True when `path` ends at a destructive sink, aligned on a dot boundary.
    #[must_use]
    pub fn is_destructive_call(&self, path: &str) -> bool {
        self.destructive
            .iter()
            .any(|entry| boundary_suffix(path, entry))
    }

    /// True when `method` is a destructive method name (the `unambiguous_methods` marked
    /// `destructive`), for a call on an object whose type is not known.
    #[must_use]
    pub fn is_destructive_method(&self, method: &str) -> bool {
        self.destructive_methods.iter().any(|name| name == method)
    }

    /// True when a written callee path ends at a model request or agent run.
    #[must_use]
    pub fn is_model_call(&self, path: &str) -> bool {
        self.model_call_suffixes
            .iter()
            .any(|entry| boundary_suffix(path, entry))
    }

    /// The canonical type bound by an exact constructor path.
    #[must_use]
    pub fn ctor_type(&self, resolved: &str) -> Option<&str> {
        self.ctor_type.get(resolved).map(String::as_str)
    }

    /// The evidence note for a finding whose callee path hits an entry kept only because its
    /// package version is unknown. shortcut: matches the written callee against the entry's
    /// names by dot-aligned suffix; `imported` says whether the scanned file imports a root
    /// module, so a bare `Agent` never earns a note about a framework the file does not use.
    #[must_use]
    pub fn assumed_note(&self, callee: &str, imported: impl Fn(&str) -> bool) -> Option<String> {
        let callee = callee.trim();
        self.assumed
            .iter()
            .find(|entry| {
                entry.names.iter().any(|n| {
                    (boundary_suffix(callee, n) || boundary_suffix(n, callee))
                        && imported(n.split('.').next().unwrap_or(n))
                })
            })
            .map(assumed_text)
    }

    /// The paths of an adapter lookup group; empty when the group is absent.
    #[must_use]
    pub fn adapter_paths(&self, group: &str) -> &[String] {
        self.adapter_paths.get(group).map_or(&[], Vec::as_slice)
    }
}

fn assumed_text(entry: &AssumedEntry) -> String {
    format!(
        "version of {} unknown; rule assumes {}",
        entry.package, entry.range
    )
}

fn valid_input(item: &str) -> bool {
    matches!(item, "receiver" | "args" | "kwargs")
        || item
            .strip_prefix("arg")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// True when `qualname` ends with `entry` aligned on a dot-segment boundary.
#[must_use]
pub fn boundary_suffix(qualname: &str, entry: &str) -> bool {
    match qualname.len().checked_sub(entry.len()) {
        None => false,
        Some(offset) => {
            let aligned = offset == 0
                || qualname
                    .as_bytes()
                    .get(offset.wrapping_sub(1))
                    .is_some_and(|byte| *byte == b'.');
            aligned && qualname.ends_with(entry)
        }
    }
}

/// A validated extension of the spec: the `spec:` section of one rule file or pack.
#[derive(Clone, Debug)]
pub struct SpecLayer {
    file: String,
    raw: Raw,
}

impl SpecLayer {
    /// Parses and validates the `spec:` value of `file`; an error names the file and entry id.
    pub fn from_value(file: &str, value: Value) -> Result<Self, SpecError> {
        let prefixed = |err: String| SpecError(format!("{file}: {err}"));
        let raw: Raw =
            serde_yaml::from_value(value).map_err(|err| prefixed(format!("spec: {err}")))?;
        Spec::from_raw(raw.clone(), &Versions::default()).map_err(|err| prefixed(err.0))?;
        Ok(Self {
            file: file.to_owned(),
            raw,
        })
    }
}

/// The embedded files merged into one raw spec. Each file is validated on its own, so an error
/// names the file and the entry id.
fn embedded_raw() -> Result<Raw, SpecError> {
    let mut merged: Option<Raw> = None;
    for (file, text) in EMBEDDED_FILES {
        let raw: Raw = serde_yaml::from_str(text)
            .map_err(|err| SpecError(format!("embedded {file}: spec: {err}")))?;
        Spec::from_raw(raw.clone(), &Versions::default())
            .map_err(|err| SpecError(format!("embedded {file}: {}", err.0)))?;
        merged = Some(match merged {
            None => raw,
            Some(base) => append(base, raw),
        });
    }
    merged.ok_or_else(|| SpecError("embedded spec: no files".to_owned()))
}

/// Concatenates two embedded files. Unlike [`merge`] it never replaces: `types` entries share a
/// canonical `type` (several constructors build one class), and a duplicate id across files is
/// rejected by the validation of the merged spec.
fn append(mut base: Raw, layer: Raw) -> Raw {
    base.types.extend(layer.types);
    base.sources.extend(layer.sources);
    base.sinks.extend(layer.sinks);
    base.features.extend(layer.features);
    base.known_base_methods.extend(layer.known_base_methods);
    base.unambiguous_methods.extend(layer.unambiguous_methods);
    base.hints.extend(layer.hints);
    base.sanitizers.extend(layer.sanitizers);
    base.validators.extend(layer.validators);
    base.propagators.extend(layer.propagators);
    base.invokers.extend(layer.invokers);
    base.adapter_paths.extend(layer.adapter_paths);
    base.unknown_calls = layer.unknown_calls.or(base.unknown_calls);
    base
}

fn entry_id(value: &Value) -> Option<&str> {
    value.get("id").and_then(Value::as_str)
}

/// Replaces entries with the same key in place and appends the rest.
fn upsert(base: &mut Vec<Value>, layer: Vec<Value>, key: fn(&Value) -> Option<&str>) {
    for value in layer {
        let same = key(&value).and_then(|id| base.iter().position(|old| key(old) == Some(id)));
        match same {
            Some(index) => base[index] = value,
            None => base.push(value),
        }
    }
}

fn type_key(value: &Value) -> Option<&str> {
    value.get("type").and_then(Value::as_str)
}

/// Applies one layer on top of `base`: `disable` first, then replace-or-add by key.
fn merge(mut base: Raw, layer: Raw, file: &str) -> Result<Raw, SpecError> {
    for id in &layer.disable {
        let mut found = false;
        for list in [
            &mut base.sources,
            &mut base.sinks,
            &mut base.features,
            &mut base.known_base_methods,
            &mut base.unambiguous_methods,
            &mut base.hints,
            &mut base.sanitizers,
            &mut base.validators,
        ] {
            let before = list.len();
            list.retain(|value| entry_id(value) != Some(id));
            found |= list.len() != before;
        }
        if !found {
            return Err(SpecError(format!(
                "{file}: spec disable: no entry with id '{id}'"
            )));
        }
    }
    upsert(&mut base.types, layer.types, type_key);
    upsert(&mut base.sources, layer.sources, entry_id);
    upsert(&mut base.sinks, layer.sinks, entry_id);
    upsert(&mut base.features, layer.features, entry_id);
    upsert(
        &mut base.known_base_methods,
        layer.known_base_methods,
        entry_id,
    );
    upsert(
        &mut base.unambiguous_methods,
        layer.unambiguous_methods,
        entry_id,
    );
    upsert(&mut base.hints, layer.hints, entry_id);
    upsert(&mut base.sanitizers, layer.sanitizers, entry_id);
    upsert(&mut base.validators, layer.validators, entry_id);
    base.propagators.extend(layer.propagators);
    base.invokers.extend(layer.invokers);
    base.adapter_paths.extend(layer.adapter_paths);
    base.unknown_calls = layer.unknown_calls.or(base.unknown_calls);
    Ok(base)
}

thread_local! {
    /// The spec of the scan running on this thread, set by [`scoped`].
    static SCOPE: RefCell<Option<Arc<Spec>>> = const { RefCell::new(None) };
}

/// Runs `body` with `spec` as the effective spec of this thread, then restores the previous one.
pub fn scoped<R>(spec: Arc<Spec>, body: impl FnOnce() -> R) -> R {
    struct Restore(Option<Arc<Spec>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            SCOPE.with(|scope| *scope.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(SCOPE.with(|scope| scope.borrow_mut().replace(spec)));
    body()
}

/// The effective spec: the one of the enclosing [`scoped`] call, else the embedded Python spec.
#[must_use]
pub fn python() -> Arc<Spec> {
    // The embedded file is covered by `embedded_spec_parses`; a panic here cannot ship.
    #[allow(clippy::expect_used)]
    static PYTHON: LazyLock<Arc<Spec>> = LazyLock::new(|| {
        Arc::new(
            embedded_raw()
                .and_then(|raw| Spec::from_raw(raw, &Versions::default()))
                .expect("embedded spec files are valid"),
        )
    });
    SCOPE
        .with(|scope| scope.borrow().clone())
        .unwrap_or_else(|| Arc::clone(&PYTHON))
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::too_many_lines, clippy::assert_is_empty)]
mod tests {
    use super::*;

    fn err(text: &str) -> String {
        Spec::parse(text).expect_err("must fail").to_string()
    }

    #[test]
    fn features_are_gated_queried_and_never_sinks() {
        use crate::versions::{Known, Versions};
        let layer = |text: &str| {
            let value = serde_yaml::from_str(text).expect("yaml");
            SpecLayer::from_value("t.yaml", value).expect("layer")
        };
        let layers = [layer(
            "features:
  - {id: old, call: lib.old, package: lib, versions: '<2'}
  - {id: new, call: lib.new, package: lib, versions: '>=2'}
  - {id: unk, call: [other.a, other.b], package: other, versions: '>=1', note: n}
  - {id: plain}",
        )];
        let mut v = Versions::default();
        v.record("lib", Known::Exact("1.5".parse().expect("v")), "t");
        let spec = Spec::with_layers_for(&layers, &v).expect("spec");
        assert_eq!(spec.feature_applies("old"), FeatureStatus::Applies);
        assert_eq!(spec.feature_applies("new"), FeatureStatus::DoesNotApply);
        assert_eq!(spec.feature_applies("missing"), FeatureStatus::DoesNotApply);
        assert_eq!(spec.feature_applies("plain"), FeatureStatus::Applies);
        assert_eq!(
            spec.feature_applies("unk"),
            FeatureStatus::Assumed("version of other unknown; rule assumes >=1".to_owned())
        );
        assert!(spec.feature_applies("unk").holds() && !spec.feature_applies("new").holds());
        assert_eq!(
            spec.feature_at("lib.old").map(|f| f.id.as_str()),
            Some("old")
        );
        assert!(spec.feature_at("lib.new").is_none());
        // The evidence note of a finding on a feature's call path is unchanged.
        assert!(spec.assumed_note("other.b", |_| true).is_some());
        // Features are not sinks.
        assert!(spec.sink_of("lib.old").is_none() && !spec.has_sink("old"));
        assert!(err("version: 1\nfeatures:\n  - {id: a}\n  - {id: a}\n").contains("duplicate id"));
        assert!(
            err("version: 1\nfeatures:\n  - {id: a, kind: shell}\n").contains("features entry 'a'")
        );
        // An extension layer can disable a feature by id.
        let id = "langgraph.unbounded-recursion-default";
        assert!(python().feature_applies(id).holds());
        let off = [layer(&format!("disable: [{id}]"))];
        let spec = Spec::with_layers_for(&off, &Versions::default()).expect("spec");
        assert_eq!(spec.feature_applies(id), FeatureStatus::DoesNotApply);
    }

    #[test]
    fn version_gate_keeps_drops_and_assumes() {
        use crate::versions::{Known, Versions};
        let layer = |text: &str| {
            let value = serde_yaml::from_str(text).expect("yaml");
            SpecLayer::from_value("t.yaml", value).expect("layer")
        };
        let layers = [layer(
            "sinks:
  - {id: old, call: lib.old, kind: sql, package: Lib, versions: '<2'}
  - {id: new, call: lib.new, kind: sql, package: lib, versions: '>=2'}
  - {id: plain, call: lib.plain, kind: sql}",
        )];
        let mut v = Versions::default();
        v.record("lib", Known::Exact("1.5".parse().expect("v")), "t");
        let spec = Spec::with_layers_for(&layers, &v).expect("spec");
        assert!(spec.sink_of("lib.old").is_some() && spec.sink_of("lib.plain").is_some());
        // Embedded framework entries may be version-gated too; only this test's package counts.
        assert!(
            spec.sink_of("lib.new").is_none() && spec.assumed.iter().all(|a| a.package != "lib")
        );
        let spec = Spec::with_layers_for(&layers, &Versions::default()).expect("spec");
        assert!(spec.sink_of("lib.old").is_some() && spec.sink_of("lib.new").is_some());
        assert_eq!(
            spec.assumed_note("lib.new", |_| true).as_deref(),
            Some("version of lib unknown; rule assumes >=2")
        );
        assert!(spec.assumed_note("lib.plain", |_| true).is_none());
        // A file that does not import the package gets no note about it.
        assert!(spec.assumed_note("lib.new", |_| false).is_none());
        let bad = serde_yaml::from_str("sinks: [{id: x, call: a, kind: sql, versions: '>=1'}]")
            .expect("yaml");
        assert!(SpecLayer::from_value("t.yaml", bad).is_err());
    }

    #[test]
    fn embedded_spec_parses() {
        assert!(python().sink_of("os.system").is_some());
        assert_eq!(python().unknown_calls, UnknownCalls::Kill);
    }

    #[test]
    fn full_schema_parses() {
        let spec = Spec::parse(
            "version: 1
types:
  - ctor: [a.A, a.B]
    type: a.A
    attrs: { x: a.X }
sinks:
  - id: s1
    call: [subprocess.run]
    kind: shell
    arg: { pos: 0, kw: args }
    when: { kw: shell, equals: true }
    confidence: medium
sanitizers:
  - { id: q, call: shlex.quote, clears: [shell] }
  - { id: c, call: [int, len], clears: all }
propagators:
  - { call: str, from: [arg0] }
unknown_calls: propagate
",
        )
        .expect("parses");
        assert_eq!(spec.unknown_calls, UnknownCalls::Propagate);
        assert_eq!(spec.ctor_type("a.B"), Some("a.A"));
        assert_eq!(
            spec.sinks[0].arg.as_ref().map(|a| a.pos.clone()),
            Some(vec![0])
        );
        assert_eq!(spec.sanitizers.len(), 2);
    }

    #[test]
    fn validators_parse_validate_and_merge() {
        let spec = Spec::parse(
            "version: 1\nvalidators:\n  - { id: v, call: re.match, arg: 1 }\n  - { id: m, method: isdigit }\n",
        )
        .expect("parses");
        assert_eq!(spec.validators.len(), 2);
        assert_eq!(spec.validators[0].arg, Some(1));
        assert!(err("version: 1\nvalidators:\n  - { id: v }\n").contains("exactly one of"));
        assert!(
            err("version: 1\nvalidators:\n  - { id: v, call: a, method: b }\n")
                .contains("exactly one of")
        );
        assert!(
            err("version: 1\nvalidators:\n  - { id: v, call: a }\n  - { id: v, call: b }\n")
                .contains("duplicate id")
        );
    }

    #[test]
    fn propagator_inputs_are_validated() {
        let msg = err("version: 1\npropagators:\n  - { call: str, from: [arg] }\n");
        assert!(msg.contains("unknown input 'arg'"), "{msg}");
    }

    #[test]
    fn when_equals_true_holds_for_true_and_dynamic_values() {
        let when = WhenSpec {
            kw: "shell".into(),
            equals: Some(true),
            absent_or: None,
        };
        assert!(when.holds(KwValue::Literal("True")));
        assert!(when.holds(KwValue::Dynamic));
        assert!(!when.holds(KwValue::Literal("False")));
        assert!(!when.holds(KwValue::Absent));
    }

    #[test]
    fn when_absent_or_false_holds_for_absent_and_false_only() {
        let when = WhenSpec {
            kw: "shell".into(),
            equals: None,
            absent_or: Some(false),
        };
        assert!(when.holds(KwValue::Absent));
        assert!(when.holds(KwValue::Literal("False")));
        assert!(!when.holds(KwValue::Literal("True")));
        assert!(!when.holds(KwValue::Dynamic));
    }

    #[test]
    fn arg_selects_by_position_or_keyword_and_empty_selects_none() {
        let arg = ArgSpec {
            pos: vec![0],
            kw: vec!["args".into()],
            head: false,
            receiver: false,
        };
        assert!(arg.selects(Some(0), None));
        assert!(arg.selects(None, Some("args")));
        assert!(!arg.selects(Some(1), None));
        assert!(!arg.selects(None, Some("timeout")));
        let none = ArgSpec {
            pos: vec![],
            kw: vec![],
            head: false,
            receiver: false,
        };
        assert!(!none.selects(Some(0), Some("args")));
    }

    #[test]
    fn embedded_subprocess_entries_split_on_shell() {
        let spec = python();
        let rules: Vec<_> = spec.sink_rules("subprocess.run").collect();
        assert_eq!(rules.len(), 2);
        assert!(
            rules
                .iter()
                .any(|r| r.confidence == Some(Confidence::Medium))
        );
        assert_eq!(spec.sink_rules("subprocess.getoutput").count(), 1);
    }

    #[test]
    fn bad_entries_name_the_id() {
        let msg = err("version: 1\nsinks:\n  - id: bad.kind\n    call: x\n    kind: nope\n");
        assert!(msg.contains("sinks entry 'bad.kind'"), "{msg}");
        let msg = err("version: 1\nsinks:\n  - id: no.call\n    call: []\n    kind: shell\n");
        assert!(msg.contains("'no.call'"), "{msg}");
        let msg =
            err("version: 1\nsinks:\n  - id: extra\n    call: x\n    kind: shell\n    arg2: 1\n");
        assert!(msg.contains("'extra'"), "{msg}");
        let msg = err(
            "version: 1\nsinks:\n  - { id: d, call: a, kind: shell }\n  - { id: d, call: b, kind: shell }\n",
        );
        assert!(msg.contains("duplicate id 'd'"), "{msg}");
        let msg = err("version: 1\nsanitizers:\n  - { id: san, call: a, clears: some }\n");
        assert!(msg.contains("'san'"), "{msg}");
        let msg = err("version: 2\n");
        assert!(msg.contains("version 2"), "{msg}");
    }

    #[test]
    fn boundary_suffix_is_dot_aligned() {
        assert!(boundary_suffix("a.b.run", "run"));
        assert!(boundary_suffix("run", "run"));
        assert!(!boundary_suffix("a.rerun", "run"));
    }

    /// Golden list: the tables the spec replaced, entry by entry.
    #[test]
    fn spec_holds_every_old_table_entry() {
        let spec = python();
        let sinks: &[(&str, Sink)] = &[
            ("os.system", Sink::Shell),
            ("os.popen", Sink::Shell),
            ("subprocess.run", Sink::Shell),
            ("subprocess.call", Sink::Shell),
            ("subprocess.check_call", Sink::Shell),
            ("subprocess.check_output", Sink::Shell),
            ("subprocess.Popen", Sink::Shell),
            ("subprocess.getoutput", Sink::Shell),
            ("subprocess.getstatusoutput", Sink::Shell),
            ("pty.spawn", Sink::Shell),
            ("asyncio.create_subprocess_shell", Sink::Shell),
            ("asyncio.create_subprocess_exec", Sink::Shell),
            ("commands.getoutput", Sink::Shell),
            ("eval", Sink::DynamicCode),
            ("exec", Sink::DynamicCode),
            ("compile", Sink::DynamicCode),
            ("__import__", Sink::DynamicCode),
            ("importlib.import_module", Sink::DynamicCode),
            ("importlib.reload", Sink::DynamicCode),
            ("marshal.loads", Sink::DynamicCode),
            ("sqlite3.Cursor.execute", Sink::Sql),
            ("sqlite3.Cursor.executemany", Sink::Sql),
            ("sqlite3.Cursor.executescript", Sink::Sql),
            ("mysql.connector.MySQLCursor.execute", Sink::Sql),
            ("psycopg2.cursor.execute", Sink::Sql),
            ("os.remove", Sink::Filesystem),
            ("os.removedirs", Sink::Filesystem),
            ("os.rmdir", Sink::Filesystem),
            ("os.unlink", Sink::Filesystem),
            ("os.rename", Sink::Filesystem),
            ("os.chmod", Sink::Filesystem),
            ("os.chown", Sink::Filesystem),
            ("os.makedirs", Sink::Filesystem),
            ("os.mkdir", Sink::Filesystem),
            ("shutil.rmtree", Sink::Filesystem),
            ("open", Sink::Filesystem),
            ("pathlib.Path.write_text", Sink::Filesystem),
            ("pathlib.Path.write_bytes", Sink::Filesystem),
            ("pathlib.Path.unlink", Sink::Filesystem),
            ("pathlib.Path.mkdir", Sink::Filesystem),
            ("os.fork", Sink::Other),
            ("socket.socket", Sink::Network),
            ("socket.create_connection", Sink::Network),
            ("urllib.request.urlopen", Sink::Network),
            ("urllib.request.urlretrieve", Sink::Network),
            ("requests.get", Sink::Network),
            ("requests.post", Sink::Network),
            ("requests.put", Sink::Network),
            ("requests.delete", Sink::Network),
            ("requests.head", Sink::Network),
            ("requests.patch", Sink::Network),
            ("requests.request", Sink::Network),
            ("http.client.HTTPConnection", Sink::Network),
            ("http.client.HTTPSConnection", Sink::Network),
            ("ftplib.FTP", Sink::Network),
            ("smtplib.SMTP", Sink::Network),
            ("telnetlib.Telnet", Sink::Network),
            ("httpx.request", Sink::Network),
            ("httpx.get", Sink::Network),
            ("httpx.post", Sink::Network),
            ("httpx.put", Sink::Network),
            ("httpx.delete", Sink::Network),
            ("httpx.head", Sink::Network),
            ("httpx.patch", Sink::Network),
            ("httpx.stream", Sink::Network),
            ("pickle.loads", Sink::Deserialization),
            ("pickle.load", Sink::Deserialization),
            ("pickle.Unpickler", Sink::Deserialization),
            ("cPickle.loads", Sink::Deserialization),
            ("cPickle.load", Sink::Deserialization),
            ("yaml.load", Sink::Deserialization),
            ("yaml.load_all", Sink::Deserialization),
            ("yaml.unsafe_load", Sink::Deserialization),
            ("dill.loads", Sink::Deserialization),
            ("marshal.load", Sink::Deserialization),
            ("shelve.open", Sink::Deserialization),
            ("logging.Logger.log", Sink::Log),
            ("logging.debug", Sink::Log),
            ("logging.info", Sink::Log),
            ("logging.warning", Sink::Log),
            ("logging.error", Sink::Log),
            ("logging.exception", Sink::Log),
            ("logging.critical", Sink::Log),
        ];
        for (name, kind) in sinks {
            assert_eq!(spec.sink_of(name), Some(*kind), "sink {name}");
        }
        // Old table plus the item-4 additions (3 warehouse clients and 3 git entries), the 2 names of
        // the CrewAI NL2SQL sink, the 8 of spec/frameworks/llamaindex.yaml and the Pydantic AI MCP
        // command sink (two entries, one per distribution name, one call). The version-gated
        // facts (CrewAI components, the pyautogen default, the LangChain gates) are `features`.
        // Plus the logger-instance receivers: 4 producers (logging.getLogger, structlog.get_logger,
        // structlog.getLogger, loguru.logger) times 8 methods. Plus the network client classes
        // (requests.Session, httpx.Client, httpx.AsyncClient, aiohttp.ClientSession) times
        // 7 methods, minus aiohttp's `stream`, plus the 2 httpx `stream` entries: 30. Plus 12
        // GitPython repository operations and 7 more pathlib receiver methods. Plus 13 high-impact
        // `other` sinks (money movement, pip), and the 7 template-compile
        // entries (Jinja2, Mako, Flask). Plus the 12 memory-store writes of spec/frameworks/memory.yaml.
        // Plus the 7 dispatch lookups (getattr and the globals/locals/vars namespaces, AGL308).
        // Plus the 37 AGL418 capability names (8 email, 7 remote shell, 22 browser script).
        assert_eq!(
            spec.sink_by_name.len(),
            sinks.len() + 6 + 2 + 8 + 1 + 4 * 8 + 30 + 12 + 7 + 13 + 7 + 12 + 7 + 37,
            "extra sinks in spec"
        );

        let destructive = [
            "os.remove",
            "os.removedirs",
            "os.rmdir",
            "os.unlink",
            "shutil.rmtree",
            "pathlib.Path.unlink",
            "pathlib.Path.rmdir",
        ];
        // Running a process or code, installing a package, renaming and chmod are not
        // destruction (they are capabilities, AGL418).
        for name in [
            "os.system",
            "subprocess.run",
            "asyncio.create_subprocess_exec",
            "eval",
            "exec",
            "compile",
            "__import__",
            "pip.main",
            "os.chmod",
            "os.rename",
        ] {
            assert!(!spec.is_destructive_call(name), "not destructive {name}");
        }
        for name in destructive {
            assert!(spec.is_destructive_call(name), "destructive {name}");
        }
        let high_impact = [
            "stripe.Refund.create",
            "stripe.Payout.create",
            "stripe.Transfer.create",
            "stripe.Refund.create_async",
            "stripe.Payout.create_async",
            "stripe.Transfer.create_async",
            "refunds.create",
            "payouts.create",
            "transfers.create",
            "paypalrestsdk.Payout.create",
        ];
        for name in high_impact {
            assert!(spec.is_destructive_call(name), "high-impact {name}");
        }
        // Method names (datastore wipes, cloud destruction, IAM) match whole, not by prefix.
        for method in [
            "flushall",
            "delete_bucket",
            "attach_user_policy",
            "drop_all",
        ] {
            assert!(spec.is_destructive_method(method), "method {method}");
        }
        for method in ["delete_bucket_tagging", "drop", "delete", "remove"] {
            assert!(!spec.is_destructive_method(method), "method {method}");
        }
        assert_eq!(spec.destructive_methods.len(), 8 + 11 + 15);
        assert_eq!(
            spec.destructive.len(),
            destructive.len() + high_impact.len()
        );

        let known: &[(&str, Sink)] = &[
            ("execute", Sink::Sql),
            ("executemany", Sink::Sql),
            ("executescript", Sink::Sql),
            ("loads", Sink::Deserialization),
            ("load", Sink::Deserialization),
            ("eval", Sink::DynamicCode),
            ("exec", Sink::DynamicCode),
            ("Popen", Sink::Shell),
            ("post", Sink::Network),
            ("put", Sink::Network),
            ("patch", Sink::Network),
            ("request", Sink::Network),
            ("remove", Sink::Filesystem),
            ("rmtree", Sink::Filesystem),
            ("unlink", Sink::Filesystem),
            ("rmdir", Sink::Filesystem),
            ("rename", Sink::Filesystem),
            ("chmod", Sink::Filesystem),
            ("write", Sink::Filesystem),
            ("writelines", Sink::Filesystem),
            ("write_text", Sink::Filesystem),
            ("write_bytes", Sink::Filesystem),
            ("evaluate", Sink::Other),
            ("evaluate_handle", Sink::Other),
            ("evaluateHandle", Sink::Other),
            ("add_init_script", Sink::Other),
            ("execute_script", Sink::Other),
            ("execute_async_script", Sink::Other),
        ];
        for (name, kind) in known {
            assert_eq!(spec.sink_of_method(name), Some(*kind), "method {name}");
        }
        assert_eq!(spec.known_base_method.len(), known.len());
        let unambiguous: &[(&str, Sink)] = &[
            ("executemany", Sink::Sql),
            ("executescript", Sink::Sql),
            ("rmtree", Sink::Filesystem),
            ("write_text", Sink::Filesystem),
            ("write_bytes", Sink::Filesystem),
            ("writelines", Sink::Filesystem),
            ("read_text", Sink::Filesystem),
            ("read_bytes", Sink::Filesystem),
            ("unlink", Sink::Filesystem),
            ("urlopen", Sink::Network),
        ];
        for (name, kind) in unambiguous {
            assert_eq!(spec.sink_of_unambiguous_method(name), Some(*kind), "{name}");
        }
        // Plus the 34 high-impact method names (`destructive_methods`) and the 8 AGL418 capability
        // methods (`methods.capability`).
        assert_eq!(spec.unambiguous_method.len(), unambiguous.len() + 34 + 8);

        let run = [
            "runner.run",
            "runner.run_sync",
            "runner.run_streamed",
            "agent.run",
            "agent.run_sync",
            "agent.run_stream",
            "chat.completions.create",
            "responses.create",
            "messages.create",
            "messages.stream",
            "messages.tool_runner",
        ];
        for name in run {
            assert!(spec.is_model_call(name), "run {name}");
        }
        // Plus the 12 LLMChain method paths (item 4) and the 12 LlamaIndex engine paths.
        assert_eq!(spec.model_call_suffixes.len(), run.len() + 12 + 12);

        let ctors = [
            "openai.OpenAI",
            "openai.resources.chat.completions.Completions",
            "openai.resources.responses.Responses",
            "anthropic.Anthropic",
            "anthropic.AsyncAnthropic",
            "anthropic.AnthropicBedrock",
            "anthropic.AsyncAnthropicBedrock",
            "anthropic.AnthropicVertex",
            "anthropic.AsyncAnthropicVertex",
            "anthropic.resources.messages.messages.Messages",
            "claude_agent_sdk.ClaudeSDKClient",
            "agents.Agent",
            "pydantic_ai.Agent",
            "langchain.agents.create_agent",
            "crewai.Agent",
            "crewai.Task",
            "crewai.Crew",
            "crewai.agent.Agent",
            "crewai.agent.core.Agent",
            "crewai.task.Task",
            "crewai.crew.Crew",
            "mcp.server.mcpserver.MCPServer",
            "fastmcp.FastMCP",
            "fastmcp.Client",
            "fastmcp.client.transports.StreamableHttpTransport",
            "fastmcp.client.transports.SSETransport",
            "agents.ShellTool",
            "agents.tool.ShellTool",
            "agents.ApplyPatchTool",
            "agents.tool.ApplyPatchTool",
            "agents.LocalShellTool",
            "agents.tool.LocalShellTool",
            "agents.ComputerTool",
            "agents.tool.ComputerTool",
            "agents.HostedMCPTool",
            "agents.tool.HostedMCPTool",
            "langchain_nvidia_ai_endpoints.ChatNVIDIA",
            "langchain_nvidia.ChatNVIDIA",
            "nemoguardrails.LLMRails",
            "nemoguardrails.Guardrails",
            "nemoguardrails.rails.llm.llmrails.LLMRails",
            "nemoguardrails.integrations.langchain.runnable_rails.RunnableRails",
            "mcp.server.fastmcp.FastMCP",
            "mcp.server.fastmcp.server.FastMCP",
            "fastmcp.server.FastMCP",
            "autogen.ConversableAgent",
            "autogen.AssistantAgent",
            "autogen.UserProxyAgent",
            "autogen.agentchat.ConversableAgent",
            "autogen.agentchat.AssistantAgent",
            "autogen.agentchat.UserProxyAgent",
            "autogen_agentchat.agents.AssistantAgent",
            "autogen_agentchat.agents.CodeExecutorAgent",
            "autogen_agentchat.teams.RoundRobinGroupChat",
            "autogen_agentchat.teams.SelectorGroupChat",
            "autogen_agentchat.teams.Swarm",
            "autogen_agentchat.teams.MagenticOneGroupChat",
            "autogen_agentchat.teams.GraphFlow",
            "semantic_kernel.Kernel",
            "fastmcp.server.server.FastMCP",
            "langgraph.prebuilt.create_react_agent",
            "langgraph.prebuilt.chat_agent_executor.create_react_agent",
            "mcp.server.Server",
            "mcp.server.lowlevel.Server",
            "mcp.server.lowlevel.server.Server",
            "pydantic_ai.toolsets.FunctionToolset",
            "pydantic_ai.FunctionToolset",
        ];
        for name in ctors {
            assert!(spec.ctor_type(name).is_some(), "ctor {name}");
        }
        // plus the 12 ctor names of spec/frameworks/llamaindex.yaml and the 8 of
        // spec/frameworks/web.yaml (read by their adapters, not listed above) plus its 2 jinja2.Environment ctors
        assert_eq!(spec.ctor_type.len(), ctors.len() + 12 + 8 + 2);
        assert_eq!(
            spec.ctor_type("anthropic.AsyncAnthropic"),
            Some("anthropic.Anthropic")
        );

        let groups: &[(&str, &[&str])] = &[
            (
                "openai-agents.run",
                &[
                    "agents.Runner.run",
                    "agents.Runner.run_sync",
                    "agents.Runner.run_streamed",
                ],
            ),
            (
                "openai-agents.tool-decorators",
                &["agents.function_tool", "agents.decorators.tool"],
            ),
            (
                "openai-agents.function-tool-classes",
                &["agents.FunctionTool", "agents.tool.FunctionTool"],
            ),
            (
                "openai-agents.hosted-tools",
                &[
                    "agents.web_search",
                    "agents.file_search",
                    "agents.code_interpreter",
                ],
            ),
            (
                "pydantic-ai.run",
                &[
                    "pydantic_ai.Agent.run",
                    "pydantic_ai.Agent.run_sync",
                    "pydantic_ai.Agent.run_stream",
                ],
            ),
            (
                "pydantic-ai.tools",
                &["pydantic_ai.Agent.tool", "pydantic_ai.Agent.tool_plain"],
            ),
            (
                "openai-direct.requests",
                &[
                    "openai.OpenAI.chat.completions.create",
                    "openai.OpenAI.responses.create",
                    "anthropic.Anthropic.messages.create",
                    "anthropic.Anthropic.messages.stream",
                    "anthropic.Anthropic.beta.messages.create",
                    "anthropic.Anthropic.beta.messages.stream",
                ],
            ),
            (
                "anthropic.tool-runner",
                &["anthropic.Anthropic.beta.messages.tool_runner"],
            ),
            (
                "anthropic.tool-decorators",
                &[
                    "anthropic.beta_tool",
                    "anthropic.beta_async_tool",
                    "anthropic.lib.tools.beta_tool",
                    "anthropic.lib.tools.beta_async_tool",
                ],
            ),
            ("claude-agent-sdk.query", &["claude_agent_sdk.query"]),
            (
                "claude-agent-sdk.options",
                &["claude_agent_sdk.ClaudeAgentOptions"],
            ),
            (
                "claude-agent-sdk.tool-decorators",
                &["claude_agent_sdk.tool"],
            ),
            (
                "claude-agent-sdk.sdk-server",
                &["claude_agent_sdk.create_sdk_mcp_server"],
            ),
            (
                "claude-agent-sdk.hook-matcher",
                &["claude_agent_sdk.HookMatcher"],
            ),
            (
                "managed-agents.agents-create",
                &["anthropic.Anthropic.beta.agents.create"],
            ),
            (
                "managed-agents.sessions-create",
                &["anthropic.Anthropic.beta.sessions.create"],
            ),
        ];
        for (group, paths) in groups {
            assert_eq!(spec.adapter_paths(group), *paths, "group {group}");
        }
        // The old groups plus the NVIDIA ones (eight, see docs/frameworks/research-nvidia.md)
        // and the OpenAI Agents capability-tool ones (four, docs/frameworks/model-openai.md).
        // Plus four Pydantic AI groups of spec/frameworks/pydantic-ai.yaml not listed above,
        // and eight AutoGen and Semantic Kernel ones.
        assert_eq!(spec.adapter_paths.len(), groups.len() + 8 + 4 + 4 + 8);
    }

    fn layer(file: &str, yaml: &str) -> SpecLayer {
        SpecLayer::from_value(file, serde_yaml::from_str(yaml).expect("yaml")).expect("layer")
    }

    #[test]
    fn embedded_exact_entries_for_wrappers_and_warehouses() {
        let spec = python();
        assert!(spec.is_model_call("langchain.chains.llm.LLMChain.predict"));
        assert!(spec.is_model_call("langchain.chains.LLMChain.run"));
        for name in [
            "databricks.sdk.service.sql.StatementExecutionAPI.execute_statement",
            "google.cloud.bigquery.Client.query",
        ] {
            assert_eq!(spec.sink_of(name), Some(Sink::Sql), "{name}");
        }
        assert_eq!(spec.sink_of("git.Repo.clone_from"), Some(Sink::Network));
        assert_eq!(spec.sink_of("git.cmd.Git.execute"), Some(Sink::Shell));
    }

    #[test]
    fn hints_match_receiver_words_and_methods() {
        let spec = python();
        assert!(spec.hint_source("self.llm.predict").is_some());
        assert!(spec.hint_source("self.llm_chain.invoke").is_some());
        assert!(spec.hint_source("self.query_engine.query").is_some());
        // `feedback` contains `db` but is not the word `db`; `run` on a plain name is not hinted.
        assert!(spec.hint_sink("feedback.execute").is_none());
        assert!(spec.hint_source("llm").is_none());
        assert_eq!(
            spec.hint_sink("self.cursor.execute").map(|(_, k)| k),
            Some(Sink::Sql)
        );
        assert_eq!(
            spec.hint_sink("self.process.stdin.write").map(|(_, k)| k),
            Some(Sink::Shell)
        );
    }

    #[test]
    fn hint_needs_exactly_one_of_origin_and_kind() {
        let bad = "hints:\n  - id: h\n    receiver: llm\n    method: run\n";
        assert!(Spec::parse(bad).is_err_and(|e| e.to_string().contains("exactly one")));
    }

    #[test]
    fn exact_entry_wins_over_a_hint() {
        // `subprocess.run` is an exact sink; the hint for `shell`/`subprocess` receivers never
        // replaces it because hints are consulted only for an unresolved callee.
        let spec = python();
        assert_eq!(spec.sink_of("subprocess.run"), Some(Sink::Shell));
        assert!(
            spec.sink_rules("subprocess.run")
                .all(|r| r.confidence != Some(Confidence::Low))
        );
    }

    #[test]
    fn layers_add_replace_and_disable() {
        let packs = layer(
            "pack.yaml",
            "sinks: [{ id: mydb.run, call: mydb.run, kind: sql }]",
        );
        let user = layer(
            "user.yaml",
            "disable: [shell.os]
sinks: [{ id: mydb.run, call: mydb.exec, kind: sql }]
sanitizers: [{ id: mine, call: my_sanitize, clears: all }]",
        );
        let spec = Spec::with_layers(&[packs, user]).expect("merges");
        assert_eq!(
            spec.sink_of("mydb.exec"),
            Some(Sink::Sql),
            "later layer replaces"
        );
        assert_eq!(spec.sink_of("mydb.run"), None, "replaced entry is gone");
        assert_eq!(spec.sink_of("os.system"), None, "disabled");
        assert_eq!(
            spec.sink_of("subprocess.run"),
            Some(Sink::Shell),
            "embedded kept"
        );
        assert!(spec.sanitizers.iter().any(|s| s.id == "mine"));
    }

    #[test]
    fn layer_errors_name_file_and_id() {
        let bad = SpecLayer::from_value(
            "my.yaml",
            serde_yaml::from_str("sinks: [{ id: oops, call: x, kind: nope }]").expect("yaml"),
        );
        let message = bad.expect_err("must fail").to_string();
        assert!(
            message.contains("my.yaml") && message.contains("oops"),
            "{message}"
        );
        let unknown = Spec::with_layers(&[layer("my.yaml", "disable: [ghost]")])
            .expect_err("must fail")
            .to_string();
        assert!(
            unknown.contains("my.yaml") && unknown.contains("ghost"),
            "{unknown}"
        );
    }

    #[test]
    fn scoped_spec_is_visible_inside_only() {
        let custom = Spec::with_layers(&[layer("u.yaml", "disable: [shell.os]")]).expect("spec");
        scoped(Arc::new(custom), || {
            assert_eq!(python().sink_of("os.system"), None);
        });
        assert!(python().sink_of("os.system").is_some());
    }

    /// The merged embedded spec, one debug line per entry. `types`, `sources` and `hints` are
    /// sorted (their file of origin is free); every other list keeps its order.
    fn snapshot(spec: &Spec) -> String {
        use std::fmt::Write as _;
        fn lines<T: std::fmt::Debug>(name: &str, items: &[T], sort: bool, out: &mut String) {
            let mut each: Vec<String> = items.iter().map(|item| format!("{item:?}")).collect();
            if sort {
                each.sort();
            }
            for line in each {
                let _ = writeln!(out, "{name}: {line}");
            }
        }
        let mut out = String::new();
        lines("types", &spec.types, true, &mut out);
        lines("sources", &spec.sources, true, &mut out);
        lines("sinks", &spec.sinks, false, &mut out);
        lines("features", &spec.features, false, &mut out);
        lines(
            "known_base_methods",
            &spec.known_base_methods,
            false,
            &mut out,
        );
        lines(
            "unambiguous_methods",
            &spec.unambiguous_methods,
            false,
            &mut out,
        );
        lines("hints", &spec.hints, true, &mut out);
        lines("sanitizers", &spec.sanitizers, false, &mut out);
        lines("propagators", &spec.propagators, false, &mut out);
        lines("validators", &spec.validators, false, &mut out);
        lines("invokers", &spec.invokers, false, &mut out);
        let _ = writeln!(out, "adapter_paths: {:?}", spec.adapter_paths);
        let _ = writeln!(out, "unknown_calls: {:?}", spec.unknown_calls);
        let _ = writeln!(out, "assumed: {:?}", spec.assumed);
        out
    }

    /// The split of the embedded spec into files must not change the merged spec. Regenerate
    /// the fixture on purpose with `UPDATE_SPEC_SNAPSHOT=1`.
    #[test]
    fn embedded_spec_equals_snapshot() {
        let got = snapshot(&python());
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/embedded-spec.snap"
        );
        if std::env::var_os("UPDATE_SPEC_SNAPSHOT").is_some() {
            std::fs::write(path, &got).expect("write snapshot");
        }
        let want = std::fs::read_to_string(path).expect("read snapshot");
        for (index, (a, b)) in got.lines().zip(want.lines()).enumerate() {
            assert_eq!(a, b, "snapshot line {}", index + 1);
        }
        assert_eq!(got.lines().count(), want.lines().count());
    }
}
