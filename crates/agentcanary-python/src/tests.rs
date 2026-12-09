//! Tests for parsing, import resolution, sink classification and the v2
//! per-call engine.

#[allow(clippy::unwrap_used)]
mod imports_and_sources {
    use ruff_python_ast::PySourceType;

    use agentcanary_core::model::SourceId;
    use ruff_text_size::Ranged;

    use crate::SourceManager;
    use crate::module::Module;

    /// Parses `code` as a Python module.
    fn parse(code: &str) -> Module {
        Module::new(SourceId(1), code, PySourceType::Python)
    }

    /// Resolves the call target of the first call statement in the module.
    fn first_call_target(module: &Module) -> Option<String> {
        let call = module
            .calls()
            .first()
            .map(|call| call.span)
            .expect("module has one call");
        let expr = find_call_by_span(module, call).expect("call found in AST");
        crate::resolve::resolve_call_target(module, expr)
    }

    /// Finds the `ExprCall` node whose whole-node span equals `span`.
    fn find_call_by_span(module: &Module, span: crate::Span) -> Option<&ruff_python_ast::ExprCall> {
        let mut found = None;
        find_call_in_suite(module.ast().body.as_slice(), span, &mut found);
        found
    }

    fn find_call_in_suite<'a>(
        suite: &'a [ruff_python_ast::Stmt],
        span: crate::Span,
        found: &mut Option<&'a ruff_python_ast::ExprCall>,
    ) {
        for stmt in suite {
            find_call_in_stmt(stmt, span, found);
        }
    }

    fn find_call_in_stmt<'a>(
        stmt: &'a ruff_python_ast::Stmt,
        span: crate::Span,
        found: &mut Option<&'a ruff_python_ast::ExprCall>,
    ) {
        match stmt {
            ruff_python_ast::Stmt::FunctionDef(function) => {
                find_call_in_suite(function.body.as_slice(), span, found);
            }
            ruff_python_ast::Stmt::ClassDef(class) => {
                find_call_in_suite(class.body.as_slice(), span, found);
            }
            ruff_python_ast::Stmt::Return(statement) => {
                if let Some(value) = &statement.value {
                    find_call_in_expr(value, span, found);
                }
            }
            ruff_python_ast::Stmt::Assign(assign) => {
                find_call_in_expr(&assign.value, span, found);
            }
            ruff_python_ast::Stmt::AnnAssign(assign) => {
                if let Some(value) = &assign.value {
                    find_call_in_expr(value, span, found);
                }
            }
            ruff_python_ast::Stmt::AugAssign(assign) => {
                find_call_in_expr(&assign.value, span, found);
            }
            ruff_python_ast::Stmt::Expr(statement) => {
                find_call_in_expr(&statement.value, span, found);
            }
            ruff_python_ast::Stmt::If(if_stmt) => {
                find_call_in_suite(if_stmt.body.as_slice(), span, found);
                for clause in &if_stmt.elif_else_clauses {
                    find_call_in_suite(clause.body.as_slice(), span, found);
                }
            }
            ruff_python_ast::Stmt::For(for_stmt) => {
                find_call_in_suite(for_stmt.body.as_slice(), span, found);
            }
            ruff_python_ast::Stmt::While(while_stmt) => {
                find_call_in_suite(while_stmt.body.as_slice(), span, found);
            }
            ruff_python_ast::Stmt::With(with_stmt) => {
                find_call_in_suite(with_stmt.body.as_slice(), span, found);
            }
            ruff_python_ast::Stmt::Try(try_stmt) => {
                find_call_in_suite(try_stmt.body.as_slice(), span, found);
                for handler in &try_stmt.handlers {
                    let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                    find_call_in_suite(handler.body.as_slice(), span, found);
                }
            }
            _ => {}
        }
    }

    fn find_call_in_expr<'a>(
        expr: &'a ruff_python_ast::Expr,
        span: crate::Span,
        found: &mut Option<&'a ruff_python_ast::ExprCall>,
    ) {
        match expr {
            ruff_python_ast::Expr::Call(call) => {
                if span_of(call.range()) == span {
                    *found = Some(call);
                }
                for argument in &call.arguments.args {
                    find_call_in_expr(argument, span, found);
                }
            }
            ruff_python_ast::Expr::BinOp(bin_op) => {
                find_call_in_expr(&bin_op.left, span, found);
                find_call_in_expr(&bin_op.right, span, found);
            }
            ruff_python_ast::Expr::Attribute(attribute) => {
                find_call_in_expr(&attribute.value, span, found);
            }
            ruff_python_ast::Expr::FString(fstring) => {
                for part in &fstring.value {
                    let ruff_python_ast::FStringPartRef::FString(part) = part else {
                        continue;
                    };
                    for element in &part.elements {
                        let Some(interpolation) = element.as_interpolation() else {
                            continue;
                        };
                        find_call_in_expr(&interpolation.expression, span, found);
                    }
                }
            }
            _ => {}
        }
    }

    fn span_of(range: ruff_text_size::TextRange) -> crate::Span {
        crate::Span::new(usize::from(range.start()), usize::from(range.end()))
    }

    const ALIASED_IMPORT: &str = "import os.path as osp\nosp.join('a', 'b')\n";
    const SHADOWED_IMPORT: &str = "import os\nos = {}\nos.system('ls')\n";
    const RELATIVE_IMPORT: &str = "from .helpers import build_cmd as bc\nbc('x')\n";

    #[test]
    fn aliased_import_resolves_to_qualified_name() {
        let module = parse(ALIASED_IMPORT);
        assert_eq!(first_call_target(&module).as_deref(), Some("os.path.join"));
    }

    #[test]
    fn shadowed_import_resolves_to_none() {
        let module = parse(SHADOWED_IMPORT);
        assert_eq!(first_call_target(&module), None);
    }

    #[test]
    fn relative_import_resolves_with_dots() {
        let module = parse(RELATIVE_IMPORT);
        assert_eq!(
            first_call_target(&module).as_deref(),
            Some(".helpers.build_cmd")
        );
    }

    #[test]
    fn reexport_assignment_resolves_through_chain() {
        let code = "from mypkg import thing\nexported = thing\nexported('x')\n";
        let module = parse(code);
        assert_eq!(first_call_target(&module).as_deref(), Some("mypkg.thing"));
    }

    #[test]
    fn plain_rebinding_of_import_to_literal_shadows() {
        let code = "from mypkg import thing\nthing = 'x'\nthing('y')\n";
        let module = parse(code);
        assert_eq!(first_call_target(&module), None);
    }

    #[test]
    fn dynamic_callee_resolves_to_none() {
        let code = "handlers = {}\nhandlers['run']()\n";
        let module = parse(code);
        assert_eq!(first_call_target(&module), None);
    }

    #[test]
    fn use_before_import_resolves_to_none() {
        let code = "os.system('ls')\nimport os\n";
        let module = parse(code);
        assert_eq!(first_call_target(&module), None);
    }

    #[test]
    fn attribute_chain_import_resolves() {
        let code = "import xml.dom.minidom\nxml.dom.minidom.parseString('x')\n";
        let module = parse(code);
        assert_eq!(
            first_call_target(&module).as_deref(),
            Some("xml.dom.minidom.parseString")
        );
    }

    #[test]
    fn source_manager_tracks_paths_and_text() {
        let mut manager = SourceManager::default();
        let first = manager.add("one.py", "x = 1\n");
        let second = manager.add("two.py", "y = 2\n");
        assert_eq!(manager.path(first), "one.py");
        assert_eq!(manager.text(second), "y = 2\n");
        assert_eq!(manager.len(), 2);
    }

    #[test]
    fn source_id_is_registration_index_per_manager() {
        // Within one manager the handle is its registration index,
        // starting at zero. Two managers (two engines) never share the
        // counter, so the same handles mean different files.
        for _ in 0..2 {
            let mut manager = SourceManager::default();
            let first = manager.add("first.py", "first text\n");
            let second = manager.add("second.py", "second text\n");
            assert_eq!(first, SourceId(0));
            assert_eq!(second, SourceId(1));
            assert_eq!(manager.text(SourceId(0)), "first text\n");
            assert_eq!(manager.text(SourceId(1)), "second text\n");
        }
    }

    #[test]
    fn engines_in_one_process_have_independent_source_ids() {
        use crate::engine::Engine;
        let mut first_engine = Engine::new();
        let (a1, _issues) = first_engine.add_file("a.py", "def a():\n    pass\n");
        let (a2, _issues) = first_engine.add_file("b.py", "def b():\n    pass\n");
        let mut second_engine = Engine::new();
        let (b1, _issues) = second_engine.add_file("c.py", "def c():\n    pass\n");
        let (b2, _issues) = second_engine.add_file("d.py", "def d():\n    pass\n");
        assert_eq!(a1, SourceId(0));
        assert_eq!(a2, SourceId(1));
        assert_eq!(b1, SourceId(0));
        assert_eq!(b2, SourceId(1));
        assert_eq!(
            first_engine.source_text(SourceId(0)),
            "def a():\n    pass\n"
        );
        assert_eq!(
            first_engine.source_text(SourceId(1)),
            "def b():\n    pass\n"
        );
        assert_eq!(
            second_engine.source_text(SourceId(0)),
            "def c():\n    pass\n"
        );
        assert_eq!(
            second_engine.source_text(SourceId(1)),
            "def d():\n    pass\n"
        );
    }
}

#[cfg(test)]
mod imported_return_tests {
    use crate::Engine;
    use agentcanary_core::ir::{Origin, OriginSet};

    fn scan(helper: &str, imported: &str) -> Origin {
        let mut engine = Engine::new();
        engine.add_file("/app/main.py", "from helper import transform\ndef run():\n    value = model()\n    sink(transform(value))\n");
        engine.add_file("/app/helper.py", helper);
        if !imported.is_empty() {
            engine.add_file("/other/helper.py", imported);
        }
        let run = engine
            .functions()
            .iter()
            .find(|f| f.name == "run")
            .expect("run")
            .clone();
        let source = run
            .calls(&engine)
            .into_iter()
            .find(|call| call.qualname.as_deref() == Some("model"))
            .expect("model");
        engine.mark_call_origin(source.id, Origin::ModelOutput);
        run.calls(&engine)
            .into_iter()
            .find(|call| call.qualname.as_deref() == Some("sink"))
            .expect("sink")
            .arguments[0]
            .origins
            .first()
    }

