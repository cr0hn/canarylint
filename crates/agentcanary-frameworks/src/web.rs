//! Adapter for the web frameworks that serve an agent application's own API.
//!
//! Documented route APIs: `FastAPI` `@app.get(path)` (and `post`, `put`,
//! `delete`, `patch`, `options`, `head`, `api_route`, `websocket`) on a
//! `FastAPI` or `APIRouter`; Starlette `@app.route(path)`; Flask
//! `@app.route(path)` and, from 2.0, `@app.get(path)` and friends on a `Flask`
//! or `Blueprint`; aiohttp `@routes.get(path)` on a `RouteTableDef`. The
//! framework fills the handler's parameters from the request (path, query,
//! body, the request object itself), so they carry `Origin::HttpInput`.
//! Flask's `request` proxy is a spec source (`spec/frameworks/web.yaml`).

use agentcanary_core::ir::{Fact, Model};
use agentcanary_core::model::Span;

use ruff_python_ast::visitor::{Visitor, walk_expr, walk_stmt};
use ruff_python_ast::{Expr, Stmt};
use ruff_text_size::Ranged;

use crate::recognize::{self, FileContext, Role, SeenCall};
use crate::{Adapter, AdapterInput, MarkMaps};

/// `FastAPI` route decorators (`FastAPI` and `APIRouter` share them).
const FASTAPI: &[&str] = &[
    "get",
    "post",
    "put",
    "delete",
    "patch",
    "options",
    "head",
    "api_route",
    "websocket",
];

/// Flask route decorators (`Flask` and `Blueprint` share them).
const FLASK: &[&str] = &["route", "get", "post", "put", "delete", "patch"];

/// Router types (canonical spec `types`) and their route decorator methods.
const ROUTES: &[(&str, &[&str])] = &[
    ("fastapi.FastAPI", FASTAPI),
    ("fastapi.APIRouter", FASTAPI),
    (
        "starlette.applications.Starlette",
        &["route", "websocket_route"],
    ),
    ("flask.Flask", FLASK),
    ("flask.Blueprint", FLASK),
    (
        "aiohttp.web.RouteTableDef",
        &[
            "route", "get", "post", "put", "delete", "patch", "head", "view",
        ],
    ),
];

/// True when `path` is a route decorator of a known router type.
fn is_route(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(owner, method)| {
        ROUTES
            .iter()
            .any(|(ty, methods)| *ty == owner && methods.contains(&method))
    })
}

/// Web framework route adapter.
#[derive(Debug)]
pub struct WebAdapter;

impl Adapter for WebAdapter {
    fn id(&self) -> &'static str {
        "web"
    }

    fn mark(
        &self,
        engine: &mut agentcanary_python::Engine,
        context: &recognize::Context,
        marks: &MarkMaps,
    ) {
        for file in &context.files {
            for call in file.calls_in_role(Role::Decorator) {
                if let Some(def_span) = call.function_span
                    && call.effective_path().is_some_and(is_route)
                {
                    marks.mark_http_handler(engine, file.source, def_span);
                }
            }
        }
    }

    fn run(&self, input: &AdapterInput, model: &mut Model) {
        let files = &input.context.files;
        // App-wide authentication (a middleware, a `before_request` hook, router-level
        // dependencies) can live in any file, so one such sign anywhere silences every route.
        if files
            .iter()
            .any(|f| f.calls.iter().any(|c| app_level_auth(f, c)))
        {
            return;
        }
        for file in files {
            let all_interfaces = file.calls.iter().any(|c| serves_all_interfaces(file, c));
            for route in file.calls_in_role(Role::Decorator) {
                let Some(def) = route.function_span else {
                    continue;
                };
                if !route.effective_path().is_some_and(is_route)
                    || route.kwarg_span("dependencies").is_some()
                    || !runs_agent(file, def, model)
                    || handler_may_authenticate(file, def)
                    || params_may_authenticate(file, def)
                {
                    continue;
                }
                let path = route
                    .args
                    .first()
                    .and_then(|s| file.literal_text(*s))
                    .unwrap_or("?");
                let host = if all_interfaces {
                    "; the server binds 0.0.0.0"
                } else {
                    ""
                };
                model.facts.push(Fact::FrameworkRisk {
                    span: def,
                    source: file.source,
                    framework: "web".to_owned(),
                    check: UNAUTHENTICATED_ROUTE.to_owned(),
                    detail: format!("route `{path}` has no authentication{host}"),
                });
            }
        }
    }
}

