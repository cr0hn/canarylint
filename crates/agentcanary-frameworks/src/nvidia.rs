//! Adapter for the NVIDIA agent stack: NIM chat clients, `NeMo` Guardrails
//! and the `NeMo` Agent Toolkit (`nat`).
//!
//! Verified against `docs/frameworks/research-nvidia.md` (wheels read
//! 2026-12-07: `nvidia-nat` 1.9.0, `nemoguardrails` 0.25.0,
//! `langchain-nvidia-ai-endpoints` 1.5.0). Modeled surface:
//!
//! - `ChatNVIDIA` (`langchain_nvidia_ai_endpoints`): `invoke`/`ainvoke`/
//!   `stream`/`astream`/`batch` are model calls whose result is model
//!   output (a runnable returned by `bind_tools` keeps the tag).
//!   `timeout=None` or `0` becomes `Fact::TimeoutDisabled`; the
//!   default is 60 s and a missing argument is never a fact. Whether `0`
//!   disables the timeout or fails every request is unverified at runtime,
//!   so the fact is "explicit disabling-looking value".
//! - `openai.OpenAI(base_url="...nvidia.com...")` stays the `OpenAI` client;
//!   only the invocation provider becomes `nvidia`.
//! - `NeMo` Guardrails: `LLMRails`, `Guardrails`, `RunnableRails` and the
//!   `LangChain` middleware classes are `Guardrail` entities; `generate`,
//!   `generate_async`, `stream_async`, `invoke` on a rails object are model
//!   calls. Bypasses map onto existing rules: a discarded `check()` result
//!   is `Fact::ValidationDiscarded` (AGL304); `options={"rails": {"input":
//!   False}}`, `raise_on_violation=False`, `enable_*_rails=False` and a raw
//!   model call beside a never-used rails object are `Fact::FailOpen`
//!   (AGL305).
//! - NAT: functions defined inside an `@register_function` builder are the
//!   callables the builder yields to `FunctionInfo.from_fn`; their
//!   parameters are model-controlled tool parameters (the `config.*`
//!   fields are not). `runner.result` is a model-output source (spec).

use agentcanary_core::ir::{
    CoverageNote, Fact, FunctionRef, Guardrail, LoopBound, Model, ModelInvocation, Origin, Tool,
    ToolParam,
};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_python::Engine;

use crate::recognize::{self, FileContext, Role, SeenCall, Tag};
use crate::{Adapter, AdapterInput, MarkMaps};

const CHAT_BIND_TOOLS: &str = "langchain_nvidia_ai_endpoints.ChatNVIDIA.bind_tools";
const RUNNABLE_RAILS: &str = "nemoguardrails.integrations.langchain.runnable_rails.RunnableRails";

/// NVIDIA family adapter.
#[derive(Debug)]
pub struct NvidiaAdapter;

impl Adapter for NvidiaAdapter {
    fn id(&self) -> &'static str {
        "nvidia"
    }

    fn mark(&self, engine: &mut Engine, context: &recognize::Context, marks: &MarkMaps) {
        for file in &context.files {
            for call in &file.calls {
                // A chain rooted at a plain local has no effective path; the NAT
                // result check below works on the written path.
                let effective = call.effective_path().unwrap_or_default();
                if call.role == Role::Decorator
                    && recognize::in_paths("nat.register-function", effective)
                {
                    if let Some(def_span) = call.function_span {
                        for (span, _) in nested_functions(engine, file, def_span) {
                            marks.mark_tool_function(engine, file.source, span);
                        }
                    }
                } else if is_model_call(effective) || is_nat_result(file, call) {
                    marks.mark_call_origin(engine, file.source, call.span, Origin::ModelOutput);
                }
            }
        }
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        for file in &input.context.files {
            for call in &file.calls {
                // A chain rooted at a plain local has no effective path; the NAT
                // result check below works on the written path.
                let effective = call.effective_path().unwrap_or_default();
                match call.role {
                    Role::Decorator => {
                        if recognize::in_paths("nat.register-function", effective) {
                            nat_tools(input, file, call, model);
                        }
                    }
                    Role::Plain | Role::BareExpr => {
                        call_surface(input, file, call, effective, model);
                    }
                }
            }
            unused_rails(file, model);
        }
    }
}

