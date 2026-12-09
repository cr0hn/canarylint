//! Adapter for `LlamaIndex`.
//!
//! Verified against `docs/frameworks/model-llamaindex.md` (wheels read without installing,
//! legacy `llama-index` 0.9.48 and `llama-index-core` 0.10.0 to 0.14.26):
//!
//! - Tools (section 1): `FunctionTool.from_defaults(fn)` and `FunctionTool(fn)` implement the
//!   tool in `fn`; a `BaseToolSpec` subclass exposes the methods of `spec_functions`. The
//!   published `CodeInterpreterToolSpec`, `DatabaseToolSpec` and `RequestsToolSpec` run model
//!   code, SQL and requests with no knob (section 3.3).
//! - A tool body that waits for a `ctx.wait_for_event` is the framework's human-in-the-loop
//!   (section 4); nothing else in core asks for approval.
//! - Components that execute model-written code by design (`PandasQueryEngine`, section 3.1)
//!   are a fact whenever constructed; the version range lives in the spec `types`.
//! - `timeout=None` disables the workflow timeout (section 4); workflow agents have no
//!   iteration cap before core 0.12.47, which the spec `types` gate decides.
//!
//! shortcuts: a tool spec's `to_tool_list(spec_functions=[...])` is read by file text, not by
//! data flow; `FunctionTool(fn)` with a positional function is read from the call text.

use agentcanary_core::ir::{Approval, Fact, LoopBound, Model, ModelInvocation, Tool};
use agentcanary_core::spec;
use agentcanary_python::Engine;

use crate::recognize::{self, ClassRec, FileContext, Role, SeenCall};
use crate::tool_classes::{self, ToolImpl};
use crate::{Adapter, AdapterInput, MarkMaps};

const FRAMEWORK: &str = "llamaindex";

/// `FunctionTool.from_defaults(fn, ...)` and `FunctionTool(fn, ...)`, core and legacy.
const FUNCTION_TOOLS: &[&str] = &[
    "llama_index.core.tools.FunctionTool.from_defaults",
    "llama_index.core.tools.function_tool.FunctionTool.from_defaults",
    "llama_index.core.tools.FunctionTool",
    "llama_index.core.tools.function_tool.FunctionTool",
    "llama_index.tools.FunctionTool.from_defaults",
    "llama_index.tools.function_tool.FunctionTool.from_defaults",
];

/// Base classes whose `spec_functions` are tools.
const TOOL_SPEC_BASES: &[&str] = &[
    "llama_index.core.tools.tool_spec.base.BaseToolSpec",
    "llama_index.core.tools.BaseToolSpec",
    "llama_index.tools.tool_spec.base.BaseToolSpec",
];

/// A published tool spec whose methods are dangerous as shipped (section 3.3).
struct DangerousSpec {
    ctors: &'static [&'static str],
    name: &'static str,
}

const DANGEROUS_SPECS: &[DangerousSpec] = &[
    DangerousSpec {
        ctors: &[
            "llama_index.tools.code_interpreter.CodeInterpreterToolSpec",
            "llama_index.tools.code_interpreter.base.CodeInterpreterToolSpec",
        ],
        name: "CodeInterpreterToolSpec",
    },
    DangerousSpec {
        ctors: &[
            "llama_index.tools.database.DatabaseToolSpec",
            "llama_index.tools.database.base.DatabaseToolSpec",
        ],
        name: "DatabaseToolSpec",
    },
    DangerousSpec {
        ctors: &[
            "llama_index.tools.requests.RequestsToolSpec",
            "llama_index.tools.requests.base.RequestsToolSpec",
        ],
        name: "RequestsToolSpec",
    },
];

/// Constructors that take `timeout=`; `None` disables the workflow timeout.
const TIMEOUT_CTORS: &[&str] = &[
    "llama_index.core.workflow.Workflow",
    "llama_index.core.agent.workflow.FunctionAgent",
    "llama_index.core.agent.workflow.ReActAgent",
    "llama_index.core.agent.workflow.CodeActAgent",
    "llama_index.core.agent.workflow.AgentWorkflow",
];

