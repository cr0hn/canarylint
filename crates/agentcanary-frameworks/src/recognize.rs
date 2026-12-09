//! Shared recognition pre-pass for the framework adapters.
//!
//! The Python engine resolves call targets through import bindings and
//! produces per-call facts only for calls inside functions. Framework
//! recognition needs more: constructor bindings (`client = OpenAI(...)`),
//! decorated definitions (`@tool`), class bases, bare decorators and `try`
//! statements. This module re-parses each engine source once and walks it
//! with a stack-driven traversal, so hostile nesting cannot overflow the
//! stack.
//!
//! Everything here is static, span-accurate recognition: classification
//! uses only exact dotted paths in the constant tables and the import
//! binding table. No secret-bearing content is recorded: dict and list
//! maps hold spans only, and literal texts are read on demand through
//! `FileContext::literal_text`, which adapters must use only for literals
//! already decided to be non-sensitive.

use std::collections::HashMap;
use std::sync::Arc;

use ruff_python_ast::{Expr, PySourceType, Stmt};
use ruff_text_size::Ranged;

use agentcanary_core::model::{SourceId, Span};
use agentcanary_core::spec;
use agentcanary_python::semantic::{BindingId, BindingKind, SemanticModel};
use agentcanary_python::{Engine, Module};

/// Tags for recognized framework classes and the classes they bind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    OpenAiClient,
    OpenAiCompletions,
    OpenAiResponses,
    AnthropicClient,
    AnthropicMessages,
    ClaudeSdkClient,
    AgentsAgent,
    PydanticAgent,
    LangchainAgent,
    CrewAgent,
    CrewTask,
    CrewCrew,
    McpServer,
    FastMcp,
    McpLowlevel,
    FastMcpClient,
    FastMcpHttp,
    FastMcpSse,
    ChatNvidia,
    NemoRails,
    AgentsShellTool,
    AgentsApplyPatchTool,
    AgentsLocalShellTool,
    AgentsComputerTool,
    AgentsHostedMcpTool,
    AutogenAgent,
    AutogenTeam,
    SkKernel,
    WebFastApi,
    WebApiRouter,
    WebStarlette,
    WebFlask,
    WebBlueprint,
    WebAiohttpRoutes,
}

/// Canonical roots a constructor tag rewrites a bound value's attribute
/// chains to, so locally named instances classify with one suffix table
/// per family (`client.chat.completions.create` for any `OpenAI()`
/// variable name). The root is the constructor's own module-level base.
#[must_use]
pub fn canonical_root(tag: Tag) -> &'static str {
    match tag {
        Tag::OpenAiClient => "openai.OpenAI",
        Tag::OpenAiCompletions => "openai.resources.chat.completions.Completions",
        Tag::OpenAiResponses => "openai.resources.responses.Responses",
        Tag::AnthropicClient => "anthropic.Anthropic",
        Tag::AnthropicMessages => "anthropic.resources.messages.messages.Messages",
        Tag::ClaudeSdkClient => "claude_agent_sdk.ClaudeSDKClient",
        Tag::AgentsAgent => "agents.Agent",
        Tag::PydanticAgent => "pydantic_ai.Agent",
        Tag::LangchainAgent => "langchain.agents.create_agent",
        Tag::CrewAgent => "crewai.Agent",
        Tag::CrewTask => "crewai.Task",
        Tag::CrewCrew => "crewai.Crew",
        Tag::McpServer => "mcp.server.mcpserver.MCPServer",
        Tag::FastMcp => "fastmcp.FastMCP",
        Tag::McpLowlevel => "mcp.server.lowlevel.Server",
        Tag::FastMcpClient => "fastmcp.Client",
        Tag::FastMcpHttp => "fastmcp.client.transports.StreamableHttpTransport",
        Tag::FastMcpSse => "fastmcp.client.transports.SSETransport",
        Tag::ChatNvidia => "langchain_nvidia_ai_endpoints.ChatNVIDIA",
        Tag::NemoRails => "nemoguardrails.LLMRails",
        Tag::AgentsShellTool => "agents.ShellTool",
        Tag::AgentsApplyPatchTool => "agents.ApplyPatchTool",
        Tag::AgentsLocalShellTool => "agents.LocalShellTool",
        Tag::AgentsComputerTool => "agents.ComputerTool",
        Tag::AgentsHostedMcpTool => "agents.HostedMCPTool",
        Tag::AutogenAgent => "autogen.ConversableAgent",
        Tag::AutogenTeam => "autogen_agentchat.teams.Team",
        Tag::SkKernel => "semantic_kernel.Kernel",
        Tag::WebFastApi => "fastapi.FastAPI",
        Tag::WebApiRouter => "fastapi.APIRouter",
        Tag::WebStarlette => "starlette.applications.Starlette",
        Tag::WebFlask => "flask.Flask",
        Tag::WebBlueprint => "flask.Blueprint",
        Tag::WebAiohttpRoutes => "aiohttp.web.RouteTableDef",
    }
}

pub use agentcanary_core::spec::boundary_suffix;

/// True when `path` ends at a destructive target (the spec's `destructive` sinks).
#[must_use]
pub fn is_destructive_call(path: &str) -> bool {
    spec::python().is_destructive_call(path)
}

/// Calls that were `destructive` before the AGL401 split (processes, code, package installs,
/// chmod/chown/rename): still the guarded operation for the fail-open checks (AGL305).
const GUARDED_NOT_DESTRUCTIVE: &[&str] = &[
    "os.system",
    "os.popen",
    "subprocess.run",
    "subprocess.call",
    "subprocess.check_call",
    "subprocess.Popen",
    "subprocess.getoutput",
    "asyncio.create_subprocess_shell",
    "asyncio.create_subprocess_exec",
    "eval",
    "exec",
    "compile",
    "__import__",
    "pip.main",
    "pip._internal.main",
    "pip._internal.cli.main.main",
    "os.chmod",
    "os.chown",
    "os.rename",
];

/// True when `path` is a sensitive operation a fail-open `try` guards: a destructive call or a
/// process, code, package-install or permission call.
#[must_use]
pub fn is_guarded_operation(path: &str) -> bool {
    is_destructive_call(path)
        || GUARDED_NOT_DESTRUCTIVE
            .iter()
            .any(|entry| boundary_suffix(path, entry))
}

/// True when `method` is a destructive method name (a datastore wipe, cloud destruction or an
/// IAM change), for a call on an object whose type is not known.
#[must_use]
pub fn is_destructive_method(method: &str) -> bool {
    spec::python().is_destructive_method(method)
}

/// True when a written callee path ends at an agent run or model request
/// segment (the spec's `model_call` sources), aligned on a dot boundary.
#[must_use]
pub fn is_recognized_run_call(path: &str) -> bool {
    spec::python().is_model_call(path)
}

/// True when `path` is exactly one of the spec's `adapter_paths` group.
#[must_use]
pub fn in_paths(group: &str, path: &str) -> bool {
    spec::python()
        .adapter_paths(group)
        .iter()
        .any(|entry| entry == path)
}

/// True when `path` ends at one of the group's paths on a dot boundary.
#[must_use]
pub fn ends_in_paths(group: &str, path: &str) -> bool {
    spec::python()
        .adapter_paths(group)
        .iter()
        .any(|entry| boundary_suffix(path, entry))
}

/// `LangChain` runnable methods that return the same kind of runnable.
const RUNNABLE_PRESERVING: [&str; 6] = [
    "bind_tools",
    "bind",
    "with_structured_output",
    "with_retry",
    "with_config",
    "with_fallbacks",
];

/// Every tag, to map a spec type path back to its tag.
const ALL_TAGS: [Tag; 34] = [
    Tag::AgentsShellTool,
    Tag::AgentsApplyPatchTool,
    Tag::AgentsLocalShellTool,
    Tag::AgentsComputerTool,
    Tag::AgentsHostedMcpTool,
    Tag::OpenAiClient,
    Tag::OpenAiCompletions,
    Tag::OpenAiResponses,
    Tag::AnthropicClient,
    Tag::AnthropicMessages,
    Tag::ClaudeSdkClient,
    Tag::AgentsAgent,
    Tag::PydanticAgent,
    Tag::LangchainAgent,
    Tag::CrewAgent,
    Tag::CrewTask,
    Tag::CrewCrew,
    Tag::McpServer,
    Tag::FastMcp,
    Tag::McpLowlevel,
    Tag::FastMcpClient,
    Tag::FastMcpHttp,
    Tag::FastMcpSse,
    Tag::ChatNvidia,
    Tag::NemoRails,
    Tag::AutogenAgent,
    Tag::AutogenTeam,
    Tag::SkKernel,
    Tag::WebFastApi,
    Tag::WebApiRouter,
    Tag::WebStarlette,
    Tag::WebFlask,
    Tag::WebBlueprint,
    Tag::WebAiohttpRoutes,
];

/// The tag bound by an exact verified constructor path, if any.
#[must_use]
pub fn ctor_tag(resolved: &str) -> Option<Tag> {
    let spec = spec::python();
    let type_path = spec.ctor_type(resolved)?;
    ALL_TAGS
        .into_iter()
        .find(|tag| canonical_root(*tag) == type_path)
}

/// One keyword argument of a recognized call, with its value span and the
/// spans of its tracked-value leaves.
#[derive(Debug, Clone)]
pub struct Kwarg {
    pub name: String,
    pub span: Span,
    /// Leaf spans of the value expression: names, attribute chains, calls,
    /// f-string interpolations and string literals; empty otherwise.
    pub leaves: Vec<Span>,
}