/// `runner.result(...)` in a file that uses `nat`: the workflow answer. shortcut: matched by
/// the written name of the `async with ... as runner` local; upgrade with a session type tag.
fn is_nat_result(file: &FileContext, call: &SeenCall) -> bool {
    call.path
        .as_deref()
        .is_some_and(|path| recognize::ends_in_paths("nat.runner-result", path))
        && file
            .calls
            .iter()
            .any(|c| c.effective_path().is_some_and(|e| e.starts_with("nat.")))
}

fn is_model_call(effective: &str) -> bool {
    recognize::in_paths("nvidia.chat-calls", effective)
        || recognize::in_paths("nemo-guardrails.generate", effective)
}

/// Functions defined strictly inside the function at `def_span`, as
/// `(span, index into engine.functions())`.
fn nested_functions(engine: &Engine, file: &FileContext, def_span: Span) -> Vec<(Span, usize)> {
    engine
        .functions()
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            f.source == file.source
                && !f.is_module()
                && f.span != def_span
                && f.span.start >= def_span.start
                && f.span.end <= def_span.end
        })
        .map(|(index, f)| (f.span, index))
        .collect()
}

/// `@register_function` builder: one `Tool` per nested callable.
fn nat_tools(input: &AdapterInput, file: &FileContext, call: &SeenCall, model: &mut Model) {
    let Some(def_span) = call.function_span else {
        return;
    };
    for (span, index) in nested_functions(input.engine, file, def_span) {
        let function = &input.engine.functions()[index];
        let destructive = file
            .calls
            .iter()
            .any(|c| c.function_span == Some(span) && c.is_destructive());
        model.tools.push(Tool {
            span,
            source: file.source,
            framework: "nat".to_owned(),
            name: Some(function.name.clone()),
            function: Some(FunctionRef {
                source: file.source,
                span,
                name: function.name.clone(),
            }),
            params: function
                .parameters
                .iter()
                .map(|p| ToolParam {
                    name: p.name.clone(),
                    annotation: p.annotation.clone(),
                    // `FunctionInfo.from_fn` builds a pydantic schema from annotations.
                    schema_constrained: p.annotation.is_some(),
                })
                .collect(),
            approval: None,
            destructive,
        });
    }
}

fn call_surface(
    input: &AdapterInput,
    file: &FileContext,
    call: &SeenCall,
    effective: &str,
    model: &mut Model,
) {
    let source = file.source;
    if is_nat_result(file, call) {
        model.model_invocations.push(ModelInvocation {
            span: call.span,
            source,
            framework: "nat".to_owned(),
            provider: None,
            in_loop: input
                .calls
                .get(&(source, call.span))
                .map_or(LoopBound::NotInLoop, |facts| facts.in_loop),
            limit: None,
        });
    } else if is_model_call(effective) {
        let in_loop = input
            .calls
            .get(&(source, call.span))
            .map_or(LoopBound::NotInLoop, |facts| facts.in_loop);
        let rails = recognize::in_paths("nemo-guardrails.generate", effective);
        model.model_invocations.push(ModelInvocation {
            span: call.span,
            source,
            framework: if rails {
                "nemo-guardrails"
            } else {
                "nvidia-nim"
            }
            .to_owned(),
            provider: Some("nvidia".to_owned()),
            in_loop,
            limit: None,
        });
        if rails
            && let Some(span) = call.kwarg_span("options")
            && rails_disabled(file.text_of(span))
        {
            model.facts.push(Fact::FailOpen {
                span,
                source,
                guarded_span: call.span,
                structural: true,
            });
        }
    } else if recognize::in_paths("nvidia.chat-ctor", effective) {
        if let Some(span) = call.kwarg_span("timeout")
            && matches!(file.text_of(span), Some("None" | "0" | "0.0"))
        {
            model.facts.push(Fact::TimeoutDisabled {
                span,
                source,
                call: effective.to_owned(),
            });
        }
    } else if effective == CHAT_BIND_TOOLS {
        model.coverage.push(CoverageNote {
            source,
            span: Some(call.span),
            framework: Some("nvidia-nim".to_owned()),
            message: "recognized but not modeled: tools bound with bind_tools produce no Tool \
                      entity; the model's tool_calls output is still tracked as model output."
                .to_owned(),
        });
    } else if recognize::in_paths("nemo-guardrails.check", effective) {
        if call.role == Role::BareExpr {
            model.facts.push(Fact::ValidationDiscarded {
                span: call.span,
                source,
                function: enclosing(input.engine, source, call.function_span),
            });
        }
    } else if recognize::in_paths("nemo-guardrails.ctor", effective) {
        model.guardrails.push(Guardrail {
            span: call.span,
            source,
            framework: "nemo-guardrails".to_owned(),
        });
    } else if recognize::in_paths("nemo-guardrails.middleware", effective) {
        model.guardrails.push(Guardrail {
            span: call.span,
            source,
            framework: "nemo-guardrails".to_owned(),
        });
        for name in [
            "raise_on_violation",
            "enable_input_rails",
            "enable_output_rails",
        ] {
            if let Some(span) = call.kwarg_span(name)
                && file.text_of(span) == Some("False")
            {
                model.facts.push(Fact::FailOpen {
                    span,
                    source,
                    guarded_span: call.span,
                    structural: true,
                });
            }
        }
    }
}

