//! Unit tests of the graph engine: spec application and the fixpoint on the graph.

use ruff_python_ast::PySourceType;

use agentcanary_core::ir::{Origin, OriginSet, Sink};
use agentcanary_core::model::{SourceId, Span};

use crate::graph_engine::{CallRow, GraphFile, GraphRows, Marks, analyze};
use crate::ir_lower::lower_file;
use crate::module::Module;

const REGISTRY: &str = "import json\n\nclass Base:\n    def execute(self, **kw):\n        pass\n\n\
class Run(Base):\n    def execute(self, command):\n        pass\n\n\
TOOLS = {\"run\": Run()}\n\n";

#[test]
fn registry_call_with_model_output_targets_the_override_family() {
    let code = format!(
        "{REGISTRY}def go(tc):\n    args = json.loads(tc.function.arguments)\n    \
         return TOOLS[tc.function.name].execute(**args)\n"
    );
    let rows = run(&code, &Marks::default());
    let starts: Vec<usize> = rows
        .model_dispatch_targets
        .iter()
        .map(|(_, s)| s.start)
        .collect();
    assert_eq!(starts.len(), 2, "{starts:?}");
    for start in starts {
        assert!(code[start..].starts_with("def execute"));
    }
}

#[test]
fn registry_call_without_model_output_targets_nothing() {
    let code = format!("{REGISTRY}def go(name, args):\n    return TOOLS[name].execute(**args)\n");
    assert_eq!(
        run(&code, &Marks::default()).model_dispatch_targets,
        Vec::new()
    );
}

fn run(code: &str, marks: &Marks) -> GraphRows {
    let module = Module::new(SourceId(1), code, PySourceType::Python);
    let ir = lower_file(&module);
    let file = GraphFile {
        ir: &ir,
        path: "t.py",
        text: code,
        module: &module,
    };
    analyze(&[file], marks)
}

/// Marks every `client.create(...)` call as model output (what an adapter would do).
fn model_marks(code: &str) -> Marks {
    let mut marks = Marks::default();
    let mut from = 0;
    while let Some(at) = code[from..].find("client.create(") {
        let start = from + at;
        let end = start + code[start..].find(')').unwrap() + 1;
        marks
            .call_origins
            .insert((SourceId(1), Span::new(start, end)), Origin::ModelOutput);
        from = end;
    }
    marks
}

fn row<'a>(rows: &'a GraphRows, callee: &str) -> &'a CallRow {
    rows.rows()
        .iter()
        .find(|r| r.callee.as_deref() == Some(callee))
        .unwrap_or_else(|| panic!("no call {callee}"))
}

fn shell_origin(body: &str) -> OriginSet {
    let code = format!("import subprocess, shlex\nimport client\n{body}");
    let rows = run(&code, &model_marks(&code));
    row(&rows, "subprocess.run").args[0].origins
}

#[test]
fn sink_arg_and_when_select_only_the_command() {
    let code =
        "import subprocess\nsubprocess.run(cmd, shell=True, timeout=t)\nsubprocess.run(cmd)\n";
    let rows = run(code, &Marks::default());
    let first = &rows.rows()[0];
    assert_eq!(first.sink, Some(Sink::Shell));
    let selected: Vec<bool> = first.args.iter().map(|a| a.sink_arg).collect();
    assert_eq!(selected, [true, false, false]);
    assert_eq!(rows.rows()[1].sink, Some(Sink::Shell));
}

#[test]
fn model_output_reaches_a_sink_argument() {
    assert!(
        shell_origin("out = client.create(x)\nsubprocess.run(out, shell=True)\n")
            .has(Origin::ModelOutput)
    );
}

#[test]
fn flow_through_assignments_and_branches() {
    let body = "out = client.create(x)\nif c:\n    y = out\nelse:\n    y = 'ls'\nsubprocess.run(y, shell=True)\n";
    assert!(shell_origin(body).has(Origin::ModelOutput));
}

#[test]
fn loop_carried_flow_reaches_the_sink_before_the_assignment() {
    let body = "cmd = 'ls'\nfor i in items:\n    subprocess.run(cmd, shell=True)\n    cmd = client.create(i)\n";
    assert!(shell_origin(body).has(Origin::ModelOutput));
}

#[test]
fn sanitizer_kills_the_origin() {
    let code = "import subprocess, shlex\nimport client\nout = client.create(x)\nsubprocess.run(shlex.quote(out), shell=True)\n";
    let rows = run(code, &model_marks(code));
    assert!(
        row(&rows, "shlex.quote").args[0]
            .origins
            .has(Origin::ModelOutput)
    );
    assert!(row(&rows, "shlex.quote").result.is_empty());
    assert!(row(&rows, "subprocess.run").args[0].origins.is_empty());
}

