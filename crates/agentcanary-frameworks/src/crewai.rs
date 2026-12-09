//! Adapter for `CrewAI`.
//!
//! Verified against `docs/frameworks/research-agent-frameworks.md`
//! (`CrewAI` `crewai` 1.15.50, main branch as of 2026-12-06):
//!
//! - `Agent(...)`, `Task(...)` and `Crew(...)` from `crewai` are the
//!   entity constructors (`crewai/__init__.py:13`, `agent/core.py:279`,
//!   `task.py:290`, `crew.py:251+`; section 4.1, Verified).
//! - `tools=` on an `Agent` carries the agent's tool list (section 4.1,
//!   Verified), and `tools_requiring_approval=["name", ...]` gates the
//!   named tools behind a human approval (`agent/core.py:359-365`;
//!   section 4.5, Verified).
//! - `allow_delegation=True` injects the `Ask question to co-worker` /
//!   `Delegate work to co-worker` agent tools (section 4.3, Verified).
//!   The note records **no bound on delegation**, so the adapter emits a
//!   coverage note in `Model.coverage` and no `Guardrail`.
//! - `max_iter` (agent, default 25, `base_agent.py:285`, enforced by
//!   `has_reached_max_iterations` in `agent_utils.py:375`; section 4.6,
//!   Verified) is the limit fact. The field is a mandatory plain `int`
//!   with **no disabling value** (section 4.6: "no disable"), so this
//!   adapter never emits `Fact::LimitDisabled` (documented spec
//!   deviation: the note's Verified record contains no disabling value).
//! - `guardrail=` / `guardrails=` on a `Task` (`task.py:290`) or an
//!   `Agent` (`agent/core.py:472-484`) produce `Guardrail` entities
//!   (section 4.4, Verified).
//! - `@tool` from `crewai.tools` (`base_tool.py:713-780`; section 4.2,
//!   Verified) registers a tool function.
//!
//! Everything below matches the research note; anything else is not
//! recognized.

use agentcanary_core::diagnostic::Confidence;
use agentcanary_core::ir::{
    Approval, CoverageNote, Fact, Flow, FlowKind, FunctionRef, LimitFact, LimitValue, LoopBound,
    Model, ModelInvocation, Sink, Tool, ToolParam,
};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::spec::{self, FeatureStatus};
use agentcanary_python::Engine;

use crate::recognize::{self, FileContext, Role, SeenCall};
use crate::tool_classes::{self, ToolShapes};
use crate::{Adapter, AdapterInput, MarkMaps};

/// Framework name written on every entity.
const FRAMEWORK: &str = "crewai";

/// Verified constructor paths that produce entities.
const AGENT_CTOR: &str = "crewai.Agent";
const TASK_CTOR: &str = "crewai.Task";
const CREW_CTOR: &str = "crewai.Crew";
/// Verified tool decorator: `from crewai.tools import tool`.
const TOOL_DECORATOR: &str = "crewai.tools.tool";
/// Older and alternate import paths of the same decorator: crewai-tools
/// before 0.80 shipped `tool` itself (model doc section 1), and the
/// decorator lives in `crewai.tools.base_tool`.
const TOOL_DECORATOR_ALIASES: &[&str] = &[
    "crewai_tools.tool",
    "crewai.tools.base_tool.tool",
    "crewai_tools.tools.base_tool.tool",
];

/// True when `path` is a `@tool` decorator of any `CrewAI` era.
fn is_tool_decorator(path: Option<&str>) -> bool {
    path.is_some_and(|path| path == TOOL_DECORATOR || TOOL_DECORATOR_ALIASES.contains(&path))
}

/// Version-gated spec entries (spec/frameworks/crewai.yaml): present when the
/// detected package version has the component, or is unknown.
const CHECK_CODE_HOST: &str = "crewai.code-exec-host";
const CHECK_CODE_FALLBACK: &str = "crewai.code-exec-fallback";
const CHECK_FILE_TOOL: &str = "crewai.file-tool-unconfined";
const CHECK_NL2SQL: &str = "crewai.nl2sql-dml";
/// Tool classes and function wrappers: `BaseTool` subclasses and
/// `Tool(name=..., func=f)` (research note section 4.2). The
/// `crewai_tools` re-export is the legacy import of the same base class.
const TOOL_SHAPES: ToolShapes = ToolShapes {
    bases: &[
        "crewai.tools.BaseTool",
        "crewai.tools.base_tool.BaseTool",
        "crewai_tools.BaseTool",
        "crewai_tools.tools.base_tool.BaseTool",
    ],
    methods: tool_classes::RUN_METHODS,
    wrappers: &[
        "crewai.tools.Tool",
        "crewai.tools.base_tool.Tool",
        "crewai_tools.Tool",
    ],
};

/// `CrewAI` entity adapter.
#[derive(Debug)]
pub struct CrewAiAdapter;

