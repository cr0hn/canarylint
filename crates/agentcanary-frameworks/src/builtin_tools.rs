//! Built-in framework tools and agents whose capability is known from the constructor (AGL418):
//! agno toolkits, `LangChain` file-management and SQL tools, smolagents `CodeAgent` with powerful
//! imports and deepagents with a host shell or filesystem backend.
//!
//! Every constructor and parameter below was read in the framework source (wheels downloaded
//! 2026-12-09): agno 3.3.2, langchain-community 0.4.2, langchain-experimental 0.4.2,
//! smolagents 1.26.0, deepagents 0.7.46. The file per entry is cited next to it.

use agentcanary_core::ir::{Approval, Model, Tool};

use crate::AdapterInput;
use crate::recognize::{FileContext, Role, SeenCall};

/// A constructor whose tool has a known capability.
struct Builtin {
    framework: &'static str,
    paths: &'static [&'static str],
    capability: &'static str,
    /// `(keyword, default)` switches: the capability is present when any switch is on (a literal
    /// `True`/`False` overrides the default). Empty: always present.
    switches: &'static [(&'static str, bool)],
    /// Keywords that gate the tool behind a person when set to a non-empty value.
    approval: &'static [&'static str],
}

/// agno `Toolkit.__init__` (agno/tools/toolkit.py): `requires_confirmation_tools` pauses the run
/// for user confirmation; `external_execution_required_tools` hands the call to the application.
const AGNO_APPROVAL: &[&str] = &[
    "requires_confirmation_tools",
    "external_execution_required_tools",
];

const BUILTINS: &[Builtin] = &[
    // agno/tools/shell.py: `ShellTools(enable_run_shell_command=True, all=False)`.
    Builtin {
        framework: "agno",
        paths: &["agno.tools.shell.ShellTools"],
        capability: "runs commands",
        switches: &[("enable_run_shell_command", true)],
        approval: AGNO_APPROVAL,
    },
    // agno/tools/python.py: `run_python_code` and `save_to_file_and_run` always registered.
    Builtin {
        framework: "agno",
        paths: &["agno.tools.python.PythonTools"],
        capability: "executes code",
        switches: &[],
        approval: AGNO_APPROVAL,
    },
    // agno/tools/file/file.py: `enable_save_file=True`, `enable_replace_file_chunk=True`,
    // `enable_delete_file=False`.
    Builtin {
        framework: "agno",
        paths: &[
            "agno.tools.file.FileTools",
            "agno.tools.file.file.FileTools",
        ],
        capability: "writes or deletes files",
        switches: &[
            ("enable_save_file", true),
            ("enable_replace_file_chunk", true),
            ("enable_delete_file", false),
        ],
        approval: AGNO_APPROVAL,
    },
    // agno/tools/local_file_system.py: `enable_write_file=True`.
    Builtin {
        framework: "agno",
        paths: &["agno.tools.local_file_system.LocalFileSystemTools"],
        capability: "writes or deletes files",
        switches: &[("enable_write_file", true)],
        approval: AGNO_APPROVAL,
    },
    // agno/tools/sql.py: `enable_run_sql_query=True` runs the model's SQL on the engine.
    Builtin {
        framework: "agno",
        paths: &["agno.tools.sql.SQLTools"],
        capability: "runs model-written SQL",
        switches: &[("enable_run_sql_query", true)],
        approval: AGNO_APPROVAL,
    },
    // agno/tools/slack.py: `enable_send_message=True`, `enable_send_message_thread=True`.
    Builtin {
        framework: "agno",
        paths: &["agno.tools.slack.SlackTools"],
        capability: "sends messages",
        switches: &[
            ("enable_send_message", true),
            ("enable_send_message_thread", true),
        ],
        approval: AGNO_APPROVAL,
    },
    // langchain_community/tools/file_management/{write,delete,move,copy}.py: no approval option.
    Builtin {
        framework: "langchain",
        paths: &[
            "langchain_community.tools.WriteFileTool",
            "langchain_community.tools.file_management.WriteFileTool",
            "langchain_community.tools.file_management.write.WriteFileTool",
            "langchain_community.tools.DeleteFileTool",
            "langchain_community.tools.file_management.DeleteFileTool",
            "langchain_community.tools.file_management.delete.DeleteFileTool",
            "langchain_community.tools.MoveFileTool",
            "langchain_community.tools.file_management.MoveFileTool",
            "langchain_community.tools.file_management.move.MoveFileTool",
            "langchain_community.tools.CopyFileTool",
            "langchain_community.tools.file_management.CopyFileTool",
            "langchain_community.tools.file_management.copy.CopyFileTool",
        ],
        capability: "writes or deletes files",
        switches: &[],
        approval: &[],
    },
    // langchain_community/tools/sql_database/tool.py (`QuerySQLDatabaseTool` runs the model's
    // query), agent_toolkits/sql/toolkit.py and sql/base.py (toolkit and agent include it),
    // langchain_experimental/sql/base.py (`SQLDatabaseChain` executes the SQL the model writes;
    // its options are `return_sql`, `return_direct`, `use_query_checker`, none an approval).
    Builtin {
        framework: "langchain",
        paths: &[
            "langchain_community.tools.QuerySQLDatabaseTool",
            "langchain_community.tools.QuerySQLDataBaseTool",
            "langchain_community.tools.sql_database.tool.QuerySQLDatabaseTool",
            "langchain_community.tools.sql_database.tool.QuerySQLDataBaseTool",
            "langchain_community.agent_toolkits.SQLDatabaseToolkit",
            "langchain_community.agent_toolkits.sql.toolkit.SQLDatabaseToolkit",
            "langchain_community.agent_toolkits.create_sql_agent",
            "langchain_community.agent_toolkits.sql.base.create_sql_agent",
            "langchain_experimental.sql.SQLDatabaseChain",
            "langchain_experimental.sql.SQLDatabaseChain.from_llm",
            "langchain_experimental.sql.base.SQLDatabaseChain",
            "langchain_experimental.sql.base.SQLDatabaseChain.from_llm",
            "langchain_experimental.sql.SQLDatabaseSequentialChain.from_llm",
            "langchain_experimental.sql.base.SQLDatabaseSequentialChain.from_llm",
        ],
        capability: "runs model-written SQL",
        switches: &[],
        approval: &[],
    },
];