#[test]
fn propagators_carry_the_union_of_their_inputs() {
    for expr in [
        "str(out)",
        "' '.join([out])",
        "'{}'.format(out)",
        "out.strip().lower()",
    ] {
        let body = format!("out = client.create(x)\nsubprocess.run({expr}, shell=True)\n");
        assert!(shell_origin(&body).has(Origin::ModelOutput), "{expr}");
    }
}

#[test]
fn unknown_calls_kill_the_origin() {
    let body = "import my_lib\nout = client.create(x)\nsubprocess.run(my_lib.f(out), shell=True)\n";
    assert!(shell_origin(body).is_empty());
}

#[test]
fn propagator_inputs_union_two_origins() {
    let code = "import subprocess, os\nimport client\nout = client.create(x)\nkey = os.getenv('API_KEY')\nsubprocess.run('{} {}'.format(out, key), shell=True)\n";
    let rows = run(code, &model_marks(code));
    let origins = row(&rows, "subprocess.run").args[0].origins;
    assert!(origins.has(Origin::ModelOutput) && origins.has(Origin::Secret));
}

#[test]
fn spec_marks_model_calls_without_adapter_marks() {
    let code =
        "import subprocess, runner\nout = runner.run(agent)\nsubprocess.run(out, shell=True)\n";
    let rows = run(code, &Marks::default());
    assert!(
        row(&rows, "subprocess.run").args[0]
            .origins
            .has(Origin::ModelOutput)
    );
}

#[test]
fn graph_is_built_with_a_node_per_value() {
    let code = "import subprocess, shlex\nsubprocess.run(shlex.quote(a), shell=True)\n";
    let rows = run(code, &Marks::default());
    assert!(rows.nodes > 5);
    assert_eq!(row(&rows, "shlex.quote").sink, None);
}

#[test]
fn comparison_and_not_kill_the_origin() {
    let kept = shell_origin("out = client.create()\nsubprocess.run(out, shell=True)\n");
    assert!(kept.has(Origin::ModelOutput));
    let cmp =
        shell_origin("out = client.create()\nok = out == 'a'\nsubprocess.run(ok, shell=True)\n");
    assert!(cmp.is_empty());
    let not = shell_origin("out = client.create()\nok = not out\nsubprocess.run(ok, shell=True)\n");
    assert!(not.is_empty());
}

#[test]
fn head_literal_argv_is_not_a_sink_argument() {
    let code = "import subprocess\nsubprocess.run(['ls', out])\nsubprocess.run([out, 'x'])\n";
    let rows = run(code, &Marks::default());
    assert!(!rows.rows()[0].args[0].sink_arg);
    assert!(rows.rows()[1].args[0].sink_arg);
}

#[test]
fn final_origins_are_kept_per_value() {
    let code = "import subprocess\nimport client\nout = client.create()\nsubprocess.run(out, shell=True)\n";
    let rows = run(code, &model_marks(code));
    let at = code.find("run(out").unwrap() + 4;
    let found = rows.value_origins(SourceId(1), Span::new(at, at + 3));
    assert!(found.has(Origin::ModelOutput));
}

#[test]
fn return_origins_come_from_the_graph() {
    let code = "import os\ndef f():\n    k = os.environ['API_KEY']\n    return k\n";
    let rows = run(code, &Marks::default());
    let at = code.find("return k").unwrap() + 7;
    let found = rows
        .return_origins(SourceId(1), Span::new(at, at + 1))
        .unwrap();
    assert!(found.0.has(Origin::Secret));
}

fn shell_origin_in(code: &str) -> OriginSet {
    let rows = run(code, &model_marks(code));
    row(&rows, "subprocess.run").args[0].origins
}

#[test]
fn summary_carries_the_caller_origin_to_the_inner_sink() {
    let code = "import subprocess\nimport client\ndef run_it(c):\n    subprocess.run(c, shell=True)\nrun_it(client.create(x))\n";
    assert!(shell_origin_in(code).has(Origin::ModelOutput));
}

#[test]
fn summary_return_edge_only_through_parameters_that_return() {
    let code = "import subprocess\nimport client\ndef keep(a, b):\n    return a\nout = client.create(x)\nsubprocess.run(keep('ls', out), shell=True)\nsubprocess.run(keep(out, 'ls'), shell=True)\n";
    let rows = run(code, &model_marks(code));
    let runs: Vec<_> = rows
        .rows()
        .iter()
        .filter(|r| r.callee.as_deref() == Some("subprocess.run"))
        .collect();
    assert!(runs[0].args[0].origins.is_empty());
    assert!(runs[1].args[0].origins.has(Origin::ModelOutput));
}

