//! Normalized facts shared by all framework adapters and all rules.
//!
//! Adapters produce these facts from Python source; rules consume them. No
//! framework-specific or syntax-specific types cross this boundary.

use serde::{Deserialize, Serialize};

use crate::diagnostic::Confidence;
use crate::labels::labelled_enum;
use crate::model::{SourceId, Span};

// ---------- Origins, sinks and controls ----------

/// Where a tracked value comes from. The set is intentionally small: v1 tracks
/// the origins that the core rules need.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    /// A value the model produced: message content, parsed tool arguments, structured output.
    ModelOutput,
    /// A value returned by a tool executed for the agent.
    ToolResult,
    Secret,
    /// Text fetched from a URL, a file or another content source the application's user does not control.
    ExternalContent,
    /// Value passed by the user of the application (request input, function argument).
    UserInput,
    /// Input an HTTP client sent to the application's own API: a route handler's
    /// parameters or a web framework's request object.
    HttpInput,
    /// The analysis saw that a value reaches the sink but could not determine
    /// where it comes from. This is not a sanitized value: it means "unknown".
    Unknown,
}

bitflags::bitflags! {
    /// The set of origins a tracked value may carry. Empty means untracked
    /// ([`Origin::Unknown`]); compositions and branch joins take the union.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
    pub struct OriginSet: u8 {
        const MODEL_OUTPUT = 1;
        const TOOL_RESULT = 1 << 1;
        const SECRET = 1 << 2;
        const EXTERNAL_CONTENT = 1 << 3;
        const USER_INPUT = 1 << 4;
        /// Not an origin: some contributing source was inferred from a name hint
        /// (`spec: hints`), so a finding that depends on it is capped one confidence tier.
        const INFERRED = 1 << 5;
        const HTTP_INPUT = 1 << 6;
    }
}

impl OriginSet {
    /// The set holding one origin; [`Origin::Unknown`] is the empty set.
    #[must_use]
    pub const fn of(origin: Origin) -> Self {
        match origin {
            Origin::ModelOutput => Self::MODEL_OUTPUT,
            Origin::ToolResult => Self::TOOL_RESULT,
            Origin::Secret => Self::SECRET,
            Origin::ExternalContent => Self::EXTERNAL_CONTENT,
            Origin::UserInput => Self::USER_INPUT,
            Origin::HttpInput => Self::HTTP_INPUT,
            Origin::Unknown => Self::empty(),
        }
    }

    #[must_use]
    pub fn has(self, origin: Origin) -> bool {
        origin != Origin::Unknown && self.contains(Self::of(origin))
    }

    /// True when a name-hinted source contributed to the value.
    #[must_use]
    pub fn inferred(self) -> bool {
        self.contains(Self::INFERRED)
    }

    /// Every origin in the set, in [`Origin`] order.
    pub fn origins(self) -> impl Iterator<Item = Origin> {
        [
            Origin::ModelOutput,
            Origin::ToolResult,
            Origin::Secret,
            Origin::ExternalContent,
            Origin::UserInput,
            Origin::HttpInput,
        ]
        .into_iter()
        .filter(move |origin| self.has(*origin))
    }

    /// The first origin in [`Origin`] order, or [`Origin::Unknown`] when empty.
    #[must_use]
    pub fn first(self) -> Origin {
        self.origins().next().unwrap_or(Origin::Unknown)
    }
}

impl Serialize for OriginSet {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.bits().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for OriginSet {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from_bits_truncate(u8::deserialize(deserializer)?))
    }
}

impl From<Origin> for OriginSet {
    fn from(origin: Origin) -> Self {
        Self::of(origin)
    }
}

labelled_enum!(Origin {
    ModelOutput => "model-output",
    ToolResult => "tool-result",
    Secret => "secret",
    ExternalContent => "external-content",
    UserInput => "user-input",
    HttpInput => "http-input",
    Unknown => "unknown",
});

