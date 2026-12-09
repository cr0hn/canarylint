//! Adapter for Microsoft `AutoGen` (0.2, `AG2`, 0.4+) and `Semantic Kernel`.
//!
//! Modeled from `docs/frameworks/model-autogen-sk.md` (wheels read 2026-12-07):
//!
//! - Tools: `@agent.register_for_llm(...)` (0.2 / `AG2` 0.x) and
//!   `@kernel_function` (`Semantic Kernel`) mark the decorated function; all its
//!   parameters are model-controlled. Plain functions passed to
//!   `register_function(f, ...)`, `FunctionTool(f)` or `AssistantAgent(tools=[f])`
//!   are tools too (a function resolved in this file or through an import).
//! - Sources: `initiate_chat`, `generate_reply`, `run`, `on_messages`, team
//!   `run` and `Kernel.invoke*` results are model output (spec `adapter_paths`).
//! - Host code execution (`Fact::HostCodeExecution`, AGL415): `use_docker=False`,
//!   `executor="commandline-local"`, a local/Jupyter executor class, an `AG2` 1.x
//!   shell or code tool with no environment, and (pyautogen below 0.2.8 only, a
//!   version-gated spec marker) a `code_execution_config` with no `use_docker`.
//! - `human_input_mode="NEVER"` beside code execution is `Fact::PermissionChecksBypassed`.
//! - A 0.4+ team run whose team has neither `termination_condition` nor
//!   `max_turns` is a model invocation with no limit (AGL505, framework `autogen-team`).

use agentcanary_core::ir::{
    Fact, FunctionRef, LimitFact, LimitValue, LoopBound, Model, ModelInvocation, Origin, Tool,
    ToolParam,
};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::spec::{self, FeatureStatus};
use agentcanary_python::{Engine, Function};

use crate::recognize::{self, FileContext, Role, SeenCall};
use crate::{Adapter, AdapterInput, MarkMaps};

/// Spec feature, applying only when `pyautogen` is pinned below 0.2.8.
const NATIVE_EXEC_FEATURE: &str = "autogen.native-exec-default";

/// `AutoGen` and `Semantic Kernel` adapter.
#[derive(Debug)]
pub struct AutogenSkAdapter;

fn is_tool_decorator(effective: &str) -> bool {
    recognize::in_paths("autogen.register-for-llm", effective)
        || recognize::in_paths("sk.kernel-function", effective)
}

fn is_model_call(effective: &str) -> bool {
    recognize::in_paths("autogen.model-calls", effective)
        || recognize::in_paths("sk.model-calls", effective)
}

impl Adapter for AutogenSkAdapter {
    fn id(&self) -> &'static str {
        "autogen-sk"
    }

    fn mark(&self, engine: &mut Engine, context: &recognize::Context, marks: &MarkMaps) {
        for file in &context.files {
            for call in &file.calls {
                let effective = call.effective_path().unwrap_or_default();
                if call.role == Role::Decorator && is_tool_decorator(effective) {
                    if let Some(def_span) = call.function_span {
                        marks.mark_tool_function(engine, file.source, def_span);
                    }
                } else if is_model_call(effective) {
                    marks.mark_call_origin(engine, file.source, call.span, Origin::ModelOutput);
                }
            }
            let listed: Vec<(SourceId, Span)> = file
                .calls
                .iter()
                .flat_map(|call| listed_functions(engine, file, call))
                .map(|function| (function.source, function.span))
                .collect();
            for (source, span) in listed {
                marks.mark_tool_function(engine, source, span);
            }
        }
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        for file in &input.context.files {
            for call in &file.calls {
                let effective = call.effective_path().unwrap_or_default();
                match call.role {
                    Role::Decorator if is_tool_decorator(effective) => {
                        tool(input, file, call, effective, model);
                    }
                    Role::Plain | Role::BareExpr => surface(input, file, call, effective, model),
                    Role::Decorator => {}
                }
                for function in listed_functions(input.engine, file, call) {
                    listed_tool(input, file, call, function, model);
                }
            }
        }
    }
}

fn tool(
    input: &AdapterInput,
    file: &FileContext,
    call: &SeenCall,
    effective: &str,
    model: &mut Model,
) {
    let Some(def_span) = call.function_span else {
        return;
    };
    let Some(function) = input
        .engine
        .functions()
        .iter()
        .find(|f| f.source == file.source && f.span == def_span)
    else {
        return;
    };
    model.tools.push(Tool {
        span: call.span,
        source: file.source,
        framework: if recognize::in_paths("sk.kernel-function", effective) {
            "semantic-kernel"
        } else {
            "autogen"
        }
        .to_owned(),
        name: Some(function.name.clone()),
        function: Some(FunctionRef {
            source: file.source,
            span: def_span,
            name: function.name.clone(),
        }),
        params: function
            .parameters
            .iter()
            .filter(|p| p.name != "self" && p.name != "cls")
            .map(|p| ToolParam {
                name: p.name.clone(),
                annotation: p.annotation.clone(),
                // Both frameworks build the schema from the annotations.
                schema_constrained: p.annotation.is_some(),
            })
            .collect(),
        approval: None,
        destructive: false,
    });
}