#[test]
fn summary_returns_a_source_of_the_callee() {
    let code = "import subprocess\nimport client\ndef ask():\n    return client.create(x)\nsubprocess.run(ask(), shell=True)\n";
    assert!(shell_origin_in(code).has(Origin::ModelOutput));
}

#[test]
fn summary_sink_through_self_method_and_keyword() {
    let code = "import subprocess\nimport client\nclass R:\n    def run(self, c, *, cmd=None):\n        subprocess.run(cmd, shell=True)\n    def go(self):\n        self.run('x', cmd=client.create(x))\n";
    assert!(shell_origin_in(code).has(Origin::ModelOutput));
}

#[test]
fn recursive_helper_is_bounded_and_keeps_the_flow() {
    let code = "import subprocess\nimport client\ndef f(c, n):\n    if n:\n        return f(c, n - 1)\n    subprocess.run(c, shell=True)\n    return c\nf(client.create(x), 3)\n";
    assert!(shell_origin_in(code).has(Origin::ModelOutput));
}

#[test]
fn summary_edges_carry_the_argument_to_the_call_result() {
    let code = "import client\ndef keep(a):\n    return a\nkeep(client.create(x))\n";
    let rows = run(code, &model_marks(code));
    assert!(row(&rows, "keep").result.has(Origin::ModelOutput));
}

fn run_sink_origins(code: &str) -> OriginSet {
    let code = format!("import subprocess\n{code}");
    let rows = run(&code, &Marks::default());
    row(&rows, "subprocess.run").args[0].origins
}

#[test]
fn parameter_every_call_site_binds_to_a_literal_is_not_user_input() {
    let origins = run_sink_origins(
        "def helper(cmd):\n    subprocess.run(cmd)\n\ndef a():\n    helper('ls')\n\nTOOL = 'pwd'\ndef b():\n    helper(TOOL)\n",
    );
    assert!(origins.is_empty(), "{origins:?}");
}

const BOX: &str = "import subprocess\nimport client\nclass Box:\n    def run(self, c):\n        subprocess.run(c, shell=True)\n    def get(self, c):\n        return c\n";

#[test]
fn instance_call_forms_apply_the_method_summary() {
    for tail in [
        "Box().run(client.create(x))\n",
        "t = Box()\nt.run(client.create(x))\n",
        "class Child(Box):\n    pass\nChild().run(client.create(x))\n",
        "class App:\n    def __init__(self):\n        self.h = Box()\n    def go(self):\n        self.h.run(client.create(x))\n",
        "class Sub(Box):\n    def go(self):\n        self.run(client.create(x))\n",
    ] {
        let code = format!("{BOX}{tail}");
        assert!(shell_origin_in(&code).has(Origin::ModelOutput), "{tail}");
    }
}

#[test]
fn instance_call_returns_the_argument_and_ignores_unknown_receivers() {
    let code = format!("{BOX}t = Box()\nsubprocess.run(t.get(client.create(x)), shell=True)\n");
    assert!(shell_origin_in(&code).has(Origin::ModelOutput));
    // A name rebound to something else, or an attribute defined two ways, is not guessed.
    for tail in [
        "t = Box()\nt = make()\nt.run(client.create(x))\n",
        "class App:\n    def __init__(self):\n        self.h = Box()\n    def set(self, v):\n        self.h = v\n    def go(self):\n        self.h.run(client.create(x))\n",
    ] {
        let code = format!("{BOX}{tail}");
        let rows = run(&code, &model_marks(&code));
        let inner = row(&rows, "subprocess.run");
        assert!(!inner.args[0].origins.has(Origin::ModelOutput), "{tail}");
    }
}

#[test]
fn parameter_with_one_non_literal_call_site_stays_user_input() {
    let origins = run_sink_origins(
        "def helper(cmd):\n    subprocess.run(cmd)\n\ndef a():\n    helper('ls')\n\ndef b(x):\n    helper(x)\n",
    );
    assert!(origins.has(Origin::UserInput), "{origins:?}");
}

#[test]
fn parameter_without_call_sites_or_with_a_decorator_keeps_its_origin() {
    let none = run_sink_origins("def helper(cmd):\n    subprocess.run(cmd)\n");
    assert!(none.has(Origin::UserInput), "{none:?}");
    let decorated = run_sink_origins(
        "def route(f):\n    return f\n\n@route\ndef helper(cmd):\n    subprocess.run(cmd)\n\ndef a():\n    helper('ls')\n",
    );
    assert!(decorated.has(Origin::UserInput), "{decorated:?}");
}

#[test]
fn defaulted_constructor_parameter_is_configuration() {
    let origins = run_sink_origins(
        "class C:\n    def __init__(self, cmd='ls'):\n        subprocess.run(cmd)\n",
    );
    assert!(origins.is_empty(), "{origins:?}");
}