/// shortcut: textual match on the written `options` literal, not a dict walk;
/// upgrade when options are built in a variable.
fn rails_disabled(text: Option<&str>) -> bool {
    let flat: String = text
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '"' && *c != '\'')
        .collect();
    flat.contains("rails:{") && (flat.contains("input:False") || flat.contains("output:False"))
}

fn enclosing(engine: &Engine, source: SourceId, span: Option<Span>) -> Option<FunctionRef> {
    let span = span?;
    let function = engine
        .functions()
        .iter()
        .find(|f| f.source == source && f.span == span)?;
    Some(FunctionRef {
        source,
        span,
        name: function.name.clone(),
    })
}

/// A rails object built but never used in the file, beside a raw model call in the
/// same function: the model is reached around the guardrails.
fn unused_rails(file: &FileContext, model: &mut Model) {
    let used = file.calls.iter().any(|c| {
        c.tag == Some(Tag::NemoRails)
            && c.effective_path().is_some_and(|e| {
                recognize::in_paths("nemo-guardrails.generate", e)
                    || recognize::in_paths("nemo-guardrails.check", e)
            })
    });
    if used {
        return;
    }
    for ctor in &file.calls {
        let Some(effective) = ctor.effective_path() else {
            continue;
        };
        // `RunnableRails` is used by composition (`rails | llm`), not by method calls.
        if effective == RUNNABLE_RAILS || !recognize::in_paths("nemo-guardrails.ctor", effective) {
            continue;
        }
        let raw = file.calls.iter().find(|c| {
            c.function_span == ctor.function_span
                && c.effective_path().is_some_and(|e| {
                    recognize::in_paths("nvidia.chat-calls", e)
                        || recognize::in_paths("openai-direct.requests", e)
                })
        });
        if let Some(raw) = raw {
            model.facts.push(Fact::FailOpen {
                span: ctor.span,
                source: file.source,
                guarded_span: raw.span,
                structural: true,
            });
        }
    }
}