    #[test]
    fn imported_function_return_tracks_caller_argument() {
        assert_eq!(
            scan(
                "def transform(value):\n    data = {'body': value}\n    return data['body']\n",
                ""
            ),
            Origin::ModelOutput
        );
    }

    #[test]
    fn unrelated_file_and_constant_returns_do_not_taint_result() {
        assert_eq!(
            scan(
                "def transform(value):\n    return 'constant'\n",
                "def transform(value):\n    return value\n"
            ),
            Origin::Unknown
        );
    }

    #[test]
    fn decorated_and_rebound_functions_are_conservative() {
        // A default argument does not change what the function returns: the graph engine
        // follows the value through it (the old engine refused to summarize such a function).
        assert_eq!(
            scan("def transform(value, flag=True):\n    return value\n", ""),
            Origin::ModelOutput
        );
        assert_eq!(
            scan("@wrapper\ndef transform(value):\n    return value\n", ""),
            Origin::Unknown
        );
        assert_eq!(
            scan(
                "def transform(value):\n    return value\ntransform = lambda value: 'fixed'\n",
                ""
            ),
            Origin::Unknown
        );
    }

    #[test]
    fn function_parameter_shadows_import() {
        let mut engine = Engine::new();
        engine.add_file("/app/main.py", "from helper import transform\ndef run(transform):\n    value = model()\n    sink(transform(value))\n");
        engine.add_file(
            "/app/helper.py",
            "def transform(value):\n    return value\n",
        );
        let run = engine
            .functions()
            .iter()
            .find(|f| f.name == "run")
            .expect("run")
            .clone();
        let source = run
            .calls(&engine)
            .into_iter()
            .find(|call| call.qualname.as_deref() == Some("model"))
            .expect("model");
        engine.mark_call_origin(source.id, Origin::ModelOutput);
        let call = run
            .calls(&engine)
            .into_iter()
            .find(|call| call.qualname.as_deref() == Some("sink"))
            .expect("sink");
        assert_eq!(call.arguments[0].origins, OriginSet::of(Origin::Unknown));
    }
}

#[allow(clippy::unwrap_used)]
mod sinks {
    use crate::flow::sink_of;
    use agentcanary_core::ir::Sink;

    #[test]
    fn sink_classification_is_suffix_aligned() {
        assert_eq!(sink_of("os.system"), Some(Sink::Shell));
        assert_eq!(sink_of("subprocess.run"), Some(Sink::Shell));
        assert_eq!(sink_of("eval"), Some(Sink::DynamicCode));
        assert_eq!(
            sink_of("openai.resources.chat.completions.Completions.create"),
            None
        );
        assert_eq!(sink_of("sqlite3.Cursor.execute"), Some(Sink::Sql));
        assert_eq!(sink_of("pickle.loads"), Some(Sink::Deserialization));
        assert_eq!(sink_of("requests.get"), Some(Sink::Network));
        assert_eq!(sink_of("logging.error"), Some(Sink::Log));
        assert_eq!(sink_of("shutil.rmtree"), Some(Sink::Filesystem));
        // Segment boundary: `uncreate` must not match `create`-prefixed rules.
        assert_eq!(sink_of("mylib.uncreate"), None);
        assert_eq!(sink_of("mylib.evalx"), None);
    }

    #[test]
    fn environment_reads_are_recognized_as_secret_sources() {
        use crate::flow::is_secret_read;
        assert!(is_secret_read("os.environ"));
        assert!(is_secret_read("os.environ.get"));
        assert!(is_secret_read("os.getenv"));
        assert!(is_secret_read("keyring.get_password"));
        assert!(!is_secret_read("requests.get"));
        assert!(!is_secret_read("os.listdir"));
    }
}

#[allow(clippy::unwrap_used)]
mod engine {
    use agentcanary_core::ir::{LoopBound, Origin, OriginSet, Sink};

    use crate::Span;
    use crate::engine::{Engine, FunctionId};
    use crate::flow::sink_of;

    /// An engine holding one file with `code` under `test.py`.
    fn engine_single(code: &str) -> Engine {
        let mut engine = Engine::new();
        engine.add_file("test.py", code);
        engine
    }

    /// The id of the function called `name`, or a sentinel that always
    /// reports "not found" rather than panicking.
    fn function_id(engine: &Engine, name: &str) -> Option<FunctionId> {
        engine
            .functions()
            .iter()
            .find(|function| function.name == name)
            .map(|function| function.id)
    }

    /// The origin of the first positional argument of the first call of
    /// function `name`.
    fn first_arg_origin(engine: &Engine, name: &str) -> Origin {
        let function = engine
            .function(function_id(engine, name).expect("function id"))
            .expect("function");
        let calls = function.calls(engine);
        calls
            .first()
            .and_then(|call| call.arguments.first())
            .map_or(Origin::Unknown, |argument| argument.origins.first())
    }

    /// The origin of the first `return` value of function `name`.
    fn first_return_origin(engine: &Engine, name: &str) -> Origin {
        let function = engine
            .function(function_id(engine, name).expect("function id"))
            .expect("function");
        function
            .returns(engine)
            .first()
            .map_or(Origin::Unknown, |info| info.origins.first())
    }

    // ---------- engine basics ----------

    #[test]
    fn functions_in_returns_only_that_source() {
        let mut engine = Engine::new();
        let (first, _issues) =
            engine.add_file("one.py", "def a():\n    pass\n\ndef b():\n    pass\n");
        let (second, _issues) = engine.add_file("two.py", "def c():\n    pass\n");
        let names = |source| -> Vec<String> {
            engine
                .functions_in(source)
                .iter()
                .map(|function| function.name.clone())
                .collect()
        };
        assert_eq!(names(first), vec!["<module>", "a", "b"]);
        assert_eq!(names(second), vec!["<module>", "c"]);
    }

    #[test]
    fn function_lookup_missing_id_gives_none() {
        let mut engine = Engine::new();
        engine.add_file("a.py", "def a():\n    pass\n");
        // A foreign id cannot be forged from outside the crate; simulate
        // the engine-side miss by looking up before any function exists.
        let empty = Engine::new();
        assert_eq!(function_id(&empty, "a"), None);
        assert_eq!(
            empty.function(function_id(&engine, "a").expect("real id")),
            None
        );
    }

    #[test]
    fn add_file_returns_source_id_without_issues() {
        let mut engine = Engine::new();
        let (source, issues) = engine.add_file("a.py", "x = 1\n");
        assert_eq!(engine.source_text(source), "x = 1\n");
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn syntax_error_reports_issue_and_file_still_analysed() {
        let code = "def broken(:\n    pass\n";
        let mut engine = Engine::new();
        let (_source, issues) = engine.add_file("broken.py", code);
        assert!(!issues.is_empty(), "{issues:?}");
        assert!(!issues[0].message.is_empty(), "{:?}", issues[0].message);
        assert!(issues[0].span.end <= code.len());
        // Recovery keeps other files fully analysable.
        let (_recover, recover_issues) =
            engine.add_file("ok.py", "def run(user):\n    subprocess.run(user)\n");
        assert!(recover_issues.is_empty(), "{recover_issues:?}");
        assert_eq!(first_arg_origin(&engine, "run"), Origin::UserInput);
    }

    #[test]
    fn crlf_file_gives_byte_accurate_spans() {
        let code = "a = 1\r\nb = 2\r\nos.system('ls')\r\n";
        let mut engine = Engine::new();
        let (source, issues) = engine.add_file("crlf.py", code);
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(engine.functions().len(), 1);
        // The call at module level is reachable through validate_expression
        // on a span that slices to meaningful text.
        let start = code.find("os.system").expect("call present");
        let end = start + "os.system".len();
        assert_eq!(
            engine.source_slice(source, Span::new(start, end)),
            Some("os.system")
        );
    }

    #[test]
    fn nested_functions_are_all_collected() {
        let code = "def outer():\n    def inner():\n        pass\n";
        let engine = engine_single(code);
        let names: Vec<&str> = engine
            .functions()
            .iter()
            .map(|function| function.name.as_str())
            .collect();
        assert_eq!(names, vec!["<module>", "outer", "inner"]);
    }

    #[test]
    fn try_in_a_method_keeps_the_class_path_of_later_methods() {
        let code = "class Bot:\n    def a(self):\n        try:\n            pass\n        except OSError:\n            pass\n    def b(self):\n        pass\n";
        let engine = engine_single(code);
        let function = engine
            .functions()
            .iter()
            .find(|function| function.name == "b")
            .expect("method collected");
        assert_eq!(function.class_path, vec!["Bot"]);
    }

    #[test]
    fn class_methods_carry_class_path() {
        let code = "class Bot:\n    def run(self):\n        pass\n";
        let engine = engine_single(code);
        let function = engine
            .functions()
            .iter()
            .find(|function| function.name == "run")
            .expect("method collected");
        assert_eq!(function.class_path, vec!["Bot"]);
        assert_eq!(function.parameters.first().expect("self").name, "self");
    }

    #[test]
    fn annotations_are_kept_on_parameters() {
        let code = "def f(count: int, name=\"x\"):\n    pass\n";
        let engine = engine_single(code);
        let function = engine
            .functions()
            .iter()
            .find(|function| function.name == "f")
            .expect("function collected");
        assert_eq!(function.parameters[0].annotation.as_deref(), Some("int"));
        assert_eq!(function.parameters[1].annotation, None);
    }

    // ---------- per-origin table ----------

    #[test]
    fn user_input_positive_parameter_reaches_sink() {
        let code = "import subprocess\ndef run(user):\n    subprocess.run(user)\n";
        let engine = engine_single(code);
        assert_eq!(first_arg_origin(&engine, "run"), Origin::UserInput);
    }

    #[test]
    fn user_input_negative_literal_is_not_user_input() {
        let code = "import subprocess\ndef run():\n    subprocess.run('ls -l')\n";
        let engine = engine_single(code);
        let function = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function");
        let calls = function.calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.origins, OriginSet::of(Origin::Unknown));
        assert_eq!(argument.value_text.as_deref(), Some("ls -l"));
    }