/// Check key of a route handler with no visible authentication (read by AGL609).
const UNAUTHENTICATED_ROUTE: &str = "web.unauthenticated-route";

/// Import roots of authentication libraries and framework security modules: any call
/// resolved into one of them in a handler makes authentication uncertain.
const AUTH_MODULES: &[&str] = &[
    "fastapi.security",
    "starlette.authentication",
    "starlette.middleware.authentication",
    "flask_login",
    "flask_httpauth",
    "flask_jwt_extended",
    "jwt",
    "authlib",
];

/// Middleware classes that never authenticate; any other added middleware may.
const NON_AUTH_MIDDLEWARE: &[&str] = &[
    "CORSMiddleware",
    "GZipMiddleware",
    "TrustedHostMiddleware",
    "HTTPSRedirectMiddleware",
    "SessionMiddleware",
];

const fn contains(outer: Span, inner: Span) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

fn path_of(call: &SeenCall) -> &str {
    call.effective_path().or(call.path.as_deref()).unwrap_or("")
}

/// True when the call may authenticate every request of an application.
fn app_level_auth(file: &FileContext, call: &SeenCall) -> bool {
    let path = path_of(call);
    match path.rsplit('.').next().unwrap_or(path) {
        // `@app.middleware("http")`, Flask `before_request`.
        "middleware" | "before_request" | "before_app_request" => true,
        "add_middleware" => !call
            .args
            .first()
            .and_then(|s| file.text_of(*s))
            .is_some_and(|m| NON_AUTH_MIDDLEWARE.contains(&m.rsplit('.').next().unwrap_or(m))),
        // Router- or app-level dependencies, aiohttp `Application(middlewares=...)`.
        "include_router" | "FastAPI" | "APIRouter" | "Application" => {
            call.kwarg_span("dependencies").is_some() || call.kwarg_span("middlewares").is_some()
        }
        _ => false,
    }
}

/// True when the handler (signature or body) holds anything that may authenticate: another
/// decorator, a `FastAPI` dependency, a header or cookie read, or an auth library call.
fn handler_may_authenticate(file: &FileContext, def: Span) -> bool {
    file.calls.iter().any(|call| {
        if call.role == Role::Decorator && call.function_span == Some(def) {
            return !call.effective_path().is_some_and(is_route);
        }
        if !contains(def, call.span) {
            return false;
        }
        let written = call.path.as_deref().unwrap_or("");
        path_of(call)
            .split('.')
            .chain(written.split('.'))
            .any(|part| {
                matches!(
                    part,
                    "Depends" | "Security" | "Header" | "Cookie" | "headers" | "cookies"
                )
            })
            || call.resolved.as_deref().is_some_and(|r| {
                AUTH_MODULES
                    .iter()
                    .any(|m| r == *m || r.strip_prefix(m).is_some_and(|rest| rest.starts_with('.')))
            })
    })
}

/// True when the handler makes a model call, or calls something on (or passes) a name bound to
/// an agent construction of the model (`agent.ainvoke(..)`, `Runner.run(agent, ..)`).
fn runs_agent(file: &FileContext, def: Span, model: &Model) -> bool {
    let is_agent = |name: &str, at: usize| {
        // The assigned value, tagged or not: `create_agent(...)` carries no constructor tag.
        let value = file
            .model
            .resolve(name, at)
            .and_then(|id| file.model.binding(id).value.as_ref().map(|v| v.span));
        value.is_some_and(|ctor| {
            model
                .agents
                .iter()
                .any(|a| a.source == file.source && a.span == ctor)
        })
    };
    model
        .model_invocations
        .iter()
        .any(|inv| inv.source == file.source && contains(def, inv.span))
        || file
            .calls
            .iter()
            .filter(|call| call.role != Role::Decorator && contains(def, call.span))
            .any(|call| {
                let at = call.span.start;
                call.path
                    .as_deref()
                    .and_then(|p| p.split('.').next())
                    .is_some_and(|root| is_agent(root, at))
                    || call
                        .args
                        .iter()
                        .filter_map(|s| file.text_of(*s))
                        .any(|arg| is_agent(arg.trim(), at))
            })
}