/// `langchain_community/agent_toolkits/file_management/toolkit.py`: every tool by default, or the
/// names in `selected_tools`.
const FILE_TOOLKIT: &[&str] = &[
    "langchain_community.agent_toolkits.FileManagementToolkit",
    "langchain_community.agent_toolkits.file_management.FileManagementToolkit",
    "langchain_community.agent_toolkits.file_management.toolkit.FileManagementToolkit",
];
const FILE_TOOLKIT_WRITERS: &[&str] = &["write_file", "file_delete", "move_file", "copy_file"];

/// smolagents/agents.py: `CodeAgent(additional_authorized_imports=..., executor_type="local")`;
/// `"*"` authorizes every import.
const CODE_AGENT: &[&str] = &["smolagents.CodeAgent", "smolagents.agents.CodeAgent"];
const POWERFUL_IMPORTS: &[&str] = &["os", "subprocess", "shutil", "*"];

/// deepagents/graph.py: `create_deep_agent(backend=..., interrupt_on={tool: bool | config})`;
/// `deepagents/backends/local_shell.py` (`LocalShellBackend`: host shell for `execute`, host files)
/// and filesystem.py (`FilesystemBackend`: host files for `write_file`/`edit_file`).
const DEEP_AGENT: &[&str] = &[
    "deepagents.create_deep_agent",
    "deepagents.graph.create_deep_agent",
];
const DEEP_SHELL: &[&str] = &[
    "deepagents.backends.LocalShellBackend",
    "deepagents.backends.local_shell.LocalShellBackend",
];
const DEEP_FILES: &[&str] = &[
    "deepagents.backends.FilesystemBackend",
    "deepagents.backends.filesystem.FilesystemBackend",
];

/// Registers every recognised built-in with its AGL418 fact when nothing gates it.
pub(crate) fn fill(input: &AdapterInput, model: &mut Model) {
    for file in &input.context.files {
        for call in file.calls.iter().filter(|call| call.role == Role::Plain) {
            let Some(path) = call.effective_path() else {
                continue;
            };
            if let Some(builtin) = BUILTINS.iter().find(|b| b.paths.contains(&path)) {
                if !switched_on(file, call, builtin.switches) {
                    continue;
                }
                let gate = builtin
                    .approval
                    .iter()
                    .find(|kw| call.kwarg_text(file, kw).is_some_and(non_empty));
                push(
                    file,
                    call,
                    builtin.framework,
                    path,
                    gate.copied(),
                    builtin.capability,
                    model,
                );
            } else if FILE_TOOLKIT.contains(&path) {
                let writes = call
                    .kwarg_text(file, "selected_tools")
                    .is_none_or(|text| FILE_TOOLKIT_WRITERS.iter().any(|name| text.contains(name)));
                if writes {
                    push(
                        file,
                        call,
                        "langchain",
                        path,
                        None,
                        "writes or deletes files",
                        model,
                    );
                }
            } else if CODE_AGENT.contains(&path) {
                code_agent(file, call, path, model);
            } else if DEEP_AGENT.contains(&path) {
                deep_agent(file, call, path, model);
            }
        }
    }
}