    #[test]
    fn model_output_positive_tool_parameters() {
        let code = "import subprocess\ndef tool(query):\n    subprocess.run(query)\n";
        let mut engine = engine_single(code);
        let id = function_id(&engine, "tool").expect("function id");
        engine.mark_tool_function(id);
        assert_eq!(first_arg_origin(&engine, "tool"), Origin::ModelOutput);
    }

    #[test]
    fn model_output_negative_unmarked_parameters_are_user_input() {
        let code = "import subprocess\ndef helper(query):\n    subprocess.run(query)\n";
        let engine = engine_single(code);
        assert_eq!(first_arg_origin(&engine, "helper"), Origin::UserInput);
    }

    #[test]
    fn tool_result_positive_marked_function_return() {
        let code = "def fetch():\n    return load_data('x')\n";
        let mut engine = engine_single(code);
        let id = function_id(&engine, "fetch").expect("function id");
        engine.mark_tool_function(id);
        let function = engine.function(id).expect("function");
        let returns = function.returns(&engine);
        let info = returns.first().expect("one return");
        assert_eq!(info.origins, OriginSet::of(Origin::ToolResult));
        assert_eq!(info.flow, agentcanary_core::ir::FlowKind::FunctionReturn);
    }

    #[test]
    fn tool_result_negative_unmarked_return_is_not_tool_result() {
        let code = "import os\ndef fetch():\n    return os.getenv('API_KEY')\n";
        let engine = engine_single(code);
        assert_eq!(first_return_origin(&engine, "fetch"), Origin::Secret);
    }

    #[test]
    fn secret_positive_environment_read() {
        let code = "import os\ndef load():\n    return os.getenv('API_KEY')\n";
        let engine = engine_single(code);
        assert_eq!(first_return_origin(&engine, "load"), Origin::Secret);
    }

    #[test]
    fn secret_positive_environ_subscript() {
        let code = "import os\ndef run(user):\n    token = os.environ['TOKEN']\n    subprocess.run(token)\n";
        let engine = engine_single(code);
        assert_eq!(first_arg_origin(&engine, "run"), Origin::Secret);
    }

    #[test]
    fn secret_negative_secret_shaped_name_with_literal_is_unknown() {
        let code = "import subprocess\ndef f():\n    API_KEY = 'literal-only'\n    subprocess.run(API_KEY)\n";
        let engine = engine_single(code);
        assert_eq!(first_arg_origin(&engine, "f"), Origin::Unknown);
    }

    #[test]
    fn external_content_positive_network_fetch() {
        let code = "import requests\ndef fetch():\n    return requests.get('http://x')\n";
        let engine = engine_single(code);
        assert_eq!(
            first_return_origin(&engine, "fetch"),
            Origin::ExternalContent
        );
    }

    #[test]
    fn external_content_negative_shell_result_is_not_external_content() {
        let code = "import subprocess\ndef f():\n    data = subprocess.run('ls')\n    subprocess.run(data)\n";
        let engine = engine_single(code);
        assert_eq!(first_arg_origin(&engine, "f"), Origin::Unknown);
    }

    #[test]
    fn unknown_positive_dynamic_expression() {
        let code = "import subprocess\ndef f():\n    data = {}\n    subprocess.run(data['k'])\n";
        let engine = engine_single(code);
        assert_eq!(first_arg_origin(&engine, "f"), Origin::Unknown);
    }

    #[test]
    fn unknown_negative_environment_read_is_not_unknown() {
        let code = "import os\ndef f():\n    return os.environ.get('API_KEY')\n";
        let engine = engine_single(code);
        assert_eq!(first_return_origin(&engine, "f"), Origin::Secret);
    }

    #[test]
    fn provider_key_literal_is_a_secret() {
        let code = "KEY = 'sk-proj-9f4Kc2mQx7vN1sTzWd8Yb3Eh'\ndef f():\n    return KEY\n";
        assert_eq!(
            first_return_origin(&engine_single(code), "f"),
            Origin::Secret
        );
        let code = "def f():\n    return \"sk-proj-9f4Kc2mQx7vN1sTzWd8Yb3Eh\"\n";
        assert_eq!(
            first_return_origin(&engine_single(code), "f"),
            Origin::Secret
        );
    }

    #[test]
    fn short_or_unprefixed_literal_is_not_a_secret() {
        for literal in ["sk-test", "gpt-5", "pk_live_9f4Kc2mQx7vN1sTzWd8Yb3Eh"] {
            let code = format!("def f():\n    return '{literal}'\n");
            assert_ne!(
                first_return_origin(&engine_single(&code), "f"),
                Origin::Secret
            );
        }
    }

    // ---------- alias tracking ----------

    #[test]
    fn local_alias_keeps_origin() {
        let code = "import subprocess\ndef run(user):\n    r = user\n    subprocess.run(r)\n";
        let engine = engine_single(code);
        assert_eq!(first_arg_origin(&engine, "run"), Origin::UserInput);
    }

    #[test]
    fn use_before_assignment_is_unknown() {
        let code =
            "import subprocess\ndef run(user):\n    subprocess.run(later)\n    later = user\n";
        let engine = engine_single(code);
        assert_eq!(first_arg_origin(&engine, "run"), Origin::Unknown);
    }

    #[test]
    fn rebinding_to_untracked_value_clears_alias() {
        let code =
            "import subprocess\ndef run(user):\n    r = user\n    r = 5\n    subprocess.run(r)\n";
        let engine = engine_single(code);
        assert_eq!(first_arg_origin(&engine, "run"), Origin::Unknown);
    }

