//! [`Session`] against a scripted adapter.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::connection::RequestError;
use super::evaluate::ExpressionQuestion;
use super::session::{FileBreakpoints, Session, SessionEvents, StartError, Started, Step};
use super::test_adapter::{Adapter, PATIENCE, failure, pipes, success};
use super::types::{Launch, SourceBreakpoint};
use crate::lsp::WorkspaceTrust;

fn launch() -> Launch {
    Launch {
        root: "/project".into(),
        program: "/build/app".into(),
        args: vec!["--fast".into()],
        env: BTreeMap::from([("RUST_LOG".into(), "debug".into())]),
        cwd: "/project/data".into(),
    }
}

fn breakpoints() -> Vec<FileBreakpoints> {
    vec![FileBreakpoints {
        path: "/project/src/main.rs".into(),
        breakpoints: vec![
            SourceBreakpoint {
                line: 3,
                condition: Some("i > 2".into()),
                hit_condition: Some("% 5".into()),
                log_message: None,
            },
            SourceBreakpoint {
                line: 9,
                log_message: Some("t={t}".into()),
                ..SourceBreakpoint::default()
            },
        ],
    }]
}

/// A session after its start, without breakpoints.
async fn started() -> (Session, SessionEvents, Adapter) {
    let (reader, writer, mut adapter) = pipes();
    let script = async {
        adapter.answer("initialize", json!({})).await;
        let launch = adapter.receive().await["seq"].as_i64().unwrap();
        adapter.event("initialized", Value::Null).await;
        adapter.answer("configurationDone", Value::Null).await;
        adapter.send(success(launch, &Value::Null)).await;
    };
    let launch = launch();
    let (result, ()) = tokio::join!(Session::handshake(reader, writer, &launch, &[]), script);
    let Started {
        session, events, ..
    } = result.unwrap();
    (session, events, adapter)
}

#[tokio::test]
async fn asks_to_stop_on_panics_when_the_adapter_can() {
    let (reader, writer, mut adapter) = pipes();
    let script = async {
        adapter.answer("initialize", json!({})).await;
        let launch = adapter.receive().await["seq"].as_i64().unwrap();
        let filters = json!([{"filter": "rust_panic", "label": "Rust: on panic"}]);
        let body = json!({"capabilities": {"exceptionBreakpointFilters": filters}});
        adapter.event("capabilities", body).await;
        adapter.event("initialized", Value::Null).await;
        let asked = adapter.answer("setExceptionBreakpoints", json!({})).await;
        assert_eq!(asked, json!({"filters": ["rust_panic"]}));
        adapter.answer("configurationDone", Value::Null).await;
        adapter.send(success(launch, &Value::Null)).await;
    };
    let launch = launch();
    let (result, ()) = tokio::join!(Session::handshake(reader, writer, &launch, &[]), script);
    assert!(result.is_ok());
}

#[tokio::test]
async fn breakpoints_are_set_before_the_program_runs() {
    let (reader, writer, mut adapter) = pipes();
    let script = async {
        adapter.answer("initialize", json!({})).await;
        let request = adapter.receive().await;
        assert_eq!(request["command"], "launch");
        assert_eq!(
            request["arguments"],
            json!({
                "program": "/build/app", "args": ["--fast"], "env": {"RUST_LOG": "debug"},
                "cwd": "/project/data", "relativePathBase": "/project", "terminal": "console",
                "sourceLanguages": ["rust"]
            })
        );
        adapter.event("output", json!({"output": "early"})).await;
        adapter.event("initialized", Value::Null).await;
        let set = adapter
            .answer(
                "setBreakpoints",
                json!({"breakpoints": [{"id": 1, "verified": true, "line": 4}, {"verified": false}]}),
            )
            .await;
        assert_eq!(
            set,
            json!({
                "source": {"path": "/project/src/main.rs"},
                "breakpoints": [
                    {"line": 3, "condition": "i > 2", "hitCondition": "% 5"},
                    {"line": 9, "logMessage": "t={t}"}
                ]
            })
        );
        adapter.answer("configurationDone", Value::Null).await;
        adapter.event("stopped", json!({"threadId": 1})).await;
        adapter
            .send(success(request["seq"].as_i64().unwrap(), &Value::Null))
            .await;
    };
    let (launch, files) = (launch(), breakpoints());
    let (result, ()) = tokio::join!(Session::handshake(reader, writer, &launch, &files), script);
    let Started {
        session: _session,
        mut events,
        breakpoints,
    } = result.unwrap();
    // The adapter moved the first one from line 3.
    assert_eq!(breakpoints.len(), 1);
    assert_eq!(breakpoints[0][0].line, Some(4));
    assert!(!breakpoints[0][1].verified);
    // Nothing that came during the start is lost.
    assert_eq!(events.recv().await.unwrap().name, "output");
    assert_eq!(events.recv().await.unwrap().name, "stopped");
}

#[tokio::test]
async fn a_launch_that_fails_says_why() {
    let (reader, writer, mut adapter) = pipes();
    let script = async {
        adapter.answer("initialize", json!({})).await;
        let launch = adapter.receive().await["seq"].as_i64().unwrap();
        adapter.send(failure(launch, "no such program")).await;
    };
    let launch = launch();
    let start = tokio::time::timeout(PATIENCE, Session::handshake(reader, writer, &launch, &[]));
    let (result, ()) = tokio::join!(start, script);
    let err = result.expect("must not hang").unwrap_err();
    assert_eq!(err.to_string(), "no such program");
}

