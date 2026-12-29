//! One debug session on a thread of its own, so the editor never waits for
//! the debugger: it sends [`Order`]s and reads [`News`] on its next tick.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use serde_json::Value;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::connection::RequestError;
use super::evaluate::ApprovedExpression;
use super::message::Event;
use super::session::{FileBreakpoints, Session, SessionEvents, Started, Step};
use super::types::{Breakpoint, Evaluated, Launch, Scope, StackFrame, Variable};
use crate::lsp::WorkspaceTrust;
use crate::lsp::sync::Waker;

/// A step that takes longer than this is told as running. A shorter one goes
/// from a stop to the next, so the screen doesn't blink.
const QUIET_STEP: Duration = Duration::from_millis(150);

/// Most calls read of a stopped thread. A deep recursion has thousands.
const MAX_FRAMES: u32 = 200;

/// What the editor asks of a running session.
#[derive(Debug)]
pub enum Order {
    /// Lets the stopped thread go on.
    Step(Step),
    /// Stops the running program.
    Pause,
    /// Replaces all breakpoints of a file.
    SetBreakpoints(FileBreakpoints),
    /// Reads the variables of the call with this index in [`Stop::frames`].
    Frame(usize),
    /// Reads the parts of a group or of a variable.
    Variables(i64),
    /// Runs an expression the user approved.
    Evaluate(ApprovedExpression),
}

/// The variables of one call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameView {
    /// Its index in [`Stop::frames`].
    pub index: usize,
    /// Its groups of variables.
    pub scopes: Vec<Scope>,
    /// The variables of the first group, the local ones.
    pub locals: Vec<Variable>,
}

/// Where and why the program stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    /// The kind of stop, such as `breakpoint`, `step` or `exception`.
    pub reason: String,
    /// More about it, such as the name of a signal.
    pub description: Option<String>,
    /// The calls, innermost first.
    pub frames: Vec<StackFrame>,
    /// The innermost call with code of the project, or the innermost one.
    pub view: FrameView,
}

/// What happened in a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// The program runs.
    Running,
    /// The program stopped. References to variables of an earlier stop are
    /// no longer good.
    Stopped(Box<Stop>),
    /// The answer to [`Order::Frame`].
    Frame(FrameView),
    /// The answer to [`Order::Variables`].
    Variables {
        /// What was asked.
        reference: i64,
        /// The parts.
        variables: Vec<Variable>,
    },
    /// The answer to [`Order::Evaluate`].
    Evaluated(Result<Evaluated, String>),
    /// What the debugger made of the breakpoints of a file, in the order
    /// they were given.
    Placed {
        /// The file.
        path: PathBuf,
        /// One for each breakpoint.
        breakpoints: Vec<Breakpoint>,
    },
    /// Text of the program (`stdout`, `stderr`) or of the debugger.
    Output {
        /// Where it came from.
        category: String,
        /// The text, with its line breaks.
        text: String,
    },
    /// The debugger refused an order.
    Refused(String),
    /// The session is over, with the program's exit code if it ended by
    /// itself. Nothing comes after it.
    Ended(Option<i64>),
    /// The session did not start. Nothing comes after it.
    Failed(String),
}

/// What a session needs to start.
pub struct Start {
    /// The adapter's executable, an absolute path.
    pub adapter: PathBuf,
    /// The program.
    pub launch: Launch,
    /// The breakpoints of every file.
    pub breakpoints: Vec<FileBreakpoints>,
    /// Which folders may run.
    pub trust: Arc<dyn WorkspaceTrust>,
}