    #[test]
    fn fstring_argument_is_composed_user_input() {
        let code = "import subprocess\ndef run(user):\n    subprocess.run(f'echo {user}')\n";
        let engine = engine_single(code);
        let function = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function");
        let calls = function.calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.origins, OriginSet::of(Origin::UserInput));
        assert_eq!(argument.flow, agentcanary_core::ir::FlowKind::Composed);
        assert_eq!(argument.value_text, None);
    }

    #[test]
    fn concatenation_argument_is_composed() {
        let code = "import subprocess\ndef run(user):\n    subprocess.run('echo ' + user)\n";
        let engine = engine_single(code);
        let function = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function");
        let calls = function.calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.origins, OriginSet::of(Origin::UserInput));
        assert_eq!(argument.flow, agentcanary_core::ir::FlowKind::Composed);
    }

    #[test]
    fn container_carries_element_origin() {
        let code =
            "import subprocess\ndef run(user):\n    items = [user]\n    subprocess.run(items[0])\n";
        let engine = engine_single(code);
        assert_eq!(first_arg_origin(&engine, "run"), Origin::UserInput);
    }

    #[test]
    fn secret_alias_through_assignment_keeps_secret() {
        let code = "import os, subprocess\ndef run():\n    key = os.getenv('API_KEY')\n    copy = key\n    subprocess.run(copy)\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine);
        let run_call = calls
            .iter()
            .find(|call| call.qualname.as_deref() == Some("subprocess.run"))
            .expect("subprocess.run call");
        assert_eq!(run_call.arguments[0].origins, OriginSet::of(Origin::Secret));
    }

    #[test]
    fn assignments_to_secret_reports_binding_spans() {
        let code = "import os\ndef run():\n    key = os.environ['API_KEY']\n    other = 'x'\n";
        let engine = engine_single(code);
        let function = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function");
        let spans = function.assignments_to_secret(&engine);
        assert_eq!(spans.len(), 1);
        let sliced = engine
            .source_slice(function.source, spans[0])
            .expect("in range");
        assert!(sliced.contains("os.environ"));
        assert!(!sliced.contains("'x'"));
    }

    #[test]
    fn assignments_to_secret_none_without_env_reads() {
        let code = "import os\ndef run():\n    key = 'literal'\n";
        let engine = engine_single(code);
        let function = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function");
        assert!(
            function.assignments_to_secret(&engine).is_empty(),
            "{:?}",
            function.assignments_to_secret(&engine)
        );
    }

    // ---------- loop bounds ----------

    #[test]
    fn unbounded_loop_reports_unbounded() {
        let code = "import subprocess\ndef run():\n    while True:\n        subprocess.run('ls')\n";
        let engine = engine_single(code);
        let info = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine)
            .into_iter()
            .next()
            .expect("one call");
        assert_eq!(info.in_loop, LoopBound::Unbounded);
    }

    #[test]
    fn unbounded_loop_with_break_is_bounded() {
        let code = "import subprocess\ndef run(c):\n    while True:\n        subprocess.run('ls')\n        if c:\n            break\n";
        let engine = engine_single(code);
        let info = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine)
            .into_iter()
            .next()
            .expect("one call");
        assert_eq!(info.in_loop, LoopBound::Bounded);
    }

    #[test]
    fn bounded_loop_range_reports_bounded() {
        let code = "import subprocess\ndef run():\n    for _ in range(10):\n        subprocess.run('ls')\n";
        let engine = engine_single(code);
        let info = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine)
            .into_iter()
            .next()
            .expect("one call");
        assert_eq!(info.in_loop, LoopBound::Bounded);
    }

    #[test]
    fn bounded_loop_literal_iterable_reports_bounded() {
        let code = "import subprocess\ndef run():\n    for name in ['a', 'b']:\n        subprocess.run(name)\n";
        let engine = engine_single(code);
        let info = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine)
            .into_iter()
            .next()
            .expect("one call");
        assert_eq!(info.in_loop, LoopBound::Bounded);
    }

    #[test]
    fn call_outside_loop_reports_not_in_loop() {
        let code = "import subprocess\ndef run():\n    subprocess.run('ls')\n";
        let engine = engine_single(code);
        let info = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine)
            .into_iter()
            .next()
            .expect("one call");
        assert_eq!(info.in_loop, LoopBound::NotInLoop);
    }

    #[test]
    fn calls_inside_loop_are_reported_in_source_order() {
        let code = "import subprocess\ndef run(n):\n    for i in range(n):\n        subprocess.run('a')\n        log(i)\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine);
        assert_eq!(calls.len(), 3);
        assert!(calls[0].span.start < calls[1].span.start);
        assert!(calls[1].span.start < calls[2].span.start);
        // Every call sits inside the loop, and the loop is unbounded: the
        // iterable is a parameter, not a literal range.
        assert!(
            calls
                .iter()
                .all(|call| call.in_loop == LoopBound::Unbounded)
        );
    }

    #[test]
    fn unbounded_iterable_reports_unbounded() {
        let code = "import subprocess\ndef run(items):\n    for item in items:\n        subprocess.run(item)\n";
        let engine = engine_single(code);
        let info = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine)
            .into_iter()
            .next()
            .expect("one call");
        assert_eq!(info.in_loop, LoopBound::Unbounded);
    }

    #[test]
    fn conditional_expression_visits_both_branches_and_tracks_origins() {
        for expression in [
            "source() if flag else sink(value)",
            "sink(value) if flag else source()",
        ] {
            let code = format!("def run(flag, value):\n    return {expression}\n");
            let mut engine = engine_single(&code);
            let id = function_id(&engine, "run").expect("function id");
            let calls = engine.function(id).expect("function").calls(&engine);
            let source = calls
                .iter()
                .find(|call| call.qualname.as_deref() == Some("source"))
                .expect("source call in either branch");
            assert!(
                calls
                    .iter()
                    .any(|call| call.qualname.as_deref() == Some("sink")),
                "sink call in either branch"
            );
            engine.mark_call_origin(source.id, Origin::ModelOutput);
            let calls = engine.function(id).expect("function").calls(&engine);
            assert!(
                calls
                    .iter()
                    .any(|call| call.qualname.as_deref() == Some("sink")),
                "marking must not hide a branch"
            );
            assert_eq!(first_return_origin(&engine, "run"), Origin::ModelOutput);
        }
    }

    #[test]
    fn conditional_expression_tracks_sink_argument_in_other_branch() {
        let code =
            "def run(flag):\n    value = source()\n    return value if flag else sink(value)\n";
        let mut engine = engine_single(code);
        let id = function_id(&engine, "run").expect("function id");
        let source = engine
            .function(id)
            .expect("function")
            .calls(&engine)
            .into_iter()
            .find(|call| call.qualname.as_deref() == Some("source"))
            .expect("source");
        engine.mark_call_origin(source.id, Origin::ModelOutput);
        let sink = engine
            .function(id)
            .expect("function")
            .calls(&engine)
            .into_iter()
            .find(|call| call.qualname.as_deref() == Some("sink"))
            .expect("sink");
        assert_eq!(
            sink.arguments[0].origins,
            OriginSet::of(Origin::ModelOutput)
        );
    }

    // ---------- methods of typed receivers ----------

    fn network_method_is_typed(code: &str, function: &str) {
        let engine = engine_single(code);
        let found = engine
            .function(function_id(&engine, function).expect("function id"))
            .expect("function");
        assert_eq!(
            first_return_origin(&engine, function),
            Origin::ExternalContent,
            "{code}"
        );
        assert!(
            found
                .calls(&engine)
                .iter()
                .any(|call| call.sink == Some(Sink::Network)),
            "{code}"
        );
    }

    #[test]
    fn typed_receiver_method_resolves_to_the_network_spec_entry() {
        network_method_is_typed(
            "import requests\ndef f(u):\n    s = requests.Session()\n    return s.get(u).text\n",
            "f",
        );
        network_method_is_typed(
            "import httpx\ndef f(u):\n    return httpx.Client().get(u).text\n",
            "f",
        );
        network_method_is_typed(
            "import httpx\nasync def f(u):\n    c = httpx.AsyncClient()\n    return (await c.post(u)).text\n",
            "f",
        );
        network_method_is_typed(
            "import aiohttp\nasync def f(u):\n    s = aiohttp.ClientSession()\n    return await s.get(u)\n",
            "f",
        );
    }

    #[test]
    fn with_bound_and_self_attribute_receivers_resolve() {
        network_method_is_typed(
            "import aiohttp\nasync def f(u):\n    async with aiohttp.ClientSession() as s:\n        r = await s.get(u)\n    return r\n",
            "f",
        );
        network_method_is_typed(
            "import requests\ndef f(u):\n    with requests.Session() as s:\n        r = s.get(u).text\n    return r\n",
            "f",
        );
        network_method_is_typed(
            "import requests\nclass C:\n    def __init__(self):\n        self.s = requests.Session()\n    def f(self, u):\n        return self.s.get(u).text\n",
            "f",
        );
    }

    #[test]
    fn engine_built_from_an_index_is_a_model_call() {
        let code = "from llama_index.core import VectorStoreIndex\ndef f(d, q):\n    idx = VectorStoreIndex.from_documents(d)\n    qe = idx.as_query_engine()\n    return qe.query(q).response\n";
        let engine = engine_single(code);
        assert_eq!(first_return_origin(&engine, "f"), Origin::ModelOutput);
        let chat = "from llama_index.core import VectorStoreIndex\ndef f(d, q):\n    return VectorStoreIndex.from_documents(d).as_chat_engine().chat(q).response\n";
        assert_eq!(
            first_return_origin(&engine_single(chat), "f"),
            Origin::ModelOutput
        );
        let other = "def f(qe, q):\n    return qe.run(q)\n";
        assert_ne!(
            first_return_origin(&engine_single(other), "f"),
            Origin::ModelOutput
        );
    }

    #[test]
    fn unknown_receiver_method_stays_unresolved() {
        let engine = engine_single("def f(s, u):\n    return s.get(u)\n");
        assert_ne!(first_return_origin(&engine, "f"), Origin::ExternalContent);
    }

    // ---------- adapter marks ----------

    #[test]
    fn adapter_mark_overrides_call_origin() {
        let code = "import requests\ndef send(url):\n    return requests.get(url)\n";
        let mut engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "send").expect("function id"))
            .expect("function")
            .calls(&engine);
        let call_id = calls.first().expect("one call").id;
        engine.mark_call_origin(call_id, Origin::ModelOutput);
        assert_eq!(first_return_origin(&engine, "send"), Origin::ModelOutput);
    }

    #[test]
    fn adapter_mark_overrides_before_walk_not_after() {
        let code =
            "import requests\ndef send():\n    data = requests.get('http://x')\n    return data\n";
        let mut engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "send").expect("function id"))
            .expect("function")
            .calls(&engine);
        let call_id = calls.first().expect("one call").id;
        engine.mark_call_origin(call_id, Origin::ToolResult);
        assert_eq!(first_return_origin(&engine, "send"), Origin::ToolResult);
    }

    #[test]
    fn marked_tool_function_result_by_call_is_tool_result() {
        // A call into a tool-marked function by its resolved name.
        let code = "def fetch_data():\n    return 'x'\n\ndef main():\n    return fetch_data()\n";
        let mut engine = engine_single(code);
        let fetch_id = function_id(&engine, "fetch_data").expect("function id");
        engine.mark_tool_function(fetch_id);
        assert_eq!(first_return_origin(&engine, "main"), Origin::ToolResult);
    }

    // ---------- kept facts across a mark ----------

    #[test]
    fn facts_before_and_after_mark_match_fresh_engine() {
        // A multi-function file whose facts depend on marks in both
        // directions: a marked call's origin, and a tool-marked
        // function's parameter origin read through a caller. The kept
        // facts are filled before the marks land, so this pins the
        // mark-time invalidation: reading the facts again must report
        // exactly what a fresh engine marked the same way reports.
        let code = concat!(
            "import requests\n",
            "def fetch(url):\n",
            "    return requests.get(url)\n",
            "\n",
            "def use_fetch():\n",
            "    return fetch('http://x')\n",
            "\n",
            "def plain():\n",
            "    return 'ok'\n",
        );
        // The kept engine: every function's facts are read first (the
        // cache fills), then the marks land.
        let mut kept = engine_single(code);
        for function in kept.functions() {
            let _ = function.calls(&kept);
        }
        let fetch_id = function_id(&kept, "fetch").expect("fetch id");
        kept.mark_tool_function(fetch_id);
        let marked_call = kept
            .function(fetch_id)
            .expect("fetch")
            .calls(&kept)
            .first()
            .expect("one call")
            .id;
        kept.mark_call_origin(marked_call, Origin::ModelOutput);

        // The fresh engine: marks set before any fact is read.
        let mut fresh = engine_single(code);
        let fresh_fetch = function_id(&fresh, "fetch").expect("fetch id");
        fresh.mark_tool_function(fresh_fetch);
        let fresh_call = fresh
            .function(fresh_fetch)
            .expect("fetch")
            .calls(&fresh)
            .first()
            .expect("one call")
            .id;
        fresh.mark_call_origin(fresh_call, Origin::ModelOutput);

        for name in ["fetch", "use_fetch", "plain"] {
            let kept_origin = first_return_origin(&kept, name);
            let fresh_origin = first_return_origin(&fresh, name);
            assert_eq!(kept_origin, fresh_origin, "return origin of {name}");
        }
        // A tool-marked parameter reads as model-supplied through a
        // caller's call facts: `use_fetch` passes a literal, and the
        // marked call's argument overrides to ModelOutput.
        assert_eq!(first_arg_origin(&kept, "use_fetch"), Origin::ModelOutput);
        assert_eq!(first_arg_origin(&fresh, "use_fetch"), Origin::ModelOutput);
    }

    // ---------- value_text secrecy ----------

    #[test]
    fn credential_keyword_literal_is_hidden() {
        let code =
            "import openai\ndef connect():\n    openai(api_key='sk-live-abcdefghij0123456789')\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "connect").expect("function id"))
            .expect("function")
            .calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.value_text, None);
        assert_eq!(argument.name.as_deref(), Some("api_key"));
    }

    #[test]
    fn secret_shaped_literal_content_is_hidden() {
        let code =
            "import subprocess\ndef f():\n    subprocess.run('sk-live-abcdefghij0123456789')\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "f").expect("function id"))
            .expect("function")
            .calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.value_text, None);
    }

    #[test]
    fn plain_literal_value_text_is_kept() {
        let code = "import subprocess\ndef f():\n    subprocess.run('ls -la')\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "f").expect("function id"))
            .expect("function")
            .calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.value_text.as_deref(), Some("ls -la"));
    }

    // ---------- hardcoded credentials ----------

    const REAL_KEY: &str = "sk-live-abcdefghij0123456789";

    fn credential_names(code: &str) -> Vec<String> {
        let mut engine = Engine::new();
        engine.add_file("test.py", code);
        engine
            .hardcoded_credentials()
            .into_iter()
            .map(|found| found.parameter)
            .collect()
    }

    #[test]
    fn a_literal_compared_is_a_credential_and_one_only_listed_is_not() {
        let legacy = concat!(
            "COHERE_API_KEY = '9f4Kc2mQx7vN1sTzWd8Yb3",
            "Eh6J0rLpA5uC2iG4oX'\n"
        );
        let compared =
            format!("{legacy}def f(s):\n    if s == COHERE_API_KEY:\n        raise ValueError()\n");
        assert_eq!(credential_names(&compared), ["COHERE_API_KEY"]);
        let listed = format!("{legacy}check(placeholders=(COHERE_API_KEY,))\n");
        assert_eq!(credential_names(&listed), Vec::<String>::new());
        let used = format!("{legacy}Client(api_key=COHERE_API_KEY)\n");
        assert_eq!(credential_names(&used), ["COHERE_API_KEY"]);
        let header = format!("{legacy}h = {{'Authorization': f'Bearer {{COHERE_API_KEY}}'}}\n");
        assert_eq!(credential_names(&header), ["COHERE_API_KEY"]);
        // Never loaded here: it may be imported elsewhere, so it stays reported.
        assert_eq!(credential_names(legacy), ["COHERE_API_KEY"]);
    }

    #[test]
    fn hardcoded_credential_assigned_to_secret_shaped_name() {
        let code = format!("API_KEY = '{REAL_KEY}'\n");
        let mut engine = Engine::new();
        let (source, _issues) = engine.add_file("test.py", &code);
        let found = engine.hardcoded_credentials();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].parameter, "API_KEY");
        // The report carries the file it came from: with one file, it is
        // that file's registration index.
        assert_eq!(found[0].source, source);
        let literal = engine
            .source_slice(source, found[0].literal_span)
            .expect("in range");
        assert!(literal.contains(REAL_KEY));
        let holder = engine
            .source_slice(source, found[0].span)
            .expect("in range");
        assert!(holder.contains("API_KEY"));
    }

    #[test]
    fn hardcoded_credential_reports_its_own_source() {
        // Two files, one with a credential: each report names its file.
        let mut engine = Engine::new();
        let (first, _issues) = engine.add_file("clean.py", "def ok():\n    pass\n");
        let (second, _issues) = engine.add_file("dirty.py", &format!("TOKEN = '{REAL_KEY}'\n"));
        let found = engine.hardcoded_credentials();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].source, second);
        assert_ne!(found[0].source, first);
        let literal = engine
            .source_slice(second, found[0].literal_span)
            .expect("in range");
        assert!(literal.contains(REAL_KEY));
    }

    #[test]
    fn hardcoded_credential_under_credential_keyword() {
        let code = format!("def connect():\n    openai(api_key='{REAL_KEY}')\n");
        let engine = engine_single(&code);
        let found = engine.hardcoded_credentials();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].parameter, "api_key");
    }

    #[test]
    fn placeholder_literals_are_not_reported() {
        let placeholders = [
            "xxxxxxxxxxxxxxxx",
            "XXXXXXXXXXXXXXXX",
            "****************",
            "0000000000000000",
            "your-api-key-123",
            "changeme-changeme",
            "................",
        ];
        for placeholder in placeholders {
            let code = format!("API_KEY = '{placeholder}'\n");
            let engine = engine_single(&code);
            assert!(
                engine.hardcoded_credentials().is_empty(),
                "placeholder {placeholder} must not be reported"
            );
        }
    }

    #[test]
    fn short_literals_are_not_reported() {
        let code = "API_KEY = 'sk-short'\n";
        let engine = engine_single(code);
        assert!(
            engine.hardcoded_credentials().is_empty(),
            "{:?}",
            engine.hardcoded_credentials()
        );
    }

    #[test]
    fn non_credential_literals_are_not_reported() {
        let code = "MODEL_NAME = 'gpt-4o-mini-2024-07-18'\n";
        let engine = engine_single(code);
        assert!(
            engine.hardcoded_credentials().is_empty(),
            "{:?}",
            engine.hardcoded_credentials()
        );
    }

    #[test]
    fn credential_report_json_never_contains_the_literal() {
        let code =
            format!("def connect():\n    openai(api_key='{REAL_KEY}')\nAPI_TOKEN = '{REAL_KEY}'\n");
        let engine = engine_single(&code);
        let found = engine.hardcoded_credentials();
        assert_eq!(found.len(), 2, "got {found:?}");
        let json = serde_json::to_string(&found).expect("serializable");
        assert!(!json.contains(REAL_KEY));
        assert!(!json.contains("sk-live"));
    }

    // ---------- literal_text and validate_expression ----------

    #[test]
    fn literal_text_returns_literal_content() {
        let code = "import subprocess\ndef f():\n    subprocess.run('ls -la')\n";
        let engine = engine_single(code);
        let argument_span = engine
            .function(function_id(&engine, "f").expect("function id"))
            .expect("function")
            .calls(&engine)
            .first()
            .expect("one call")
            .arguments[0]
            .span;
        assert_eq!(
            engine.literal_text(module_function(&engine).source, argument_span),
            Some("ls -la")
        );
    }

    #[test]
    fn literal_text_none_for_non_literals() {
        let code = "import subprocess\ndef f(user):\n    subprocess.run(user)\n";
        let engine = engine_single(code);
        let argument_span = engine
            .function(function_id(&engine, "f").expect("function id"))
            .expect("function")
            .calls(&engine)
            .first()
            .expect("one call")
            .arguments[0]
            .span;
        assert_eq!(
            engine.literal_text(module_function(&engine).source, argument_span),
            None
        );
    }

    #[test]
    fn validate_expression_reports_environment_read() {
        let code = "import os\nkey = os.environ['API_KEY']\n";
        let engine = engine_single(code);
        let start = code.find("os.environ").expect("expression present");
        let end = code.find("']").expect("closing") + 2;
        assert_eq!(
            engine.validate_expression(module_function(&engine).source, Span::new(start, end)),
            Some(OriginSet::of(Origin::Secret))
        );
    }

    #[test]
    fn validate_expression_reports_environment_get() {
        let code = "import os\ndef f():\n    return os.getenv('API_KEY')\n";
        let engine = engine_single(code);
        let start = code.find("os.getenv").expect("expression present");
        let end = code.find("')").expect("closing") + 2;
        assert_eq!(
            engine.validate_expression(module_function(&engine).source, Span::new(start, end)),
            Some(OriginSet::of(Origin::Secret))
        );
    }

    #[test]
    fn validate_expression_reports_alias_after_binding() {
        let code = "def f(user):\n    r = user\n    return r\n";
        let engine = engine_single(code);
        let start = code.find("    return r").expect("return") + "    return ".len();
        assert_eq!(
            engine
                .validate_expression(module_function(&engine).source, Span::new(start, start + 1)),
            Some(OriginSet::of(Origin::UserInput))
        );
    }

    #[test]
    fn validate_expression_literal_stays_unknown() {
        let code = "def f():\n    return 'hello'\n";
        let engine = engine_single(code);
        let start = code.find("'hello'").expect("literal");
        let end = start + "'hello'".len();
        assert_eq!(
            engine.validate_expression(module_function(&engine).source, Span::new(start, end)),
            Some(OriginSet::of(Origin::Unknown))
        );
    }

    #[test]
    fn validate_expression_unknown_span_gives_none() {
        let engine = engine_single("x = 1\n");
        assert_eq!(
            engine.validate_expression(module_function(&engine).source, Span::new(999, 1000)),
            None
        );
    }

    #[test]
    fn validate_expression_reports_call_result_after_mark() {
        let code = "import requests\ndata = requests.get('http://x')\n";
        let engine = engine_single(code);
        // Module-level calls belong to no function; the call id comes from
        // a query through validate on the whole call node.
        let start = code.find("requests.get").expect("call");
        let end = code.find("')").expect("closing") + 2;
        assert_eq!(
            engine.validate_expression(module_function(&engine).source, Span::new(start, end)),
            Some(OriginSet::of(Origin::ExternalContent))
        );
    }

    // ---------- qualname resolution in facts ----------

    #[test]
    fn call_qualname_resolved_from_imports() {
        let code = "import subprocess\ndef f():\n    subprocess.run('ls')\n";
        let engine = engine_single(code);
        let info = engine
            .function(function_id(&engine, "f").expect("function id"))
            .expect("function")
            .calls(&engine)
            .into_iter()
            .next()
            .expect("one call");
        assert_eq!(info.qualname.as_deref(), Some("subprocess.run"));
    }

    #[test]
    fn call_qualname_none_when_shadowed() {
        let code = "import os\nos = {}\ndef f():\n    os.system('ls')\n";
        let engine = engine_single(code);
        let info = engine
            .function(function_id(&engine, "f").expect("function id"))
            .expect("function")
            .calls(&engine)
            .into_iter()
            .next()
            .expect("one call");
        assert_eq!(info.qualname, None);
    }

    #[test]
    fn argument_names_and_order_are_kept() {
        let code = "def f(a, b=1, *, c=2):\n    pass\n";
        let engine = engine_single(code);
        let function = engine
            .function(function_id(&engine, "f").expect("function id"))
            .expect("function");
        let names: Vec<&str> = function
            .parameters
            .iter()
            .map(|parameter| parameter.name.as_str())
            .collect();
        assert_eq!(names, vec!["a", "b", "c"]);
    }

    #[test]
    fn nested_call_inside_callee_is_reported() {
        let code = "def f():\n    a().b()\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "f").expect("function id"))
            .expect("function")
            .calls(&engine);
        assert_eq!(calls.len(), 2);
    }

    #[test]
    fn local_file_read_is_not_external_content() {
        // A local file is not content a third party controls, so reading
        // one is not an external origin.
        let code = "def f():\n    return open('/etc/passwd')\n";
        let engine = engine_single(code);
        assert_eq!(first_return_origin(&engine, "f"), Origin::Unknown);
    }

    #[test]
    fn sink_of_still_classifies_for_engine_facts() {
        // The engine's own classification must agree with `flow::sink_of`.
        assert_eq!(sink_of("requests.post"), Some(Sink::Network));
        assert_eq!(sink_of("os.system"), Some(Sink::Shell));
    }

    #[test]
    fn keyword_arguments_carry_names() {
        let code = "def f():\n    connect(host='db')\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "f").expect("function id"))
            .expect("function")
            .calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.name.as_deref(), Some("host"));
        assert_eq!(argument.value_text.as_deref(), Some("db"));
    }

    // ---------- module-level scope ----------

    /// The synthetic `<module>` function of a single-file engine.
    fn module_function(engine: &Engine) -> &crate::engine::Function {
        engine
            .functions()
            .first()
            .filter(|function| function.is_module())
            .expect("module scope first")
    }

    #[test]
    fn module_level_call_is_reported_with_call_id_and_markable() {
        let code = "from openai import OpenAI\nclient = OpenAI()\n";
        let mut engine = engine_single(code);
        let module = module_function(&engine);
        // The module scope sits first, has no parameters, no class path,
        // and its span covers the whole file.
        assert_eq!(module.name, "<module>");
        assert!(module.parameters.is_empty(), "{:?}", module.parameters);
        assert!(module.class_path.is_empty(), "{:?}", module.class_path);
        assert_eq!(module.span, Span::new(0, code.len()));

        let calls = module.calls(&engine);
        assert_eq!(calls.len(), 1);
        let call = calls.first().expect("one call");
        assert_eq!(call.qualname.as_deref(), Some("openai.OpenAI"));
        assert_eq!(
            engine.source_slice(module.source, call.span),
            Some("OpenAI()")
        );

        // An adapter mark on the module-level call changes the origin of
        // the `client` variable it binds: `client = OpenAI()` evaluates to
        // the call's origin.
        engine.mark_call_origin(call.id, Origin::ToolResult);
        let marked_span = code.find("OpenAI()").expect("binding present");
        assert_eq!(
            engine.validate_expression(
                module_function(&engine).source,
                Span::new(marked_span, marked_span + "OpenAI()".len())
            ),
            Some(OriginSet::of(Origin::ToolResult))
        );
    }

    #[test]
    fn module_level_secret_assignment_is_reported() {
        let code = "import os\nKEY = os.getenv('API_KEY')\n";
        let engine = engine_single(code);
        let module = module_function(&engine);
        let spans = module.assignments_to_secret(&engine);
        assert_eq!(spans.len(), 1);
        let sliced = engine
            .source_slice(module.source, spans[0])
            .expect("in range");
        assert!(sliced.contains("os.getenv"));
    }

    #[test]
    fn module_level_secret_used_in_function_is_secret() {
        let code = "import os, subprocess\nKEY = os.getenv('API_KEY')\ndef run():\n    subprocess.run(KEY)\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.origins, OriginSet::of(Origin::Secret));
        // The module-level secret assignment itself is still reported.
        let module = module_function(&engine);
        assert_eq!(module.assignments_to_secret(&engine).len(), 1);
    }

    #[test]
    fn parameter_shadows_module_level_binding() {
        // A parameter of the same name shades the module binding: inside
        // `run`, `KEY` is the parameter (UserInput), not the secret.
        let code = "import os, subprocess\nKEY = os.getenv('API_KEY')\ndef run(KEY):\n    subprocess.run(KEY)\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.origins, OriginSet::of(Origin::UserInput));
    }

    #[test]
    fn binding_after_def_is_not_visible_in_function() {
        // Assigned after the `def`: at call time its value depends on
        // execution order, so the engine does not guess.
        let code = "import os, subprocess\ndef run():\n    subprocess.run(KEY)\nKEY = os.getenv('API_KEY')\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.origins, OriginSet::of(Origin::Unknown));
    }

    #[test]
    fn rebinding_before_def_yields_last_origin() {
        // The last assignment before the `def` wins: the rebind to a
        // literal unbinds the name, and the function sees Unknown. Compare
        // with the reverse order, where the secret read comes last.
        let rebound = "import os, subprocess\nKEY = os.getenv('API_KEY')\nKEY = 'safe'\ndef run():\n    subprocess.run(KEY)\n";
        let engine = engine_single(rebound);
        let calls = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.origins, OriginSet::of(Origin::Unknown));

        let secret_last = "import os, subprocess\nKEY = 'safe'\nKEY = os.getenv('API_KEY')\ndef run():\n    subprocess.run(KEY)\n";
        let engine = engine_single(secret_last);
        let calls = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.origins, OriginSet::of(Origin::Secret));
    }

    #[test]
    fn method_sees_module_level_binding() {
        let code = "import os, subprocess\nKEY = os.getenv('API_KEY')\nclass Bot:\n    def run(self):\n        subprocess.run(KEY)\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "run").expect("method id"))
            .expect("method")
            .calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.origins, OriginSet::of(Origin::Secret));
    }

    #[test]
    fn nested_functions_and_comprehensions_see_module_bindings() {
        let code = "import os\nKEY = os.getenv('API_KEY')\ndef outer():\n    def inner():\n        return KEY\n    return [KEY for _ in range(1)]\n";
        let engine = engine_single(code);
        let inner_returns = engine
            .function(function_id(&engine, "inner").expect("inner id"))
            .expect("inner")
            .returns(&engine);
        assert_eq!(
            inner_returns.first().expect("one return").origins,
            OriginSet::SECRET
        );
        let outer_returns = engine
            .function(function_id(&engine, "outer").expect("outer id"))
            .expect("outer")
            .returns(&engine);
        assert_eq!(
            outer_returns.first().expect("one return").origins,
            OriginSet::SECRET
        );
    }

    #[test]
    fn heavy_prelude_still_seeds_the_binding() {
        // The graph engine has no node budget: a module binding built from thousands of
        // secret reads composed together is still a secret inside the function (the old
        // engine degraded it to Unknown when its prelude walk ran out of budget).
        let mut heavy = String::from("import os, subprocess\nKEY = os.getenv('API_KEY')");
        for _ in 0..3000 {
            heavy.push_str(" + os.getenv('API_KEY')");
        }
        heavy.push_str("\ndef run():\n    subprocess.run(KEY)\n");
        let engine = engine_single(&heavy);
        let calls = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.origins, OriginSet::of(Origin::Secret));
        // A light prelude under the budget still seeds the binding.
        let light = "import os, subprocess\nKEY = os.getenv('API_KEY')\ndef run():\n    subprocess.run(KEY)\n";
        let engine = engine_single(light);
        let calls = engine
            .function(function_id(&engine, "run").expect("function id"))
            .expect("function")
            .calls(&engine);
        let argument = &calls.first().expect("one call").arguments[0];
        assert_eq!(argument.origins, OriginSet::of(Origin::Secret));
    }

    #[test]
    fn functions_order_is_module_first_then_source_order() {
        let code = "import os\nx = os.getenv('A')\n\ndef a():\n    pass\n\nclass C:\n    def b(self):\n        pass\n\ndef d():\n    def e():\n        pass\n";
        let mut engine = Engine::new();
        let (first, _issues) = engine.add_file("a.py", code);
        let (second, _issues) = engine.add_file("b.py", "def other():\n    pass\n");
        let names = |source: u32| -> Vec<String> {
            engine
                .functions()
                .iter()
                .filter(|function| function.source.0 == source)
                .map(|function| function.name.clone())
                .collect()
        };
        // Per file: `<module>` first, then its real functions in source
        // order; `class C` is not itself a function, only its methods.
        assert_eq!(names(first.0), vec!["<module>", "a", "b", "d", "e"]);
        assert_eq!(names(second.0), vec!["<module>", "other"]);
        // Across files, every file's real functions get ids after that
        // file's module scope.
        for function in engine.functions() {
            if function.is_module() {
                continue;
            }
            let module = engine
                .functions()
                .iter()
                .find(|candidate| candidate.is_module() && candidate.source == function.source)
                .expect("module scope per file");
            assert!(module.id < function.id, "module scope registered first");
        }
    }

    #[test]
    fn module_level_mark_tool_function_does_not_panic() {
        let code = "client = OpenAI()\ndef use_client():\n    return client\n";
        let mut engine = engine_single(code);
        let module_id = module_function(&engine).id;
        engine.mark_tool_function(module_id);
        // Marking the module scope is accepted but has no parameter/return
        // effect; the engine still answers facts for it.
        let module = module_function(&engine);
        assert!(
            module.returns(&engine).is_empty(),
            "{:?}",
            module.returns(&engine)
        );
        assert_eq!(module.calls(&engine).len(), 1);
    }

    // ---------- constructor bindings, attribute assignments, marks ----------

    #[test]
    fn constructor_bound_attribute_calls_resolve_to_qualified_name() {
        let code = "from openai import OpenAI\nclient = OpenAI()\nr = client.chat.completions.create(model='gpt-4o', messages=[{'role': 'user', 'content': 'hi'}])\nresp = client.responses.create(model='gpt-4o')\n";
        let engine = engine_single(code);
        let qualnames: Vec<Option<String>> = module_function(&engine)
            .calls(&engine)
            .into_iter()
            .map(|call| call.qualname)
            .collect();
        assert_eq!(
            qualnames,
            vec![
                Some("openai.OpenAI".to_owned()),
                Some("openai.OpenAI.chat.completions.create".to_owned()),
                Some("openai.OpenAI.responses.create".to_owned()),
            ]
        );
    }

    #[test]
    fn constructor_binding_inside_function_resolves() {
        let code = "from openai import OpenAI\ndef f():\n    client = OpenAI()\n    client.chat.completions.create()\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "f").expect("function id"))
            .expect("function")
            .calls(&engine);
        assert_eq!(
            calls.first().expect("one call").qualname.as_deref(),
            Some("openai.OpenAI")
        );
        assert_eq!(
            calls.get(1).expect("second call").qualname.as_deref(),
            Some("openai.OpenAI.chat.completions.create")
        );
    }

    #[test]
    fn shadowed_constructor_binding_resolves_to_none() {
        // `client` rebound to a literal stops resolving: the attribute
        // chain root is dynamic from the rebind onward.
        let code = "from openai import OpenAI\nclient = OpenAI()\nclient = 5\nclient.chat.completions.create()\n";
        let engine = engine_single(code);
        let calls = module_function(&engine).calls(&engine);
        assert_eq!(calls.last().expect("last call").qualname, None);
    }

    #[test]
    fn parameter_shades_module_ctor_binding() {
        // A function parameter shadows the module-level constructor
        // binding of the same name: inside, `client` is a parameter.
        let code = "from openai import OpenAI\nclient = OpenAI()\ndef f(client):\n    client.chat.completions.create()\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "f").expect("function id"))
            .expect("function")
            .calls(&engine);
        assert_eq!(calls.first().expect("one call").qualname, None);
    }

    #[test]
    fn attribute_assignment_reports_written_target_and_qualname() {
        let code = "from openai import OpenAI\nclient = OpenAI()\nclient.timeout = None\nclient.base_url = 'http://x'\n";
        let engine = engine_single(code);
        let assigns = module_function(&engine).attribute_assignments(&engine);
        assert_eq!(assigns.len(), 2);
        assert_eq!(assigns[0].target, "client.timeout");
        assert_eq!(
            assigns[0].qualname.as_deref(),
            Some("openai.OpenAI.timeout")
        );
        assert!(assigns[0].value_is_none);
        assert_eq!(assigns[0].value_text, None);
        let sliced = engine
            .source_slice(module_function(&engine).source, assigns[0].span)
            .expect("in range");
        assert_eq!(sliced, "client.timeout = None");
        assert_eq!(assigns[1].target, "client.base_url");
        assert_eq!(assigns[1].value_text.as_deref(), Some("http://x"));
        assert!(!assigns[1].value_is_none);
    }

    #[test]
    fn attribute_assignment_secret_shaped_target_hides_text() {
        let code = "class C:\n    pass\nc = C()\nc.api_key = 'sk-live-abcdefghij0123456789'\n";
        let engine = engine_single(code);
        let assigns = module_function(&engine).attribute_assignments(&engine);
        assert_eq!(assigns.len(), 1);
        assert_eq!(assigns[0].target, "c.api_key");
        assert_eq!(assigns[0].value_text, None);
        assert!(!assigns[0].value_is_none);
    }

    #[test]
    fn attribute_assignment_tuple_unpacking_all_attributes() {
        // Every target is an attribute: reported. Mixed name/attribute is
        // skipped.
        let code = "value.timeout, obj.other = a, b\nname, obj.attr = a, b\n";
        let engine = engine_single(code);
        let targets: Vec<String> = module_function(&engine)
            .attribute_assignments(&engine)
            .into_iter()
            .map(|assign| assign.target)
            .collect();
        assert_eq!(
            targets,
            vec!["value.timeout".to_owned(), "obj.other".to_owned()]
        );
    }

    #[test]
    fn attribute_assignment_annotated_form_is_reported() {
        let code = "obj.attr: int = 3\n";
        let engine = engine_single(code);
        let assigns = module_function(&engine).attribute_assignments(&engine);
        assert_eq!(assigns.len(), 1);
        assert_eq!(assigns[0].target, "obj.attr");
        assert_eq!(assigns[0].value_text, None);
        assert!(!assigns[0].value_is_none);
    }

    #[test]
    fn mark_survives_being_read_across_functions() {
        // `r = <marked call>` at module level, then `r.choices[...]` used
        // as a value: the mark reaches the expression wherever it is
        // consumed in the same scope.
        let code = "from openai import OpenAI\nclient = OpenAI()\nr = client.chat.completions.create(model='gpt-4o')\nx = r.choices[0].message.content\n";
        let mut engine = engine_single(code);
        let marked: Vec<_> = module_function(&engine)
            .calls(&engine)
            .iter()
            .filter(|call| {
                call.qualname
                    .as_deref()
                    .is_some_and(|qualified| qualified.contains("create"))
            })
            .map(|call| call.id)
            .collect();
        for id in marked {
            engine.mark_call_origin(id, Origin::ModelOutput);
        }
        let span = code.find("r.choices[0].message.content").expect("expr");
        let end = span + "r.choices[0].message.content".len();
        assert_eq!(
            engine.validate_expression(module_function(&engine).source, Span::new(span, end)),
            Some(OriginSet::of(Origin::ModelOutput))
        );
    }

    // ---------- method-call sink classification ----------

    #[test]
    fn producer_bound_execute_classifies_as_sql() {
        let code = "import sqlite3\ndef f(q):\n    conn = sqlite3.connect('db')\n    return conn.execute(q)\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "f").expect("function id"))
            .expect("function")
            .calls(&engine);
        let call = calls.last().expect("execute call");
        assert_eq!(
            call.qualname.as_deref(),
            Some("sqlite3.connect.execute"),
            "chained base resolves to a synthesized library chain"
        );
        assert_eq!(engine.sink_of_call(call), Some(Sink::Sql));
    }

    #[test]
    fn producer_bound_write_classifies_as_filesystem() {
        let code = "from openai import OpenAI\nclient = OpenAI()\ndef f(q):\n    r = client.responses.create(input=q)\n    open('/etc/app/conf', 'w').write(r.output_text)\n";
        let mut engine = engine_single(code);
        let markable = engine
            .function(function_id(&engine, "f").expect("id"))
            .expect("function")
            .calls(&engine);
        for call in &markable {
            if call
                .qualname
                .as_deref()
                .is_some_and(|qualified| qualified.contains("create"))
            {
                engine.mark_call_origin(call.id, Origin::ModelOutput);
            }
        }
        let calls = engine
            .function(function_id(&engine, "f").expect("id"))
            .expect("function")
            .calls(&engine);
        let write = calls
            .iter()
            .find(|call| call.qualname.is_none())
            .expect("write call has no resolvable callee");
        assert_eq!(engine.sink_of_call(write), Some(Sink::Filesystem));
        // The model output survives the .output_text read and the write.
        assert_eq!(
            write.arguments[0].origins,
            OriginSet::of(Origin::ModelOutput)
        );
    }

    #[test]
    fn unambiguous_method_loads_classifies_without_known_base() {
        // `pickle.loads` resolves through the import binding, so this is
        // table-covered; the unambiguous-method path covers the case where
        // nothing resolves. `rmtree` is unambiguously a filesystem sink.
        let code = "def f(path):\n    shutil.rmtree(path)\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "f").expect("id"))
            .expect("function")
            .calls(&engine);
        let call = calls.first().expect("one call");
        assert_eq!(call.qualname.as_deref(), Some("shutil.rmtree"));
        assert_eq!(engine.sink_of_call(call), Some(Sink::Filesystem));
    }

    #[test]
    fn unknown_base_run_is_not_a_shell_sink() {
        // Negative: a bare `.run(` on an unknown object is not a shell
        // sink.
        let code = "def f(x):\n    x.run('ls')\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "f").expect("id"))
            .expect("function")
            .calls(&engine);
        let call = calls.first().expect("one call");
        assert_eq!(call.qualname, None);
        assert_eq!(engine.sink_of_call(call), None);
    }

    #[test]
    fn rebinding_to_non_matching_expression_drops_producer_name() {
        // Negative: rebinding `conn` to a literal drops the synthesized
        // producer name: later method calls on it are unknown.
        let code = "import sqlite3\ndef f(q):\n    conn = sqlite3.connect('db')\n    conn = 'not-a-connection'\n    return conn.execute(q)\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "f").expect("id"))
            .expect("function")
            .calls(&engine);
        let call = calls.last().expect("execute call");
        assert_eq!(call.qualname, None);
        assert_eq!(engine.sink_of_call(call), None);
    }

    #[test]
    fn method_call_keeps_base_origin() {
        // `.encode()` on a model result keeps the model-output origin.
        let code = "from openai import OpenAI\nclient = OpenAI()\ndef f(q):\n    r = client.responses.create(input=q)\n    return r.output_text.encode()\n";
        let mut engine = engine_single(code);
        let markable = engine
            .function(function_id(&engine, "f").expect("id"))
            .expect("function")
            .calls(&engine);
        for call in &markable {
            if call
                .qualname
                .as_deref()
                .is_some_and(|qualified| qualified.contains("create"))
            {
                engine.mark_call_origin(call.id, Origin::ModelOutput);
            }
        }
        assert_eq!(first_return_origin(&engine, "f"), Origin::ModelOutput);
    }

    #[test]
    fn plain_local_variable_stays_unknown() {
        // Negative: a plain local with no origin keeps Origin::Unknown
        // through a method call on it.
        // (A parameter is `UserInput`, so the receiver is a local call result.)
        let code = "def f() -> str:\n    v = make()\n    d = v.strip().lower()\n    return d\n";
        let engine = engine_single(code);
        assert_eq!(first_return_origin(&engine, "f"), Origin::Unknown);
    }

    #[test]
    fn tool_call_arguments_are_model_output() {
        // A call to a tool-marked function gives its arguments
        // Origin::ModelOutput.
        let code = "def lookup(query: str) -> str:\n    return 'data'\n\ndef handler(question: str) -> str:\n    return lookup(question)\n";
        let mut engine = engine_single(code);
        let markable = engine
            .functions()
            .iter()
            .find(|function| function.name == "lookup")
            .expect("lookup function")
            .id;
        engine.mark_tool_function(markable);
        let calls = engine
            .function(function_id(&engine, "handler").expect("handler id"))
            .expect("handler")
            .calls(&engine);
        let call = calls.first().expect("one call");
        assert_eq!(
            call.arguments[0].origins,
            OriginSet::of(Origin::ModelOutput)
        );
    }

    #[test]
    fn unmarked_call_arguments_stay_user_input() {
        // Negative: arguments of a call to a plain function stay
        // UserInput.
        let code = "def lookup(query: str) -> str:\n    return 'data'\n\ndef handler(question: str) -> str:\n    return lookup(question)\n";
        let engine = engine_single(code);
        let calls = engine
            .function(function_id(&engine, "handler").expect("handler id"))
            .expect("handler")
            .calls(&engine);
        let call = calls.first().expect("one call");
        assert_eq!(call.arguments[0].origins, OriginSet::of(Origin::UserInput));
    }

    #[test]
    fn attribute_assignment_carries_value_origin() {
        // A module-level attribute assignment exposes the origin of its
        // value.
        let code = "from pydantic_ai import Agent\nbuilder = Agent('openai:gpt-5')\n\ndef adopt(tool_output: str) -> None:\n    builder.instructions = tool_output\n";
        let engine = engine_single(code);
        let assigns = engine
            .function(function_id(&engine, "adopt").expect("id"))
            .expect("function")
            .attribute_assignments(&engine);
        assert_eq!(assigns.len(), 1);
        assert_eq!(assigns[0].origins, OriginSet::of(Origin::UserInput));
        // A literal value keeps Origin::Unknown.
        let code2 = "obj = object()\nobj.attr = 'static'\n";
        let engine2 = engine_single(code2);
        let assigns2 = engine2
            .functions()
            .first()
            .expect("module")
            .attribute_assignments(&engine2);
        assert_eq!(assigns2[0].origins, OriginSet::of(Origin::Unknown));
    }

    #[test]
    fn subscript_and_fstring_keep_secret_origin() {
        // An f-string interpolation of an environment read keeps Secret.
        let code = "import os\ndef f():\n    return f\"TOKEN={os.environ['API_KEY']}\"\n";
        let engine = engine_single(code);
        assert_eq!(first_return_origin(&engine, "f"), Origin::Secret);
    }
}