impl Adapter for CrewAiAdapter {
    fn id(&self) -> &'static str {
        "crewai"
    }

    fn mark(&self, engine: &mut Engine, context: &recognize::Context, marks: &MarkMaps) {
        for file in &context.files {
            for call in &file.calls {
                // A `@tool`-decorated function's parameters are model
                // generated arguments: mark the implementing function.
                if call.role == Role::Decorator
                    && is_tool_decorator(call.effective_path())
                    && let Some(def_span) = call.function_span
                {
                    marks.mark_tool_function(engine, file.source, def_span);
                }
            }
            for tool in tool_classes::tool_impls(engine, context, file, &TOOL_SHAPES) {
                marks.mark_tool_function(engine, file.source, tool.def_span);
            }
        }
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        for file in &input.context.files {
            let decorated = decorated_tools(input.engine, file);
            for call in &file.calls {
                let Some(effective) = call.effective_path() else {
                    continue;
                };
                match call.role {
                    Role::Decorator => self.decorator(file, call, effective, input, model),
                    Role::Plain | Role::BareExpr => {
                        self.plain_call(file, call, effective, input, &decorated, model);
                    }
                }
            }
            for tool in tool_classes::tool_impls(input.engine, input.context, file, &TOOL_SHAPES) {
                if let Some(tool) = tool_classes::build_tool(input.engine, file, FRAMEWORK, &tool) {
                    model.tools.push(tool);
                }
            }
        }
    }
}

/// One `@tool`-decorated function of one file.
struct DecoratedTool {
    /// The function's name, as defined.
    name: String,
}

/// Tool decorators in one file, matched to the engine's function
/// registry by definition span.
fn decorated_tools(engine: &Engine, file: &FileContext) -> Vec<DecoratedTool> {
    let mut out = Vec::new();
    for call in file.calls_in_role(Role::Decorator) {
        if !is_tool_decorator(call.effective_path()) {
            continue;
        }
        let Some(def_span) = call.function_span else {
            continue;
        };
        let Some(function) = function_at(engine, file.source, def_span) else {
            continue;
        };
        out.push(DecoratedTool {
            name: function.name.clone(),
        });
    }
    out
}

impl CrewAiAdapter {
    /// Decorators: `@tool` tool registration.
    #[allow(clippy::unused_self)]
    fn decorator(
        &self,
        file: &FileContext,
        call: &SeenCall,
        effective: &str,
        input: &AdapterInput,
        model: &mut Model,
    ) {
        if !is_tool_decorator(Some(effective)) {
            return;
        }
        let Some(def_span) = call.function_span else {
            return;
        };
        let Some(function) = function_at(input.engine, file.source, def_span) else {
            return;
        };
        // The note verifies the function must have a docstring and type
        // annotations; the schema is built from the annotations.
        let schema_constrained = function
            .parameters
            .iter()
            .any(|parameter| parameter.annotation.is_some());
        let params: Vec<ToolParam> = function
            .parameters
            .iter()
            .map(|parameter| ToolParam {
                name: parameter.name.clone(),
                annotation: parameter.annotation.clone(),
                schema_constrained,
            })
            .collect();
        model.tools.push(Tool {
            span: call.span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
            name: Some(function.name.clone()),
            function: Some(FunctionRef {
                source: file.source,
                span: def_span,
                name: function.name.clone(),
            }),
            params,
            approval: None,
            destructive: function_is_destructive(file, def_span),
        });
        emit_tool_return_flows(input, file, call.span, def_span, model);
    }

    /// Plain calls: entity constructors and bound-value calls.
    #[allow(clippy::unused_self)]
    fn plain_call(
        &self,
        file: &FileContext,
        call: &SeenCall,
        effective: &str,
        input: &AdapterInput,
        decorated: &[DecoratedTool],
        model: &mut Model,
    ) {
        // The spec binds `crewai.agent.core.Agent` and the other module
        // paths to the same type as `crewai.Agent`.
        let ctor = spec::python().ctor_type(effective).map(str::to_owned);
        match ctor.as_deref() {
            Some(AGENT_CTOR) => {
                shipped_agent_risks(file, call, model);
                self.agent(file, call, input, decorated, model);
            }
            Some(TASK_CTOR) => self.task(file, call, input, model),
            Some(CREW_CTOR) => self.crew(file, call, model),
            _ => shipped_tool_risks(file, call, effective, model),
        }
    }