/// A dangerous or sensitive operation that untrusted values must not reach unchecked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Sink {
    Shell,
    DynamicCode,
    Sql,
    Filesystem,
    Network,
    Deserialization,
    /// A string compiled and rendered as a server-side template (Jinja2, Mako).
    Template,
    Log,
    /// Return value of a tool function (leaves the tool function toward the agent).
    ToolReturn,
    /// Assignment to a privileged instruction field (system prompt, developer message).
    Instruction,
    /// Model request content (leaves the application towards the model provider).
    ModelRequest,
    /// Agent memory or trace persistence.
    Persistence,
    /// A function or attribute looked up by a run-time name (`getattr(obj, name)`,
    /// `globals()[name]`): whoever supplies the name picks the code that runs.
    Dispatch,
    /// A generic sensitive operation outside the modelled sinks.
    Other,
}

labelled_enum!(Sink {
    Shell => "shell",
    DynamicCode => "dynamic-code",
    Sql => "sql",
    Filesystem => "filesystem",
    Network => "network",
    Deserialization => "deserialization",
    Template => "template",
    Log => "log",
    ToolReturn => "tool-return",
    Instruction => "instruction",
    ModelRequest => "model-request",
    Persistence => "persistence",
    Dispatch => "dispatch",
    Other => "other",
});

// ---------- Flows, entities and model ----------

/// How a tracked value travels from its origin to a sink.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FlowKind {
    /// The origin value flows into the sink directly, unchanged.
    Direct,
    /// The origin value is combined with other values (concatenation, f-string, format call).
    Composed,
    /// The origin value passes through the return value or parameter of a called function.
    ThroughCall,
    /// The origin value is passed as an argument to a function that reaches the sink.
    FunctionArgument,
    /// The origin value is returned by a function whose return value reaches the sink.
    FunctionReturn,
}

labelled_enum!(FlowKind {
    Direct => "direct",
    Composed => "composed",
    ThroughCall => "through-call",
    FunctionArgument => "function-argument",
    FunctionReturn => "function-return",
});

/// A value that travels from an origin into a sink.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Flow {
    pub origin: Origin,
    pub kind: FlowKind,
    pub sink: Sink,
    /// Span where the sink operation appears.
    pub sink_span: Span,
    /// Span where the origin appears.
    pub origin_span: Span,
    /// Source file where the flow was observed.
    pub source: SourceId,
    /// Strength of the evidence backing this flow.
    pub confidence: Confidence,
    /// Function whose call carries the flow, when the kind routes through one.
    pub function: Option<FunctionRef>,
    /// Set when the evidence is not proof: a name hint (not an exact spec entry or a resolved
    /// type), "inferred from name `x`", or an argv whose program is not a literal. Stable
    /// flow rules never report such a flow.
    #[serde(default)]
    pub inferred: Option<String>,
}

impl Flow {
    /// Builds a flow from its required facts, so callers never bind private
    /// fields by struct literal.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        origin: Origin,
        kind: FlowKind,
        sink: Sink,
        sink_span: Span,
        origin_span: Span,
        source: SourceId,
        confidence: Confidence,
        function: Option<FunctionRef>,
    ) -> Self {
        Self {
            origin,
            kind,
            sink,
            sink_span,
            origin_span,
            source,
            confidence,
            function,
            inferred: None,
        }
    }

    /// The same flow, noting the name hint it depends on.
    #[must_use]
    pub fn with_inferred(mut self, note: String) -> Self {
        self.inferred = Some(note);
        self
    }
}

/// An AI agent object declared in the analyzed code.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Agent {
    pub span: Span,
    pub source: SourceId,
    /// Framework that declared the agent, e.g. `openai-agents`.
    pub framework: String,
    pub name: Option<String>,
    /// What the agent can reach: its tools, handoff targets and MCP servers,
    /// as far as the adapter resolved them statically.
    #[serde(default)]
    pub links: Vec<AgentLink>,
}

/// One thing an agent can reach. `source` and `span` identify the target
/// entity: a [`Tool`], an [`Agent`] (its construction) or an [`McpServer`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentLink {
    Tool {
        source: SourceId,
        span: Span,
    },
    /// A handoff or sub-agent: the target agent's construction span.
    Handoff {
        source: SourceId,
        span: Span,
    },
    McpServer {
        source: SourceId,
        span: Span,
    },
    /// A framework-hosted tool with no implementation in the code (web search,
    /// file search); `kind` is its class as written in the framework.
    Hosted {
        source: SourceId,
        span: Span,
        kind: String,
    },
}

/// Reference to the function implementing a tool.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FunctionRef {
    pub source: SourceId,
    pub span: Span,
    /// Name of the implementing function.
    pub name: String,
}

