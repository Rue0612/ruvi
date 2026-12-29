//! One debug run, from the question of what to run to the program's end.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ruvi_core::debug_view::OutputKind;
use ruvi_core::editor::{EditorState, PlacedBreakpoint};
use ruvi_core::packages::debuggers;
use ruvi_protocols::dap::types::{Launch, SourceBreakpoint};
use ruvi_protocols::dap::worker::{Debugger, News, Order, Start};
use ruvi_protocols::dap::{ExpressionQuestion, FileBreakpoints, Step};
use ruvi_protocols::lsp::WorkspaceTrust;
use ruvi_protocols::lsp::sync::Waker;

use super::cargo::{Job, JobNews, Kind, Project, Target, package_dir};
use super::choose::Chooser;
use super::output::Output;
use super::panel::{Panel, Stopped, short_name};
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
const NOT_STOPPED: &str = "The program is not stopped";
const NOT_RUNNING: &str = "Nothing is being debugged";
/// Tests run one at a time, or a step could jump from one to another, and
/// print as they go.
const TEST_ARGUMENTS: [&str; 2] = ["--test-threads=1", "--nocapture"];
/// Most news read at once, so a program that prints without end leaves time
/// for the keys.
const NEWS_AT_ONCE: usize = 2000;

/// What a run needs from the rest of Ruvi.
#[derive(Clone)]
pub(crate) struct Hooks {
    pub(crate) paths: Option<XdgPaths>,
    pub(crate) wake: Waker,
}

enum Phase {
    /// Nothing runs.
    Off,
    /// Cargo lists what can run.
    Looking(Job),
    /// Cargo builds the target.
    Building(Job),
    /// The program runs or is stopped.
    On(Debugger),
}

/// The current run, or the last one.
pub(crate) struct Run {
    hooks: Hooks,
    phase: Phase,
    /// The project's folder and what ran last in it, for the next time.
    pub(super) last: Option<(PathBuf, Target)>,
    /// The workspace's folder of the open question.
    pub(super) chooser: Option<(PathBuf, Chooser)>,
    pub(super) stopped: Option<Stopped>,
    /// Parts of variables already asked for.
    asked: BTreeSet<i64>,
    /// The breakpoints the debugger has.
    sent: BTreeMap<PathBuf, Vec<SourceBreakpoint>>,
    pub(super) output: Output,
    pub(super) panel: Panel,
    /// Whether the panel shows (`None` before the first run).
    pub(super) shown: Option<bool>,
    pub(super) status: String,
    /// The expression that waits for the user's yes.
    pub(super) question: Option<ExpressionQuestion>,
    /// For the command line.
    pub(super) message: Option<String>,
    pub(super) requests: Vec<HostRequest>,
}