/// One statically recognizable call or decorator path.
#[derive(Debug, Clone)]
pub struct SeenCall {
    /// Span of the whole call; for a bare decorator path, the decorator
    /// expression's span.
    pub span: Span,
    /// The written dotted callee path, e.g. `client.chat.completions.create`.
    pub path: Option<String>,
    /// The written path re-rooted through its import binding. `None` when
    /// the root is unbound or shadowed.
    pub resolved: Option<String>,
    /// Classification path: the root substituted through a constructor
    /// binding when one applies, else the import-resolved path, else the
    /// written path (for unbound builtin-style roots). `None` when static
    /// recognition fails (shadowed root, dynamic callee).
    pub effective: Option<String>,
    /// Constructor tag of the call's root, if any.
    pub tag: Option<Tag>,
    /// Keyword arguments in source order.
    pub kwargs: Vec<Kwarg>,
    /// Spans of the positional arguments, in source order.
    pub args: Vec<Span>,
    /// Syntactic role of the call.
    pub role: Role,
    /// True for a bare decorator path (not a call).
    pub bare: bool,
    /// Span of the enclosing function definition, when inside one.
    pub function_span: Option<Span>,
    /// Spans of enclosing `try` statements whose guard applies to this
    /// call's role as a guarded operation.
    pub in_try: bool,
}

impl SeenCall {
    /// True when the call is destructive: its effective path ends at a destructive target, or
    /// the written method name is a destructive method (`client.delete_bucket(..)`).
    #[must_use]
    pub fn is_destructive(&self) -> bool {
        self.effective_path().is_some_and(is_destructive_call)
            || self
                .path
                .as_deref()
                .and_then(|path| path.rsplit_once('.'))
                .is_some_and(|(_, method)| is_destructive_method(method))
    }

    /// The path to classify: the effective path.
    #[must_use]
    pub fn effective_path(&self) -> Option<&str> {
        self.effective.as_deref()
    }

    /// The value span of a keyword argument.
    #[must_use]
    pub fn kwarg_span(&self, name: &str) -> Option<Span> {
        self.kwargs
            .iter()
            .find(|kwarg| kwarg.name == name)
            .map(|kwarg| kwarg.span)
    }

    /// The text of a keyword argument, as written.
    #[must_use]
    pub fn kwarg_text<'fc>(&self, fc: &'fc FileContext, name: &str) -> Option<&'fc str> {
        let span = self.kwarg_span(name)?;
        fc.text_of(span)
    }
}

/// Syntactic role of a recognized call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// An ordinary call in executable code.
    Plain,
    /// A decorator (called or bare) of a function definition.
    Decorator,
    /// A call whose value is a bare expression statement.
    BareExpr,
}

/// A class definition with its resolved bases.
#[derive(Debug, Clone)]
pub struct ClassRec {
    /// Span of the whole `class` statement.
    pub span: Span,
    /// The class's simple name.
    pub name: String,
    /// Positional bases whose written callee is a name or attribute chain.
    pub bases: Vec<BaseRef>,
}

/// One class base expression.
#[derive(Debug, Clone)]
pub struct BaseRef {
    /// Span of the base expression.
    pub span: Span,
    /// The written dotted path.
    pub path: Option<String>,
    /// The path re-rooted through its import binding, when bound.
    pub resolved: Option<String>,
}

impl BaseRef {
    /// The path to classify: the import-resolved path, else the written one.
    #[must_use]
    pub fn effective_path(&self) -> Option<&str> {
        self.resolved.as_deref().or(self.path.as_deref())
    }
}

/// One `try` statement, for fail-open detection. The boolean members
/// answer detector questions one-by-one; the walker sets each from one
/// spot, so a flag struct would move the reads behind accessors without
/// fewer decisions.
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)]
pub struct TryRec {
    /// Span of the whole `try` statement.
    pub span: Span,
    /// At least one handler body consists only of `pass` statements.
    pub bare_pass_handler: bool,
    /// At least one handler neither re-raises (`raise`) nor returns from the
    /// function, so execution continues after the failure.
    pub continues_after_failure: bool,
    /// At least one handler ends with a `return`, which yields a default
    /// value instead of stopping the operation.
    pub returns_after_failure: bool,
    /// Lower-cased names of the exceptions the handlers catch, joined; empty
    /// for a bare `except:`.
    pub exception_names: String,
    /// Lower-cased text of every string literal in the handler bodies,
    /// joined.
    pub handler_text: String,
    /// Lower-cased written callee paths of the calls inside the protected
    /// body, joined.
    pub protected_call_names: String,
    /// Lower-cased written callee paths of the direct calls in the `except`
    /// handler bodies, in source order, joined.
    pub handler_call_names: String,
    /// Span of every `return` statement in a handler body, in source order.
    /// Empty when the handlers only fall through.
    pub handler_return_spans: Vec<Span>,
    /// Span of the statement right after the whole `try`, when the `try` is
    /// not the last statement of its suite. When the handlers fall through,
    /// execution resumes here after the failure.
    pub after_span_end: usize,
    /// Written callee paths of the direct calls in the after-`try` suite of
    /// the enclosing body, lower-cased and joined. Empty when the `try`
    /// ends its enclosing block.
    pub after_call_names: String,
    /// Whether a handler body returns a literal mapping or tuple with a
    /// literal `False` under a key such as `valid`, `success`, `ok` or
    /// `allowed`: the function answers the caller with a failure verdict
    /// instead of proceeding, so the failure is handled, not swallowed.
    pub handler_returns_failure_verdict: bool,
    /// True when a name the protected body binds, or one a handler assigns
    /// a sentinel to (`verdict = None`), is read in the statements after
    /// the `try` (in an expression, not assigned to). The failure therefore
    /// changes the data the function works on below the `try`.
    pub protected_bindings_read_after: bool,
    /// True when a `return` statement in the after-`try` suite hands a
    /// computed result to the caller: the returned expression contains a
    /// call and is not a failure-verdict mapping. A `return` of a plain
    /// name or of a call-free literal — including the failure verdict the
    /// caller reads and acts on — moves no new operation for the caller.
    pub after_returns_result: bool,
    /// True when any `return` statement in the after-`try` suite returns a
    /// failure verdict: a literal mapping that sets a key such as `valid`,
    /// `success`, `ok` or `allowed` to the literal `False`. The consumed
    /// result is the refusal itself, so the failure is handled downstream.
    pub after_returns_failure_verdict: bool,
    /// Lower-cased name of the enclosing class, when the `try` is in a method.
    pub class_name: Option<String>,
    /// Span of the function definition the `try` sits in.
    pub function_span: Option<Span>,
    /// At least one handler returns an explicit allow value (`None`, `True`,
    /// or a literal container without calls or strings): the caller reads
    /// it as "nothing was refused". A bare `return`, a call, a string, an
    /// f-string or a reference to the caught exception is an error or
    /// denial payload and does not count.
    pub handler_returns_allow: bool,
    /// At least one handler uses the caught exception (`except E as e`)
    /// outside a logging call: the failure is recorded or reported
    /// (`errors.append(str(e))`), not swallowed.
    pub handler_records_failure: bool,
}

/// Recognition facts for one Python source file.
#[derive(Debug)]
pub struct FileContext {
    /// The file's source id.
    pub source: SourceId,
    /// The engine's parsed module with the import binding table.
    pub module: Arc<Module>,
    /// The file text, for span slicing.
    pub text: String,
    /// Every recognized call and decorator path, in source order.
    pub calls: Vec<SeenCall>,
    /// The semantic model of the file: scopes, bindings, imports.
    pub model: SemanticModel,
    /// Class definitions, in source order.
    pub classes: Vec<ClassRec>,
    /// `try` statements, in source order.
    pub tries: Vec<TryRec>,
    /// Leaf spans per value-expression span, for multi-origin flows.
    pub leaves: HashMap<Span, Vec<Span>>,
    /// Dict literal entries per dict span: key literal texts and value
    /// spans, recorded for call arguments that are dict literals.
    pub dicts: HashMap<Span, Vec<(String, Span)>>,
    /// List element spans per list span, for call arguments that are list
    /// literals.
    pub lists: HashMap<Span, Vec<Span>>,
    /// `receiver.attr = value` statements whose receiver is a plain name.
    pub attr_assigns: Vec<AttrAssign>,
}

/// One `receiver.attr = value` statement.
#[derive(Debug, Clone)]
pub struct AttrAssign {
    /// Span of the whole statement.
    pub span: Span,
    /// The receiver's root name, resolved at `span.start`.
    pub receiver: String,
    /// The assigned attribute.
    pub attr: String,
    /// Span of the assigned value.
    pub value: Span,
}

impl FileContext {
    /// The source text covered by `span`, or `None` when out of range.
    #[must_use]
    pub fn text_of(&self, span: Span) -> Option<&str> {
        self.text.get(span.start..span.end)
    }

    /// Names written as function references in the first `positional`
    /// positional arguments and in the keyword arguments `kwargs`, with the
    /// reference's span. A list or tuple argument contributes its elements.
    /// Only plain dotted names count (calls, lambdas and strings do not).
    #[must_use]
    pub fn function_refs(
        &self,
        call: &SeenCall,
        positional: usize,
        kwargs: &[&str],
    ) -> Vec<(Span, String)> {
        let mut spans: Vec<Span> = call.args.iter().take(positional).copied().collect();
        spans.extend(
            call.kwargs
                .iter()
                .filter(|kwarg| kwargs.contains(&kwarg.name.as_str()))
                .map(|kwarg| kwarg.span),
        );
        let mut refs = Vec::new();
        for span in spans {
            let elements = self
                .lists
                .get(&span)
                .map_or_else(|| vec![span], Clone::clone);
            for element in elements {
                let Some(text) = self.text_of(element).map(str::trim) else {
                    continue;
                };
                let dotted = text.split('.').all(|part| {
                    part.chars()
                        .next()
                        .is_some_and(|c| c.is_alphabetic() || c == '_')
                        && part.chars().all(|c| c.is_alphanumeric() || c == '_')
                });
                if dotted {
                    refs.push((element, text.to_owned()));
                }
            }
        }
        refs
    }

