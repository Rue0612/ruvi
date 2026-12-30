//! One debug run, from the question of what to run to the program's end.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_core::debug_view::OutputKind;
use ruvi_core::editor::EditorState;
use ruvi_core::packages::debuggers;
use ruvi_protocols::dap::types::Launch;
use ruvi_protocols::dap::worker::{Debugger, News, Order, Start};
use ruvi_protocols::dap::{ExpressionQuestion, FileBreakpoints, Step};
use ruvi_protocols::lsp::WorkspaceTrust;
use ruvi_protocols::lsp::sync::Waker;

use super::breakpoints::{SentBreakpoints, by_file};
use super::cargo::{Job, JobNews, Project, Target, package_dir};
use super::changes::Seen;
use super::choose::Chooser;
use super::output::Output;
use super::panel::Panel;
use super::stopped::Stopped;
use super::test_at::TestAt;
use super::view::StopCache;
use crate::config::XdgPaths;
use crate::debuggers::debuggers_dir;
use crate::lsp::trust::{ServerGate, real_path};
use crate::plugin::HostRequest;

const CODELLDB: &str = "codelldb";
const NOT_INSTALLED: &str =
    "The debugger is not installed: run `ruvi --install-debugger codelldb` in a terminal";
const NOT_TRUSTED: &str =
    "Debugging runs the project's code, so only in a folder you trust: run :trust, then try again";
const OFF_LIMITS: &str =
    "No debugging here: plugins and agents write this folder without your review";
const NO_CARGO_PROJECT: &str = "No Cargo.toml here or in a folder above";
const NOTHING_TO_RUN: &str = "This project has no program, test or example to run";
pub(super) const NOT_STOPPED: &str = "The program is not stopped";
const NOT_RUNNING: &str = "Nothing is being debugged";
/// Most news read at once, so a program that prints without end leaves time
/// for the keys.
const NEWS_AT_ONCE: usize = 2000;

/// What a run needs from the rest of Ruvi.
#[derive(Clone)]
pub(crate) struct Hooks {
    pub(crate) paths: Option<XdgPaths>,
    pub(crate) wake: Waker,
}

pub(super) enum Phase {
    /// Nothing runs.
    Off,
    /// Cargo lists what can run.
    Looking(Job),
    /// Cargo builds the target.
    Building(Job),
    /// The program runs or is stopped.
    On(Debugger),
    #[cfg(test)]
    Mock(std::sync::mpsc::Sender<Order>),
}

/// The current run, or the last one.
pub(crate) struct Run {
    hooks: Hooks,
    pub(super) phase: Phase,
    /// The project's folder and what ran last in it, for the next time.
    pub(super) last: Option<(PathBuf, Target)>,
    /// The workspace's folder of the open question.
    pub(super) chooser: Option<(PathBuf, Chooser)>,
    pub(super) stopped: Option<Stopped>,
    /// The values at the last stop.
    seen: Seen,
    /// Parts of variables already asked for.
    asked: BTreeSet<i64>,
    /// The breakpoints the debugger has.
    pub(super) sent: SentBreakpoints,
    pub(super) synced_breakpoints: Option<(u64, u64)>,
    /// The line to run to, which is a breakpoint until the next stop.
    pub(super) until: Option<(PathBuf, u32)>,
    pub(super) until_revision: u64,
    pub(super) output: Output,
    pub(super) panel: Panel,
    /// Whether the panel shows (`None` before the first run).
    pub(super) shown: Option<bool>,
    pub(super) status: String,
    pub(super) revision: u64,
    pub(super) stop_revision: u64,
    pub(super) stop_cache: StopCache,
    /// The expression that waits for the user's yes.
    pub(super) question: Option<ExpressionQuestion>,
    /// For the command line.
    pub(super) message: Option<String>,
    pub(super) requests: Vec<HostRequest>,
}

