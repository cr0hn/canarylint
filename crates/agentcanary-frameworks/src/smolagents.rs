//! Adapter for Hugging Face `smolagents`.
//!
//! Documented tool API (smolagents `tools.py`, 1.x): a subclass of
//! `smolagents.Tool` declares `name`, `description`, `inputs` and
//! `output_type`, and the agent calls its `forward` method with the
//! arguments the model chose; the `@tool` decorator turns a type-hinted
//! function into the same kind of tool. Either way the parameters are model
//! supplied, so the implementing function is marked as a tool and one model
//! `Tool` is emitted. Agents, limits and guardrails are not modeled.

use agentcanary_core::ir::Model;

use crate::recognize::{self, Role};
use crate::tool_classes::{self, ToolImpl, ToolShapes};
use crate::{Adapter, AdapterInput, MarkMaps};

/// Framework name written on every entity.
const FRAMEWORK: &str = "smolagents";

/// `from smolagents import tool` and its defining module.
const TOOL_DECORATORS: &[&str] = &["smolagents.tool", "smolagents.tools.tool"];

/// `Tool` subclasses run `forward`; smolagents has no `func=` wrapper.
const TOOL_SHAPES: ToolShapes = ToolShapes {
    bases: &["smolagents.Tool", "smolagents.tools.Tool"],
    methods: &["forward"],
    wrappers: &[],
};

/// `smolagents` tool adapter.
#[derive(Debug)]
pub struct SmolagentsAdapter;

/// Every tool implementation of `file`: `Tool` subclasses and `@tool`
/// functions.
fn impls(
    engine: &agentcanary_python::Engine,
    context: &recognize::Context,
    file: &recognize::FileContext,
) -> Vec<ToolImpl> {
    let mut out = tool_classes::tool_impls(engine, context, file, &TOOL_SHAPES);
    // smolagents rejects a `Tool` subclass without an `inputs` schema and a
    // `@tool` function without type hints, so every tool declares its schema.
    for tool in &mut out {
        tool.schema_declared = true;
    }
    for call in file.calls_in_role(Role::Decorator) {
        if !call
            .effective_path()
            .is_some_and(|path| TOOL_DECORATORS.contains(&path))
        {
            continue;
        }
        let Some(def_span) = call.function_span else {
            continue;
        };
        let Some(function) = engine
            .functions_in(file.source)
            .into_iter()
            .find(|f| f.span == def_span)
        else {
            continue;
        };
        out.push(ToolImpl {
            name: function.name.clone(),
            span: def_span,
            def_span,
            schema_declared: true,
        });
    }
    out
}

impl Adapter for SmolagentsAdapter {
    fn id(&self) -> &'static str {
        "smolagents"
    }

    fn mark(
        &self,
        engine: &mut agentcanary_python::Engine,
        context: &recognize::Context,
        marks: &MarkMaps,
    ) {
        for file in &context.files {
            for tool in impls(engine, context, file) {
                marks.mark_tool_function(engine, file.source, tool.def_span);
            }
        }
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        for file in &input.context.files {
            for tool in impls(input.engine, input.context, file) {
                if let Some(tool) = tool_classes::build_tool(input.engine, file, FRAMEWORK, &tool) {
                    model.tools.push(tool);
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::{Flow, Origin, Sink};
    use agentcanary_python::Engine;

    use crate::run_all;

    fn analyze(code: &str) -> agentcanary_core::ir::Model {
        let mut engine = Engine::new();
        engine.add_file("app.py", code);
        run_all(&mut engine, &[])
    }

    /// Sinks reached by a model-produced value.
    fn sinks(model: &agentcanary_core::ir::Model) -> Vec<Sink> {
        model
            .flows
            .iter()
            .filter(|flow: &&Flow| flow.origin == Origin::ModelOutput)
            .map(|flow| flow.sink)
            .collect()
    }

    #[test]
    fn tool_subclass_forward_is_a_tool_with_model_parameters() {
        let model = analyze(
            "import requests\nfrom smolagents import Tool\n\n\
             class Reader(Tool):\n    name = 'reader'\n    inputs = {'path': {'type': 'string'}}\n\n\
             \x20   def _read(self, target):\n        with open(target) as fh:\n            return fh.read()\n\n\
             \x20   def forward(self, path):\n        return self._read(path)\n",
        );
        assert_eq!(model.tools.len(), 1, "{model:?}");
        let tool = model.tools.first().unwrap();
        assert_eq!(tool.framework, "smolagents");
        assert_eq!(tool.name.as_deref(), Some("Reader"));
        assert!(tool.params.iter().all(|param| param.schema_constrained));
        assert!(sinks(&model).contains(&Sink::Filesystem), "{model:?}");
    }

    #[test]
    fn tool_decorator_marks_the_function() {
        let model = analyze(
            "import requests\nfrom smolagents import tool\n\n\
             @tool\ndef fetch(url: str) -> str:\n    \"\"\"Fetch.\"\"\"\n    return requests.get(url).text\n",
        );
        assert_eq!(model.tools.len(), 1, "{model:?}");
        assert!(sinks(&model).contains(&Sink::Network), "{model:?}");
    }

    #[test]
    fn unrelated_forward_method_is_not_a_tool() {
        let model = analyze(
            "import requests\n\nclass Tool:\n    pass\n\n\
             class Layer(Tool):\n    def forward(self, url):\n        return requests.get(url)\n",
        );
        assert!(model.tools.is_empty(), "{model:?}");
        assert!(!sinks(&model).contains(&Sink::Network), "{model:?}");
    }
}