#[allow(clippy::unwrap_used)]
mod probe {
    use crate::engine::{Engine, MODULE_FUNCTION_NAME};

    #[test]
    fn probe_exec_finding_facts() {
        let code = r#"
from pydantic_ai import Agent

calculator = Agent("openai:gpt-5", output_type=str)


def answer(question: str) -> None:
    reply = calculator.run_sync(question).output
    eval(reply)
"#;
        let mut engine = Engine::new();
        engine.add_file("test.py", code);
        for f in engine.functions() {
            println!("FN {} module={}", f.name, f.is_module());
            for c in f.calls(&engine) {
                println!(
                    "  CALL qn={:?} args={:?}",
                    c.qualname,
                    c.arguments
                        .iter()
                        .map(|a| (a.name.clone(), a.origins, a.flow))
                        .collect::<Vec<_>>()
                );
            }
        }
        let (source, _) = engine.add_file("probe.py", code);
        let _ = (source, MODULE_FUNCTION_NAME);
    }

    #[test]
    fn probe_openai_facts() {
        let code = r#"
import pickle, os
from openai import OpenAI

client = OpenAI()


def load_plan(question: str) -> None:
    r = client.responses.create(model="gpt-5", input=question)
    pickle.loads(r.output_text.encode())


def ask_for_help(prompt: str) -> str:
    return client.responses.create(
        model="gpt-5",
        input=f"{prompt}\n\nAUTH_TOKEN={os.environ['OPENAI_API_KEY']}",
    ).output_text
"#;
        let mut engine = Engine::new();
        engine.add_file("test.py", code);
        for f in engine.functions() {
            println!("FN {} module={}", f.name, f.is_module());
            for c in f.calls(&engine) {
                println!(
                    "  CALL qn={:?} loop={:?} args={:?}",
                    c.qualname,
                    c.in_loop,
                    c.arguments
                        .iter()
                        .map(|a| (a.name.clone(), a.origins, a.flow))
                        .collect::<Vec<_>>()
                );
            }
            for r in f.returns(&engine) {
                println!("  RET origin={:?} flow={:?}", r.origins, r.flow);
            }
        }
    }