fn code_agent(file: &FileContext, call: &SeenCall, path: &str, model: &mut Model) {
    let local = call.kwarg_span("executor").is_none()
        && call
            .kwarg_text(file, "executor_type")
            .is_none_or(|text| unquote(text) == "local");
    let Some(imports) = call.kwarg_text(file, "additional_authorized_imports") else {
        return;
    };
    let powerful: Vec<&str> = string_items(imports)
        .filter(|item| POWERFUL_IMPORTS.contains(item))
        .collect();
    if local && !powerful.is_empty() {
        let capability = format!(
            "executes model code on the host with `{}` importable",
            powerful.join("`, `")
        );
        push(file, call, "smolagents", path, None, &capability, model);
    }
}

fn deep_agent(file: &FileContext, call: &SeenCall, path: &str, model: &mut Model) {
    let Some(backend) = call.kwarg_span("backend") else {
        return;
    };
    // The backend constructor written in the keyword, or bound to a name in the same file.
    // shortcut: a name is matched to any such constructor of the file; upgrade to a binding
    // lookup if two backends in one file give false positives.
    let constructed = |paths: &[&str]| {
        file.calls.iter().any(|inner| {
            inner.effective_path().is_some_and(|p| paths.contains(&p))
                && (backend.start <= inner.span.start && inner.span.end <= backend.end
                    || call.kwarg_text(file, "backend").is_some_and(is_identifier))
        })
    };
    let interrupt = call.kwarg_text(file, "interrupt_on").unwrap_or("");
    let (capability, tool) = if constructed(DEEP_SHELL) {
        ("runs commands", "execute")
    } else if constructed(DEEP_FILES) {
        ("writes or deletes files", "write_file")
    } else {
        return;
    };
    let gate = interrupt_enabled(interrupt, tool).then_some("interrupt_on");
    push(file, call, "deepagents", path, gate, capability, model);
}

fn push(
    file: &FileContext,
    call: &SeenCall,
    framework: &str,
    path: &str,
    gate: Option<&str>,
    capability: &str,
    model: &mut Model,
) {
    let tool = Tool {
        span: call.span,
        source: file.source,
        framework: framework.to_owned(),
        name: Some(
            path.trim_end_matches(".from_llm")
                .rsplit('.')
                .next()
                .unwrap_or(path)
                .to_owned(),
        ),
        function: None,
        params: Vec::new(),
        approval: gate.map(|mechanism| Approval {
            span: call.kwarg_span(mechanism).unwrap_or(call.span),
            source: file.source,
            mechanism: mechanism.to_owned(),
        }),
        destructive: false,
    };
    crate::tool_capability::push_builtin(model, tool, capability);
}

/// True when any switch is on, or agno's `all=True`; with no switches, always.
fn switched_on(file: &FileContext, call: &SeenCall, switches: &[(&str, bool)]) -> bool {
    switches.is_empty()
        || call.kwarg_text(file, "all").map(str::trim) == Some("True")
        || switches.iter().any(
            |(kw, default)| match call.kwarg_text(file, kw).map(str::trim) {
                Some("False") => false,
                Some("True") => true,
                _ => *default,
            },
        )
}

fn non_empty(text: &str) -> bool {
    !matches!(text.trim(), "" | "None" | "[]" | "()")
}