/// A session on its own thread. Dropping it ends the program.
#[derive(Debug)]
pub struct Debugger {
    orders: UnboundedSender<Order>,
    news: Receiver<News>,
    /// Closes with this handle, which ends the session.
    _open: oneshot::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Debugger {
    /// Starts a session. `wake` is called after each of the [`News`].
    ///
    /// # Errors
    /// When the system gives it no thread.
    pub fn spawn(start: Start, wake: Waker) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let (orders, orders_rx) = unbounded_channel();
        let (news_tx, news) = channel();
        let (open, closed) = oneshot::channel();
        let tell = Teller {
            news: news_tx,
            wake,
        };
        let thread = std::thread::Builder::new()
            .name("ruvi-debugger".to_owned())
            .spawn(move || runtime.block_on(run(start, orders_rx, closed, tell)))?;
        Ok(Self {
            orders,
            news,
            _open: open,
            thread: Some(thread),
        })
    }

    /// Sends an order. One sent after the end does nothing.
    pub fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }

    /// The next news, if there are any.
    #[must_use]
    pub fn try_news(&self) -> Option<News> {
        self.news.try_recv().ok()
    }

    /// Ends the program and waits until it is gone.
    pub fn stop(mut self) {
        let thread = self.thread.take();
        drop(self);
        if let Some(thread) = thread {
            let _ = thread.join();
        }
    }
}

/// Queues news for the editor and wakes it.
struct Teller {
    news: Sender<News>,
    wake: Waker,
}

impl Teller {
    fn tell(&self, news: News) {
        // The editor closed the session.
        let _ = self.news.send(news);
        (self.wake)();
    }
}

async fn run(
    start: Start,
    orders: UnboundedReceiver<Order>,
    mut closed: oneshot::Receiver<()>,
    tell: Teller,
) {
    let trust = start.trust;
    let session = Session::start(
        &start.adapter,
        &start.launch,
        &start.breakpoints,
        trust.as_ref(),
    );
    let started = tokio::select! {
        started = session => started,
        _ = &mut closed => return,
    };
    match started {
        Err(err) => tell.tell(News::Failed(err.to_string())),
        Ok(started) => {
            let files = start.breakpoints.into_iter().map(|file| file.path);
            for (path, breakpoints) in files.zip(started.breakpoints.iter().cloned()) {
                tell.tell(News::Placed { path, breakpoints });
            }
            serve(started, &start.launch.root, orders, closed, &tell).await;
        }
    }
}

/// Runs a session until it ends or the editor closes it.
async fn serve(
    started: Started,
    root: &Path,
    orders: UnboundedReceiver<Order>,
    closed: oneshot::Receiver<()>,
    tell: &Teller,
) {
    let mut code = None;
    let follow = Follow {
        session: &started.session,
        root,
        tell,
        thread: None,
        frames: Vec::new(),
        quiet_until: None,
    };
    // An expression can run for ever, so closing doesn't wait its turn.
    tokio::select! {
        () = follow.follow(started.events, orders, &mut code) => {}
        _ = closed => {}
    }
    started.session.stop().await;
    tell.tell(News::Ended(code));
}

struct Follow<'a> {
    session: &'a Session,
    root: &'a Path,
    tell: &'a Teller,
    /// The thread that stopped, or that runs since.
    thread: Option<i64>,
    frames: Vec<StackFrame>,
    /// When to tell that the program runs since a step.
    quiet_until: Option<Instant>,
}