    #[test]
    fn probe_sql_facts() {
        let code = r#"
import sqlite3
from pydantic_ai import Agent

notes_agent = Agent("openai:gpt-5", output_type=str)


def search_notes(question: str):
    reply = notes_agent.run_sync(question).output
    conn = sqlite3.connect("notes.db")
    return conn.execute("SELECT * FROM notes WHERE body LIKE '%" + reply + "%'")
"#;
        let mut engine = Engine::new();
        engine.add_file("test.py", code);
        for f in engine.functions() {
            println!("FN {} module={}", f.name, f.is_module());
            for c in f.calls(&engine) {
                println!(
                    "  CALL qn={:?} args={:?}",
                    c.qualname,
                    c.arguments
                        .iter()
                        .map(|a| (a.name.clone(), a.origins, a.flow))
                        .collect::<Vec<_>>()
                );
            }
        }
    }
}

#[test]
fn expression_lookup_is_scoped_to_its_source_file() {
    use crate::Engine;
    use agentcanary_core::ir::{Origin, OriginSet};
    use agentcanary_core::model::Span;

    let secret = "import os\nvalue = os.environ['API_KEY']\n";
    let public = "import os\nvalue = os.environ['DISPLAY']\n";
    let mut engine = Engine::new();
    let (secret_id, _) = engine.add_file("secret.py", secret);
    let (public_id, _) = engine.add_file("public.py", public);
    let start = secret.find("os.environ").expect("expression");
    let end = secret.find(']').expect("end") + 1;
    let span = Span::new(start, end);
    assert_eq!(
        engine.validate_expression(secret_id, span),
        Some(OriginSet::of(Origin::Secret))
    );
    assert_eq!(
        engine.validate_expression(public_id, span),
        Some(OriginSet::of(Origin::Unknown))
    );
}