/// The files under `root` with changes that are not saved.
fn unsaved(root: &Path, editor: &EditorState) -> Vec<String> {
    let buffers = editor.buffer_ids().filter_map(|id| editor.buffer(id));
    let changed = buffers.filter(|buffer| buffer.is_dirty());
    let paths = changed.filter_map(|buffer| Some(real_path(buffer.path()?)));
    let name = |path: PathBuf| Some(path.strip_prefix(root).ok()?.display().to_string());
    paths.filter_map(name).collect()
}

impl Run {
    pub(super) fn new(hooks: Hooks) -> Self {
        Self {
            hooks,
            phase: Phase::Off,
            last: None,
            chooser: None,
            stopped: None,
            seen: Seen::default(),
            asked: BTreeSet::new(),
            sent: BTreeMap::new(),
            synced_breakpoints: None,
            until: None,
            until_revision: 0,
            output: Output::default(),
            panel: Panel::default(),
            shown: None,
            status: String::new(),
            revision: 0,
            stop_revision: 0,
            stop_cache: StopCache::default(),
            question: None,
            message: None,
            requests: Vec::new(),
        }
    }

    /// Whether a program is being debugged or built.
    pub(super) const fn is_on(&self) -> bool {
        !matches!(self.phase, Phase::Off)
    }

    pub(super) fn say(&mut self, message: impl Into<String>) {
        self.message = Some(message.into());
    }