impl Follow<'_> {
    async fn follow(
        mut self,
        mut events: SessionEvents,
        mut orders: UnboundedReceiver<Order>,
        code: &mut Option<i64>,
    ) {
        self.tell.tell(News::Running);
        for event in events.take_early() {
            // What the debugger says about itself while it starts.
            if event.name == "output" {
                log::debug!("codelldb: {}", event.body);
            } else if self.event(event, code).await.is_break() {
                return;
            }
        }
        loop {
            let quiet_until = self.quiet_until;
            let quiet = async {
                match quiet_until {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = quiet => {
                    self.quiet_until = None;
                    self.tell.tell(News::Running);
                }
                event = events.recv() => match event {
                    None => return,
                    Some(event) => if self.event(event, code).await.is_break() {
                        return;
                    }
                },
                order = orders.recv() => match order {
                    None => return,
                    Some(order) => if let Err(err) = self.order(order).await {
                        self.tell.tell(News::Refused(err.to_string()));
                    }
                }
            }
        }
    }

    async fn event(&mut self, event: Event, code: &mut Option<i64>) -> std::ops::ControlFlow<()> {
        let text = |name: &str| event.body.get(name).and_then(Value::as_str);
        match event.name.as_str() {
            "stopped" => {
                self.quiet_until = None;
                self.thread = event.body.get("threadId").and_then(Value::as_i64);
                let reason = text("reason").unwrap_or_default().to_owned();
                let description = text("description").or_else(|| text("text"));
                let description = description.map(str::to_owned);
                match self.stopped(reason, description).await {
                    Ok(stop) => self.tell.tell(News::Stopped(Box::new(stop))),
                    Err(err) => self.tell.tell(News::Refused(err.to_string())),
                }
            }
            "output" => self.tell.tell(News::Output {
                category: text("category").unwrap_or("console").to_owned(),
                text: text("output").unwrap_or_default().to_owned(),
            }),
            "exited" => *code = event.body.get("exitCode").and_then(Value::as_i64),
            "terminated" => return std::ops::ControlFlow::Break(()),
            _ => {}
        }
        std::ops::ControlFlow::Continue(())
    }

    async fn stopped(
        &mut self,
        reason: String,
        description: Option<String>,
    ) -> Result<Stop, RequestError> {
        let thread = self.thread().await?;
        self.frames = self.session.stack(thread, MAX_FRAMES).await?;
        let path = |frame: &StackFrame| frame.source.as_ref().and_then(|s| s.path.clone());
        let own = |frame: &StackFrame| path(frame).is_some_and(|path| path.starts_with(self.root));
        let index = self.frames.iter().position(own).unwrap_or(0);
        Ok(Stop {
            reason,
            description,
            view: self.view(index).await?,
            frames: self.frames.clone(),
        })
    }

    async fn view(&self, index: usize) -> Result<FrameView, RequestError> {
        let mut view = FrameView {
            index,
            scopes: Vec::new(),
            locals: Vec::new(),
        };
        if let Some(frame) = self.frames.get(index) {
            view.scopes = self.session.scopes(frame.id).await?;
        }
        if let Some(scope) = view.scopes.first() {
            view.locals = self.session.variables(scope.variables_reference).await?;
        }
        Ok(view)
    }

    /// The thread to act on: the one that stopped last, else the first.
    async fn thread(&self) -> Result<i64, RequestError> {
        if let Some(thread) = self.thread {
            return Ok(thread);
        }
        let threads = self.session.threads().await?;
        Ok(threads.first().map_or(0, |thread| thread.id))
    }

    async fn order(&mut self, order: Order) -> Result<(), RequestError> {
        match order {
            Order::Step(step) => {
                self.session.step(self.thread().await?, step).await?;
                self.quiet_until = Some(Instant::now() + QUIET_STEP);
            }
            Order::Pause => self.session.pause(self.thread().await?).await?,
            Order::SetBreakpoints(file) => {
                let placed = self.session.set_breakpoints(&file.path, &file.breakpoints);
                let breakpoints = placed.await?;
                let path = file.path;
                self.tell.tell(News::Placed { path, breakpoints });
            }
            Order::Frame(index) => {
                let view = self.view(index).await?;
                self.tell.tell(News::Frame(view));
            }
            Order::Variables(reference) => {
                let variables = self.session.variables(reference).await?;
                self.tell.tell(News::Variables {
                    reference,
                    variables,
                });
            }
            Order::Evaluate(expression) => {
                let answer = self.session.evaluate(expression).await;
                let answer = answer.map_err(|err| err.to_string());
                self.tell.tell(News::Evaluated(answer));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "worker_tests.rs"]
mod tests;