/// Collects whether a `FastAPI` parameter-level dependency (`Depends`, `Security`, `Header`,
/// `Cookie`, also inside `Annotated[...]`) or a header or cookie read sits in the function at `def`.
struct ParamAuth<'f> {
    file: &'f FileContext,
    def: Span,
    in_params: bool,
    in_body: bool,
    found: bool,
}

impl<'a> Visitor<'a> for ParamAuth<'_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if let Stmt::FunctionDef(function) = stmt {
            let range = function.range();
            if Span::new(range.start().into(), range.end().into()) == self.def {
                self.in_params = true;
                self.visit_parameters(&function.parameters);
                self.in_params = false;
                self.in_body = true;
                self.visit_body(&function.body);
                self.in_body = false;
                return;
            }
        }
        walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        // A header or cookie read in the body (`request.headers[...]`, `.cookies.get(...)`).
        if self.in_body
            && let Expr::Attribute(attribute) = expr
            && matches!(attribute.attr.as_str(), "headers" | "cookies")
        {
            self.found = true;
        }
        if self.in_params
            && let Expr::Call(call) = expr
            // Defaults and annotations resolve in the enclosing scope, at the `def`.
            && let Some(written) = recognize::dotted_path(&call.func)
            && let Some(path) = self.file.classify(&written, self.def.start)
            && path.starts_with("fastapi.")
            && matches!(
                path.rsplit('.').next(),
                Some("Depends" | "Security" | "Header" | "Cookie")
            )
        {
            self.found = true;
        }
        walk_expr(self, expr);
    }
}

fn params_may_authenticate(file: &FileContext, def: Span) -> bool {
    let mut visitor = ParamAuth {
        file,
        def,
        in_params: false,
        in_body: false,
        found: false,
    };
    visitor.visit_body(&file.module.ast().body);
    visitor.found
}

/// `uvicorn.run(app, host="0.0.0.0")`, `app.run(host="0.0.0.0")`, `web.run_app(.., host=...)`.
fn serves_all_interfaces(file: &FileContext, call: &SeenCall) -> bool {
    let path = path_of(call);
    matches!(path.rsplit('.').next(), Some("run" | "run_app"))
        && call
            .kwarg_span("host")
            .and_then(|s| file.literal_text(s))
            .is_some_and(|h| h == "0.0.0.0")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use agentcanary_core::ir::{Model, Origin, Sink};
    use agentcanary_python::Engine;

    use crate::run_all;

    fn analyze(code: &str) -> Model {
        let mut engine = Engine::new();
        engine.add_file("app.py", code);
        run_all(&mut engine, &[])
    }

    fn http_sinks(model: &Model) -> Vec<Sink> {
        model
            .flows
            .iter()
            .filter(|f| f.origin == Origin::HttpInput)
            .map(|f| f.sink)
            .collect()
    }

    #[test]
    fn fastapi_route_parameter_reaches_network() {
        let model = analyze(
            "import requests\nfrom fastapi import APIRouter\nrouter = APIRouter()\n\
             @router.post('/fetch')\ndef fetch(url: str):\n    return requests.get(url)\n",
        );
        assert_eq!(http_sinks(&model), vec![Sink::Network]);
    }

    #[test]
    fn fastapi_request_body_reaches_file_open() {
        let model = analyze(
            "from fastapi import FastAPI, Request\napp = FastAPI()\n\
             @app.post('/read')\nasync def read(request: Request):\n    \
             body = await request.json()\n    return open(body['path']).read()\n",
        );
        assert!(!http_sinks(&model).is_empty(), "{:?}", model.flows);
    }

    #[test]
    fn flask_request_args_reach_shell() {
        let model = analyze(
            "import os\nfrom flask import Flask, request\napp = Flask(__name__)\n\
             @app.route('/run')\ndef run():\n    os.system(request.args.get('cmd'))\n",
        );
        assert_eq!(http_sinks(&model), vec![Sink::Shell]);
    }

    #[test]
    fn numeric_route_parameter_and_plain_function_do_not_seed() {
        let model = analyze(
            "import os\nfrom fastapi import FastAPI\napp = FastAPI()\n\
             @app.get('/n')\ndef n(count: int):\n    os.system('ls ' + str(count))\n\
             def helper(cmd):\n    os.system(cmd)\n",
        );
        assert!(http_sinks(&model).is_empty(), "{:?}", model.flows);
    }
}