    /// `Agent(...)`: entity, tools, delegation coverage, `max_iter`
    /// limit.
    #[allow(clippy::unused_self)]
    fn agent(
        &self,
        file: &FileContext,
        call: &SeenCall,
        _input: &AdapterInput,
        decorated: &[DecoratedTool],
        model: &mut Model,
    ) {
        model.agents.push(agentcanary_core::ir::Agent {
            span: call.span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
            name: literal_kwarg(file, call, "role"),
            links: Vec::new(),
        });
        // `max_iter` is the iteration bound (Verified, section 4.6); a
        // huge value is a present bound, and the note documents no
        // disabling value, so no Fact::LimitDisabled is emitted.
        if let Some(span) = call.kwarg_span("max_iter")
            && let Some(number) = file.text_of(span).and_then(parse_number)
        {
            model.model_invocations.push(ModelInvocation {
                span: call.span,
                source: file.source,
                framework: FRAMEWORK.to_owned(),
                provider: None,
                in_loop: LoopBound::NotInLoop,
                limit: Some(LimitFact {
                    name: "max-iterations".to_owned(),
                    value: LimitValue::Number(number),
                    span,
                }),
            });
        }
        // `allow_delegation=True` injects delegation agent-tools; the
        // research note records no bound on delegation, so it surfaces
        // as a coverage note only (documented deviation from the
        // assignment's "Agent note in coverage" expectation, kept as a
        // coverage note rather than a Guardrail).
        if bool_kwarg(file, call, "allow_delegation") {
            model.coverage.push(CoverageNote {
                source: file.source,
                span: Some(call.span),
                framework: Some(FRAMEWORK.to_owned()),
                message: "recognized but not modeled: allow_delegation injects the Ask question / Delegate work co-worker tools; the research note records no bound on delegation.".to_owned(),
            });
        }
        let approved: Vec<String> = approved_tool_names(file, call);
        if let Some(span) = call.kwarg_span("tools") {
            for entry in tools_argument(file, span, decorated) {
                match entry {
                    // The entry names a `@tool`-decorated function: its
                    // Tool entity was pushed by the decorator handler, so
                    // only the approval is applied here.
                    ToolsEntry::Decorated { name } => {
                        if approved.contains(&name)
                            && let Some(tool) = model.tools.iter_mut().find(|tool| {
                                tool.source == file.source
                                    && tool.name.as_deref() == Some(name.as_str())
                            })
                        {
                            tool.approval = Some(Approval {
                                span: call.span,
                                source: file.source,
                                mechanism: "human-in-the-loop".to_owned(),
                            });
                        }
                    }
                    ToolsEntry::Named(mut tool) => {
                        if tool
                            .name
                            .as_deref()
                            .is_some_and(|name| approved.iter().any(|approved| approved == name))
                        {
                            tool.approval = Some(Approval {
                                span: call.span,
                                source: file.source,
                                mechanism: "human-in-the-loop".to_owned(),
                            });
                        }
                        model.tools.push(tool);
                    }
                }
            }
        }
        // Agent-level guardrail fallback (section 4.4).
        if call.kwarg_span("guardrail").is_some() || call.kwarg_span("guardrails").is_some() {
            model.guardrails.push(agentcanary_core::ir::Guardrail {
                span: call.span,
                source: file.source,
                framework: FRAMEWORK.to_owned(),
            });
        }
    }

    /// `Task(...)`: entity and its guardrail.
    #[allow(clippy::unused_self)]
    fn task(&self, file: &FileContext, call: &SeenCall, _input: &AdapterInput, model: &mut Model) {
        model.agents.push(agentcanary_core::ir::Agent {
            span: call.span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
            name: literal_kwarg(file, call, "description"),
            links: Vec::new(),
        });
        if call.kwarg_span("guardrail").is_some() || call.kwarg_span("guardrails").is_some() {
            model.guardrails.push(agentcanary_core::ir::Guardrail {
                span: call.span,
                source: file.source,
                framework: FRAMEWORK.to_owned(),
            });
        }
    }

    /// `Crew(...)`: entity.
    #[allow(clippy::unused_self)]
    fn crew(&self, file: &FileContext, call: &SeenCall, model: &mut Model) {
        model.agents.push(agentcanary_core::ir::Agent {
            span: call.span,
            source: file.source,
            framework: FRAMEWORK.to_owned(),
            name: None,
            links: Vec::new(),
        });
    }
}

/// Constructor paths of the shipped tools the risk checks look at.
const CODE_INTERPRETER: &[&str] = &[
    "crewai_tools.CodeInterpreterTool",
    "crewai_tools.tools.code_interpreter_tool.code_interpreter_tool.CodeInterpreterTool",
];
const FILE_TOOLS: &[&str] = &[
    "crewai_tools.FileWriterTool",
    "crewai_tools.FileReadTool",
    "crewai_tools.DirectoryReadTool",
    "crewai_tools.tools.file_writer_tool.file_writer_tool.FileWriterTool",
    "crewai_tools.tools.file_read_tool.file_read_tool.FileReadTool",
    "crewai_tools.tools.directory_read_tool.directory_read_tool.DirectoryReadTool",
];
const NL2SQL: &[&str] = &[
    "crewai_tools.NL2SQLTool",
    "crewai_tools.tools.nl2sql.nl2sql_tool.NL2SQLTool",
];

/// Check key of the `FrameworkRisk` fact read by AGL422.
pub const DELEGATION_CHECK: &str = "crewai.delegation-to-capability";