/// Spec type of the workflow agents that have no iteration cap in the detected version.
const UNCAPPED_TYPE: &str = "llamaindex.UncappedWorkflowAgent";
const PANDAS_TYPE: &str = "llamaindex.PandasQueryEngine";

/// `LlamaIndex` adapter.
#[derive(Debug)]
pub struct LlamaIndexAdapter;

impl Adapter for LlamaIndexAdapter {
    fn id(&self) -> &'static str {
        "llamaindex"
    }

    fn mark(&self, engine: &mut Engine, context: &recognize::Context, marks: &MarkMaps) {
        for file in &context.files {
            for tool in tool_impls(engine, file) {
                marks.mark_tool_function(engine, file.source, tool.def_span);
            }
        }
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        let spec = spec::python();
        for file in &input.context.files {
            for tool in tool_impls(input.engine, file) {
                if let Some(mut built) =
                    tool_classes::build_tool(input.engine, file, FRAMEWORK, &tool)
                {
                    built.approval = approval(input.engine, file, &tool);
                    model.tools.push(built);
                }
            }
            for call in file.calls.iter().filter(|c| c.role != Role::Decorator) {
                let Some(path) = call.effective_path() else {
                    continue;
                };
                if let Some(entry) = DANGEROUS_SPECS.iter().find(|s| s.ctors.contains(&path))
                    && !restricted_to_safe_functions(file, entry.name)
                {
                    let tool = spec_tool(file, call, entry.name);
                    // Requests are not a capability AGL418 reports (searching and fetching is
                    // normal for agents).
                    let capability = match entry.name {
                        "CodeInterpreterToolSpec" => Some("executes code"),
                        "DatabaseToolSpec" => Some("writes to a database"),
                        _ => None,
                    };
                    match capability {
                        Some(capability) => {
                            crate::tool_capability::push_builtin(model, tool, capability);
                        }
                        None => model.tools.push(tool),
                    }
                }
                if spec.ctor_type(path) == Some(PANDAS_TYPE) {
                    model.facts.push(Fact::CodeExecutingComponent {
                        span: call.span,
                        source: file.source,
                        component: path.rsplit('.').next().unwrap_or(path).to_owned(),
                    });
                }
                let subclass = file.classes.iter().any(|class| {
                    call.path.as_deref() == Some(class.name.as_str())
                        && class.bases.iter().any(|base| {
                            base.effective_path()
                                .is_some_and(|base| TIMEOUT_CTORS.contains(&base))
                        })
                });
                if (TIMEOUT_CTORS.contains(&path) || subclass)
                    && let Some(span) = call.kwarg_span("timeout")
                    && file.text_of(span) == Some("None")
                {
                    model.facts.push(Fact::LimitDisabled {
                        span: call.span,
                        source: file.source,
                        limit: "timeout".to_owned(),
                    });
                }
                // A version pinned in range: the agent has no iteration cap unless the file
                // passes `max_iterations`. An unpinned version only assumes the range: no claim.
                if spec.ctor_type(path) == Some(UNCAPPED_TYPE)
                    && !spec
                        .assumed
                        .iter()
                        .any(|entry| entry.names.iter().any(|name| name == path))
                    && !file.text.contains("max_iterations")
                {
                    model.model_invocations.push(ModelInvocation {
                        span: call.span,
                        source: file.source,
                        framework: FRAMEWORK.to_owned(),
                        provider: None,
                        in_loop: LoopBound::NotInLoop,
                        limit: None,
                    });
                }
            }
        }
    }
}

