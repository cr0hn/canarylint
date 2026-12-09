//! Adapter for tool-scope checks read from one call each: every tool of a library or MCP server
//! loaded at once (AGL419), a sub-agent definition that inherits every tool of its parent
//! (AGL420) and a Hugging Face model loaded with remote code and no pinned revision (AGL421).
//! Each result is a `Fact::FrameworkRisk`.
//!
//! Parameter names were read from the frameworks' sources (cited in each rule's docs):
//! langchain-community 0.4 `agent_toolkits/load_tools.py` and
//! `agent_toolkits/file_management/toolkit.py`, openai-agents 0.26 `mcp/server.py`,
//! claude-agent-sdk 0.2 `types.py`, transformers 5.27 `models/auto/auto_factory.py` and
//! `pipelines/__init__.py`, sentence-transformers 6.3 `base/model.py`.

use agentcanary_core::ir::{Fact, Model};
use agentcanary_core::model::Span;

use crate::recognize::{self, FileContext, Role, SeenCall};
use crate::{Adapter, AdapterInput, MarkMaps};

/// Tool-scope checks over single calls.
#[derive(Debug)]
pub struct ToolScopeAdapter;

fn risk(
    file: &FileContext,
    span: Span,
    framework: &str,
    check: &str,
    detail: String,
    model: &mut Model,
) {
    model.facts.push(Fact::FrameworkRisk {
        span,
        source: file.source,
        framework: framework.to_owned(),
        check: check.to_owned(),
        detail,
    });
}

/// True when the call forwards `**kwargs`: any option may be inside, so absence is unknown.
fn has_splat(file: &FileContext, call: &SeenCall) -> bool {
    file.text_of(call.span)
        .is_some_and(|text| text.contains("**"))
}

/// The class name when `path` is `<module>.<class>` with `module` under `package`.
fn class_in<'p>(path: &'p str, package: &str) -> Option<&'p str> {
    let (module, class) = path.rsplit_once('.')?;
    (module == package || module.starts_with(&format!("{package}."))).then_some(class)
}

/// The call written exactly at `span`, if any.
fn call_at(file: &FileContext, span: Span) -> Option<&SeenCall> {
    file.calls.iter().find(|call| call.span == span)
}

/// AGL419: `load_tools(get_all_tool_names())`, a `FileManagementToolkit` with no
/// `selected_tools`, an `OpenAI` Agents MCP server with no `tool_filter`, and a Claude Agent SDK
/// `allowed_tools` entry `mcp__<server>__*`.
fn load_all(file: &FileContext, call: &SeenCall, path: &str, model: &mut Model) {
    let (framework, detail) = match path {
        "langchain_community.agent_toolkits.load_tools.load_tools"
        | "langchain_community.agent_toolkits.load_tools"
        | "langchain.agents.load_tools"
        | "langchain.agents.load_tools.load_tools" => {
            let Some(names) = call
                .kwarg_span("tool_names")
                .or_else(|| call.args.first().copied())
            else {
                return;
            };
            let all = call_at(file, names)
                .and_then(SeenCall::effective_path)
                .is_some_and(|p| p.ends_with(".get_all_tool_names"));
            if !all {
                return;
            }
            (
                "langchain",
                "`load_tools(get_all_tool_names())` gives the agent every built-in LangChain tool"
                    .to_owned(),
            )
        }
        _ if class_in(path, "langchain_community") == Some("FileManagementToolkit") => {
            if call.kwarg_span("selected_tools").is_some() || has_splat(file, call) {
                return;
            }
            (
                "langchain",
                "`FileManagementToolkit` with no `selected_tools` gives the agent every file tool, \
                 including write, move and delete"
                    .to_owned(),
            )
        }
        _ if matches!(
            class_in(path, "agents"),
            Some("MCPServerStdio" | "MCPServerSse" | "MCPServerStreamableHttp")
        ) =>
        {
            if call.kwarg_span("tool_filter").is_some() || has_splat(file, call) {
                return;
            }
            (
                "openai-agents",
                "MCP server with no `tool_filter`: the agent gets every tool the server lists, \
                 including any it adds later"
                    .to_owned(),
            )
        }
        _ if class_in(path, "claude_agent_sdk") == Some("ClaudeAgentOptions") => {
            let Some(list) = call
                .kwarg_span("allowed_tools")
                .and_then(|span| file.list_of(span))
            else {
                return;
            };
            let Some(entry) = list.iter().find_map(|span| {
                file.literal_text(*span)
                    .filter(|t| t.starts_with("mcp__") && t.ends_with("__*"))
            }) else {
                return;
            };
            (
                "claude-agent-sdk",
                format!(
                    "`allowed_tools` entry `{entry}` pre-approves every tool of the MCP server, \
                     including any it adds later"
                ),
            )
        }
        _ => return,
    };
    risk(file, call.span, framework, "tool.load-all", detail, model);
}

/// AGL420: a Claude Agent SDK `AgentDefinition` with no `tools` inherits every tool.
fn inherits_all(file: &FileContext, call: &SeenCall, path: &str, model: &mut Model) {
    if class_in(path, "claude_agent_sdk") != Some("AgentDefinition")
        || call.kwarg_span("tools").is_some()
        || call.args.len() > 2
        || has_splat(file, call)
    {
        return;
    }
    risk(
        file,
        call.span,
        "claude-agent-sdk",
        "agent.inherits-all-tools",
        "sub-agent defined with no `tools`: it inherits every tool of the main agent".to_owned(),
        model,
    );
}