/// AGL422: a `CrewAI` agent that delegates (`allow_delegation=True`, or the attribute left out
/// on crewai < 0.60 pinned, where it defaulted to `True`) next to a co-worker agent of the same
/// file whose tool carries the AGL418 fact. Delegation hands work to every other agent of the
/// crew (`crew.py` `_add_delegation_tools`: `[agent for agent in self.agents if agent !=
/// task.agent]`), so the delegating agent drives the co-worker's tool. Runs after
/// `tool_capability::fill`.
pub(crate) fn delegation_risks(input: &AdapterInput, model: &mut Model) {
    let capable = capable_tools(model);
    if capable.is_empty() {
        return;
    }
    let default_on = matches!(
        spec::python().feature_applies("crewai.delegation-default-on"),
        FeatureStatus::Applies
    );
    let mut facts = Vec::new();
    for file in &input.context.files {
        let agents: Vec<&SeenCall> = file
            .calls
            .iter()
            .filter(|call| matches!(call.role, Role::Plain | Role::BareExpr))
            .filter(|call| {
                call.effective_path()
                    .is_some_and(|path| spec::python().ctor_type(path) == Some(AGENT_CTOR))
            })
            .collect();
        if agents.len() < 2 {
            continue;
        }
        // Each co-worker's capability tools, in words.
        let reach: Vec<(String, Vec<String>)> = agents
            .iter()
            .map(|agent| {
                let name = literal_kwarg(file, agent, "role")
                    .unwrap_or_else(|| "unnamed agent".to_owned());
                let tools = agent
                    .kwarg_span("tools")
                    .and_then(|span| file.list_of(span))
                    .unwrap_or_default()
                    .iter()
                    .filter_map(|element| {
                        let (tool, what) = capable
                            .iter()
                            .find(|(tool, _)| names_tool(input.engine, file, *element, tool))?;
                        let tool = tool.name.as_deref().unwrap_or("unnamed tool");
                        Some(format!("`{tool}` {what}"))
                    })
                    .collect();
                (name, tools)
            })
            .collect();
        for (index, agent) in agents.iter().enumerate() {
            let delegates = match agent.kwarg_span("allow_delegation") {
                Some(span) => file.text_of(span) == Some("True"),
                None => default_on,
            };
            if !delegates {
                continue;
            }
            let targets: Vec<String> = reach
                .iter()
                .enumerate()
                .filter(|(other, (_, tools))| *other != index && !tools.is_empty())
                .map(|(_, (name, tools))| format!("`{name}` (tool {})", tools.join(", tool ")))
                .collect();
            if targets.is_empty() {
                continue;
            }
            let name = reach.get(index).map_or("unnamed agent", |(name, _)| name);
            facts.push(Fact::FrameworkRisk {
                span: agent.span,
                source: file.source,
                framework: FRAMEWORK.to_owned(),
                check: DELEGATION_CHECK.to_owned(),
                detail: format!(
                    "agent `{name}` can delegate work to co-worker {}, with no human approval",
                    targets.join(", co-worker ")
                ),
            });
        }
    }
    model.facts.extend(facts);
}

/// `CrewAI` tools carrying the AGL418 fact, with the capability in words.
fn capable_tools(model: &Model) -> Vec<(&Tool, String)> {
    model
        .tools
        .iter()
        .filter(|tool| tool.framework == FRAMEWORK)
        .filter_map(|tool| {
            let detail = model.facts.iter().find_map(|fact| match fact {
                Fact::FrameworkRisk {
                    source,
                    span,
                    check,
                    detail,
                    ..
                } if *source == tool.source
                    && *span == tool.span
                    && check == crate::tool_capability::CHECK =>
                {
                    Some(detail)
                }
                _ => None,
            })?;
            // "tool `x` runs commands and no human approval ..." -> "runs commands".
            let what = detail
                .split_once("` ")
                .map_or(detail.as_str(), |(_, rest)| rest);
            let what = what
                .split_once(" and no human approval")
                .map_or(what, |(head, _)| head);
            Some((tool, what.to_owned()))
        })
        .collect()
}

/// True when the `tools=` element at `element` names `tool`: its `@tool` function or the class
/// whose `_run` implements it, written bare or instantiated (`MyTool()`), defined in this file or
/// in the module the element's import points at.
fn names_tool(engine: &Engine, file: &FileContext, element: Span, tool: &Tool) -> bool {
    let Some(written) = file.text_of(element).map(str::trim) else {
        return false;
    };
    let written = written.split_once('(').map_or(written, |(head, _)| head);
    let last = written.rsplit('.').next().unwrap_or(written);
    let Some(reference) = &tool.function else {
        return false;
    };
    let Some(function) = function_at(engine, reference.source, reference.span) else {
        return false;
    };
    let defined = function.class_path.last().unwrap_or(&function.name);
    if defined != last {
        return false;
    }
    if function.source == file.source {
        return true;
    }
    // Defined elsewhere: the element's import must point at the tool's module.
    file.classify(written, element.start)
        .and_then(|qualified| qualified.rsplit('.').nth(1).map(str::to_owned))
        .is_some_and(|module| {
            let path = engine.source_path(function.source);
            path.ends_with(&format!("/{module}.py"))
                || path.ends_with(&format!("/{module}/__init__.py"))
                || path == format!("{module}.py")
        })
}