    /// Which folders may run, if the project at `root` may.
    fn trust(&self, root: &Path) -> Result<Arc<ServerGate>, &'static str> {
        let paths = self.hooks.paths.as_ref().ok_or(NOT_TRUSTED)?;
        let gate = ServerGate::read(paths);
        if gate.is_off_limits(root) {
            Err(OFF_LIMITS)
        } else if gate.is_trusted(root) {
            Ok(Arc::new(gate))
        } else {
            Err(NOT_TRUSTED)
        }
    }

    fn adapter(&self) -> Option<PathBuf> {
        let dir = debuggers_dir(self.hooks.paths.as_ref()?);
        let catalog = debuggers::catalog();
        let spec = catalog.iter().find(|spec| spec.name == CODELLDB)?;
        debuggers::program(&dir, spec)
    }

    /// Goes on when the program is stopped, else runs the last target again,
    /// or asks for one.
    pub(super) fn go(&mut self, editor: &EditorState) {
        if self.stopped.is_some() {
            self.step(Step::Continue);
        } else if self.is_on() {
            self.say(format!("{}: wait, or stop it first", self.status));
        } else if let Some((root, target)) = self.last.clone() {
            self.build(&root, target, editor);
        } else {
            self.ask(editor);
        }
    }

    /// Asks what to run in the project of the open file.
    pub(super) fn ask(&mut self, editor: &EditorState) {
        if self.is_on() {
            return self.say(format!("{}: stop it first", self.status));
        }
        let file = editor.active_buffer().path().map(|path| real_path(path));
        let test = file.clone().and_then(|file| {
            let code = editor.active_buffer().rope().to_string();
            TestAt::find(file, &code, editor.cursor_row_byte_col().0.0)
        });
        let near = file.clone().or_else(|| std::env::current_dir().ok());
        let Some(dir) = near.as_deref().and_then(package_dir) else {
            return self.say(NO_CARGO_PROJECT);
        };
        let looking = self
            .trust(dir)
            .map_err(str::to_owned)
            .and_then(|_| Job::look(dir, file.clone(), test, Arc::clone(&self.hooks.wake)));
        match looking {
            Ok(job) => {
                "Asking Cargo what can run".clone_into(&mut self.status);
                self.phase = Phase::Looking(job);
                self.bump_revision();
            }
            Err(why) => self.say(why),
        }
    }

    /// Opens the window with the targets of `project`.
    fn found(&mut self, project: Project) {
        if project.targets.is_empty() {
            return self.say(NOTHING_TO_RUN);
        }
        self.chooser = Some((project.root, Chooser::new(project.targets)));
    }

    /// Builds `target` of the project at `root`, to run it next.
    pub(super) fn build(&mut self, root: &Path, target: Target, editor: &EditorState) {
        self.output.clear();
        if self.stopped.take().is_some() {
            self.bump_stop_revision();
        }
        self.set_until(None);
        self.seen = Seen::default();
        // The answer is read again before each run: `:trust` can change it.
        if let Err(why) = self.trust(root) {
            return self.say(why);
        }
        if self.adapter().is_none() {
            return self.say(NOT_INSTALLED);
        }
        for file in unsaved(root, editor) {
            let text =
                format!("{file} has changes that are not saved: Cargo builds the saved file");
            self.output.line(OutputKind::Error, &text);
        }
        match Job::build(root, &target, Arc::clone(&self.hooks.wake)) {
            Ok(job) => {
                self.status = format!("Building {}", target.name);
                self.last = Some((root.to_owned(), target));
                self.shown = Some(true);
                self.phase = Phase::Building(job);
                self.bump_revision();
            }
            Err(why) => self.say(why),
        }
    }

    /// Starts the built `program` under the debugger.
    fn launch(&mut self, program: PathBuf, editor: &EditorState) {
        let Some((root, target)) = &self.last else {
            return;
        };
        let started = self.trust(root).map_err(str::to_owned).and_then(|trust| {
            let adapter = self.adapter().ok_or(NOT_INSTALLED)?;
            let sent = by_file(&editor.breakpoints());
            let files = sent.iter().map(|(path, points)| FileBreakpoints {
                path: path.clone(),
                breakpoints: points.clone(),
            });
            let start = Start {
                adapter,
                launch: Launch {
                    root: root.clone(),
                    program,
                    args: target.arguments(),
                    env: BTreeMap::new(),
                    cwd: target.working_dir(root),
                },
                breakpoints: files.collect(),
                trust,
            };
            let wake = Arc::clone(&self.hooks.wake);
            let debugger = Debugger::spawn(start, wake).map_err(|err| err.to_string())?;
            Ok((debugger, sent))
        });
        match started {
            Ok((debugger, sent)) => {
                self.status = format!("Starting {}", target.name);
                self.sent = sent;
                self.synced_breakpoints =
                    Some((editor.breakpoints_revision(), self.until_revision));
                self.phase = Phase::On(debugger);
                self.bump_revision();
            }
            Err(why) => self.say(why),
        }
    }

    pub(super) fn order(&self, order: Order) {
        match &self.phase {
            Phase::On(debugger) => debugger.order(order),
            #[cfg(test)]
            Phase::Mock(tx) => {
                let _ = tx.send(order);
            }
            _ => {}
        }
    }

    pub(super) fn step(&mut self, step: Step) {
        if self.stopped.is_some() {
            self.output.go_on();
            self.order(Order::Step(step));
        } else {
            self.say(NOT_STOPPED);
        }
    }

    /// Ends the program and runs it again.
    pub(super) fn restart(&mut self, editor: &EditorState) {
        self.set_off();
        if self.stopped.take().is_some() {
            self.bump_stop_revision();
        }
        self.go(editor);
    }

    pub(super) fn pause(&mut self) {
        match &self.phase {
            Phase::On(debugger) if self.stopped.is_none() => debugger.order(Order::Pause),
            Phase::On(_) => self.say("The program is already stopped"),
            _ => self.say(NOT_RUNNING),
        }
    }

    /// Ends the program, or the build.
    pub(super) fn stop(&mut self) {
        if !self.is_on() {
            return self.say(NOT_RUNNING);
        }
        self.set_off();
        if self.stopped.take().is_some() {
            self.bump_stop_revision();
        }
        self.set_until(None);
        self.question = None;
        "Ended by you".clone_into(&mut self.status);
    }

    /// Reads what happened since the last time.
    pub(super) fn read(&mut self, editor: &EditorState) {
        self.read_job(editor);
        self.read_debugger();
        self.send_breakpoints(editor);
    }

    /// The project's folder.
    pub(super) fn root(&self) -> Option<&Path> {
        self.last.as_ref().map(|(root, _)| root.as_path())
    }

    /// Asks for the parts of the variables in `references`, once each.
    pub(super) fn read_parts(&mut self, references: Vec<i64>) {
        for reference in references {
            if self.asked.insert(reference) {
                self.order(Order::Variables(reference));
            }
        }
    }

    fn read_job(&mut self, editor: &EditorState) {
        while let Phase::Looking(job) | Phase::Building(job) = &self.phase {
            let Some(news) = job.try_news() else {
                return;
            };
            if let JobNews::Line(line) = news {
                self.output.line(OutputKind::Build, &line);
                continue;
            }
            self.set_off();
            match news {
                JobNews::Found(project) => self.found(project),
                JobNews::Built(program) => self.launch(program, editor),
                JobNews::Failed(why) => {
                    self.output.line(OutputKind::Error, &why);
                    self.shown = Some(true);
                    self.status = why;
                    self.bump_revision();
                }
                JobNews::Line(_) => {}
            }
        }
    }

    fn read_debugger(&mut self) {
        for _ in 0..NEWS_AT_ONCE {
            let Phase::On(debugger) = &self.phase else {
                return;
            };
            let Some(news) = debugger.try_news() else {
                return;
            };
            self.hear(news);
        }
        // There can be more.
        (self.hooks.wake)();
    }

    pub(super) fn hear(&mut self, news: News) {
        let name = self
            .last
            .as_ref()
            .map_or_else(String::new, |(_, target)| target.name.clone());
        if matches!(
            news,
            News::Running | News::Stopped(_) | News::Ended(_) | News::Failed(_)
        ) {
            // It was about a call that is over.
            self.question = None;
        }
        if matches!(news, News::Stopped(_) | News::Ended(_) | News::Failed(_)) {
            self.set_until(None);
        }
        match news {
            News::Running => {
                self.status = format!("Running {name}");
                self.leave_stop();
                self.bump_revision();
            }
            News::Stopped(stop) => {
                self.asked.clear();
                self.leave_stop();
                self.stopped = Some(Stopped::new(*stop, std::mem::take(&mut self.seen)));
                self.bump_stop_revision();
                self.status = self.stop_status();
                self.go_to_frame();
            }
            News::Frame(view) => {
                if let Some(stopped) = &mut self.stopped {
                    stopped.show_call(view);
                    self.bump_stop_revision();
                    self.go_to_frame();
                }
            }
            News::Variables {
                reference,
                variables,
            } => {
                if let Some(stopped) = &mut self.stopped {
                    stopped.keep_parts(reference, variables);
                    self.bump_revision();
                }
            }
            News::Evaluated(answer) => {
                let (kind, text) = match answer {
                    Ok(value) => (OutputKind::Debugger, format!("= {}", value.result)),
                    Err(why) => (OutputKind::Error, why),
                };
                self.output.line(kind, &text);
            }
            // Where it moved a breakpoint to shows in the stop.
            News::Placed { .. } => {}
            News::Output { category, text } => {
                let kind = match category.as_str() {
                    "stdout" => OutputKind::Program,
                    "stderr" => OutputKind::Error,
                    _ => OutputKind::Debugger,
                };
                self.output.print(kind, &text);
            }
            News::Refused(why) => self.say(why),
            News::Ended(code) => {
                self.set_off();
                if self.stopped.take().is_some() {
                    self.bump_stop_revision();
                }
                self.status = code.map_or_else(
                    || format!("{name} ended"),
                    |code| format!("{name} ended with code {code}"),
                );
            }
            News::Failed(why) => {
                self.set_off();
                self.output.line(OutputKind::Error, &why);
                "The debugger did not start".clone_into(&mut self.status);
            }
        }
    }

    /// Keeps the values of the stop that is over.
    fn leave_stop(&mut self) {
        if let Some(stopped) = self.stopped.take() {
            self.seen = stopped.into_seen();
            self.bump_stop_revision();
        }
    }

    /// Shows the line of the current call.
    fn go_to_frame(&mut self) {
        let frame = self.stopped.as_ref().and_then(Stopped::frame);
        // The standard library's source is only there when it was installed.
        let place = frame.and_then(Stopped::place);
        if let Some((path, row)) = place.filter(|(path, _)| path.is_file()) {
            self.requests.push(HostRequest::OpenFileAt {
                path: path.to_owned(),
                row,
                col: 0,
            });
        }
    }
}