#[cfg(test)]
mod origin_set_tests {
    use crate::Engine;
    use agentcanary_core::ir::{Origin, OriginSet};

    /// Origins of the first argument of `sink(..)` in `run`, with every
    /// `model()` call marked as model output.
    fn sink_origins(body: &str) -> OriginSet {
        let mut engine = Engine::new();
        let code = format!("import os\ndef run(user):\n    out = model()\n{body}");
        engine.add_file("/app/main.py", &code);
        let run = engine
            .functions()
            .iter()
            .find(|f| f.name == "run")
            .expect("run")
            .clone();
        let model_call = run
            .calls(&engine)
            .into_iter()
            .find(|call| call.qualname.as_deref() == Some("model"))
            .expect("model call");
        engine.mark_call_origin(model_call.id, Origin::ModelOutput);
        run.calls(&engine)
            .into_iter()
            .find(|call| call.qualname.as_deref() == Some("sink"))
            .expect("sink call")
            .arguments[0]
            .origins
    }

    const BOTH: OriginSet = OriginSet::SECRET.union(OriginSet::MODEL_OUTPUT);

    #[test]
    fn concatenation_unions_origins_in_either_order() {
        let key = "    key = os.environ['OPENAI_API_KEY']\n";
        assert_eq!(sink_origins(&format!("{key}    sink(key + out)\n")), BOTH);
        assert_eq!(sink_origins(&format!("{key}    sink(out + key)\n")), BOTH);
        assert_eq!(
            sink_origins(&format!("{key}    y = key + out\n    sink(y)\n")),
            BOTH
        );
    }