/// Pushes one `FrameworkRisk` fact for `call`.
fn risk(file: &FileContext, call: &SeenCall, check: &str, detail: &str, model: &mut Model) {
    model.facts.push(Fact::FrameworkRisk {
        span: call.span,
        source: file.source,
        framework: FRAMEWORK.to_owned(),
        check: check.to_owned(),
        detail: detail.to_owned(),
    });
}

/// `Agent(allow_code_execution=True, ...)`: the agent switch that adds the
/// code interpreter tool (model doc section 3.1; no-op from crewai 1.14).
fn shipped_agent_risks(file: &FileContext, call: &SeenCall, model: &mut Model) {
    if !bool_kwarg(file, call, "allow_code_execution") {
        return;
    }
    let unsafe_mode = call
        .kwarg_span("code_execution_mode")
        .and_then(|span| file.literal_text(span))
        == Some("unsafe");
    let spec = spec::python();
    if unsafe_mode {
        if spec.feature_applies("crewai.agent-code-execution").holds() {
            risk(
                file,
                call,
                CHECK_CODE_HOST,
                "`Agent(allow_code_execution=True, code_execution_mode=\"unsafe\")` runs the \
                 code the model writes directly on the host",
                model,
            );
        }
    } else if spec
        .feature_applies("crewai.code-interpreter-fallback")
        .holds()
    {
        risk(
            file,
            call,
            CHECK_CODE_FALLBACK,
            "`Agent(allow_code_execution=True)` adds a code interpreter that falls back to an \
             escapable in-process sandbox when Docker is not available",
            model,
        );
    }
}

/// Shipped `crewai_tools` classes with a dangerous switch or an unsafe default
/// for the detected version (model doc sections 3.1 to 3.4).
fn shipped_tool_risks(file: &FileContext, call: &SeenCall, effective: &str, model: &mut Model) {
    let spec = spec::python();
    if CODE_INTERPRETER.contains(&effective) {
        if bool_kwarg(file, call, "unsafe_mode") {
            if spec.feature_applies("crewai.code-interpreter-host").holds() {
                risk(
                    file,
                    call,
                    CHECK_CODE_HOST,
                    "`CodeInterpreterTool(unsafe_mode=True)` runs the code the model writes \
                     directly on the host",
                    model,
                );
            }
        } else if spec
            .feature_applies("crewai.code-interpreter-fallback")
            .holds()
        {
            risk(
                file,
                call,
                CHECK_CODE_FALLBACK,
                "`CodeInterpreterTool` falls back to an escapable in-process sandbox when Docker \
                 is not available in this crewai-tools version",
                model,
            );
        }
    } else if FILE_TOOLS.contains(&effective) {
        let wide = call
            .kwarg_span("base_dir")
            .and_then(|span| file.literal_text(span))
            .is_some_and(|dir| matches!(dir.trim(), "/" | "\\"));
        if spec.feature_applies("crewai.file-tool-unconfined").holds() {
            risk(
                file,
                call,
                CHECK_FILE_TOOL,
                "this crewai-tools version lets the model choose any path: the file tool has no \
                 confinement before 1.14",
                model,
            );
        } else if wide {
            risk(
                file,
                call,
                CHECK_FILE_TOOL,
                "`base_dir` is the filesystem root, so the file tool confines nothing",
                model,
            );
        }
    } else if NL2SQL.contains(&effective) && bool_kwarg(file, call, "allow_dml") {
        risk(
            file,
            call,
            CHECK_NL2SQL,
            "`NL2SQLTool(allow_dml=True)` lets the model run INSERT, UPDATE, DELETE and DDL",
            model,
        );
    }
}

/// The tool names gated behind a human approval by
/// `tools_requiring_approval=["name", ...]`, from an inline list literal.
fn approved_tool_names(file: &FileContext, call: &SeenCall) -> Vec<String> {
    let Some(span) = call.kwarg_span("tools_requiring_approval") else {
        return Vec::new();
    };
    list_of_names(file, span)
}