/// `breakpoints` as the debugger takes them, by the real path of the file.
pub(super) fn by_file(
    breakpoints: &[PlacedBreakpoint<'_>],
) -> BTreeMap<PathBuf, Vec<SourceBreakpoint>> {
    let mut files: BTreeMap<PathBuf, Vec<SourceBreakpoint>> = BTreeMap::new();
    for placed in breakpoints {
        let point = placed.breakpoint.clone();
        let file = files.entry(real_path(placed.path)).or_default();
        file.push(SourceBreakpoint {
            line: u32::try_from(placed.row + 1).unwrap_or(u32::MAX),
            condition: point.condition,
            hit_condition: point.hits,
            log_message: point.message,
        });
    }
    files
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
            asked: BTreeSet::new(),
            sent: BTreeMap::new(),
            output: Output::default(),
            panel: Panel::default(),
            shown: None,
            status: String::new(),
            question: None,
            message: None,
            requests: Vec::new(),
        }
    }

    /// Whether a program is being debugged or built.
    pub(super) const fn is_on(&self) -> bool {
        !matches!(self.phase, Phase::Off)
    }

    fn say(&mut self, message: impl Into<String>) {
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
        let near = file.or_else(|| std::env::current_dir().ok());
        let Some(dir) = near.as_deref().and_then(package_dir) else {
            return self.say(NO_CARGO_PROJECT);
        };
        let looking = self
            .trust(dir)
            .map_err(str::to_owned)
            .and_then(|_| Job::look(dir, Arc::clone(&self.hooks.wake)));
        match looking {
            Ok(job) => {
                "Asking Cargo what can run".clone_into(&mut self.status);
                self.phase = Phase::Looking(job);
            }
            Err(why) => self.say(why),
        }
    }

    /// Opens the window with the targets of `project`.
    fn found(&mut self, mut project: Project, editor: &EditorState) {
        if let Some(file) = editor.active_buffer().path() {
            project.near(&real_path(file));
        }
        if project.targets.is_empty() {
            return self.say(NOTHING_TO_RUN);
        }
        self.chooser = Some((project.root, Chooser::new(project.targets)));
    }

    /// Builds `target` of the project at `root`, to run it next.
    pub(super) fn build(&mut self, root: &Path, target: Target, editor: &EditorState) {
        self.output.clear();
        self.stopped = None;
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
            let tests = target.kind == Kind::Tests;
            let arguments = TEST_ARGUMENTS.iter().filter(|_| tests);
            let start = Start {
                adapter,
                launch: Launch {
                    root: root.clone(),
                    program,
                    args: arguments.map(|&word| word.to_owned()).collect(),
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
                self.phase = Phase::On(debugger);
            }
            Err(why) => self.say(why),
        }
    }

    pub(super) fn order(&self, order: Order) {
        if let Phase::On(debugger) = &self.phase {
            debugger.order(order);
        }
    }

    pub(super) fn step(&mut self, step: Step) {
        if self.stopped.is_some() {
            self.order(Order::Step(step));
        } else {
            self.say(NOT_STOPPED);
        }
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
        self.phase = Phase::Off;
        self.stopped = None;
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
            self.phase = Phase::Off;
            match news {
                JobNews::Found(project) => self.found(project, editor),
                JobNews::Built(program) => self.launch(program, editor),
                JobNews::Failed(why) => {
                    self.output.line(OutputKind::Error, &why);
                    self.shown = Some(true);
                    self.status = why;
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
        let name = self.last.as_ref().map_or("", |(_, target)| &target.name);
        if matches!(
            news,
            News::Running | News::Stopped(_) | News::Ended(_) | News::Failed(_)
        ) {
            // It was about a call that is over.
            self.question = None;
        }
        match news {
            News::Running => {
                self.status = format!("Running {name}");
                self.stopped = None;
            }
            News::Stopped(stop) => {
                self.asked.clear();
                self.stopped = Some(Stopped::new(*stop));
                self.status = self.stop_status();
                self.go_to_frame();
            }
            News::Frame(view) => {
                if let Some(stopped) = &mut self.stopped {
                    stopped.stop.view = view;
                    stopped.keep_locals();
                    self.go_to_frame();
                }
            }
            News::Variables {
                reference,
                variables,
            } => {
                if let Some(stopped) = &mut self.stopped {
                    stopped.keep_parts(reference, variables);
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
                self.phase = Phase::Off;
                self.stopped = None;
                self.status = code.map_or_else(
                    || format!("{name} ended"),
                    |code| format!("{name} ended with code {code}"),
                );
            }
            News::Failed(why) => {
                self.phase = Phase::Off;
                self.output.line(OutputKind::Error, &why);
                "The debugger did not start".clone_into(&mut self.status);
            }
        }
    }

    /// Where the program stopped and why, in a few words.
    fn stop_status(&self) -> String {
        let Some(stopped) = &self.stopped else {
            return String::new();
        };
        let Some(frame) = stopped.frame() else {
            return "Stopped".to_owned();
        };
        let place = Stopped::place(frame);
        let at = place.map_or_else(
            || format!("Stopped in {}", short_name(&frame.name)),
            |(_, row)| format!("Stopped at line {}", row + 1),
        );
        let points = place.and_then(|(path, _)| self.sent.get(path));
        let point = points.and_then(|points| points.iter().find(|p| p.line == frame.line));
        let why = match stopped.stop.reason.as_str() {
            "breakpoint" => point.and_then(|p| {
                let hits = p.hit_condition.as_ref().map(|hits| format!("hits {hits}"));
                p.condition.clone().or(hits)
            }),
            "step" => None,
            _ => stopped.stop.description.clone(),
        };
        why.map_or_else(|| at.clone(), |why| format!("{at}: {why}"))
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

    /// Sends the breakpoints that changed since the last time.
    fn send_breakpoints(&mut self, editor: &EditorState) {
        if !matches!(self.phase, Phase::On(_)) {
            return;
        }
        let now = by_file(&editor.breakpoints());
        let files: BTreeSet<&PathBuf> = now.keys().chain(self.sent.keys()).collect();
        for path in files {
            if now.get(path) != self.sent.get(path) {
                self.order(Order::SetBreakpoints(FileBreakpoints {
                    path: path.clone(),
                    breakpoints: now.get(path).cloned().unwrap_or_default(),
                }));
            }
        }
        self.sent = now;
    }
}