/// The plain-function wrappers: `register_function(f, ...)`, `FunctionTool(f)`
/// and the `tools=[f]` list of an `AutoGen` 0.4+ `AssistantAgent`.
fn listed_functions<'e>(
    engine: &'e Engine,
    file: &FileContext,
    call: &SeenCall,
) -> Vec<&'e Function> {
    if call.role == Role::Decorator {
        return Vec::new();
    }
    let Some(effective) = call.effective_path() else {
        return Vec::new();
    };
    let refs = if effective.ends_with(".register_function") && effective.starts_with("autogen.") {
        file.function_refs(call, 1, &["f"])
    } else if effective.ends_with(".FunctionTool") && effective.starts_with("autogen_core.") {
        file.function_refs(call, 1, &["func"])
    } else if effective.ends_with(".AssistantAgent") && effective.starts_with("autogen_agentchat.")
    {
        file.function_refs(call, 0, &["tools"])
    } else {
        return Vec::new();
    };
    refs.into_iter()
        .filter_map(|(span, reference)| file.resolve_function(engine, &reference, span.start))
        .collect()
}

/// A plain function registered by wrapper: same entity as the decorator form.
fn listed_tool(
    input: &AdapterInput,
    file: &FileContext,
    call: &SeenCall,
    function: &Function,
    model: &mut Model,
) {
    let already = model.tools.iter().any(|tool| {
        tool.function
            .as_ref()
            .is_some_and(|f| f.source == function.source && f.span == function.span)
    });
    if already {
        return;
    }
    let def_file = input
        .context
        .files
        .iter()
        .find(|candidate| candidate.source == function.source)
        .unwrap_or(file);
    model.tools.push(Tool {
        span: call.span,
        source: file.source,
        framework: "autogen".to_owned(),
        name: Some(function.name.clone()),
        function: Some(FunctionRef {
            source: function.source,
            span: function.span,
            name: function.name.clone(),
        }),
        params: function
            .parameters
            .iter()
            .map(|p| ToolParam {
                name: p.name.clone(),
                annotation: p.annotation.clone(),
                schema_constrained: p.annotation.is_some(),
            })
            .collect(),
        approval: None,
        destructive: crate::pydantic_ai::function_is_destructive(input, def_file, function.span),
    });
}

/// `text` with whitespace and quotes removed, for literal-shape checks.
fn flat(text: Option<&str>) -> String {
    text.unwrap_or("")
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '"' && *c != '\'')
        .collect()
}

fn host_exec(file: &FileContext, span: Span, mechanism: &str, model: &mut Model) {
    model.facts.push(Fact::HostCodeExecution {
        span,
        source: file.source,
        mechanism: mechanism.to_owned(),
    });
}

/// True only when `pyautogen` is pinned below 0.2.8; an unpinned project does not assume it.
fn native_exec_default_pinned() -> bool {
    spec::python().feature_applies(NATIVE_EXEC_FEATURE) == FeatureStatus::Applies
}

fn surface(
    input: &AdapterInput,
    file: &FileContext,
    call: &SeenCall,
    effective: &str,
    model: &mut Model,
) {
    if recognize::in_paths("autogen.agent-ctors", effective) {
        agent_ctor(file, call, model);
    } else if recognize::in_paths("autogen.local-executors", effective) {
        host_exec(file, call.span, effective, model);
    } else if recognize::in_paths("ag2.shell-tools", effective) {
        let environment = flat(call.kwarg_text(file, "environment"));
        if environment.is_empty() || environment.contains("LocalEnvironment") {
            host_exec(file, call.span, "local environment (no sandbox)", model);
        }
    } else if is_model_call(effective) {
        invocation(input, file, call, effective, model);
    }
}

fn agent_ctor(file: &FileContext, call: &SeenCall, model: &mut Model) {
    let Some(span) = call.kwarg_span("code_execution_config") else {
        return;
    };
    let config = flat(file.text_of(span));
    if matches!(config.as_str(), "False" | "None") {
        return;
    }
    if config.contains("use_docker:False") {
        host_exec(file, span, "use_docker=False", model);
    } else if config.contains("executor:commandline-local") {
        host_exec(file, span, "executor=commandline-local", model);
    } else if !config.contains("use_docker")
        && !config.contains("executor")
        && native_exec_default_pinned()
    {
        host_exec(
            file,
            span,
            "code_execution_config without use_docker (native fallback before pyautogen 0.2.8)",
            model,
        );
    }
    // An explicit docker backend is a sandbox; the missing human gate is then the lesser risk.
    let docker = config.contains("use_docker:True") || config.contains("DockerCommandLine");
    if !docker && flat(call.kwarg_text(file, "human_input_mode")) == "NEVER" {
        model.facts.push(Fact::PermissionChecksBypassed {
            span: call.kwarg_span("human_input_mode").unwrap_or(call.span),
            source: file.source,
            mechanism: "human_input_mode=NEVER with code execution".to_owned(),
        });
    }
}