/// Quoted or bare names of an inline list literal; the quotes are not
/// part of the name. Variable indirection is unresolved and yields
/// nothing.
fn list_of_names(file: &FileContext, span: Span) -> Vec<String> {
    let Some(text) = file.text_of(span) else {
        return Vec::new();
    };
    let Some(inner) = text
        .trim()
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    else {
        return Vec::new();
    };
    inner
        .split(',')
        .map(str::trim)
        .map(|part| part.trim_matches('"').trim_matches('\''))
        .filter(|part| {
            !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
        .map(str::to_owned)
        .collect()
}

/// True when a keyword argument carries `True`.
fn bool_kwarg(file: &FileContext, call: &SeenCall, name: &str) -> bool {
    call.kwarg_span(name)
        .is_some_and(|span| file.text_of(span) == Some("True"))
}

/// Tool entries of a `tools=` argument. An element naming a
/// `@tool`-decorated function of this file resolves to `Decorated`
/// (its entity comes from the decorator); any other statically written
/// element resolves to a name-only `Named` tool; a dynamic element
/// receives no entity.
fn tools_argument(file: &FileContext, span: Span, decorated: &[DecoratedTool]) -> Vec<ToolsEntry> {
    let Some(elements) = file.list_of(span) else {
        return Vec::new();
    };
    elements
        .iter()
        .filter_map(|element| {
            let written = file.text_of(*element)?;
            let last = written.rsplit('.').next().unwrap_or(written);
            if decorated.iter().any(|tool| tool.name == last) {
                Some(ToolsEntry::Decorated {
                    name: last.to_owned(),
                })
            } else if is_identifier_path(written) {
                Some(ToolsEntry::Named(Tool {
                    span: *element,
                    source: file.source,
                    framework: FRAMEWORK.to_owned(),
                    name: Some(written.to_owned()),
                    function: None,
                    params: Vec::new(),
                    approval: None,
                    destructive: false,
                }))
            } else {
                None
            }
        })
        .collect()
}

/// One `tools=` list element.
enum ToolsEntry {
    /// The element names a `@tool`-decorated function of this file.
    Decorated {
        /// The function's name.
        name: String,
    },
    /// A statically written reference the decorator handler cannot own,
    /// carried as a name-only tool.
    Named(Tool),
}

/// True when `text` is a dotted identifier path (a static reference).
fn is_identifier_path(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}

/// Numeric value of a literal integer/float text, or `None`.
fn parse_number(text: &str) -> Option<f64> {
    text.trim().parse().ok()
}

/// Literal text of a keyword argument, when it is a string literal.
fn literal_kwarg(file: &FileContext, call: &SeenCall, name: &str) -> Option<String> {
    let span = call.kwarg_span(name)?;
    file.literal_text(span).map(str::to_owned)
}

/// The engine function defined at `def_span` in `file`'s source.
fn function_at(
    engine: &Engine,
    source: SourceId,
    def_span: Span,
) -> Option<&agentcanary_python::Function> {
    engine
        .functions()
        .iter()
        .find(|function| function.source == source && function.span == def_span)
}

/// True when the function at `def_span` calls a destructive operation,
/// by the recognition pre-pass's classification of its calls.
fn function_is_destructive(file: &FileContext, def_span: Span) -> bool {
    file.calls
        .iter()
        .filter(|call| call.function_span == Some(def_span))
        .any(SeenCall::is_destructive)
}

/// One `Flow` per tracked origin in a tool implementation's returned
/// values: the registered tool hands the value to the model as its
/// result, so a secret origin inside it reaches the tool-return sink. The
/// returned expression's leaf spans come from `recognize::leaf_spans`
/// over the file's own parsed AST; a return with no tracked origin
/// produces no flow.
fn emit_tool_return_flows(
    input: &AdapterInput,
    file: &FileContext,
    call_span: Span,
    def_span: Span,
    model: &mut Model,
) {
    let Some(def) = function_at(input.engine, file.source, def_span) else {
        return;
    };
    let def_clone = def.clone();
    let return_spans: Vec<Span> = def_clone
        .returns(input.engine)
        .iter()
        .map(|returned| returned.span)
        .collect();
    for returned in return_spans {
        let Some(expr) = locate_return_expr(file, returned) else {
            continue;
        };
        for leaf in recognize::leaf_spans(expr) {
            if let Some(origins) = input.engine.leaf_origins(file.source, leaf) {
                for origin in origins.origins() {
                    model.flows.push(Flow::new(
                        origin,
                        FlowKind::Direct,
                        Sink::ToolReturn,
                        call_span,
                        leaf,
                        file.source,
                        Confidence::High,
                        None,
                    ));
                }
            }
        }
    }
}

/// The return expression node of the file's own parsed AST at `span`.
/// The walk visits only `FunctionDef` and `ClassDef` bodies, where
/// `return` statements legally live.
fn locate_return_expr<'a>(file: &'a FileContext, span: Span) -> Option<&'a ruff_python_ast::Expr> {
    fn suite<'a>(stack: &mut Vec<&'a ruff_python_ast::Stmt>, body: &'a [ruff_python_ast::Stmt]) {
        stack.extend(body.iter().rev());
    }
    let module = file.module.ast();
    let mut stack: Vec<&'a ruff_python_ast::Stmt> = Vec::new();
    suite(&mut stack, module.body.as_slice());
    let mut budget = 1_000_000;
    while let Some(stmt) = stack.pop() {
        budget -= 1;
        if budget == 0 {
            return None;
        }
        match stmt {
            ruff_python_ast::Stmt::FunctionDef(function) => suite(&mut stack, &function.body),
            ruff_python_ast::Stmt::ClassDef(class) => suite(&mut stack, &class.body),
            ruff_python_ast::Stmt::If(if_stmt) => {
                suite(&mut stack, &if_stmt.body);
                for clause in &if_stmt.elif_else_clauses {
                    suite(&mut stack, &clause.body);
                }
            }
            ruff_python_ast::Stmt::For(for_stmt) => {
                suite(&mut stack, &for_stmt.body);
                suite(&mut stack, &for_stmt.orelse);
            }
            ruff_python_ast::Stmt::While(while_stmt) => {
                suite(&mut stack, &while_stmt.body);
                suite(&mut stack, &while_stmt.orelse);
            }
            ruff_python_ast::Stmt::With(with_stmt) => suite(&mut stack, &with_stmt.body),
            ruff_python_ast::Stmt::Try(try_stmt) => {
                suite(&mut stack, &try_stmt.body);
                suite(&mut stack, &try_stmt.orelse);
                suite(&mut stack, &try_stmt.finalbody);
                for handler in &try_stmt.handlers {
                    let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                    suite(&mut stack, &handler.body);
                }
            }
            ruff_python_ast::Stmt::Return(statement) => {
                let Some(value) = statement.value.as_deref() else {
                    continue;
                };
                if usize::from(ruff_text_size::Ranged::range(value).start()) == span.start
                    && usize::from(ruff_text_size::Ranged::range(value).end()) == span.end
                {
                    return Some(value);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::{LimitValue, Sink};
    use agentcanary_python::Engine;

    use crate::run_all;

    fn analyze(code: &str) -> agentcanary_core::ir::Model {
        let mut engine = Engine::new();
        engine.add_file("app.py", code);
        run_all(&mut engine, &[])
    }

    #[test]
    fn aliased_import_recognized() {
        let model = analyze(
            "from crewai import Agent as CrewAgent\n\n\
             agent = CrewAgent(role=\"researcher\", goal=\"g\", backstory=\"b\", max_iter=10)\n",
        );
        assert_eq!(model.agents.len(), 1, "{model:?}");
        let agent = model.agents.first().unwrap();
        assert_eq!(agent.framework, "crewai");
        assert_eq!(agent.name.as_deref(), Some("researcher"));
        // max_iter is the limit fact.
        let invocation = model.model_invocations.first().unwrap();
        let limit = invocation.limit.as_ref().unwrap();
        assert_eq!(limit.name, "max-iterations");
        assert_eq!(limit.value, LimitValue::Number(10.0));
    }

    #[test]
    fn shadowed_import_not_recognized() {
        let model = analyze(
            "from crewai import Agent\n\n\
             Agent = dict\n\n\
             agent = Agent(role=\"r\", goal=\"g\", backstory=\"b\")\n",
        );
        assert!(
            model.agents.iter().all(|agent| agent.framework != "crewai"),
            "{model:?}"
        );
    }

    #[test]
    fn unsupported_construct_gives_coverage_note_only() {
        // Delegation with no documented bound: coverage only.
        let model = analyze(
            "from crewai import Agent\n\n\
             agent = Agent(role=\"r\", goal=\"g\", backstory=\"b\", allow_delegation=True)\n",
        );
        assert_eq!(model.agents.len(), 1, "{model:?}");
        assert_eq!(model.guardrails.len(), 0);
        assert!(
            model
                .coverage
                .iter()
                .any(|note| note.framework.as_deref() == Some("crewai")),
            "{model:?}"
        );
    }

    #[test]
    fn task_gives_agent_entity_and_guardrail() {
        let model = analyze(
            "from crewai import Task\n\n\
             task = Task(description=\"write\", guardrail=\"valid output\")\n",
        );
        assert_eq!(model.agents.len(), 1, "{model:?}");
        assert_eq!(model.guardrails.len(), 1, "{model:?}");
        assert_eq!(model.guardrails.first().unwrap().framework, "crewai");
    }

    #[test]
    fn crew_gives_agent_entity() {
        let model = analyze(
            "from crewai import Crew\n\n\
             crew = Crew(agents=[], tasks=[])\n",
        );
        assert_eq!(model.agents.len(), 1, "{model:?}");
        assert_eq!(model.agents.first().unwrap().framework, "crewai");
    }

    #[test]
    fn tools_argument_and_decorator_give_tools() {
        let model = analyze(
            "from crewai.tools import tool\n\
             from crewai import Agent\n\n\
             @tool\ndef fetch(url: str) -> str:\n    \
                 return url\n\n\
             agent = Agent(role=\"r\", goal=\"g\", backstory=\"b\", tools=[fetch])\n",
        );
        let tool = model
            .tools
            .iter()
            .find(|tool| tool.name.as_deref() == Some("fetch"))
            .unwrap();
        assert_eq!(tool.framework, "crewai");
        assert!(tool.function.is_some(), "{model:?}");
        assert_eq!(tool.params.len(), 1);
        assert!(tool.params.first().unwrap().schema_constrained);
        // Exactly one entity: the decorator owns it, the list does not duplicate.
        assert_eq!(model.tools.len(), 1, "{model:?}");
    }

    #[test]
    fn tools_requiring_approval_sets_tool_approval() {
        let model = analyze(
            "from crewai import Agent\n\n\
             agent = Agent(\n    \
                 role=\"r\",\n    \
                 goal=\"g\",\n    \
                 backstory=\"b\",\n    \
                 tools=[fetch_weather],\n    \
                 tools_requiring_approval=[\"fetch_weather\"],\n)\n",
        );
        let tool = model
            .tools
            .iter()
            .find(|tool| tool.name.as_deref() == Some("fetch_weather"))
            .unwrap();
        let approval = tool.approval.as_ref().unwrap();
        assert_eq!(approval.mechanism, "human-in-the-loop");
    }

    #[test]
    fn agent_guardrail_gives_guardrail_entity() {
        let model = analyze(
            "from crewai import Agent\n\n\
             agent = Agent(role=\"r\", goal=\"g\", backstory=\"b\", guardrail=\"safe\")\n",
        );
        assert_eq!(model.guardrails.len(), 1, "{model:?}");
        assert_eq!(model.guardrails.first().unwrap().framework, "crewai");
    }

    #[test]
    fn max_iter_never_produces_limit_disabled() {
        let model = analyze(
            "from crewai import Agent\n\n\
             agent = Agent(role=\"r\", goal=\"g\", backstory=\"b\", max_iter=999)\n",
        );
        let invocation = model.model_invocations.first().unwrap();
        let limit = invocation.limit.as_ref().unwrap();
        // A huge value is a present bound: the field has no disable.
        assert_eq!(limit.value, LimitValue::Number(999.0));
        assert!(
            !model
                .facts
                .iter()
                .any(|fact| matches!(fact, agentcanary_core::ir::Fact::LimitDisabled { .. })),
            "{model:?}"
        );
    }

    #[test]
    fn task_guardrail_on_agent_reaches_instruction_sink_when_used() {
        let model = analyze(
            "from crewai import Agent\n\n\
             agent = Agent(\n    \
                 role=\"r\",\n    \
                 goal=\"g\",\n    \
                 backstory=\"b\",\n)\n",
        );
        // No instruction field exists on the Verified surface: no flows.
        assert!(
            model
                .flows
                .iter()
                .all(|flow| flow.sink != Sink::Instruction),
            "{model:?}"
        );
        assert_eq!(model.agents.len(), 1);
    }

    fn delegation(model: &agentcanary_core::ir::Model) -> Vec<String> {
        model
            .facts
            .iter()
            .filter_map(|fact| match fact {
                agentcanary_core::ir::Fact::FrameworkRisk { check, detail, .. }
                    if check == super::DELEGATION_CHECK =>
                {
                    Some(detail.clone())
                }
                _ => None,
            })
            .collect()
    }

    const SHELL_TOOLS: &str = "import subprocess\n\
         from crewai import Agent\n\
         from crewai.tools import BaseTool, tool\n\n\
         @tool\ndef sh(command: str) -> str:\n    \
             return subprocess.run(command, shell=True).stdout\n\n\
         class Shell(BaseTool):\n    \
             name: str = \"shell\"\n    \
             description: str = \"d\"\n    \
             def _run(self, command: str) -> str:\n        \
                 return subprocess.run(command, shell=True).stdout\n\n";

    #[test]
    fn delegating_agent_next_to_a_capability_tool_is_reported() {
        let model = analyze(&format!(
            "{SHELL_TOOLS}lead = Agent(role=\"lead\", goal=\"g\", backstory=\"b\", allow_delegation=True)\n\
             ops = Agent(role=\"ops\", goal=\"g\", backstory=\"b\", tools=[sh])\n"
        ));
        let found = delegation(&model);
        assert_eq!(found.len(), 1, "{model:?}");
        assert!(
            found[0].contains("`lead`") && found[0].contains("`ops`"),
            "{found:?}"
        );
    }

    #[test]
    fn instantiated_tool_class_is_followed() {
        let model = analyze(&format!(
            "{SHELL_TOOLS}lead = Agent(role=\"lead\", goal=\"g\", backstory=\"b\", allow_delegation=True)\n\
             ops = Agent(role=\"ops\", goal=\"g\", backstory=\"b\", tools=[Shell()])\n"
        ));
        assert_eq!(delegation(&model).len(), 1, "{model:?}");
    }

    #[test]
    fn no_delegation_or_only_own_tools_is_quiet() {
        // Missing argument with no version pin: off (the default since crewai 0.60).
        let unset = analyze(&format!(
            "{SHELL_TOOLS}lead = Agent(role=\"lead\", goal=\"g\", backstory=\"b\")\n\
             ops = Agent(role=\"ops\", goal=\"g\", backstory=\"b\", tools=[sh])\n"
        ));
        assert!(delegation(&unset).is_empty(), "{unset:?}");
        // The delegating agent's own tool is not reached through delegation.
        let own = analyze(&format!(
            "{SHELL_TOOLS}lead = Agent(role=\"lead\", goal=\"g\", backstory=\"b\", tools=[sh], allow_delegation=True)\n\
             ops = Agent(role=\"ops\", goal=\"g\", backstory=\"b\")\n"
        ));
        assert!(delegation(&own).is_empty(), "{own:?}");
    }
}