    /// The plain function a written reference names: a module-level
    /// function of this file, or the function an `import` binding of the
    /// reference points at (matched by module file name). `None` for
    /// anything else, so an unrelated function with the same name in
    /// another file is never picked.
    #[must_use]
    pub fn resolve_function<'e>(
        &self,
        engine: &'e Engine,
        reference: &str,
        at: usize,
    ) -> Option<&'e agentcanary_python::Function> {
        let last = reference.rsplit('.').next()?;
        let free = |function: &&agentcanary_python::Function| {
            function.name == last && function.class_path.is_empty() && !function.is_module()
        };
        if !reference.contains('.')
            && let Some(function) = engine.functions_in(self.source).into_iter().find(free)
        {
            return Some(function);
        }
        let qualified = self.model.qualified_name(reference, at)?;
        let module = qualified.rsplit('.').nth(1)?;
        engine.functions().iter().find(|function| {
            free(function) && {
                let path = engine.source_path(function.source);
                path.ends_with(&format!("/{module}.py"))
                    || path.ends_with(&format!("/{module}/__init__.py"))
                    || path == format!("{module}.py")
            }
        })
    }

    /// The recognized call at `span`, if any.
    #[must_use]
    pub fn call_at(&self, span: Span) -> Option<&SeenCall> {
        self.calls.iter().find(|call| call.span == span)
    }

    /// Calls with `role`, in source order.
    pub fn calls_in_role(&self, role: Role) -> impl Iterator<Item = &SeenCall> {
        self.calls.iter().filter(move |call| call.role == role)
    }

    /// The raw source slice of a string-literal span with its quotes
    /// stripped, escapes kept as written. Read only after deciding the
    /// literal is not sensitive.
    #[must_use]
    pub fn literal_text(&self, span: Span) -> Option<&str> {
        let text = self.text_of(span)?;
        let trimmed = text.trim();
        let body = trimmed
            .strip_prefix('\'')
            .or_else(|| trimmed.strip_prefix('"'))?;
        let body = body.strip_suffix('\'').or_else(|| body.strip_suffix('"'))?;
        Some(body)
    }

    /// Leaf spans recorded for a value-expression span.
    pub fn leaves_of(&self, span: Span) -> &[Span] {
        self.leaves.get(&span).map_or(&[], Vec::as_slice)
    }

    /// Dict literal entries recorded for a dict span.
    pub fn dict_of(&self, span: Span) -> Option<&[(String, Span)]> {
        self.dicts.get(&span).map(Vec::as_slice)
    }

    /// List element spans recorded for a list span.
    #[must_use]
    pub fn list_of(&self, span: Span) -> Option<&[Span]> {
        self.lists.get(&span).map(Vec::as_slice)
    }

    /// The tag `root` resolves to at byte offset `at`: the binding the
    /// semantic model picks (position, scope and shadowing aware) when it
    /// is an assignment of a recognized constructor or an alias of one.
    #[must_use]
    pub fn ctor_tag_at(&self, root: &str, at: usize) -> Option<Tag> {
        self.binding_tag(self.model.resolve(root, at)?, 0)
    }

    fn binding_tag(&self, id: BindingId, depth: usize) -> Option<Tag> {
        let binding = self.model.binding(id);
        if depth > 8 || binding.kind != BindingKind::Assignment {
            return None;
        }
        let value = binding.value.as_ref()?;
        if value.call {
            let Some(effective) = self.classify_untagged(&value.path, binding.span.start) else {
                // `bound = llm.bind_tools(...)`: a runnable-preserving method keeps
                // the receiver's tag (the result is the same kind of model).
                let (root, method) = value.path.split_once('.')?;
                if !RUNNABLE_PRESERVING.contains(&method) {
                    return None;
                }
                return self.binding_tag(self.model.resolve(root, binding.span.start)?, depth + 1);
            };
            return ctor_tag(&effective);
        }
        // `alias = client`: the alias carries the tag of its root.
        let root = value.path.split('.').next()?;
        self.binding_tag(self.model.resolve(root, binding.span.start)?, depth + 1)
    }

    /// Span of the constructor call `root` is bound to at `at`, when the
    /// binding carries a recognized tag.
    #[must_use]
    pub fn ctor_value_span_at(&self, root: &str, at: usize) -> Option<Span> {
        let id = self.model.resolve(root, at)?;
        self.binding_tag(id, 0)?;
        Some(self.model.binding(id).value.as_ref()?.span)
    }

    /// True when `root` at `at` is an assignment with a value that is not
    /// a recognized constructor (`OpenAI = dict`, `client = make_client()`):
    /// the root was examined and is not an AI client.
    #[must_use]
    pub fn is_bound_to_non_client(&self, root: &str, at: usize) -> bool {
        self.model.resolve(root, at).is_some_and(|id| {
            let binding = self.model.binding(id);
            binding.kind == BindingKind::Assignment
                && binding.value.is_some()
                && self.binding_tag(id, 0).is_none()
        })
    }

    /// The classification path for a written path at `at`: the root
    /// substituted by its constructor's canonical path, else the qualified
    /// import name, else the written path for roots that are unbound or
    /// local definitions/parameters; `None` when the root is shadowed by a
    /// non-import value.
    #[must_use]
    pub fn classify(&self, path: &str, at: usize) -> Option<String> {
        let root = path.split('.').next()?;
        if let Some(tag) = self.ctor_tag_at(root, at) {
            let mut out = canonical_root(tag).to_owned();
            out.push_str(&path[root.len()..]);
            return Some(out);
        }
        self.classify_untagged(path, at)
    }

    fn classify_untagged(&self, path: &str, at: usize) -> Option<String> {
        let root = path.split('.').next()?;
        let Some(id) = self.model.resolve(root, at) else {
            return Some(path.to_owned());
        };
        if let Some(mut qualified) = self.model.qualified_binding(id) {
            qualified.push_str(&path[root.len()..]);
            return Some(qualified);
        }
        match self.model.binding(id).kind {
            BindingKind::Assignment => None,
            _ => Some(path.to_owned()),
        }
    }
}

/// One re-parsed engine source with everything the walker recognized.
#[derive(Debug)]
pub struct Context {
    /// One entry per engine source that holds at least one function, in
    /// registration order.
    pub files: Vec<FileContext>,
}

impl Context {
    /// The file context for `source`, if that source was analysed.
    #[must_use]
    pub fn file(&self, source: SourceId) -> Option<&FileContext> {
        self.files.iter().find(|file| file.source == source)
    }
}

/// Builds a [`Context`] for one engine.
#[derive(Debug)]
pub struct Recognition;

impl Recognition {
    /// Re-parses and walks every engine source that holds functions.
    #[must_use]
    pub fn recognize(engine: &Engine) -> Context {
        let mut sources: Vec<SourceId> = Vec::new();
        for function in engine.functions() {
            if !sources.contains(&function.source) {
                sources.push(function.source);
            }
        }
        let mut files = agentcanary_python::par_map(&sources, |&source| {
            let text = engine.source_text(source);
            // Every engine file is `.py`, so the engine's parse is the one a re-parse would give.
            let module = engine
                .shared_module(source)
                .unwrap_or_else(|| Arc::new(Module::new(source, text, PySourceType::Python)));
            let mut file = Walker::new(source, &module, text).walk();
            // The walker borrowed the module; the context keeps that same parse.
            file.module = module;
            file
        });
        let paths: Vec<String> = sources
            .iter()
            .map(|&source| engine.source_path(source).to_owned())
            .collect();
        crate::param_types::apply(&mut files, &paths);
        Context { files }
    }
}

/// The stack-driven walker over one module.
struct Walker<'a> {
    file: FileContext,
    module: &'a Module,
    /// The innermost open function definition's span.
    current_def: Option<Span>,
    /// Number of open `try` levels around the current statement.
    try_depth: usize,
    /// Name of the innermost open class definition.
    current_class_name: Option<String>,
    /// Statement suites currently being walked, outermost first. The last
    /// entry is the suite holding the statement at hand; `try` handlers and
    /// `orelse` clauses are pushed as their own entries, so the entry below
    /// the top is the suite the statement itself sits in.
    suites: Vec<&'a [Stmt]>,
    budget: usize,
}

const WALK_BUDGET: usize = 400_000;