/// A tool built from a published, dangerous-as-shipped tool spec.
fn spec_tool(file: &FileContext, call: &SeenCall, name: &str) -> Tool {
    Tool {
        span: call.span,
        source: file.source,
        framework: FRAMEWORK.to_owned(),
        name: Some(name.to_owned()),
        function: None,
        params: Vec::new(),
        approval: None,
        destructive: false,
    }
}

/// True when the file narrows `DatabaseToolSpec` to its read-only functions:
/// `to_tool_list(spec_functions=[...])` that never names `load_data`.
fn restricted_to_safe_functions(file: &FileContext, name: &str) -> bool {
    name == "DatabaseToolSpec"
        && file.text.contains("spec_functions=[")
        && !file.text.contains("\"load_data\"")
        && !file.text.contains("'load_data'")
}

/// Human-in-the-loop in the tool body: the workflow `ctx.wait_for_event`.
fn approval(engine: &Engine, file: &FileContext, tool: &ToolImpl) -> Option<Approval> {
    let function = engine
        .functions_in(file.source)
        .into_iter()
        .find(|f| f.span == tool.def_span)?;
    file.text_of(function.span)?
        .contains("wait_for_event")
        .then(|| Approval {
            span: tool.span,
            source: file.source,
            mechanism: "human-in-the-loop".to_owned(),
        })
}

/// Tool implementations of one file: functions given to `FunctionTool` and the
/// `spec_functions` methods of `BaseToolSpec` subclasses.
fn tool_impls(engine: &Engine, file: &FileContext) -> Vec<ToolImpl> {
    let mut out = Vec::new();
    for call in file.calls.iter().filter(|c| c.role != Role::Decorator) {
        if !call
            .effective_path()
            .is_some_and(|path| FUNCTION_TOOLS.contains(&path))
        {
            continue;
        }
        let Some(target) = function_argument(file, call) else {
            continue;
        };
        if let Some(function) = engine
            .functions_in(file.source)
            .into_iter()
            .find(|f| f.name == target && f.class_path.is_empty() && !f.is_module())
        {
            let name = call
                .kwarg_span("name")
                .and_then(|span| file.literal_text(span))
                .map_or_else(|| function.name.clone(), str::to_owned);
            out.push(ToolImpl {
                name,
                span: call.span,
                def_span: function.span,
                schema_declared: call.kwarg_span("fn_schema").is_some(),
            });
        }
    }
    for class in &file.classes {
        if !class.bases.iter().any(|base| {
            base.effective_path()
                .is_some_and(|path| TOOL_SPEC_BASES.contains(&path))
        }) {
            continue;
        }
        let listed = spec_functions(file, class);
        for function in engine.functions_in(file.source) {
            let owned = function.class_path.last() == Some(&class.name)
                && function.span.start >= class.span.start
                && function.span.end <= class.span.end;
            if owned && listed.contains(&function.name) {
                out.push(ToolImpl {
                    name: function.name.clone(),
                    span: function.span,
                    def_span: function.span,
                    schema_declared: false,
                });
            }
        }
    }
    out
}