/// One declared parameter of a tool.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ToolParam {
    pub name: String,
    /// Python type annotation as written, when annotated.
    pub annotation: Option<String>,
    /// True only when the framework validates the parameter through a recognized schema.
    pub schema_constrained: bool,
}

/// An approval observed on the path into a tool.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Approval {
    pub span: Span,
    pub source: SourceId,
    /// How the approval is enforced, e.g. `human-in-the-loop` or `policy`.
    pub mechanism: String,
}

/// A tool the agent can call.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Tool {
    pub span: Span,
    pub source: SourceId,
    /// Framework that declared the tool.
    pub framework: String,
    pub name: Option<String>,
    /// The implementing function, when statically known.
    pub function: Option<FunctionRef>,
    /// Declared parameters of the tool, in declaration order.
    pub params: Vec<ToolParam>,
    /// Approval observed on the path into the tool, when any.
    pub approval: Option<Approval>,
    /// True when the tool's implementation reaches a destructive operation
    /// (file deletion, a datastore or cloud wipe, moving money), as judged by the
    /// adapter. Running a process or code is not destructive (AGL418).
    pub destructive: bool,
}

/// Whether a model invocation sits inside a loop and whether that loop is bounded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LoopBound {
    Bounded,
    Unbounded,
    NotInLoop,
}

labelled_enum!(LoopBound {
    Bounded => "bounded",
    Unbounded => "unbounded",
    NotInLoop => "not-in-loop",
});

/// The concrete value of a loop or iteration bound. `f64` rules out `Eq`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LimitValue {
    Disabled,
    Number(f64),
    Other,
}

/// A bound observed on a loop or an iteration limit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LimitFact {
    /// Name of the bound, e.g. `max-iterations`.
    pub name: String,
    pub value: LimitValue,
    pub span: Span,
}

/// A call to a model provider made by the analyzed code.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModelInvocation {
    pub span: Span,
    pub source: SourceId,
    /// Framework or SDK making the call, e.g. `openai`.
    pub framework: String,
    pub provider: Option<String>,
    pub in_loop: LoopBound,
    /// Bound observed near the call, when any.
    pub limit: Option<LimitFact>,
}

/// An MCP server configured by the analyzed code.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct McpServer {
    pub span: Span,
    pub source: SourceId,
    /// Framework that configured the server.
    pub framework: String,
    /// Transport used by the server, e.g. `stdio` or `sse`.
    pub transport: Option<String>,
    /// Executable or command that starts the server, when known.
    pub executable: Option<String>,
    pub tls_verify_disabled: bool,
}

/// A guardrail wrapping a model invocation or an agent.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Guardrail {
    pub span: Span,
    pub source: SourceId,
    /// Framework that declared the guardrail.
    pub framework: String,
}

/// A note about a construct an adapter recognized but does not model.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CoverageNote {
    pub source: SourceId,
    /// Span of the construct, when known.
    pub span: Option<Span>,
    /// Framework the construct belongs to, when known.
    pub framework: Option<String>,
    /// Human-readable description of what is not modelled.
    pub message: String,
}