/// Work items; children are pushed so they pop in source order.
enum Task<'a> {
    Stmt(&'a Stmt),
    /// An expression to visit with an inherited role for call records.
    Expr(&'a Expr, Role),
    /// Restores the previous innermost `def` when popped.
    ExitDef(Option<Span>),
    /// Restores the enclosing class name after a class body.
    ExitClass(Option<String>),
    /// Enters a `try` body: calls visited until the paired `ExitTry`
    /// carry `in_try`.
    EnterTry,
    /// Leaves the enter/exit pair for a `try` body.
    ExitTry,
    /// Pops a tracked statement suite after its last statement.
    ExitSuite,
}

impl<'a> Walker<'a> {
    fn new(source: SourceId, module: &'a Module, text: &'a str) -> Walker<'a> {
        Walker {
            file: FileContext {
                source,
                // Replaced by the walked module once the walk ends.
                module: Arc::new(Module::new(source, "", PySourceType::Python)),
                text: text.to_owned(),
                calls: Vec::new(),
                model: SemanticModel::new(module.ast()),
                classes: Vec::new(),
                tries: Vec::new(),
                leaves: HashMap::new(),
                dicts: HashMap::new(),
                lists: HashMap::new(),
                attr_assigns: Vec::new(),
            },
            module,
            current_def: None,
            try_depth: 0,
            current_class_name: None,
            suites: Vec::new(),
            budget: WALK_BUDGET,
        }
    }

    fn walk(mut self) -> FileContext {
        let body = self.module.ast().body.as_slice();
        self.suites.push(body);
        let mut stack: Vec<Task> = body.iter().rev().map(Task::Stmt).collect();
        while let Some(task) = stack.pop() {
            self.budget -= 1;
            if self.budget == 0 {
                break;
            }
            match task {
                Task::Stmt(stmt) => self.stmt(stmt, &mut stack),
                Task::Expr(expr, role) => self.expr(expr, role, &mut stack),
                Task::ExitDef(previous) => self.current_def = previous,
                Task::EnterTry => self.try_depth += 1,
                Task::ExitTry => self.try_depth = self.try_depth.saturating_sub(1),
                Task::ExitClass(previous) => self.current_class_name = previous,
                Task::ExitSuite => {
                    self.suites.pop();
                }
            }
        }
        self.file
    }

    #[allow(clippy::too_many_lines)]
    fn stmt(&mut self, stmt: &'a Stmt, stack: &mut Vec<Task<'a>>) {
        match stmt {
            Stmt::Expr(statement) => stack.push(Task::Expr(&statement.value, Role::BareExpr)),
            Stmt::Assign(assign) => {
                for target in &assign.targets {
                    if let Expr::Attribute(attribute) = target
                        && let Expr::Name(receiver) = &*attribute.value
                    {
                        let value = convert_span(assign.value.range());
                        self.file.leaves.insert(value, leaf_spans(&assign.value));
                        self.file.attr_assigns.push(AttrAssign {
                            span: convert_span(assign.range()),
                            receiver: receiver.id.as_str().to_owned(),
                            attr: attribute.attr.as_str().to_owned(),
                            value,
                        });
                    }
                }
                stack.push(Task::Expr(&assign.value, Role::Plain));
            }
            Stmt::AnnAssign(assign) => {
                if let Some(value) = &assign.value {
                    stack.push(Task::Expr(value, Role::Plain));
                }
            }
            Stmt::Return(statement) => {
                if let Some(value) = &statement.value {
                    stack.push(Task::Expr(value, Role::Plain));
                }
            }
            Stmt::AugAssign(assign) => {
                stack.push(Task::Expr(&assign.value, Role::Plain));
            }
            Stmt::If(if_stmt) => {
                self.push_suite(stack, if_stmt.body.as_slice(), true);
                for clause in &if_stmt.elif_else_clauses {
                    if let Some(test) = &clause.test {
                        stack.push(Task::Expr(test, Role::Plain));
                    }
                    self.push_suite(stack, clause.body.as_slice(), true);
                }
                stack.push(Task::Expr(&if_stmt.test, Role::Plain));
            }
            Stmt::While(while_stmt) => {
                self.push_suite(stack, while_stmt.orelse.as_slice(), true);
                self.push_suite(stack, while_stmt.body.as_slice(), true);
                stack.push(Task::Expr(&while_stmt.test, Role::Plain));
            }
            Stmt::For(for_stmt) => {
                self.push_suite(stack, for_stmt.orelse.as_slice(), true);
                self.push_suite(stack, for_stmt.body.as_slice(), true);
                stack.push(Task::Expr(&for_stmt.iter, Role::Plain));
            }
            Stmt::With(with_stmt) => {
                self.push_suite(stack, with_stmt.body.as_slice(), true);
                for item in with_stmt.items.iter().rev() {
                    stack.push(Task::Expr(&item.context_expr, Role::Plain));
                }
            }
            Stmt::Try(try_stmt) => {
                let bare = try_stmt.handlers.iter().any(|handler| {
                    let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                    handler
                        .body
                        .iter()
                        .all(|stmt| matches!(stmt, Stmt::Pass(_)))
                });
                let continues = try_stmt.handlers.iter().any(|handler| {
                    let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                    handler
                        .body
                        .iter()
                        .all(|stmt| !matches!(stmt, Stmt::Raise(_) | Stmt::Return(_)))
                });
                // Execution after a swallowed failure: the statements that
                // follow the whole `try` in the enclosing body, plus calls
                // and literal returns in the handlers. The top tracked
                // suite is the suite this statement sits in (handlers and
                // `orelse` are pushed untracked so their own statements do
                // not join the after region).
                let owning_suite = self.suites.last().copied().unwrap_or(&[]);
                let after_suite: &[Stmt] = owning_suite
                    .iter()
                    .position(|item| item.range() == try_stmt.range())
                    .map_or(&[], |index| &owning_suite[index + 1..]);
                let after_calls = string_literals_of_calls_stmts(after_suite);
                self.file.tries.push(TryRec {
                    span: convert_span(try_stmt.range()),
                    bare_pass_handler: bare,
                    continues_after_failure: continues,
                    returns_after_failure: try_stmt.handlers.iter().any(|handler| {
                        let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                        handler
                            .body
                            .iter()
                            .any(|stmt| matches!(stmt, Stmt::Return(_)))
                    }),
                    exception_names: try_stmt
                        .handlers
                        .iter()
                        .filter_map(|handler| {
                            let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                            handler
                                .type_
                                .as_deref()
                                .and_then(dotted_path)
                                .map(|ty| ty.to_lowercase())
                        })
                        .collect::<Vec<_>>()
                        .join(" "),
                    handler_text: try_stmt
                        .handlers
                        .iter()
                        .flat_map(|handler| {
                            let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                            string_literals(&handler.body)
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                        .to_lowercase(),
                    protected_call_names: try_stmt
                        .body
                        .iter()
                        .flat_map(string_literals_of_calls)
                        .collect::<Vec<_>>()
                        .join(" ")
                        .to_lowercase(),
                    handler_call_names: try_stmt
                        .handlers
                        .iter()
                        .map(|handler| {
                            let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                            string_literals_of_calls_stmts(&handler.body).join(" ")
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                        .to_lowercase(),
                    handler_return_spans: try_stmt
                        .handlers
                        .iter()
                        .map(|handler| {
                            let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                            handler.body.as_slice()
                        })
                        .flat_map(return_spans)
                        .collect(),
                    after_span_end: after_suite
                        .first()
                        .map_or(0, |stmt| usize::from(stmt.range().start())),
                    after_call_names: after_calls.join(" ").to_lowercase(),
                    protected_bindings_read_after: protected_bindings_read_after(
                        try_stmt,
                        after_suite,
                    ),
                    after_returns_result: {
                        let returns = return_stmts(after_suite);
                        returns.iter().any(|stmt| match stmt {
                            Stmt::Return(ret) => ret.value.as_deref().is_some_and(|value| {
                                contains_call(value) && !is_failure_verdict_expr(value)
                            }),
                            _ => false,
                        })
                    },
                    after_returns_failure_verdict: {
                        let returns = return_stmts(after_suite);
                        returns.iter().any(|stmt| match stmt {
                            Stmt::Return(ret) => {
                                ret.value.as_deref().is_some_and(is_failure_verdict_expr)
                            }
                            _ => false,
                        })
                    },
                    handler_returns_failure_verdict: try_stmt.handlers.iter().any(|handler| {
                        let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                        returns_failure_verdict(handler.body.as_slice())
                    }),
                    class_name: self.current_class_name.clone(),
                    function_span: self.current_def,
                    handler_returns_allow: try_stmt.handlers.iter().any(|handler| {
                        let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                        return_stmts(handler.body.as_slice()).iter().any(|stmt| {
                            matches!(stmt, Stmt::Return(ret) if ret.value.as_deref().is_some_and(|value| {
                                !is_failure_verdict_expr(value) && is_allow_value(value, true)
                            }))
                        })
                    }),
                    handler_records_failure: try_stmt.handlers.iter().any(|handler| {
                        let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                        handler.name.as_ref().is_some_and(|name| {
                            handler.body.iter().any(|stmt| {
                                !is_logging_statement(stmt)
                                    && mentions_name(&self.file.text[stmt.range()], name.as_str())
                            })
                        })
                    }),
                });
                // Calls inside the try body carry in_try: the depth is
                // restored by the paired exit task after the body.
                self.push_suite(stack, try_stmt.orelse.as_slice(), true);
                for handler in &try_stmt.handlers {
                    let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                    self.push_suite(stack, handler.body.as_slice(), false);
                }
                stack.push(Task::ExitTry);
                self.push_suite(stack, try_stmt.body.as_slice(), true);
                stack.push(Task::EnterTry);
            }
            Stmt::Raise(raise) => {
                if let Some(exc) = &raise.exc {
                    stack.push(Task::Expr(exc, Role::Plain));
                }
            }
            Stmt::Assert(assert) => stack.push(Task::Expr(&assert.test, Role::Plain)),
            Stmt::FunctionDef(function) => {
                let previous = self.current_def.replace(convert_span(function.range()));
                stack.push(Task::ExitDef(previous));
                self.push_suite(stack, function.body.as_slice(), true);
                for decorator in function.decorator_list.iter().rev() {
                    let expression = &decorator.expression;
                    if matches!(expression, Expr::Call(_)) {
                        stack.push(Task::Expr(expression, Role::Decorator));
                    } else {
                        self.record_bare_decorator(expression);
                    }
                }
            }
            Stmt::ClassDef(class) => {
                let mut bases = Vec::new();
                if let Some(arguments) = &class.arguments {
                    for base in &arguments.args {
                        let path = dotted_path(base);
                        let resolved = path.as_deref().and_then(|written| {
                            self.file
                                .model
                                .qualified_name(written, usize::from(base.range().start()))
                        });
                        bases.push(BaseRef {
                            span: convert_span(base.range()),
                            path,
                            resolved,
                        });
                        stack.push(Task::Expr(base, Role::Plain));
                    }
                    for keyword in arguments.keywords.iter().rev() {
                        stack.push(Task::Expr(&keyword.value, Role::Plain));
                    }
                }
                self.file.classes.push(ClassRec {
                    span: convert_span(class.range()),
                    name: class.name.as_str().to_owned(),
                    bases,
                });
                let previous = self
                    .current_class_name
                    .replace(class.name.as_str().to_owned());
                stack.push(Task::ExitClass(previous));
                self.push_suite(stack, class.body.as_slice(), true);
            }
            // Import, Pass, Break, Continue, Global, Nonlocal, Delete,
            // Match, TypeAlias and the command statements carry no
            // framework-relevant calls in the modelled surface.
            _ => {}
        }
    }

    /// Pushes statements so they pop in source order (the stack is LIFO).
    /// When `tracked` is set, the suite is also recorded on the walker and
    /// popped by the paired `ExitSuite` task: it lets `try` recognition
    /// find the statements that follow the `try` in its own body.
    fn push_suite(&mut self, stack: &mut Vec<Task<'a>>, suite: &'a [Stmt], tracked: bool) {
        if tracked {
            // The exit task pops the tracked suite after the last pushed
            // statement is processed (the stack is LIFO).
            self.suites.push(suite);
            stack.push(Task::ExitSuite);
        }
        for stmt in suite.iter().rev() {
            stack.push(Task::Stmt(stmt));
        }
    }

    fn expr(&mut self, expr: &'a Expr, role: Role, stack: &mut Vec<Task<'a>>) {
        if let Expr::Await(awaited) = expr {
            // `await call(...)`: the awaited expression is still a call.
            stack.push(Task::Expr(&awaited.value, role));
            return;
        }
        if let Expr::Call(call) = expr {
            self.record_call(call, role);
            for argument in call.arguments.args.iter().rev() {
                stack.push(Task::Expr(argument, Role::Plain));
            }
            for keyword in call.arguments.keywords.iter().rev() {
                stack.push(Task::Expr(&keyword.value, Role::Plain));
            }
            // `X().method()`: the callee is not a dotted path, but the inner call is still a call.
            stack.push(Task::Expr(&call.func, Role::Plain));
            return;
        }
        self.record_shape(expr);
        match expr {
            Expr::Attribute(attribute) => {
                stack.push(Task::Expr(&attribute.value, Role::Plain));
            }
            Expr::Subscript(subscript) => {
                stack.push(Task::Expr(&subscript.slice, Role::Plain));
                stack.push(Task::Expr(&subscript.value, Role::Plain));
            }
            Expr::FString(fstring) => {
                for part in fstring.value.iter().rev() {
                    let ruff_python_ast::FStringPartRef::FString(part) = part else {
                        continue;
                    };
                    for element in part.elements.iter().rev() {
                        let Some(interpolation) = element.as_interpolation() else {
                            continue;
                        };
                        stack.push(Task::Expr(&interpolation.expression, Role::Plain));
                    }
                }
            }
            // Calls written inside a list or tuple argument (`tools=[Tool(...)]`).
            Expr::List(list) => {
                for element in list.elts.iter().rev() {
                    stack.push(Task::Expr(element, Role::Plain));
                }
            }
            Expr::Tuple(tuple) => {
                for element in tuple.elts.iter().rev() {
                    stack.push(Task::Expr(element, Role::Plain));
                }
            }
            Expr::BinOp(bin_op) => {
                stack.push(Task::Expr(&bin_op.right, Role::Plain));
                stack.push(Task::Expr(&bin_op.left, Role::Plain));
            }
            // Calls written as dict values (`agents={"r": AgentDefinition(...)}`).
            Expr::Dict(dict) => {
                for item in dict.items.iter().rev() {
                    stack.push(Task::Expr(&item.value, Role::Plain));
                }
            }
            _ => {}
        }
    }

    /// Records every statically written dict/list shape reachable in an
    /// argument value, keyed by span, for adapters that inspect kwargs.
    fn record_shape(&mut self, expr: &Expr) {
        match expr {
            Expr::Dict(dict) => {
                let span = convert_span(dict.range());
                let mut entries = Vec::new();
                for item in &dict.items {
                    let Some(key) = &item.key else { continue };
                    let Some(key_text) = key.as_string_literal_expr() else {
                        continue;
                    };
                    // Nested dicts (per-server connection options) are read by span too.
                    if matches!(item.value, Expr::Dict(_)) {
                        self.record_shape(&item.value);
                    }
                    entries.push((
                        key_text.value.to_str().to_owned(),
                        convert_span(item.value.range()),
                    ));
                }
                self.file.dicts.insert(span, entries);
            }
            Expr::List(_) | Expr::Tuple(_) => {
                let elements: Vec<Span> = match expr {
                    Expr::List(list) => list.elts.iter().map(|e| convert_span(e.range())).collect(),
                    Expr::Tuple(tuple) => {
                        tuple.elts.iter().map(|e| convert_span(e.range())).collect()
                    }
                    _ => Vec::new(),
                };
                let span = convert_span(expr.range());
                self.file.lists.insert(span, elements);
            }
            _ => {}
        }
    }

    /// Records one call (or, via the caller, a decorator call) with its
    /// classified path.
    fn record_call(&mut self, call: &ruff_python_ast::ExprCall, role: Role) {
        let Some(path) = dotted_path(&call.func) else {
            return;
        };
        let at = usize::from(call.func.range().start());
        let resolved = self.file.model.qualified_name(&path, at);
        let tag = self.root_tag(&path, at);
        let mut kwargs: Vec<Kwarg> = Vec::new();
        for keyword in &call.arguments.keywords {
            let Some(name) = keyword.arg.as_ref() else {
                continue;
            };
            let value_span = convert_span(keyword.value.range());
            self.record_shape(&keyword.value);
            kwargs.push(Kwarg {
                name: name.as_str().to_owned(),
                span: value_span,
                leaves: leaf_spans(&keyword.value),
            });
            self.file
                .leaves
                .insert(value_span, leaf_spans(&keyword.value));
        }
        // Positional argument shapes are also recorded, keyed by span, so
        // adapters can read list/dict-literal values of leading arguments.
        for argument in &call.arguments.args {
            self.record_shape(argument);
            self.file
                .leaves
                .insert(convert_span(argument.range()), leaf_spans(argument));
        }
        let effective = self.file.classify(&path, at);
        self.file.calls.push(SeenCall {
            span: convert_span(call.range()),
            path: Some(path),
            resolved,
            effective,
            tag,
            kwargs,
            args: call
                .arguments
                .args
                .iter()
                .map(|argument| convert_span(argument.range()))
                .collect(),
            role,
            bare: false,
            function_span: self.current_def,
            in_try: self.try_depth > 0,
        });
    }

    /// Records a bare decorator path (`@tool`).
    fn record_bare_decorator(&mut self, expr: &Expr) {
        let Some(path) = dotted_path(expr) else {
            return;
        };
        let at = usize::from(expr.range().start());
        let resolved = self.file.model.qualified_name(&path, at);
        let tag = self.root_tag(&path, at);
        let effective = self.file.classify(&path, at);
        self.file.calls.push(SeenCall {
            span: convert_span(expr.range()),
            path: Some(path),
            resolved,
            effective,
            tag,
            kwargs: Vec::new(),
            args: Vec::new(),
            role: Role::Decorator,
            bare: true,
            function_span: self.current_def,
            in_try: false,
        });
    }

    /// The constructor tag of a path's root at `at`, from the walker's own
    /// binding records.
    fn root_tag(&self, path: &str, at: usize) -> Option<Tag> {
        let root = path.split('.').next()?;
        self.file.ctor_tag_at(root, at)
    }
}

/// The dotted path a callee expression denotes, restricted to names and
/// attribute chains rooted at a plain name.
pub(crate) fn dotted_path(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Name(name) => Some(name.id.as_str().to_owned()),
        Expr::Attribute(attribute) => {
            let mut path = dotted_path(&attribute.value)?;
            path.push('.');
            path.push_str(attribute.attr.as_str());
            Some(path)
        }
        _ => None,
    }
}

/// Leaf spans of a value expression: names, attribute chains, calls,
/// f-string interpolations and string literals, in source order.
#[must_use]
pub fn leaf_spans(expr: &Expr) -> Vec<Span> {
    let mut leaves = Vec::new();
    collect_leaf(expr, &mut leaves, 0);
    leaves
}

fn collect_leaf(expr: &Expr, leaves: &mut Vec<Span>, depth: usize) {
    if depth > MAX_LEAF_DEPTH || leaves.len() > MAX_LEAVES {
        return;
    }
    match expr {
        Expr::Name(_) | Expr::Attribute(_) | Expr::StringLiteral(_) => {
            leaves.push(convert_span(expr.range()));
        }
        Expr::Call(call) => {
            leaves.push(convert_span(expr.range()));
            for argument in &call.arguments.args {
                collect_leaf(argument, leaves, depth + 1);
            }
            for keyword in &call.arguments.keywords {
                collect_leaf(&keyword.value, leaves, depth + 1);
            }
        }
        Expr::FString(fstring) => {
            for part in &fstring.value {
                let ruff_python_ast::FStringPartRef::FString(part) = part else {
                    continue;
                };
                for element in &part.elements {
                    let Some(interpolation) = element.as_interpolation() else {
                        continue;
                    };
                    collect_leaf(&interpolation.expression, leaves, depth + 1);
                }
            }
        }
        Expr::BinOp(bin_op) => {
            collect_leaf(&bin_op.left, leaves, depth + 1);
            collect_leaf(&bin_op.right, leaves, depth + 1);
        }
        Expr::List(_) | Expr::Tuple(_) => {
            let elements = match expr {
                Expr::List(list) => list.elts.as_slice(),
                Expr::Tuple(tuple) => tuple.elts.as_slice(),
                _ => &[],
            };
            for element in elements {
                collect_leaf(element, leaves, depth + 1);
            }
        }
        Expr::Dict(dict) => {
            for item in &dict.items {
                if let Some(key) = &item.key {
                    collect_leaf(key, leaves, depth + 1);
                }
                collect_leaf(&item.value, leaves, depth + 1);
            }
        }
        Expr::Await(awaited) => collect_leaf(&awaited.value, leaves, depth + 1),
        Expr::Subscript(subscript) => collect_leaf(&subscript.value, leaves, depth + 1),
        Expr::Starred(starred) => collect_leaf(&starred.value, leaves, depth + 1),
        _ => {}
    }
}

/// Maximum leaf-collection depth and count for one expression.
const MAX_LEAF_DEPTH: usize = 32;
const MAX_LEAVES: usize = 256;

/// Converts a ruff byte range to a span.
fn convert_span(range: ruff_text_size::TextRange) -> Span {
    Span::new(usize::from(range.start()), usize::from(range.end()))
}

/// Lower-cased text of every string literal in `stmts`, without the quotes.
/// Used only to look for words in log messages; it is never printed.
fn string_literals(stmts: &[Stmt]) -> Vec<String> {
    let mut out = Vec::new();
    collect_string_literals(stmts, &mut out, 0);
    out
}

fn collect_string_literals(stmts: &[Stmt], out: &mut Vec<String>, depth: usize) {
    if depth > 8 {
        return;
    }
    for stmt in stmts {
        match stmt {
            Stmt::Expr(statement) => {
                if let Some(text) = literal_of(&statement.value) {
                    out.push(text);
                }
                if let Expr::Call(call) = statement.value.as_ref() {
                    for argument in call
                        .arguments
                        .args
                        .iter()
                        .chain(call.arguments.keywords.iter().map(|keyword| &keyword.value))
                    {
                        if let Some(text) = literal_of(argument) {
                            out.push(text);
                        }
                    }
                }
            }
            Stmt::Return(ret) => {
                if let Some(value) = &ret.value
                    && let Some(text) = literal_of(value)
                {
                    out.push(text);
                }
            }
            _ => {}
        }
    }
}

/// The unquoted text when `expr` is a plain string literal.
fn literal_of(expr: &Expr) -> Option<String> {
    match expr {
        Expr::StringLiteral(literal) => Some(literal.value.to_str().to_owned()),
        _ => None,
    }
}

/// Lower-cased written callee paths of the direct calls in `stmts`.
fn string_literals_of_calls(stmt: &Stmt) -> Vec<String> {
    let mut out = Vec::new();
    collect_call_names(stmt, &mut out, 0);
    out
}

fn collect_call_names(stmt: &Stmt, out: &mut Vec<String>, depth: usize) {
    if depth > 4 {
        return;
    }
    match stmt {
        Stmt::Expr(statement) => {
            if let Some(name) = awaited_call_name(&statement.value) {
                out.push(name.to_lowercase());
            }
        }
        Stmt::Assign(assign) => {
            if let Some(name) = awaited_call_name(&assign.value) {
                out.push(name.to_lowercase());
            }
        }
        Stmt::If(if_stmt) => {
            if let Some(name) = awaited_call_name(&if_stmt.test) {
                out.push(name.to_lowercase());
            }
        }
        _ => {}
    }
}

/// The written callee path of `expr` when it is `call(...)` or `await call(...)`.
fn awaited_call_name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Await(awaited) => awaited_call_name(&awaited.value),
        Expr::Call(call) => dotted_path(&call.func),
        _ => None,
    }
}

/// Written callee paths of the direct calls of every statement in one
/// suite, in source order. Recurses into composite statements so a call
/// nested under an `if` or loop still counts, but not into nested function
/// or class definitions, which own their bodies.
fn string_literals_of_calls_stmts(stmts: &[Stmt]) -> Vec<String> {
    let mut out = Vec::new();
    collect_call_names_stmts(stmts, &mut out, 0);
    out
}

/// Cap on the call names collected from one after-`try` region.
const MAX_AFTER_CALLS: usize = 512;

fn collect_call_names_stmts(stmts: &[Stmt], out: &mut Vec<String>, depth: usize) {
    if depth > 8 || out.len() > MAX_AFTER_CALLS {
        return;
    }
    for stmt in stmts {
        out.extend(string_literals_of_calls(stmt));
        match stmt {
            Stmt::If(if_stmt) => {
                collect_call_names_stmts(&if_stmt.body, out, depth + 1);
                for clause in &if_stmt.elif_else_clauses {
                    collect_call_names_stmts(&clause.body, out, depth + 1);
                }
            }
            Stmt::While(while_stmt) => {
                collect_call_names_stmts(&while_stmt.body, out, depth + 1);
                collect_call_names_stmts(&while_stmt.orelse, out, depth + 1);
            }
            Stmt::For(for_stmt) => {
                collect_call_names_stmts(&for_stmt.body, out, depth + 1);
                collect_call_names_stmts(&for_stmt.orelse, out, depth + 1);
            }
            Stmt::With(with_stmt) => collect_call_names_stmts(&with_stmt.body, out, depth + 1),
            Stmt::Try(try_stmt) => {
                collect_call_names_stmts(&try_stmt.body, out, depth + 1);
                for handler in &try_stmt.handlers {
                    let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                    collect_call_names_stmts(&handler.body, out, depth + 1);
                }
                collect_call_names_stmts(&try_stmt.orelse, out, depth + 1);
                collect_call_names_stmts(&try_stmt.finalbody, out, depth + 1);
            }
            // A nested definition owns its body; any other statement
            // carries no direct calls the after-region can reach into.
            _ => {}
        }
    }
}

/// Spans of the `return` statements in one suite, in source order; a bare
/// `return` counts. Not collected from nested definitions.
fn return_spans(stmts: &[Stmt]) -> Vec<Span> {
    stmts
        .iter()
        .filter(|stmt| matches!(stmt, Stmt::Return(_)))
        .map(|stmt| convert_span(stmt.range()))
        .collect()
}

/// Every `return` statement in one suite at any body depth.
fn return_stmts(stmts: &[Stmt]) -> Vec<&Stmt> {
    let mut out = Vec::new();
    collect_return_stmts(stmts, &mut out, 0);
    out
}

/// Every `return` statement in the suite, recursing through `if`, `while`,
/// `for`, `with` and `try` bodies; not into nested definitions.
fn collect_return_stmts<'a>(stmts: &'a [Stmt], out: &mut Vec<&'a Stmt>, depth: usize) {
    if depth > 8 {
        return;
    }
    for stmt in stmts {
        match stmt {
            Stmt::Return(_) => out.push(stmt),
            Stmt::If(if_stmt) => {
                collect_return_stmts(&if_stmt.body, out, depth + 1);
                for clause in &if_stmt.elif_else_clauses {
                    collect_return_stmts(&clause.body, out, depth + 1);
                }
            }
            Stmt::While(while_stmt) => {
                collect_return_stmts(&while_stmt.body, out, depth + 1);
                collect_return_stmts(&while_stmt.orelse, out, depth + 1);
            }
            Stmt::For(for_stmt) => {
                collect_return_stmts(&for_stmt.body, out, depth + 1);
                collect_return_stmts(&for_stmt.orelse, out, depth + 1);
            }
            Stmt::With(with_stmt) => collect_return_stmts(&with_stmt.body, out, depth + 1),
            Stmt::Try(try_stmt) => {
                collect_return_stmts(try_stmt.body.as_slice(), out, depth + 1);
                for handler in &try_stmt.handlers {
                    let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                    collect_return_stmts(handler.body.as_slice(), out, depth + 1);
                }
                collect_return_stmts(try_stmt.orelse.as_slice(), out, depth + 1);
                collect_return_stmts(try_stmt.finalbody.as_slice(), out, depth + 1);
            }
            _ => {}
        }
    }
}