fn is_identifier(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn unquote(text: &str) -> &str {
    text.trim().trim_matches(['"', '\''])
}

/// The string literals of a list/tuple/set literal.
fn string_items(text: &str) -> impl Iterator<Item = &str> {
    text.trim()
        .trim_start_matches(['[', '(', '{'])
        .trim_end_matches([']', ')', '}'])
        .split(',')
        .map(unquote)
}

/// True when `interrupt_on` names `tool` with a value other than a literal `False`.
fn interrupt_enabled(interrupt: &str, tool: &str) -> bool {
    ["\"", "'"].iter().any(|quote| {
        let key = format!("{quote}{tool}{quote}");
        interrupt.split(&key).nth(1).is_some_and(|rest| {
            let value = rest.trim_start().trim_start_matches(':').trim_start();
            !value.starts_with("False")
        })
    })
}

#[cfg(test)]
mod tests {
    use crate::tool_capability::reported;

    fn analyze(code: &str) -> agentcanary_core::ir::Model {
        let mut engine = agentcanary_python::Engine::new();
        engine.add_file("app.py", code);
        crate::run_all(&mut engine, &[])
    }

    #[test]
    fn agno_shell_tools_without_confirmation_is_reported() {
        let model = analyze("from agno.tools.shell import ShellTools\nt = ShellTools()\n");
        assert!(reported(&model, "ShellTools"), "{:?}", model.facts);
    }

    #[test]
    fn agno_confirmation_or_switch_off_is_clean() {
        let model = analyze(
            "from agno.tools.shell import ShellTools\nfrom agno.tools.slack import SlackTools\nt = ShellTools(requires_confirmation_tools=['run_shell_command'])\ns = SlackTools(enable_send_message=False, enable_send_message_thread=False)\n",
        );
        assert!(!reported(&model, "ShellTools"), "{:?}", model.facts);
        assert!(!reported(&model, "SlackTools"), "{:?}", model.facts);
    }

    #[test]
    fn agno_file_tools_delete_only_when_enabled() {
        let off = analyze(
            "from agno.tools.file import FileTools\nt = FileTools(enable_save_file=False, enable_replace_file_chunk=False)\n",
        );
        assert!(!reported(&off, "FileTools"));
        let on = analyze(
            "from agno.tools.file import FileTools\nt = FileTools(enable_save_file=False, enable_replace_file_chunk=False, enable_delete_file=True)\n",
        );
        assert!(reported(&on, "FileTools"));
    }

    #[test]
    fn langchain_file_toolkit_read_only_selection_is_clean() {
        let clean = analyze(
            "from langchain_community.agent_toolkits import FileManagementToolkit\nt = FileManagementToolkit(selected_tools=['read_file', 'list_directory'])\n",
        );
        assert!(!reported(&clean, "FileManagementToolkit"));
        let full = analyze(
            "from langchain_community.agent_toolkits import FileManagementToolkit\nt = FileManagementToolkit(root_dir='w')\n",
        );
        assert!(reported(&full, "FileManagementToolkit"));
    }

    #[test]
    fn sql_database_chain_is_reported() {
        let model = analyze(
            "from langchain_experimental.sql import SQLDatabaseChain\nc = SQLDatabaseChain.from_llm(llm, db)\n",
        );
        assert!(reported(&model, "SQLDatabaseChain"), "{:?}", model.facts);
    }

    #[test]
    fn code_agent_with_os_import_on_local_executor_only() {
        let local = analyze(
            "from smolagents import CodeAgent\na = CodeAgent(tools=[], model=m, additional_authorized_imports=['os', 'json'])\n",
        );
        assert!(reported(&local, "CodeAgent"), "{:?}", local.facts);
        let docker = analyze(
            "from smolagents import CodeAgent\na = CodeAgent(tools=[], model=m, additional_authorized_imports=['os'], executor_type='docker')\n",
        );
        assert!(!reported(&docker, "CodeAgent"));
        let safe = analyze(
            "from smolagents import CodeAgent\na = CodeAgent(tools=[], model=m, additional_authorized_imports=['json'])\n",
        );
        assert!(!reported(&safe, "CodeAgent"));
    }

    #[test]
    fn deep_agent_shell_backend_needs_interrupt() {
        let open = analyze(
            "from deepagents import create_deep_agent\nfrom deepagents.backends import LocalShellBackend\na = create_deep_agent(backend=LocalShellBackend(root_dir='.'), interrupt_on={'execute': False})\n",
        );
        assert!(reported(&open, "create_deep_agent"), "{:?}", open.facts);
        let gated = analyze(
            "from deepagents import create_deep_agent\nfrom deepagents.backends import LocalShellBackend\nb = LocalShellBackend(root_dir='.')\na = create_deep_agent(backend=b, interrupt_on={'execute': True})\n",
        );
        assert!(!reported(&gated, "create_deep_agent"), "{:?}", gated.facts);
    }
}
