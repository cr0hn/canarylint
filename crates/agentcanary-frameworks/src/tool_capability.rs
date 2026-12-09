//! Capability inventory of framework-recognised tools (AGL418): what the body of a tool with no
//! approval can do, read from the engine's call facts and the sink spec. Network requests are
//! not a capability here: searching and fetching is normal for agents (owner, 2026-12-09).

use std::collections::HashSet;

use agentcanary_core::ir::{Fact, Model, OriginSet, Sink, Tool};
use agentcanary_python::{CallInfo, Engine, Function};

/// Check key of the `FrameworkRisk` fact read by AGL418.
pub const CHECK: &str = "tool.capability-without-approval";

/// How deep same-file helper functions called by the tool body are followed.
const CALLEE_DEPTH: usize = 2;

/// SQL statement keywords that write (a literal statement starting with one).
const SQL_WRITES: &[&str] = &[
    "INSERT", "UPDATE", "DELETE", "DROP", "TRUNCATE", "ALTER", "CREATE", "REPLACE", "MERGE",
];

/// One `FrameworkRisk` fact per tool with a known implementation and no approval whose body (or
/// same-file helpers it calls) runs processes, executes code, writes or deletes files, installs
/// packages or writes to a database.
pub(crate) fn fill(engine: &Engine, model: &mut Model) {
    let mut facts = Vec::new();
    for tool in &model.tools {
        if tool.approval.is_some() {
            continue;
        }
        let Some(function) = &tool.function else {
            continue;
        };
        let Some(body) = engine
            .functions()
            .iter()
            .find(|f| f.source == function.source && f.span == function.span)
        else {
            continue;
        };
        let mut found: Vec<&'static str> = Vec::new();
        let mut seen = HashSet::new();
        collect(engine, body, CALLEE_DEPTH, &mut seen, &mut found);
        if found.is_empty() {
            continue;
        }
        let name = tool.name.as_deref().unwrap_or("unnamed tool");
        facts.push(Fact::FrameworkRisk {
            span: tool.span,
            source: tool.source,
            framework: tool.framework.clone(),
            check: CHECK.to_owned(),
            detail: format!(
                "tool `{name}` {} and no human approval is configured for it",
                found.join(", ")
            ),
        });
    }
    model.facts.extend(facts);
}

fn collect(
    engine: &Engine,
    function: &Function,
    depth: usize,
    seen: &mut HashSet<(
        agentcanary_core::model::SourceId,
        agentcanary_core::model::Span,
    )>,
    found: &mut Vec<&'static str>,
) {
    if !seen.insert((function.source, function.span)) {
        return;
    }
    for call in function.calls(engine) {
        if let Some(capability) = capability(&call)
            && !found.contains(&capability)
        {
            found.push(capability);
        }
        if depth == 0 {
            continue;
        }
        // A free function of the same file called by name (`helper(..)`).
        let Some(qualname) = call.qualname.as_deref() else {
            continue;
        };
        let simple = qualname.rsplit('.').next().unwrap_or(qualname);
        if let Some(callee) = engine.functions().iter().find(|f| {
            f.source == function.source
                && f.class_path.is_empty()
                && f.name == simple
                && !f.is_module()
        }) {
            collect(engine, callee, depth - 1, seen, found);
        }
    }
}

/// The capability one call gives the tool, in the words of the message.
fn capability(call: &CallInfo) -> Option<&'static str> {
    let qualname = call.qualname.as_deref().unwrap_or("");
    match call.sink? {
        Sink::Shell => Some("runs commands"),
        // importlib/marshal are dynamic-code sinks but load modules, not model-written code.
        Sink::DynamicCode
            if matches!(qualname, "eval" | "exec" | "compile")
                || qualname.starts_with("runpy.") =>
        {
            Some("executes code")
        }
        Sink::Filesystem if writes_file(qualname, call) => Some("writes or deletes files"),
        Sink::Sql if writes_sql(call) => Some("writes to a database"),
        Sink::Other if qualname.starts_with("pip.") => Some("installs packages"),
        Sink::Other => other_capability(call, qualname),
        _ => None,
    }
}

/// Email, remote shell and in-browser JavaScript: the `other.send-email`, `other.remote-shell`
/// and `other.browser-js` spec entries, told apart by the library of the resolved callee.
fn other_capability(call: &CallInfo, qualname: &str) -> Option<&'static str> {
    // An unresolved receiver (`page = browser.new_page()`) is told by the method name alone.
    let library = match (
        qualname.split('.').next().unwrap_or(""),
        call.method.as_deref(),
    ) {
        (
            known @ ("smtplib" | "yagmail" | "paramiko" | "fabric" | "asyncssh" | "playwright"
            | "selenium" | "pyppeteer"),
            _,
        ) => known,
        (_, Some("sendmail")) => "smtplib",
        (_, Some("exec_command" | "invoke_shell")) => "paramiko",
        (
            _,
            Some(
                "evaluate"
                | "evaluate_handle"
                | "evaluateHandle"
                | "add_init_script"
                | "execute_script"
                | "execute_async_script",
            ),
        ) => "playwright",
        _ => return None,
    };
    match library {
        "smtplib" | "yagmail" => Some("sends email"),
        "paramiko" | "fabric" | "asyncssh" => Some("runs commands on a remote host"),
        // A constant script is not a capability: the script must carry a value the caller
        // supplies (a tool parameter, model output).
        _ if call.arguments.first().is_some_and(|arg| {
            !(arg.origins - OriginSet::INFERRED - OriginSet::SECRET).is_empty()
        }) =>
        {
            Some("runs JavaScript in a browser page")
        }
        _ => None,
    }
}