/// Keys under which a literal `False` in a returned mapping reads as a
/// failure verdict handed back to the caller, not as a swallowed failure.
const FAILURE_VERDICT_KEYS: &[&str] = &["valid", "success", "ok", "allowed"];

/// True when the expression is a literal mapping that sets one of the
/// [`FAILURE_VERDICT_KEYS`] to the literal `False`.
fn is_failure_verdict_expr(expr: &Expr) -> bool {
    let Expr::Dict(dict) = expr else {
        return false;
    };
    dict.items.iter().any(|item| {
        let Some(key) = &item.key else { return false };
        let Some(key_text) = key.as_string_literal_expr() else {
            return false;
        };
        let Some(value_bool) = item.value.as_boolean_literal_expr() else {
            return false;
        };
        FAILURE_VERDICT_KEYS.contains(&key_text.value.to_str()) && !value_bool.value
    })
}

/// True when the expression subtree contains a call, in any composite
/// position (arguments, subscripts, f-string interpolations, collections).
fn contains_call(expr: &Expr) -> bool {
    match expr {
        Expr::Call(_) => true,
        Expr::Await(awaited) => contains_call(&awaited.value),
        Expr::BinOp(bin_op) => contains_call(&bin_op.left) || contains_call(&bin_op.right),
        Expr::UnaryOp(unary) => contains_call(&unary.operand),
        Expr::BoolOp(bool_op) => bool_op.values.iter().any(contains_call),
        Expr::Compare(compare) => compare.operands.iter().any(contains_call),
        Expr::If(if_expr) => {
            contains_call(&if_expr.test)
                || contains_call(&if_expr.body)
                || contains_call(&if_expr.orelse)
        }
        Expr::Named(named) => contains_call(&named.value),
        Expr::FString(fstring) => fstring.value.iter().any(|part| {
            let ruff_python_ast::FStringPartRef::FString(part) = part else {
                return false;
            };
            part.elements.iter().any(|element| {
                element
                    .as_interpolation()
                    .is_some_and(|interpolation| contains_call(&interpolation.expression))
            })
        }),
        Expr::List(list) => list.elts.iter().any(contains_call),
        Expr::Tuple(tuple) => tuple.elts.iter().any(contains_call),
        Expr::Set(set) => set.elts.iter().any(contains_call),
        Expr::Dict(dict) => dict
            .items
            .iter()
            .any(|item| item.key.as_ref().is_some_and(contains_call) || contains_call(&item.value)),
        Expr::ListComp(comp) => contains_call(&comp.elt),
        Expr::SetComp(comp) => contains_call(&comp.elt),
        Expr::DictComp(comp) => {
            comp.key.as_deref().is_some_and(contains_call) || contains_call(&comp.value)
        }
        Expr::Generator(generator) => contains_call(&generator.elt),
        Expr::Subscript(subscript) => {
            contains_call(&subscript.value) || contains_call(&subscript.slice)
        }
        Expr::Attribute(attribute) => contains_call(&attribute.value),
        Expr::Starred(starred) => contains_call(&starred.value),
        Expr::Lambda(lambda) => contains_call(&lambda.body),
        _ => false,
    }
}

