//! End-to-end: a project's own tool registry. Model output (`tool_call.function.arguments`)
//! passed to a callee picked from a registry reaches every candidate the program stores there.

mod common;
use std::{fs, process::Command};

const BASE: &str = "import json\nimport subprocess\n\n\
class BaseTool:\n    name = \"\"\n\n    def __call__(self, **kwargs):\n        return self.execute(**kwargs)\n\n\
\x20   def execute(self, **kwargs):\n        raise NotImplementedError\n\n\n\
class Shell(BaseTool):\n    name = \"shell\"\n\n    def execute(self, command):\n        return subprocess.run(command, shell=True)\n\n\n\
TOOLS = {t.name: t for t in [Shell()]}\n\n\n";

fn rules(code: &str) -> Vec<String> {
    let dir = tempfile::tempdir().expect("temporary project");
    common::install_rules(dir.path());
    fs::write(dir.path().join("agent.py"), code).expect("write project");
    let output = Command::new(env!("CARGO_BIN_EXE_agentcanary"))
        .args(["check", "--preview", "--format", "json", "."])
        .current_dir(dir.path())
        .output()
        .expect("run scanner");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .map(|f| f["rule_id"].as_str().expect("rule").to_owned())
        .collect()
}

#[test]
fn own_base_tool_registry_reaches_the_shell_in_a_subclass() {
    let code = format!(
        "{BASE}def run_tool(tool_call):\n    args = json.loads(tool_call.function.arguments)\n    \
         tool = TOOLS[tool_call.function.name]\n    return tool(**args)\n"
    );
    assert!(rules(&code).contains(&"ORG101".to_owned()));
}

#[test]
fn registry_method_call_reaches_the_shell_in_a_subclass() {
    let code = format!(
        "{BASE}def run_tool(tool_call):\n    args = json.loads(tool_call.function.arguments)\n    \
         return TOOLS.get(tool_call.function.name).execute(**args)\n"
    );
    assert!(rules(&code).contains(&"ORG101".to_owned()));
}

#[test]
fn dict_of_functions_reaches_the_shell() {
    let code = "import json\nimport subprocess\n\n\ndef shell(command):\n    \
                return subprocess.run(command, shell=True)\n\n\nFUNCS = {\"shell\": shell}\n\n\n\
                def run_tool(tool_call):\n    args = json.loads(tool_call.function.arguments)\n    \
                return FUNCS[tool_call.function.name](**args)\n";
    assert!(rules(code).contains(&"ORG101".to_owned()));
}

#[test]
fn registry_called_with_constants_is_not_a_finding() {
    let code = format!(
        "{BASE}def run_tool(tool_call):\n    tool = TOOLS[tool_call.function.name]\n    \
         return tool(command=\"ls\")\n"
    );
    assert!(rules(&code).is_empty(), "{:?}", rules(&code));
}

#[test]
fn registry_called_with_arguments_not_from_the_model_is_not_a_finding() {
    let code = format!(
        "{BASE}def run_tool(name, payload):\n    tool = TOOLS[name]\n    return tool(**payload)\n"
    );
    assert!(!rules(&code).contains(&"ORG101".to_owned()));
}

#[test]
fn model_arguments_passed_through_a_helper_reach_the_registry_dispatch() {
    let code = format!(
        "{BASE}def dispatch(name, tool_input):\n    tool = TOOLS.get(name)\n    \
         return tool(**tool_input)\n\n\n\
         def run_tool(tool_call):\n    args = json.loads(tool_call.function.arguments)\n    \
         return dispatch(tool_call.function.name, args)\n"
    );
    assert!(rules(&code).contains(&"ORG101".to_owned()));
}

#[test]
fn helper_called_only_with_constants_is_not_a_dispatch_of_model_output() {
    let code = format!(
        "{BASE}def dispatch(name, tool_input):\n    tool = TOOLS.get(name)\n    \
         return tool(**tool_input)\n\n\n\
         def run_tool(tool_call):\n    \
         return dispatch(tool_call.function.name, {{\"command\": \"ls\"}})\n"
    );
    assert!(!rules(&code).contains(&"ORG101".to_owned()));
}

/// `self.tools` typed only by a class-body annotation (a pydantic field with a default factory).
#[test]
fn class_annotation_types_the_registry_attribute() {
    let code = format!(
        "{BASE}class Collection:\n    def __init__(self, *tools):\n        \
         self.tool_map = {{t.name: t for t in tools}}\n\n    \
         def execute(self, *, name, tool_input):\n        tool = self.tool_map.get(name)\n        \
         return tool(**tool_input)\n\n\n\
         class Agent(BaseModel):\n    \
         tools: Collection = Field(default_factory=lambda: Collection(Shell()))\n\n    \
         def act(self, tool_call):\n        args = json.loads(tool_call.function.arguments)\n        \
         return self.tools.execute(name=tool_call.function.name, tool_input=args)\n"
    )
    .replace("import json\n", "import json\nfrom pydantic import BaseModel, Field\n");
    assert!(rules(&code).contains(&"ORG101".to_owned()));
}