/// A structural fact about input validation, error handling or secret handling.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Fact {
    /// A validation check exists but its result is discarded, so input is unvalidated.
    ValidationDiscarded {
        span: Span,
        source: SourceId,
        function: Option<FunctionRef>,
    },
    /// A failure path degrades to allowing the operation instead of blocking it.
    FailOpen {
        span: Span,
        source: SourceId,
        /// Span of the operation the open failure allows.
        guarded_span: Span,
        /// True when the control was recognized by code structure (a
        /// guardrail, a raising validator, a project exception); false when
        /// only the handler message states that a control failed.
        structural: bool,
    },
    /// A secret value enters the tracked data flow.
    SecretSource {
        span: Span,
        source: SourceId,
        /// Kind of secret, e.g. `api-key`; never the secret content itself.
        kind: String,
    },
    /// A credential written in the source. The value is never part of this fact.
    HardcodedCredential {
        span: Span,
        source: SourceId,
        /// Name of the parameter or variable that holds the literal.
        parameter: String,
    },
    /// A client that makes network requests was configured to skip certificate verification.
    TlsVerificationDisabled {
        span: Span,
        source: SourceId,
        /// Qualified name of the client constructor.
        client: String,
    },
    /// A network or SDK call was configured with an explicit argument that disables its timeout.
    TimeoutDisabled {
        span: Span,
        source: SourceId,
        /// Qualified name of the call.
        call: String,
    },
    /// An explicit option turns off a limit the framework supports.
    LimitDisabled {
        span: Span,
        source: SourceId,
        /// Name of the option, as the framework documents it.
        limit: String,
    },
    /// An agent runtime is configured to approve every tool call without
    /// asking, with no hook or deny rule observed beside it.
    PermissionChecksBypassed {
        span: Span,
        source: SourceId,
        /// The option that bypasses the checks, e.g. `permission_mode=bypassPermissions`.
        mechanism: String,
    },
    /// A framework component is configured in a way its documentation or source shows to be
    /// unsafe for the detected package version (a dangerous knob enabled, an unsafe default).
    FrameworkRisk {
        span: Span,
        source: SourceId,
        framework: String,
        /// Stable check key, e.g. `crewai.code-interpreter-host`; a rule selects on it.
        check: String,
        /// What was found, e.g. `CodeInterpreterTool(unsafe_mode=True)`.
        detail: String,
    },
    /// A framework component that executes model-written code by design (an
    /// `eval`-driven query engine) is constructed, whatever feeds it.
    CodeExecutingComponent {
        span: Span,
        source: SourceId,
        /// The component as written in the framework, e.g. `PandasQueryEngine`.
        component: String,
    },
    /// An MCP server or client setting that turns off a protection the framework
    /// offers (`env-leak`).
    McpUnsafeConfig {
        span: Span,
        source: SourceId,
        /// Which MCP rule reads it: `env-leak`.
        kind: String,
        /// What is configured, in one sentence.
        detail: String,
    },
    /// A tool asks for human approval, but the run has no route to hand the
    /// request to a human (Pydantic AI: `DeferredToolRequests` not an output type).
    ApprovalUnroutable {
        span: Span,
        source: SourceId,
        framework: String,
    },
    /// A tool capability is configured with an option that removes its safeguard.
    UnsafeToolOption {
        span: Span,
        source: SourceId,
        framework: String,
        /// The option as written, e.g. `env=os.environ`.
        option: String,
        /// What the option lets the model or the remote side reach.
        effect: String,
    },
    /// Code the model writes is executed on the host (or in-process), with no sandbox.
    HostCodeExecution {
        span: Span,
        source: SourceId,
        /// What configures it, e.g. `use_docker=False` or the local executor class.
        mechanism: String,
    },
}

/// A parsed source file, addressed by its [`SourceId`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ModelSource {
    pub path: String,
    pub text: String,
}

/// Policy constraint facts applying to the whole analyzed project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    /// MCP executables the configuration explicitly allows; empty means unrestricted.
    pub allowed_mcp_executables: Vec<String>,
    /// True when the configuration requires an explicit run limit on agents.
    pub require_explicit_run_limit: bool,
}

/// All normalized facts extracted from a project: the single input of every rule.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Model {
    /// Indexed by position: `sources[i]` is the file with `SourceId(i)`.
    pub sources: Vec<ModelSource>,
    pub flows: Vec<Flow>,
    pub agents: Vec<Agent>,
    pub tools: Vec<Tool>,
    pub model_invocations: Vec<ModelInvocation>,
    pub mcp_servers: Vec<McpServer>,
    pub guardrails: Vec<Guardrail>,
    pub coverage: Vec<CoverageNote>,
    /// Structural facts observed across the project.
    pub facts: Vec<Fact>,
    /// Policy constraints configured for the project.
    pub policy: Policy,
}