/// True when a name the protected body binds, or one a handler assigns a
/// sentinel to (`verdict = None`), is read in the after-`try` suite: it
/// appears as a plain name or an attribute-chain root in any expression of
/// the suite, without being just assigned to.
fn protected_bindings_read_after(
    try_stmt: &ruff_python_ast::StmtTry,
    after_suite: &[Stmt],
) -> bool {
    let mut bound: Vec<String> = Vec::new();
    collect_binding_targets(try_stmt.body.as_slice(), &mut bound, 0);
    for handler in &try_stmt.handlers {
        let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
        collect_binding_targets(handler.body.as_slice(), &mut bound, 0);
    }
    if bound.is_empty() {
        return false;
    }
    let mut assigned: Vec<String> = Vec::new();
    collect_binding_targets(after_suite, &mut assigned, 0);
    bound
        .iter()
        .any(|name| !assigned.contains(name) && appears_in_after_suite(name, after_suite))
}

/// True when `name` (a plain name or an attribute chain rooted at it)
/// appears inside an expression of `stmts`, not inside nested definitions.
fn appears_in_after_suite(name: &str, stmts: &[Stmt]) -> bool {
    let mut found = false;
    collect_reads_stmts(name, stmts, &mut found, 0);
    found
}

fn collect_reads_stmts(name: &str, stmts: &[Stmt], found: &mut bool, depth: usize) {
    if *found || depth > 8 {
        return;
    }
    for stmt in stmts {
        match stmt {
            Stmt::Expr(statement) => collect_reads_expr(name, &statement.value, found, depth),
            Stmt::If(if_stmt) => {
                collect_reads_expr(name, &if_stmt.test, found, depth);
                collect_reads_stmts(name, &if_stmt.body, found, depth + 1);
                for clause in &if_stmt.elif_else_clauses {
                    if let Some(test) = &clause.test {
                        collect_reads_expr(name, test, found, depth);
                    }
                    collect_reads_stmts(name, &clause.body, found, depth + 1);
                }
            }
            Stmt::While(while_stmt) => {
                collect_reads_expr(name, &while_stmt.test, found, depth);
                collect_reads_stmts(name, &while_stmt.body, found, depth + 1);
                collect_reads_stmts(name, &while_stmt.orelse, found, depth + 1);
            }
            Stmt::For(for_stmt) => {
                collect_reads_expr(name, &for_stmt.iter, found, depth);
                collect_reads_stmts(name, &for_stmt.body, found, depth + 1);
                collect_reads_stmts(name, &for_stmt.orelse, found, depth + 1);
            }
            Stmt::With(with_stmt) => {
                for item in &with_stmt.items {
                    collect_reads_expr(name, &item.context_expr, found, depth);
                }
                collect_reads_stmts(name, &with_stmt.body, found, depth + 1);
            }
            Stmt::Return(return_stmt) => {
                if let Some(value) = &return_stmt.value {
                    collect_reads_expr(name, value, found, depth);
                }
            }
            Stmt::Assign(assign) => collect_reads_expr(name, &assign.value, found, depth),
            Stmt::Raise(raise) => {
                if let Some(exc) = &raise.exc {
                    collect_reads_expr(name, exc, found, depth);
                }
            }
            // Nested definitions own their bodies.
            _ => {}
        }
    }
}