#[tokio::test]
async fn an_adapter_that_dies_during_the_start_ends_it() {
    let (reader, writer, mut adapter) = pipes();
    let script = async move {
        adapter.answer("initialize", json!({})).await;
        adapter.receive().await;
    };
    let launch = launch();
    let start = tokio::time::timeout(PATIENCE, Session::handshake(reader, writer, &launch, &[]));
    let (result, ()) = tokio::join!(start, script);
    assert!(matches!(
        result.expect("must not hang"),
        Err(StartError::Request(RequestError::Closed))
    ));
}

#[tokio::test]
async fn each_step_is_its_own_request() {
    let (session, _events, mut adapter) = started().await;
    for (step, command) in [
        (Step::Continue, "continue"),
        (Step::Over, "next"),
        (Step::Into, "stepIn"),
        (Step::Out, "stepOut"),
    ] {
        let (result, arguments) =
            tokio::join!(session.step(7, step), adapter.answer(command, json!({})));
        assert_eq!(result, Ok(()));
        assert_eq!(arguments, json!({"threadId": 7}));
    }
}

#[tokio::test]
async fn reads_the_stack_and_the_variables() {
    let (session, _events, mut adapter) = started().await;
    let (frames, _) = tokio::join!(
        session.stack(7, 20),
        adapter.answer(
            "stackTrace",
            json!({"stackFrames": [
                {"id": 1, "name": "add", "line": 3, "column": 5,
                 "source": {"name": "main.rs", "path": "/project/src/main.rs"}},
                {"id": 2, "name": "start", "line": 0, "column": 0}
            ]})
        )
    );
    let frames = frames.unwrap();
    let source = frames[0].source.as_ref().unwrap();
    assert_eq!(
        source.path.as_deref(),
        Some(Path::new("/project/src/main.rs"))
    );
    assert_eq!(frames[1].source, None);

    let (scopes, _) = tokio::join!(
        session.scopes(1),
        adapter.answer(
            "scopes",
            json!({"scopes": [{"name": "Local", "variablesReference": 4, "expensive": false}]})
        )
    );
    let (variables, arguments) = tokio::join!(
        session.variables(scopes.unwrap()[0].variables_reference),
        adapter.answer(
            "variables",
            json!({"variables": [{"name": "a", "value": "1", "type": "int"}]})
        )
    );
    assert_eq!(arguments, json!({"variablesReference": 4}));
    let variables = variables.unwrap();
    assert_eq!(
        (variables[0].value.as_str(), variables[0].kind.as_deref()),
        ("1", Some("int"))
    );
}

#[tokio::test]
async fn an_answer_of_the_wrong_shape_is_an_error() {
    let (session, _events, mut adapter) = started().await;
    let (threads, _) = tokio::join!(
        session.threads(),
        adapter.answer("threads", json!({"threads": 3}))
    );
    assert!(matches!(threads, Err(RequestError::Decode(_))));
}

#[tokio::test]
async fn an_approved_expression_runs_exactly_as_shown() {
    let (session, _events, mut adapter) = started().await;
    let question = ExpressionQuestion::new("a + b", 1);
    assert_eq!(question.text(), "a + b");
    let (result, arguments) = tokio::join!(
        session.evaluate(question.approve()),
        adapter.answer("evaluate", json!({"result": "3"}))
    );
    assert_eq!(result.unwrap().result, "3");
    assert_eq!(
        arguments,
        json!({"expression": "a + b", "frameId": 1, "context": "watch"})
    );
}

#[tokio::test]
async fn stopping_ends_the_program() {
    let (session, _events, mut adapter) = started().await;
    let ((), arguments) = tokio::join!(session.stop(), adapter.answer("disconnect", Value::Null));
    assert_eq!(arguments, json!({"terminateDebuggee": true}));
}

/// Trusts `/project`; plugins write in `/plugins`.
struct Trust;

impl WorkspaceTrust for Trust {
    fn is_trusted(&self, root: &Path) -> bool {
        root.starts_with("/project")
    }

    fn is_off_limits(&self, path: &Path) -> bool {
        path.starts_with("/plugins")
    }
}

/// The error of a start whose adapter does not exist.
async fn start_error(launch: &Launch) -> StartError {
    Session::start(Path::new("/missing/codelldb"), launch, &[], &Trust)
        .await
        .map(drop)
        .unwrap_err()
}

#[tokio::test]
async fn nothing_starts_without_trust() {
    // Trusted: it gets as far as starting the adapter.
    assert!(matches!(
        start_error(&launch()).await,
        StartError::Spawn { .. }
    ));

    let untrusted = Launch {
        root: "/elsewhere".into(),
        ..launch()
    };
    assert!(matches!(
        start_error(&untrusted).await,
        StartError::Untrusted(root) if root == Path::new("/elsewhere")
    ));

    let theirs = PathBuf::from("/plugins/agent/app");
    for off_limits in [
        Launch {
            root: theirs.clone(),
            ..launch()
        },
        Launch {
            program: theirs.clone(),
            ..launch()
        },
        Launch {
            cwd: theirs.clone(),
            ..launch()
        },
    ] {
        assert!(matches!(
            start_error(&off_limits).await,
            StartError::OffLimits(path) if path == theirs
        ));
    }
}
