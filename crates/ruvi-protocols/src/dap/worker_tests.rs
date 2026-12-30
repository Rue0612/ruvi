//! A session's thread against a scripted adapter.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;

use super::super::evaluate::ExpressionQuestion;
use super::super::session::{Session, Step};
use super::super::test_adapter::{Adapter, failure, pipes, success};
use super::super::types::Launch;
use super::{News, Order, Teller, serve};

const ROOT: &str = "/project";

struct Script {
    adapter: Adapter,
    orders: UnboundedSender<Order>,
    news: Receiver<News>,
}

impl Script {
    async fn next(&self) -> News {
        for _ in 0..500 {
            if let Ok(news) = self.news.try_recv() {
                return news;
            }
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        panic!("no news");
    }

    /// The answers a stop at `main.rs:3`, called from the library, needs.
    async fn stop(&mut self) -> News {
        let body = json!({"reason": "breakpoint", "threadId": 7});
        self.adapter.event("stopped", body).await;
        let stack = json!({"stackFrames": [
            {"id": 1, "name": "sleep", "line": 9, "column": 1},
            {"id": 2, "name": "add", "line": 3, "column": 1,
             "source": {"path": "/project/src/main.rs"}},
        ]});
        assert_eq!(
            self.adapter.answer("stackTrace", stack).await["threadId"],
            7
        );
        self.view(2).await;
        self.next().await
    }

    async fn view(&mut self, frame: i64) {
        let scopes = json!({"scopes": [{"name": "Local", "variablesReference": 10}]});
        let asked = self.adapter.answer("scopes", scopes).await;
        assert_eq!(asked["frameId"], frame);
        let variables = json!({"variables": [{"name": "a", "value": "3"}]});
        let asked = self.adapter.answer("variables", variables).await;
        assert_eq!(asked["variablesReference"], 10);
    }
}

/// Runs `test` against a session that just started, then closes the session.
/// Returns its last news.
async fn with_session(test: impl AsyncFnOnce(&mut Script)) -> News {
    let (reader, writer, mut adapter) = pipes();
    let launch = Launch {
        root: ROOT.into(),
        program: "/build/app".into(),
        args: Vec::new(),
        env: BTreeMap::new(),
        cwd: ROOT.into(),
    };
    let greet = async {
        adapter.answer("initialize", json!({})).await;
        let launch = adapter.receive().await["seq"].as_i64().unwrap();
        adapter.event("initialized", Value::Null).await;
        adapter.answer("configurationDone", Value::Null).await;
        adapter.send(success(launch, &Value::Null)).await;
    };
    let (started, ()) = tokio::join!(Session::handshake(reader, writer, &launch, &[]), greet);
    let (orders, orders_rx) = unbounded_channel();
    let (news_tx, news) = channel();
    let (open, closed) = oneshot::channel();
    let tell = Teller {
        news: news_tx,
        wake: Arc::new(|| {}),
    };
    let mut script = Script {
        adapter,
        orders,
        news,
    };
    let session = serve(started.unwrap(), Path::new(ROOT), orders_rx, closed, &tell);
    let user = async {
        assert_eq!(script.next().await, News::Running);
        test(&mut script).await;
        drop(open);
        let end = script.adapter.answer("disconnect", Value::Null).await;
        assert_eq!(end["terminateDebuggee"], true);
    };
    tokio::join!(session, user);
    script.news.try_iter().last().unwrap()
}

#[tokio::test]
async fn a_stop_shows_the_innermost_call_of_the_project() {
    with_session(async |script| {
        let News::Stopped(stop) = script.stop().await else {
            panic!("no stop");
        };
        assert_eq!(stop.reason, "breakpoint");
        assert_eq!(stop.frames.len(), 2);
        assert_eq!(stop.view.index, 1);
        assert_eq!(stop.view.locals[0].value, "3");

        script.orders.send(Order::Frame(0)).unwrap();
        script.view(1).await;
        let News::Frame(view) = script.next().await else {
            panic!("no call");
        };
        assert_eq!(view.index, 0);
    })
    .await;
}

#[tokio::test]
async fn a_step_moves_the_thread_that_stopped() {
    with_session(async |script| {
        script.stop().await;
        script.orders.send(Order::Step(Step::Over)).unwrap();
        assert_eq!(
            script.adapter.answer("next", json!({})).await["threadId"],
            7
        );
        assert_eq!(script.next().await, News::Running);
    })
    .await;
}

#[tokio::test]
async fn a_refused_order_leaves_the_session_open() {
    with_session(async |script| {
        script.stop().await;
        script.orders.send(Order::Variables(99)).unwrap();
        let request = script.adapter.receive().await["seq"].as_i64().unwrap();
        script.adapter.send(failure(request, "gone")).await;
        let News::Refused(why) = script.next().await else {
            panic!("not refused");
        };
        assert!(why.contains("gone"), "{why}");
        script.orders.send(Order::Pause).unwrap();
        script.adapter.answer("pause", json!({})).await;
    })
    .await;
}

#[tokio::test]
async fn output_and_the_answer_of_an_expression_arrive() {
    with_session(async |script| {
        let body = json!({"category": "stdout", "output": "total 3\n"});
        script.adapter.event("output", body).await;
        let output = News::Output {
            category: "stdout".to_owned(),
            text: "total 3\n".to_owned(),
        };
        assert_eq!(script.next().await, output);
        let yes = ExpressionQuestion::new("a + b", 2).approve();
        script.orders.send(Order::Evaluate(yes)).unwrap();
        let answer = json!({"result": "6"});
        let asked = script.adapter.answer("evaluate", answer).await;
        assert_eq!(asked["expression"], "a + b");
        let News::Evaluated(Ok(answer)) = script.next().await else {
            panic!("no answer");
        };
        assert_eq!(answer.result, "6");
    })
    .await;
}

#[tokio::test]
async fn a_program_that_ends_gives_its_exit_code() {
    let last = with_session(async |script| {
        script.adapter.event("exited", json!({"exitCode": 3})).await;
        script.adapter.event("terminated", Value::Null).await;
    });
    assert_eq!(last.await, News::Ended(Some(3)));
}

#[tokio::test]
async fn closing_does_not_wait_for_an_expression_that_never_ends() {
    let last = with_session(async |script| {
        let yes = ExpressionQuestion::new("loop {}", 2).approve();
        script.orders.send(Order::Evaluate(yes)).unwrap();
        assert_eq!(script.adapter.receive().await["command"], "evaluate");
    });
    assert_eq!(last.await, News::Ended(None));
}