/// `nvidia` when the `openai.OpenAI(...)` client behind a request call was built with a
/// literal `base_url` on an `nvidia.com` host; provenance only, the client stays `OpenAI`.
pub(crate) fn openai_provider(file: &FileContext, call: &SeenCall) -> Option<&'static str> {
    let root = call.path.as_deref()?.split('.').next()?;
    let ctor = file.call_at(file.ctor_value_span_at(root, call.span.start)?)?;
    ctor.kwarg_text(file, "base_url")?
        .contains("nvidia.com")
        .then_some("nvidia")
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

    #[test]
    fn chat_nvidia_call_is_a_model_invocation() {
        let model = analyze(
            "from langchain_nvidia_ai_endpoints import ChatNVIDIA\n\
             llm = ChatNVIDIA(model='m')\n\
             bound = llm.bind_tools([])\n\
             def run(q):\n    return bound.invoke(q)\n",
        );
        let call = model.model_invocations.first().unwrap();
        assert_eq!(call.framework, "nvidia-nim");
        assert_eq!(call.provider.as_deref(), Some("nvidia"));
    }

    #[test]
    fn timeout_none_or_zero_is_a_fact_default_is_not() {
        let model = analyze(
            "from langchain_nvidia_ai_endpoints import ChatNVIDIA\n\
             a = ChatNVIDIA(model='m', timeout=None)\n\
             b = ChatNVIDIA(model='m', timeout=0)\n\
             c = ChatNVIDIA(model='m', timeout=30)\n\
             d = ChatNVIDIA(model='m')\n",
        );
        let disabled = model
            .facts
            .iter()
            .filter(|fact| matches!(fact, Fact::TimeoutDisabled { .. }))
            .count();
        assert_eq!(disabled, 2, "{model:?}");
    }

    #[test]
    fn openai_client_with_nvidia_base_url_gets_provenance() {
        let model = analyze(
            "from openai import OpenAI\n\
             c = OpenAI(base_url='https://integrate.api.nvidia.com/v1')\n\
             def run(q):\n    return c.chat.completions.create(model='m', messages=[])\n\
             p = OpenAI(base_url='https://api.openai.com/v1')\n\
             def run2(q):\n    return p.chat.completions.create(model='m', messages=[])\n",
        );
        let providers: Vec<_> = model
            .model_invocations
            .iter()
            .map(|call| call.provider.as_deref().unwrap_or(""))
            .collect();
        assert_eq!(providers, ["nvidia", "openai"], "{model:?}");
        assert!(
            model
                .model_invocations
                .iter()
                .all(|c| c.framework == "openai")
        );
    }

    #[test]
    fn rails_objects_are_guardrails_and_generate_is_a_model_call() {
        let model = analyze(
            "from nemoguardrails import Guardrails, RailsConfig\n\
             rails = Guardrails(RailsConfig.from_path('c'))\n\
             def run(m):\n    return rails.generate(messages=m)\n",
        );
        assert_eq!(model.guardrails.len(), 1, "{model:?}");
        assert_eq!(model.model_invocations.len(), 1);
        assert_eq!(model.model_invocations[0].framework, "nemo-guardrails");
        assert!(model.facts.is_empty(), "{model:?}");
    }

    #[test]
    fn rails_bypasses_become_existing_facts() {
        let model = analyze(
            "from nemoguardrails import LLMRails\n\
             rails = LLMRails(None)\n\
             def a(m):\n    rails.check(m)\n\
             def b(m):\n    return rails.generate(messages=m, options={'rails': {'output': False}})\n",
        );
        assert!(
            model
                .facts
                .iter()
                .any(|f| matches!(f, Fact::ValidationDiscarded { .. })),
            "{model:?}"
        );
        assert!(
            model
                .facts
                .iter()
                .any(|f| matches!(f, Fact::FailOpen { .. })),
            "{model:?}"
        );
    }

    #[test]
    fn used_rails_beside_a_raw_call_is_not_a_bypass() {
        let model = analyze(
            "from langchain_nvidia_ai_endpoints import ChatNVIDIA\n\
             from nemoguardrails import LLMRails\n\
             rails = LLMRails(None)\n\
             llm = ChatNVIDIA(model='m')\n\
             def a(m):\n    return rails.generate(messages=m)\n\
             def b(m):\n    return llm.invoke(m)\n",
        );
        assert!(model.facts.is_empty(), "{model:?}");
    }

    #[test]
    fn nat_inner_function_params_are_tool_params() {
        let model = analyze(
            "from nat.cli.register_workflow import register_function\n\
             @register_function(config_type=object)\n\
             async def build(config, builder):\n    \
                 async def _inner(query: str) -> str:\n        return query\n    \
                 yield _inner\n",
        );
        assert_eq!(model.tools.len(), 1, "{model:?}");
        let tool = &model.tools[0];
        assert_eq!(tool.framework, "nat");
        assert_eq!(tool.name.as_deref(), Some("_inner"));
        assert_eq!(tool.params.len(), 1);
        assert_eq!(tool.params[0].name, "query");
    }

    #[test]
    fn unrelated_runner_result_is_not_nat() {
        let model = analyze("def f(runner):\n    return runner.result()\n");
        assert!(model.model_invocations.is_empty(), "{model:?}");
    }
}