fn collect_reads_expr(name: &str, expr: &Expr, found: &mut bool, depth: usize) {
    if *found || depth > 16 {
        return;
    }
    if let Some(root) = dotted_path(expr)
        && (root == name || root.starts_with(&format!("{name}.")))
    {
        *found = true;
        return;
    }
    match expr {
        Expr::Await(awaited) => collect_reads_expr(name, &awaited.value, found, depth + 1),
        Expr::Attribute(attribute) => collect_reads_expr(name, &attribute.value, found, depth + 1),
        Expr::Call(call) => {
            collect_reads_expr(name, &call.func, found, depth + 1);
            for argument in &call.arguments.args {
                collect_reads_expr(name, argument, found, depth + 1);
            }
            for keyword in &call.arguments.keywords {
                collect_reads_expr(name, &keyword.value, found, depth + 1);
            }
        }
        Expr::BinOp(bin_op) => {
            collect_reads_expr(name, &bin_op.left, found, depth + 1);
            collect_reads_expr(name, &bin_op.right, found, depth + 1);
        }
        Expr::UnaryOp(unary) => collect_reads_expr(name, &unary.operand, found, depth + 1),
        Expr::BoolOp(bool_op) => {
            for value in &bool_op.values {
                collect_reads_expr(name, value, found, depth + 1);
            }
        }
        Expr::Compare(compare) => {
            for operand in &compare.operands {
                collect_reads_expr(name, operand, found, depth + 1);
            }
        }
        Expr::Subscript(subscript) => {
            collect_reads_expr(name, &subscript.value, found, depth + 1);
            collect_reads_expr(name, &subscript.slice, found, depth + 1);
        }
        Expr::List(list) => {
            for element in &list.elts {
                collect_reads_expr(name, element, found, depth + 1);
            }
        }
        Expr::Tuple(tuple) => {
            for element in &tuple.elts {
                collect_reads_expr(name, element, found, depth + 1);
            }
        }
        Expr::Dict(dict) => {
            for item in &dict.items {
                if let Some(key) = &item.key {
                    collect_reads_expr(name, key, found, depth + 1);
                }
                collect_reads_expr(name, &item.value, found, depth + 1);
            }
        }
        Expr::If(if_expr) => {
            collect_reads_expr(name, &if_expr.test, found, depth + 1);
            collect_reads_expr(name, &if_expr.body, found, depth + 1);
            collect_reads_expr(name, &if_expr.orelse, found, depth + 1);
        }
        Expr::ListComp(comp) => {
            collect_reads_expr(name, &comp.elt, found, depth + 1);
            for generator in &comp.generators {
                collect_reads_expr(name, &generator.iter, found, depth + 1);
            }
        }
        Expr::SetComp(comp) => {
            collect_reads_expr(name, &comp.elt, found, depth + 1);
            for generator in &comp.generators {
                collect_reads_expr(name, &generator.iter, found, depth + 1);
            }
        }
        Expr::DictComp(comp) => {
            if let Some(key) = &comp.key {
                collect_reads_expr(name, key, found, depth + 1);
            }
            collect_reads_expr(name, &comp.value, found, depth + 1);
            for generator in &comp.generators {
                collect_reads_expr(name, &generator.iter, found, depth + 1);
            }
        }
        Expr::Generator(generator) => {
            collect_reads_expr(name, &generator.elt, found, depth + 1);
            for item in &generator.generators {
                collect_reads_expr(name, &item.iter, found, depth + 1);
            }
        }
        Expr::Named(named) => collect_reads_expr(name, &named.value, found, depth + 1),
        _ => {}
    }
}

/// Names one assignment target binds: a plain name or attribute chain, or
/// the plain names inside a tuple or list pattern (`a, b = call(...)`).
fn collect_target_names(target: &Expr, out: &mut Vec<String>) {
    match target {
        Expr::Name(name) => out.push(name.id.as_str().to_owned()),
        Expr::Starred(starred) => collect_target_names(&starred.value, out),
        Expr::Tuple(tuple) => {
            for element in &tuple.elts {
                collect_target_names(element, out);
            }
        }
        Expr::List(list) => {
            for element in &list.elts {
                collect_target_names(element, out);
            }
        }
        _ => {
            if let Some(path) = dotted_path(target) {
                out.push(path.split('.').next().unwrap_or(&path).to_owned());
            }
        }
    }
}

/// Plain names whose value the suite binds on assignment targets; not
/// collected from nested definitions.
fn collect_binding_targets(stmts: &[Stmt], out: &mut Vec<String>, depth: usize) {
    if depth > 8 {
        return;
    }
    for stmt in stmts {
        match stmt {
            Stmt::Assign(assign) => {
                for target in &assign.targets {
                    collect_target_names(target, out);
                }
            }
            Stmt::AnnAssign(assign) => {
                if let Some(path) = dotted_path(&assign.target) {
                    out.push(path.split('.').next().unwrap_or(&path).to_owned());
                }
            }
            Stmt::If(if_stmt) => {
                collect_binding_targets(&if_stmt.body, out, depth + 1);
                for clause in &if_stmt.elif_else_clauses {
                    collect_binding_targets(&clause.body, out, depth + 1);
                }
            }
            Stmt::While(while_stmt) => {
                collect_binding_targets(&while_stmt.body, out, depth + 1);
                collect_binding_targets(&while_stmt.orelse, out, depth + 1);
            }
            Stmt::For(for_stmt) => {
                collect_binding_targets(&for_stmt.body, out, depth + 1);
                collect_binding_targets(&for_stmt.orelse, out, depth + 1);
            }
            Stmt::With(with_stmt) => collect_binding_targets(&with_stmt.body, out, depth + 1),
            Stmt::Try(try_stmt) => {
                collect_binding_targets(try_stmt.body.as_slice(), out, depth + 1);
                for handler in &try_stmt.handlers {
                    let ruff_python_ast::ExceptHandler::ExceptHandler(handler) = handler;
                    collect_binding_targets(handler.body.as_slice(), out, depth + 1);
                }
                collect_binding_targets(try_stmt.orelse.as_slice(), out, depth + 1);
                collect_binding_targets(try_stmt.finalbody.as_slice(), out, depth + 1);
            }
            _ => {}
        }
    }
}