/// The function the call wraps: `fn=name` or the first positional argument, when it is a name.
fn function_argument(file: &FileContext, call: &SeenCall) -> Option<String> {
    if let Some(text) = call.kwarg_text(file, "fn") {
        return Some(text.trim().to_owned());
    }
    let text = file.text_of(call.span)?;
    let args = &text[text.find('(')? + 1..];
    let first = args.split([',', ')']).next()?.trim();
    (!first.is_empty() && first.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .then(|| first.to_owned())
}

/// Names in the class's `spec_functions = ["a", "b"]` list.
fn spec_functions(file: &FileContext, class: &ClassRec) -> Vec<String> {
    let Some(text) = file.text_of(class.span) else {
        return Vec::new();
    };
    let Some(at) = text.find("spec_functions") else {
        return Vec::new();
    };
    let rest = &text[at..];
    let (Some(open), Some(close)) = (rest.find('['), rest.find(']')) else {
        return Vec::new();
    };
    if close < open {
        return Vec::new();
    }
    rest[open + 1..close]
        .split(',')
        .map(|part| part.trim().trim_matches(['"', '\'']).to_owned())
        .filter(|part| !part.is_empty())
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::Fact;
    use agentcanary_python::Engine;

    use crate::run_all;

    fn analyze(code: &str) -> agentcanary_core::ir::Model {
        let mut engine = Engine::new();
        engine.add_file("app.py", code);
        run_all(&mut engine, &[])
    }

    #[test]
    fn function_tool_wraps_a_function_and_waits_for_approval() {
        let model = analyze(
            "import os\nfrom llama_index.core.tools import FunctionTool\n\n\
             def run_cmd(cmd: str) -> str:\n    return os.system(cmd)\n\n\
             async def gated(ctx, cmd: str) -> str:\n    await ctx.wait_for_event(None)\n    return cmd\n\n\
             a = FunctionTool.from_defaults(run_cmd)\n\
             b = FunctionTool.from_defaults(fn=gated, name=\"gated\")\n",
        );
        let a = model
            .tools
            .iter()
            .find(|t| t.name.as_deref() == Some("run_cmd"))
            .unwrap();
        assert!(
            crate::tool_capability::reported(&model, "run_cmd") && a.approval.is_none(),
            "{model:?}"
        );
        let b = model
            .tools
            .iter()
            .find(|t| t.name.as_deref() == Some("gated"))
            .unwrap();
        assert!(b.approval.is_some(), "{model:?}");
    }

    #[test]
    fn tool_spec_subclass_exposes_only_spec_functions() {
        let model = analyze(
            "from llama_index.core.tools.tool_spec.base import BaseToolSpec\n\n\
             class Spec(BaseToolSpec):\n    spec_functions = [\"listed\"]\n\n    \
             def listed(self, q: str) -> str:\n        return q\n\n    \
             def hidden(self, q: str) -> str:\n        return q\n",
        );
        let names: Vec<_> = model
            .tools
            .iter()
            .filter_map(|t| t.name.as_deref())
            .collect();
        assert_eq!(names, ["listed"], "{model:?}");
    }

    #[test]
    fn shipped_tool_specs_are_reported_unless_database_is_narrowed() {
        let model = analyze(
            "from llama_index.tools.code_interpreter import CodeInterpreterToolSpec\n\
             from llama_index.tools.database import DatabaseToolSpec\n\n\
             tools = CodeInterpreterToolSpec().to_tool_list()\n\
             db = DatabaseToolSpec(uri=\"sqlite://\")\n",
        );
        assert!(
            crate::tool_capability::reported(&model, "CodeInterpreterToolSpec"),
            "{model:?}"
        );
        assert!(
            crate::tool_capability::reported(&model, "DatabaseToolSpec"),
            "{model:?}"
        );
        assert!(model.tools.iter().all(|t| !t.destructive), "{model:?}");
        let narrowed = analyze(
            "from llama_index.tools.database import DatabaseToolSpec\n\n\
             db = DatabaseToolSpec(uri=\"sqlite://\")\n\
             tools = db.to_tool_list(spec_functions=[\"list_tables\"])\n",
        );
        assert!(narrowed.tools.is_empty(), "{narrowed:?}");
    }

    #[test]
    fn pandas_engine_and_disabled_timeout_are_facts() {
        let model = analyze(
            "from llama_index.experimental.query_engine import PandasQueryEngine\n\
             from llama_index.core.workflow import Workflow\n\n\
             engine = PandasQueryEngine(df=None)\nflow = Workflow(timeout=None)\n",
        );
        assert!(model.facts.iter().any(|f| matches!(
            f,
            Fact::CodeExecutingComponent { component, .. } if component == "PandasQueryEngine"
        )));
        assert!(
            model
                .facts
                .iter()
                .any(|f| matches!(f, Fact::LimitDisabled { limit, .. } if limit == "timeout"))
        );
    }
}
