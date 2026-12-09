//! Tools written as classes or built from a function, shared by the
//! `LangChain` and `CrewAI` adapters.
//!
//! A subclass of the framework's `BaseTool` (directly, or through a base class
//! of the same file or of another scanned file) implements the tool in
//! `_run` / `_arun`; a `Tool(name=..., func=f)` or
//! `StructuredTool.from_function(func=f)` call implements it in `f`. Either
//! way the parameters are what the model supplies, exactly like a `@tool`
//! function: the implementing function is marked as a tool and one model
//! `Tool` is emitted.
//!
//! shortcut: `from_function(f)` with a positional function is not seen (call
//! facts keep keyword arguments only); a base class is matched across files
//! by its class name plus the last module segment of its import path.

use agentcanary_core::ir::{FunctionRef, Tool, ToolParam};
use agentcanary_core::model::{SourceId, Span};
use agentcanary_python::{Engine, Function};

use crate::recognize::{ClassRec, Context, FileContext, Role, SeenCall};

/// Methods of a `BaseTool` subclass that run with model-supplied arguments.
pub const RUN_METHODS: &[&str] = &["_run", "_arun"];

/// What a framework recognizes as tool classes and function wrappers.
#[derive(Debug)]
pub struct ToolShapes {
    /// Canonical paths of the `BaseTool` base classes.
    pub bases: &'static [&'static str],
    /// Methods of a subclass that run with model-supplied arguments.
    pub methods: &'static [&'static str],
    /// Canonical callee paths that wrap a function given as `func=`.
    pub wrappers: &'static [&'static str],
}

/// One tool implementation found in a file.
#[derive(Debug)]
pub struct ToolImpl {
    /// The tool's name: the class name, the `name=` literal or the function.
    pub name: String,
    /// Span the tool is reported at.
    pub span: Span,
    /// Definition span of the implementing function.
    pub def_span: Span,
    /// True when the tool declares an `args_schema`.
    pub schema_declared: bool,
}

/// True when `class` derives from one of `roots`, directly or through a
/// scanned base class.
fn derives(
    engine: &Engine,
    context: &Context,
    file: &FileContext,
    class: &ClassRec,
    roots: &[&str],
    depth: usize,
) -> bool {
    if depth > 8 {
        return false;
    }
    class.bases.iter().any(|base| {
        let Some(path) = base.effective_path() else {
            return false;
        };
        if roots.contains(&path) {
            return true;
        }
        let simple = path.rsplit('.').next().unwrap_or(path);
        let module = path.rsplit('.').nth(1).map(|m| m.trim_start_matches('.'));
        context.files.iter().any(|other| {
            let same = other.source == file.source;
            // An imported base needs its module segment to name the file.
            if !same && module.is_none_or(|m| file_stem(engine.source_path(other.source)) != m) {
                return false;
            }
            other.classes.iter().any(|candidate| {
                candidate.name == simple
                    && !(same && candidate.span == class.span)
                    && derives(engine, context, other, candidate, roots, depth + 1)
            })
        })
    })
}

/// The module name of a display path: the file stem, or the directory for
/// `__init__.py`.
fn file_stem(path: &str) -> &str {
    let mut parts = path.rsplit(['/', '\\']);
    let file = parts.next().unwrap_or(path);
    let stem = file.strip_suffix(".py").unwrap_or(file);
    if stem == "__init__" {
        parts.next().unwrap_or(stem)
    } else {
        stem
    }
}

/// The engine function defined at `def_span` in `source`.
fn function_at(engine: &Engine, source: SourceId, def_span: Span) -> Option<&Function> {
    engine
        .functions()
        .iter()
        .find(|function| function.source == source && function.span == def_span)
}

/// Every tool implementation of `file`: `BaseTool` subclasses' `_run` /
/// `_arun`, and functions wrapped by the framework's wrappers.
pub fn tool_impls(
    engine: &Engine,
    context: &Context,
    file: &FileContext,
    shapes: &ToolShapes,
) -> Vec<ToolImpl> {
    let mut out = Vec::new();
    for class in &file.classes {
        if !derives(engine, context, file, class, shapes.bases, 0) {
            continue;
        }
        let schema_declared = file.text_of(class.span).is_some_and(declares_args_schema);
        for function in engine.functions_in(file.source) {
            let owned = function.class_path.last() == Some(&class.name)
                && function.span.start >= class.span.start
                && function.span.end <= class.span.end;
            if owned && shapes.methods.contains(&function.name.as_str()) {
                out.push(ToolImpl {
                    name: class.name.clone(),
                    span: function.span,
                    def_span: function.span,
                    schema_declared,
                });
            }
        }
    }
    for call in file.calls.iter().filter(|c| c.role != Role::Decorator) {
        if !call
            .effective_path()
            .is_some_and(|path| shapes.wrappers.contains(&path))
        {
            continue;
        }
        let Some(target) = call.kwarg_text(file, "func") else {
            continue;
        };
        let Some(function) = engine
            .functions_in(file.source)
            .into_iter()
            .find(|f| f.name == target.trim() && f.class_path.is_empty() && !f.is_module())
        else {
            continue;
        };
        out.push(ToolImpl {
            name: literal_name(file, call).unwrap_or_else(|| function.name.clone()),
            span: call.span,
            def_span: function.span,
            schema_declared: call.kwarg_span("args_schema").is_some(),
        });
    }
    out
}

/// True when a class body assigns or annotates `args_schema`.
fn declares_args_schema(text: &str) -> bool {
    text.match_indices("args_schema").any(|(at, _)| {
        let rest = text[at + "args_schema".len()..].trim_start();
        rest.starts_with(':') || (rest.starts_with('=') && !rest.starts_with("=="))
    })
}

/// The `name=` keyword when it is a string literal.
fn literal_name(file: &FileContext, call: &SeenCall) -> Option<String> {
    let span = call.kwarg_span("name")?;
    file.literal_text(span).map(str::to_owned)
}

/// The model `Tool` of one implementation.
pub fn build_tool(
    engine: &Engine,
    file: &FileContext,
    framework: &str,
    tool: &ToolImpl,
) -> Option<Tool> {
    let function = function_at(engine, file.source, tool.def_span)?;
    // A method's first parameter is the receiver, not an argument.
    let skip = usize::from(!function.class_path.is_empty());
    let params = function
        .parameters
        .iter()
        .skip(skip)
        .map(|parameter| ToolParam {
            name: parameter.name.clone(),
            annotation: parameter.annotation.clone(),
            schema_constrained: tool.schema_declared || parameter.annotation.is_some(),
        })
        .collect();
    Some(Tool {
        span: tool.span,
        source: file.source,
        framework: framework.to_owned(),
        name: Some(tool.name.clone()),
        function: Some(FunctionRef {
            source: file.source,
            span: tool.def_span,
            name: function.name.clone(),
        }),
        params,
        approval: None,
        destructive: file
            .calls
            .iter()
            .filter(|call| call.function_span == Some(tool.def_span))
            .any(SeenCall::is_destructive),
    })
}