fn invocation(
    input: &AdapterInput,
    file: &FileContext,
    call: &SeenCall,
    effective: &str,
    model: &mut Model,
) {
    let team = recognize::in_paths("autogen.team-runs", effective);
    let framework = if team {
        "autogen-team"
    } else if effective.starts_with("semantic_kernel") {
        "semantic-kernel"
    } else {
        "autogen"
    };
    model.model_invocations.push(ModelInvocation {
        span: call.span,
        source: file.source,
        framework: framework.to_owned(),
        provider: None,
        in_loop: input
            .calls
            .get(&(file.source, call.span))
            .map_or(LoopBound::NotInLoop, |facts| facts.in_loop),
        limit: if team { team_limit(file, call) } else { None },
    });
}

/// The `termination_condition` or `max_turns` the team was built with, if any.
fn team_limit(file: &FileContext, call: &SeenCall) -> Option<LimitFact> {
    let root = call.path.as_deref()?.split('.').next()?;
    let ctor = file.call_at(file.ctor_value_span_at(root, call.span.start)?)?;
    ["termination_condition", "max_turns"]
        .into_iter()
        .find_map(|name| {
            let span = ctor.kwarg_span(name)?;
            (file.text_of(span) != Some("None")).then(|| LimitFact {
                name: name.to_owned(),
                value: LimitValue::Other,
                span,
            })
        })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use agentcanary_core::ir::{Fact, Model};
    use agentcanary_python::Engine;

    use crate::run_all;

    fn analyze(code: &str) -> Model {
        let mut engine = Engine::new();
        engine.add_file("app.py", code);
        run_all(&mut engine, &[])
    }

    fn mechanisms(model: &Model) -> Vec<&str> {
        model
            .facts
            .iter()
            .filter_map(|f| match f {
                Fact::HostCodeExecution { mechanism, .. } => Some(mechanism.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn use_docker_false_is_host_execution_and_never_is_bypass() {
        let model = analyze(
            "from autogen import UserProxyAgent\n\
             u = UserProxyAgent('u', human_input_mode='NEVER', \
             code_execution_config={'work_dir': 'w', 'use_docker': False})\n",
        );
        assert_eq!(mechanisms(&model), ["use_docker=False"], "{model:?}");
        assert!(
            model
                .facts
                .iter()
                .any(|f| matches!(f, Fact::PermissionChecksBypassed { .. })),
            "{model:?}"
        );
    }

    #[test]
    fn disabled_or_docker_execution_is_clean() {
        let model = analyze(
            "from autogen import UserProxyAgent\n\
             a = UserProxyAgent('a', human_input_mode='NEVER', code_execution_config=False)\n\
             b = UserProxyAgent('b', code_execution_config={'use_docker': True})\n",
        );
        assert!(model.facts.is_empty(), "{model:?}");
    }

    #[test]
    fn local_executors_are_host_execution() {
        let model = analyze(
            "from autogen.coding import LocalCommandLineCodeExecutor\n\
             from autogen_ext.code_executors.local import LocalCommandLineCodeExecutor as L4\n\
             a = LocalCommandLineCodeExecutor(work_dir='w')\n\
             b = L4()\n",
        );
        assert_eq!(mechanisms(&model).len(), 2, "{model:?}");
    }

    #[test]
    fn ag2_shell_tool_without_environment_is_host_execution() {
        let model = analyze(
            "from ag2.tools import SandboxShellTool\n\
             a = SandboxShellTool()\n\
             b = SandboxShellTool(environment=DockerEnvironment())\n",
        );
        assert_eq!(mechanisms(&model).len(), 1, "{model:?}");
    }

    #[test]
    fn tools_and_model_calls() {
        let model = analyze(
            "from autogen import AssistantAgent, UserProxyAgent\n\
             from semantic_kernel.functions import kernel_function\n\
             a = AssistantAgent('a')\n\
             u = UserProxyAgent('u')\n\
             @u.register_for_execution()\n\
             @a.register_for_llm(description='d')\n\
             def run(cmd: str) -> str:\n    return cmd\n\
             class P:\n    @kernel_function\n    def get(self, url: str) -> str:\n        return url\n\
             def go():\n    return u.initiate_chat(a, message='hi')\n",
        );
        let names: Vec<_> = model
            .tools
            .iter()
            .map(|t| (t.framework.as_str(), t.params.len()))
            .collect();
        assert_eq!(names, [("autogen", 1), ("semantic-kernel", 1)], "{model:?}");
        assert_eq!(model.model_invocations.len(), 1, "{model:?}");
    }

    #[test]
    fn team_limits() {
        let model = analyze(
            "from autogen_agentchat.teams import RoundRobinGroupChat\n\
             open_t = RoundRobinGroupChat([])\n\
             capped = RoundRobinGroupChat([], max_turns=3)\n\
             async def go():\n    await open_t.run(task='x')\n    await capped.run(task='y')\n",
        );
        let limits: Vec<_> = model
            .model_invocations
            .iter()
            .map(|i| (i.framework.as_str(), i.limit.is_some()))
            .collect();
        assert_eq!(
            limits,
            [("autogen-team", false), ("autogen-team", true)],
            "{model:?}"
        );
    }
}