impl Model {
    /// Returns the source file with the given id.
    #[must_use]
    pub fn source(&self, id: SourceId) -> Option<&ModelSource> {
        self.sources.get(id.0 as usize)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// Builds a model holding one of every entity across two sources.
    #[allow(clippy::too_many_lines)]
    fn sample_model() -> Model {
        let source0 = SourceId(0);
        let source1 = SourceId(1);
        let mut model = Model {
            sources: vec![
                ModelSource {
                    path: "src/main.py".to_owned(),
                    text: "import os\n".to_owned(),
                },
                ModelSource {
                    path: "src/tools.py".to_owned(),
                    text: "def run():\n".to_owned(),
                },
            ],
            flows: vec![Flow::new(
                Origin::UserInput,
                FlowKind::Composed,
                Sink::Shell,
                Span::new(12, 34),
                Span::new(4, 10),
                source0,
                Confidence::High,
                None,
            )],
            agents: vec![Agent {
                span: Span::new(0, 8),
                source: source0,
                framework: "openai-agents".to_owned(),
                name: Some("assistant".to_owned()),
                links: vec![AgentLink::Tool {
                    source: source1,
                    span: Span::new(2, 9),
                }],
            }],
            tools: vec![Tool {
                span: Span::new(2, 9),
                source: source1,
                framework: "pydantic-ai".to_owned(),
                name: None,
                function: Some(FunctionRef {
                    source: source1,
                    span: Span::new(20, 28),
                    name: "run".to_owned(),
                }),
                params: vec![ToolParam {
                    name: "query".to_owned(),
                    annotation: Some("str".to_owned()),
                    schema_constrained: false,
                }],
                approval: Some(Approval {
                    span: Span::new(30, 44),
                    source: source1,
                    mechanism: "human-in-the-loop".to_owned(),
                }),
                destructive: true,
            }],
            model_invocations: vec![ModelInvocation {
                span: Span::new(48, 60),
                source: source0,
                framework: "openai".to_owned(),
                provider: Some("anthropic".to_owned()),
                in_loop: LoopBound::Bounded,
                limit: Some(LimitFact {
                    name: "max-iterations".to_owned(),
                    value: LimitValue::Number(10.0),
                    span: Span::new(62, 70),
                }),
            }],
            mcp_servers: vec![McpServer {
                span: Span::new(72, 88),
                source: source0,
                framework: "mcp".to_owned(),
                transport: Some("stdio".to_owned()),
                executable: None,
                tls_verify_disabled: false,
            }],
            guardrails: vec![Guardrail {
                span: Span::new(90, 100),
                source: source0,
                framework: "openai-agents".to_owned(),
            }],
            coverage: vec![CoverageNote {
                source: source0,
                span: Some(Span::new(102, 110)),
                framework: Some("langchain".to_owned()),
                message: "unsupported construct: dynamic tool spec".to_owned(),
            }],
            facts: vec![
                Fact::ValidationDiscarded {
                    span: Span::new(112, 120),
                    source: source0,
                    function: None,
                },
                Fact::FailOpen {
                    span: Span::new(122, 130),
                    source: source0,
                    guarded_span: Span::new(132, 140),
                    structural: true,
                },
                Fact::SecretSource {
                    span: Span::new(142, 150),
                    source: source0,
                    kind: "api-key".to_owned(),
                },
                Fact::HardcodedCredential {
                    span: Span::new(152, 160),
                    source: source0,
                    parameter: "api_key".to_owned(),
                },
                Fact::TlsVerificationDisabled {
                    span: Span::new(162, 170),
                    source: source0,
                    client: "httpx.Client".to_owned(),
                },
                Fact::TimeoutDisabled {
                    span: Span::new(172, 180),
                    source: source0,
                    call: "openai.resources.chat.ChatCompletions.create".to_owned(),
                },
                Fact::LimitDisabled {
                    span: Span::new(182, 190),
                    source: source0,
                    limit: "max_turns".to_owned(),
                },
            ],
            policy: Policy {
                allowed_mcp_executables: vec!["uvx".to_owned()],
                require_explicit_run_limit: true,
            },
        };
        model.flows[0].function = Some(FunctionRef {
            source: source0,
            span: Span::new(36, 42),
            name: "build_command".to_owned(),
        });
        model
    }

    #[test]
    fn json_round_trip_preserves_model() {
        let model = sample_model();
        let json = serde_json::to_string(&model).unwrap();
        let parsed: Model = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, model);
    }

    #[test]
    fn source_lookup_finds_indexed_sources() {
        let model = sample_model();
        assert_eq!(
            model.source(SourceId(0)).map(|s| s.path.as_str()),
            Some("src/main.py")
        );
        assert_eq!(
            model.source(SourceId(1)).map(|s| s.path.as_str()),
            Some("src/tools.py")
        );
        assert!(model.source(SourceId(2)).is_none());
    }
}