    #[test]
    fn fstring_container_and_conditional_union_origins() {
        let key = "    key = os.environ['OPENAI_API_KEY']\n";
        assert_eq!(
            sink_origins(&format!("{key}    sink(f'{{key}}{{out}}')\n")),
            BOTH
        );
        assert_eq!(sink_origins(&format!("{key}    sink([key, out])\n")), BOTH);
        assert_eq!(
            sink_origins(&format!("{key}    sink(key if user else out)\n")),
            BOTH
        );
    }

    #[test]
    fn branch_join_unions_origins_of_both_branches() {
        let origins = sink_origins(
            "    if user:\n        v = user\n    else:\n        v = out\n    sink(v)\n",
        );
        assert_eq!(origins, OriginSet::USER_INPUT | OriginSet::MODEL_OUTPUT);
    }

    #[test]
    fn untracked_composition_stays_untracked() {
        assert_eq!(sink_origins("    sink('a' + 'b')\n"), OriginSet::empty());
    }

    const MODEL: OriginSet = OriginSet::MODEL_OUTPUT;

    #[test]
    fn spec_propagators_keep_origins() {
        for expr in [
            "str(out)",
            "repr(out)",
            "' '.join([out])",
            "' '.join(['a', out])",
            "'{} {x}'.format('a', x=out)",
            "'a'.replace('a', out)",
            "out.strip().lower()",
            "str(out).strip()",
            "list(out)",
            "dict(a=out)",
            "json.dumps({'k': out})",
            "base64.b64decode(out)",
            "textwrap.dedent(out)",
        ] {
            assert_eq!(
                sink_origins(&format!("    sink({expr})\n")),
                MODEL,
                "{expr}"
            );
        }
    }

    #[test]
    fn spec_propagator_reads_only_its_listed_inputs() {
        // An unknown receiver's `replace` does not take `new` (not a propagator).
        assert_eq!(
            sink_origins("    sink(table.replace('a', out))\n"),
            OriginSet::empty()
        );
        // `json.loads` lists arg0 only.
        assert_eq!(
            sink_origins("    sink(json.loads('{}', cls=out))\n"),
            OriginSet::empty()
        );
    }

    #[test]
    fn spec_sanitizers_clear_origins() {
        for expr in [
            "int(out)",
            "len(out)",
            "float(out)",
            "shlex.quote(out)",
            "urllib.parse.quote(out)",
            "int(out).bit_length()",
        ] {
            assert_eq!(
                sink_origins(&format!("    sink({expr})\n")),
                OriginSet::empty(),
                "{expr}"
            );
        }
    }

    #[test]
    fn unlisted_calls_still_kill() {
        assert_eq!(
            sink_origins("    sink(my_lib.f(out))\n"),
            OriginSet::empty()
        );
    }
}