/// True when `expr` reads as "allowed" to a caller: `None`, `True`, or a
/// literal container of call-free, string-valued-free literals. A top-level
/// `False` is a refusal; inside a container (`{"off_topic": False}`) the
/// booleans are data, so the container is judged on its shape.
fn is_allow_value(expr: &Expr, top: bool) -> bool {
    match expr {
        Expr::NoneLiteral(_) => true,
        // Only 0 is an allow value: a nonzero code (`return 1`) is an exit status, not a pass.
        Expr::NumberLiteral(n) => matches!(&n.value, ruff_python_ast::Number::Int(i) if *i == 0),
        Expr::BooleanLiteral(b) => !top || b.value,
        Expr::Dict(dict) => dict
            .items
            .iter()
            .all(|item| is_allow_value(&item.value, false)),
        Expr::Tuple(t) => t.elts.iter().all(|e| is_allow_value(e, false)),
        Expr::List(l) => l.elts.iter().all(|e| is_allow_value(e, false)),
        _ => false,
    }
}

/// An expression statement that is a call rooted at a logging object.
fn is_logging_statement(stmt: &Stmt) -> bool {
    let Stmt::Expr(expr) = stmt else {
        return false;
    };
    let Expr::Call(call) = expr.value.as_ref() else {
        return false;
    };
    dotted_path(&call.func).is_some_and(|path| {
        let root = path.split('.').next().unwrap_or("");
        matches!(root, "logger" | "logging" | "log" | "print" | "warnings")
            || root.ends_with("logger")
    })
}

/// True when `name` occurs in `text` as a whole identifier.
fn mentions_name(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        let is_ident = |c: char| c.is_alphanumeric() || c == '_';
        !text[..at].chars().next_back().is_some_and(is_ident)
            && !text[at + name.len()..].chars().next().is_some_and(is_ident)
    })
}

/// True when a `return` statement directly in `stmts` returns a literal
/// mapping that sets one of the [`FAILURE_VERDICT_KEYS`] to the literal
/// `False`: the function answers the caller with an explicit failure
/// verdict, so the failure is handled, not swallowed.
fn returns_failure_verdict(stmts: &[Stmt]) -> bool {
    for stmt in stmts {
        let Stmt::Return(ret) = stmt else {
            continue;
        };
        let Some(value) = &ret.value else {
            continue;
        };
        let Expr::Dict(dict) = value.as_ref() else {
            continue;
        };
        for item in &dict.items {
            let Some(key) = &item.key else { continue };
            let Some(key_text) = key.as_string_literal_expr() else {
                continue;
            };
            let Some(value_bool) = item.value.as_boolean_literal_expr() else {
                continue;
            };
            if FAILURE_VERDICT_KEYS.contains(&key_text.value.to_str()) && !value_bool.value {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// Walks one Python snippet and returns its first `try` record.
    fn first_try(code: &str) -> TryRec {
        let mut engine = Engine::new();
        engine.add_file("test.py", code);
        let context = Recognition::recognize(&engine);
        let try_records: Vec<TryRec> = context
            .files
            .first()
            .map_or_default(|file| file.tries.clone());
        let rec = try_records.first().cloned();
        if let Some(rec) = rec {
            return rec;
        }
        TryRec {
            span: Span::new(0, 0),
            bare_pass_handler: false,
            continues_after_failure: false,
            returns_after_failure: false,
            exception_names: String::new(),
            handler_text: String::new(),
            protected_call_names: String::new(),
            handler_call_names: String::new(),
            handler_return_spans: Vec::new(),
            after_span_end: 0,
            after_call_names: String::new(),
            handler_returns_failure_verdict: false,
            protected_bindings_read_after: false,
            after_returns_result: false,
            after_returns_failure_verdict: false,
            class_name: None,
            function_span: None,
            handler_returns_allow: false,
            handler_records_failure: false,
        }
    }

    /// Only the numeric literal 0 is an allow value; `return 1` is not fail-open.
    #[test]
    fn only_zero_is_a_numeric_allow_value() {
        let handler = |value: &str| {
            let code = format!(
                "def f():\n    try:\n        check_guardrail()\n    except Exception:\n        return {value}\n"
            );
            first_try(&code).handler_returns_allow
        };
        assert!(handler("0"));
        assert!(!handler("1"));
        assert!(!handler("2.5"));
    }

    /// A tuple-unpacking target of an awaited call: the names are read
    /// after the `try`.
    #[test]
    fn tuple_await_targets_read_after() {
        let code = "\
import asyncio

async def validate(message):
    checked = None
    anchors = None
    try:
        checked, anchors = await asyncio.wait_for(asyncio.gather(load(u)), t)
    except Exception:
        pass
    bad = [u for u in checked if not ok(u)]
    return fixed(anchors)
";
        let try_rec = first_try(code);
        assert!(
            try_rec.protected_bindings_read_after,
            "checked/anchors read after the try"
        );
    }

    /// A name a handler assigns a sentinel to (`verdict = None`) counts as
    /// a binding that is read after the `try`.
    #[test]
    fn handler_sentinel_name_read_after() {
        let code = "\
class Guardrails:
    async def decide(self, request):
        try:
            verdict, decision = await verdict_task
        except Exception:
            logger.exception(\"check failed; allowing query.\")
            verdict = None
        if verdict and verdict.get(\"jump_to\") == \"end\":
            return blocked(verdict)
        return deliver(model_task)
";
        let try_rec = first_try(code);
        assert!(
            try_rec.protected_bindings_read_after,
            "the sentinel name verdict is read after the try"
        );
    }

    /// A function that returns a failure verdict after the `try` sets
    /// `after_returns_failure_verdict`; its handler must not need to carry
    /// the verdict itself.
    #[test]
    fn after_suite_failure_verdict_is_recorded() {
        let code = "\
def verify(token, key):
    payload = None
    try:
        payload = decode(token, key)
    except InvalidToken:
        errors.append(\"signature_invalid\")
    if errors:
        return {
            \"valid\": False,
            \"errors\": errors,
        }
    return {
        \"valid\": payload is not None,
        \"errors\": errors,
    }
";
        let try_rec = first_try(code);
        assert!(
            try_rec.after_returns_failure_verdict,
            "the after-suite return carries the failure verdict"
        );
        assert!(
            !try_rec.after_returns_result,
            "the non-verdict return is call-free"
        );
    }

    /// A `return` in the after-suite whose value contains a call, with a
    /// handler that is not a bare `pass`, sets `after_returns_result`.
    #[test]
    fn after_suite_computed_result_is_recorded() {
        let code = "\
async def validate(message):
    try:
        checked = await check(u)
        invalid.update(u for u in checked if not ok(u))
    except Exception:
        logger.warning(\"validation failed; preserving unchecked links\")
    if not invalid and not fixes:
        return None
    return rewrite(content)
";
        let try_rec = first_try(code);
        assert!(try_rec.after_returns_result, "rewrite(content) is returned");
        assert!(!try_rec.bare_pass_handler);
    }

    /// A handler that returns a literal failure verdict marks
    /// `handler_returns_failure_verdict`.
    #[test]
    fn handler_failure_verdict_is_recorded() {
        let code = "\
def inspect(cmd):
    try:
        result = run(cmd)
        return {\"success\": result.returncode == 0}
    except Exception as e:
        return {\"success\": False, \"error\": str(e)[:200]}
";
        let try_rec = first_try(code);
        assert!(try_rec.handler_returns_failure_verdict);
        assert!(
            !try_rec.continues_after_failure
                || !try_rec.returns_after_failure
                || try_rec.handler_returns_failure_verdict
        );
    }

    /// A bare `pass` handler with nothing after the try: nothing records a
    /// used value.
    #[test]
    fn bare_pass_with_nothing_after_records_nothing() {
        let code = "\
class Tracing:
    def track(self, decision):
        try:
            run_tree = get_run_tree()
            if run_tree:
                run_tree.metadata[\"result\"] = decision[\"decision\"]
        except Exception:
            pass
";
        let try_rec = first_try(code);
        assert!(try_rec.bare_pass_handler);
        assert!(!try_rec.protected_bindings_read_after);
        assert!(!try_rec.after_returns_result);
        assert!(!try_rec.after_returns_failure_verdict);
    }

    /// A bare `except:` with no type must not panic and names no control.
    #[test]
    fn bare_except_records_no_exception_names() {
        let try_rec = first_try(
            "def run(cmd):\n    try:\n        subprocess.run(cmd)\n    except:\n        pass\n",
        );
        assert_eq!(try_rec.exception_names, "");
    }

    /// A `try` as the last statement of its body records no after region.
    #[test]
    fn try_at_end_records_no_after_span() {
        let try_rec = first_try(
            "def run():\n    try:\n        work()\n    except Exception:\n        pass\n",
        );
        assert_eq!(try_rec.after_span_end, 0);
        assert_eq!(try_rec.after_call_names, "");
    }

    /// The recognized-run classifier: exact segments count, plain method
    /// segments do not.
    #[test]
    fn recognized_run_call_matches_only_full_paths() {
        // The caller lower-cases the written path (TryRec does).
        assert!(is_recognized_run_call("runner.run"));
        assert!(is_recognized_run_call("agents.runner.run"));
        assert!(is_recognized_run_call(
            "openai.openai.chat.completions.create"
        ));
        assert!(is_recognized_run_call("client.messages.create"));
        assert!(!is_recognized_run_call("task.runner")); // no run segment
        assert!(!is_recognized_run_call("handler.rewrite"));
        assert!(!is_recognized_run_call("run"));
        assert!(!is_recognized_run_call("config.runner"));
        // `task.run`: `run` alone is not a recognized run segment.
        assert!(!is_recognized_run_call("task.run"));
    }
}

#[cfg(test)]
mod spec_tests {
    use super::*;

    #[test]
    fn every_spec_type_maps_to_a_tag() {
        for entry in &spec::python().types {
            for ctor in &entry.ctor {
                assert_eq!(
                    ctor_tag(ctor).is_none(),
                    entry.ctor_only,
                    "ctor {ctor}: a type has a tag unless it is `ctor_only`"
                );
            }
        }
        assert_eq!(
            ctor_tag("anthropic.AsyncAnthropic"),
            Some(Tag::AnthropicClient)
        );
    }
}