/// A filesystem call that writes file content, deletes or moves: `open` in a write mode, the
/// write, delete and rename calls. Creating a directory, chmod or a read is not (owner,
/// 2026-12-09: a tool creating its own working directory does not write files).
fn writes_file(qualname: &str, call: &CallInfo) -> bool {
    let simple = qualname
        .rsplit('.')
        .next()
        .filter(|name| !name.is_empty())
        .or(call.method.as_deref())
        .unwrap_or("");
    match simple {
        "write" | "writelines" | "write_text" | "write_bytes" | "remove" | "removedirs"
        | "rmdir" | "unlink" | "rmtree" | "rename" | "replace" | "move" | "mv" => true,
        "open" => {
            // `open(file, mode)` and `Path.open(mode)`: the mode is the first literal string
            // argument after the path, or the `mode=` keyword; the default mode reads.
            let mode = call
                .arguments
                .iter()
                .find(|arg| arg.name.as_deref() == Some("mode"))
                .or_else(|| {
                    let positional = call.arguments.iter().filter(|arg| arg.name.is_none());
                    if qualname == "open" {
                        positional.clone().nth(1)
                    } else {
                        positional.clone().next()
                    }
                })
                .and_then(|arg| arg.value_text.as_deref());
            mode.is_some_and(|mode| mode.contains(['w', 'a', 'x', '+']))
        }
        _ => false,
    }
}

/// A database call whose literal statement writes; a statement built at run time is not judged.
fn writes_sql(call: &CallInfo) -> bool {
    call.arguments
        .iter()
        .find(|arg| arg.name.is_none() || arg.name.as_deref() == Some("sql"))
        .and_then(|arg| arg.value_text.as_deref())
        .is_some_and(|text| {
            let statement = text
                .trim_start_matches(['r', 'b', 'f', 'R', 'B', 'F'])
                .trim_start_matches(['"', '\''])
                .trim_start();
            let head = statement
                .split(|c: char| !c.is_ascii_alphabetic())
                .next()
                .unwrap_or("")
                .to_ascii_uppercase();
            SQL_WRITES.contains(&head.as_str())
        })
}

/// Registers a built-in tool whose capability is known by its class (a shell tool, a code
/// interpreter), with the AGL418 fact when it has no approval. Such a tool is not destructive:
/// running a process or code is a capability, not data destruction.
pub(crate) fn push_builtin(model: &mut Model, mut tool: Tool, capability: &str) {
    tool.destructive = false;
    if tool.approval.is_none() {
        let name = tool.name.as_deref().unwrap_or("unnamed tool");
        model.facts.push(Fact::FrameworkRisk {
            span: tool.span,
            source: tool.source,
            framework: tool.framework.clone(),
            check: CHECK.to_owned(),
            detail: format!(
                "tool `{name}` {capability} and no human approval is configured for it"
            ),
        });
    }
    model.tools.push(tool);
}

/// True when the model carries the AGL418 fact for the tool named `name` (unit tests).
#[cfg(test)]
pub(crate) fn reported(model: &Model, name: &str) -> bool {
    let needle = format!("tool `{name}` ");
    model.facts.iter().any(|fact| {
        matches!(fact, Fact::FrameworkRisk { check, detail, .. }
            if check == CHECK && detail.starts_with(&needle))
    })
}

#[cfg(test)]
mod tests {
    use super::reported;
    use crate::run_all;
    use agentcanary_python::Engine;

    fn analyze(body: &str) -> agentcanary_core::ir::Model {
        let code = format!(
            "from agents import Agent, function_tool\n\n@function_tool\ndef t(arg: str) -> str:\n{body}\n    return \"\"\n\nagent = Agent(name=\"a\", tools=[t])\n"
        );
        let mut engine = Engine::new();
        engine.add_file("app.py", &code);
        run_all(&mut engine, &[])
    }

    #[test]
    fn email_and_remote_shell_are_capabilities() {
        let mail = analyze("    import smtplib\n    smtplib.SMTP('h').sendmail('a', 'b', arg)");
        assert!(reported(&mail, "t"), "{:?}", mail.facts);
        let ssh =
            analyze("    import paramiko\n    c = paramiko.SSHClient()\n    c.exec_command(arg)");
        assert!(reported(&ssh, "t"), "{:?}", ssh.facts);
    }

    #[test]
    fn browser_javascript_needs_a_script_the_caller_supplies() {
        let from_param = analyze(
            "    from selenium import webdriver\n    webdriver.Chrome().execute_script(arg)",
        );
        assert!(reported(&from_param, "t"), "{:?}", from_param.facts);
        let constant = analyze(
            "    from selenium import webdriver\n    webdriver.Chrome().execute_script('return 1')",
        );
        assert!(!reported(&constant, "t"), "{:?}", constant.facts);
    }
}