/// AGL421: a Hugging Face loader with `trust_remote_code=True` and no `revision`.
fn remote_code(file: &FileContext, call: &SeenCall, path: &str, model: &mut Model) {
    let framework = if path.starts_with("transformers.") {
        "transformers"
    } else if path.starts_with("sentence_transformers.") {
        "sentence-transformers"
    } else {
        return;
    };
    let trusted = call
        .kwarg_span("trust_remote_code")
        .is_some_and(|span| file.text_of(span) == Some("True"));
    if !trusted || call.kwarg_span("revision").is_some() || has_splat(file, call) {
        return;
    }
    risk(
        file,
        call.span,
        framework,
        "model.remote-code-unpinned",
        "model loaded with `trust_remote_code=True` and no `revision`: the Python code in the \
         model repository runs at its latest commit"
            .to_owned(),
        model,
    );
}

impl Adapter for ToolScopeAdapter {
    fn id(&self) -> &'static str {
        "tool-scope"
    }

    fn mark(
        &self,
        _engine: &mut agentcanary_python::Engine,
        _context: &recognize::Context,
        _marks: &MarkMaps,
    ) {
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        for file in &input.context.files {
            for call in file
                .calls
                .iter()
                .filter(|call| call.role != Role::Decorator && !call.bare)
            {
                let Some(path) = call.effective_path() else {
                    continue;
                };
                load_all(file, call, path, model);
                inherits_all(file, call, path, model);
                remote_code(file, call, path, model);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::{Fact, Model};
    use agentcanary_python::Engine;

    use crate::run_all;

    fn checks(code: &str) -> Vec<String> {
        let mut engine = Engine::new();
        engine.add_file("app.py", code);
        let model: Model = run_all(&mut engine, &[]);
        model
            .facts
            .iter()
            .filter_map(|fact| match fact {
                Fact::FrameworkRisk { check, .. } => Some(check.clone()),
                _ => None,
            })
            .filter(|check| {
                matches!(
                    check.as_str(),
                    "tool.load-all" | "agent.inherits-all-tools" | "model.remote-code-unpinned"
                )
            })
            .collect()
    }

    #[test]
    fn load_all_tools_is_reported() {
        let head = "from langchain_community.agent_toolkits.load_tools import load_tools, get_all_tool_names\n";
        assert_eq!(
            checks(&format!("{head}t = load_tools(get_all_tool_names())\n")),
            ["tool.load-all"]
        );
        let some = checks(&format!("{head}t = load_tools(['llm-math'])\n"));
        assert!(some.is_empty(), "{some:?}");
        let head = "from langchain_community.agent_toolkits import FileManagementToolkit\n";
        assert_eq!(
            checks(&format!("{head}t = FileManagementToolkit(root_dir='/d')\n")),
            ["tool.load-all"]
        );
        let picked = checks(&format!(
            "{head}t = FileManagementToolkit(root_dir='/d', selected_tools=['read_file'])\n"
        ));
        assert!(picked.is_empty(), "{picked:?}");
    }

    #[test]
    fn mcp_server_without_filter_is_reported() {
        let head = "from agents.mcp import MCPServerStdio, create_static_tool_filter\n";
        assert_eq!(
            checks(&format!(
                "{head}s = MCPServerStdio(params={{'command': 'x'}})\n"
            )),
            ["tool.load-all"]
        );
        let filtered = checks(&format!(
            "{head}s = MCPServerStdio(params={{'command': 'x'}}, tool_filter=create_static_tool_filter(allowed_tool_names=['a']))\n"
        ));
        assert!(filtered.is_empty(), "{filtered:?}");
        let head = "from claude_agent_sdk import ClaudeAgentOptions\n";
        assert_eq!(
            checks(&format!(
                "{head}o = ClaudeAgentOptions(allowed_tools=['mcp__fs__*'])\n"
            )),
            ["tool.load-all"]
        );
        let named = checks(&format!(
            "{head}o = ClaudeAgentOptions(allowed_tools=['mcp__fs__read_file'])\n"
        ));
        assert!(named.is_empty(), "{named:?}");
    }

    #[test]
    fn subagent_without_tools_is_reported() {
        let head = "from claude_agent_sdk import AgentDefinition\n";
        assert_eq!(
            checks(&format!(
                "{head}a = AgentDefinition(description='d', prompt='p')\n"
            )),
            ["agent.inherits-all-tools"]
        );
        let scoped = checks(&format!(
            "{head}a = AgentDefinition(description='d', prompt='p', tools=['Read'])\n"
        ));
        assert!(scoped.is_empty(), "{scoped:?}");
    }

    #[test]
    fn remote_code_without_revision_is_reported() {
        let head = "from transformers import AutoModel\n";
        assert_eq!(
            checks(&format!(
                "{head}m = AutoModel.from_pretrained('o/m', trust_remote_code=True)\n"
            )),
            ["model.remote-code-unpinned"]
        );
        let pinned = checks(&format!(
            "{head}m = AutoModel.from_pretrained('o/m', trust_remote_code=True, revision='abc123')\n"
        ));
        assert!(pinned.is_empty(), "{pinned:?}");
        let head = "from sentence_transformers import SentenceTransformer\n";
        assert_eq!(
            checks(&format!(
                "{head}m = SentenceTransformer('o/m', trust_remote_code=True)\n"
            )),
            ["model.remote-code-unpinned"]
        );
        let plain = checks(&format!("{head}m = SentenceTransformer('o/m')\n"));
        assert!(plain.is_empty(), "{plain:?}");
    }
}
