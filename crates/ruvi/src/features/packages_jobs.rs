//! The changes the `:packages` screen makes, run on a worker thread.

use std::sync::Mutex;

use ruvi_core::packages::PackageError;
use ruvi_core::packages::manager::{Kind, Manager, Outcome, Report, Wanted};
use ruvi_protocols::lsp::progress::{ProgressEvent, ProgressKind};

use super::rows::{Key, join_names};
use super::{Env, Hooks, JOB_TOKEN, Shared, lock, read_entries};
use crate::packages::{PROGRESS_GROUP, capitalize};

/// Above this many packages, a job is named by their count.
const NAMED_TARGETS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Op {
    Install,
    Update,
    Remove,
    Rollback,
}

impl Op {
    const fn doing(self) -> &'static str {
        match self {
            Self::Install => "installing",
            Self::Update => "updating",
            Self::Remove => "removing",
            Self::Rollback => "rolling back",
        }
    }
}

/// One change to packages.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Job {
    pub(super) op: Op,
    pub(super) targets: Vec<Key>,
}

impl Job {
    fn subject(&self) -> String {
        if self.targets.len() > NAMED_TARGETS {
            format!("{} packages", self.targets.len())
        } else {
            join_names(
                &self
                    .targets
                    .iter()
                    .map(|(_, n)| n.clone())
                    .collect::<Vec<_>>(),
            )
        }
    }

    /// What the header shows while the job runs.
    pub(super) fn label(&self) -> String {
        format!("{} {}...", self.op.doing(), self.subject())
    }

    /// Initial `(title, message, percentage)` for the shared progress overlay.
    fn progress_begin(&self) -> (String, Option<String>, Option<u32>) {
        match self.targets.as_slice() {
            [(kind, name)] => (
                name.clone(),
                Some(format!("{} {kind}", self.op.doing())),
                None,
            ),
            list => (
                self.op.doing().to_owned(),
                Some(format!("0/{}", list.len())),
                Some(0),
            ),
        }
    }
}

fn emit_progress(hooks: &Hooks, kind: ProgressKind) {
    (hooks.on_progress)(ProgressEvent {
        server: PROGRESS_GROUP.to_owned(),
        token: JOB_TOKEN.to_owned(),
        kind,
    });
}

/// Runs `job`, then publishes the result and a fresh package list.
pub(super) fn run_job(env: &Env, shared: &Mutex<Shared>, job: &Job) {
    let (title, message, percentage) = job.progress_begin();
    emit_progress(
        &env.hooks,
        ProgressKind::Begin {
            title,
            message,
            percentage,
        },
    );
    let result = execute(env, job);
    let end_message = match &result {
        Ok(report) if report.failed() => Some("Completed with errors".to_owned()),
        Ok(_) => None,
        Err(_) => Some("Failed".to_owned()),
    };
    emit_progress(
        &env.hooks,
        ProgressKind::End {
            message: end_message,
        },
    );
    let snapshot = read_entries(env);
    let (mut notice, failures, changed) = summarize(job, &result, &env.wanted);
    if let (Op::Remove, false, [(Kind::Plugin, name)]) =
        (job.op, notice.error, job.targets.as_slice())
    {
        notice.text.extend(env.services.kept_data(name));
    }
    {
        let mut s = lock(shared);
        s.publish(snapshot);
        s.busy = None;
        s.notice = Some(notice);
        if job.op == Op::Remove {
            s.removed.extend(job.targets.iter().cloned());
        }
        for (key, error) in failures {
            match error {
                Some(error) => {
                    s.failures.insert(key, error);
                }
                None => {
                    s.failures.remove(&key);
                }
            }
        }
    }
    for kind in changed {
        (env.hooks.on_changed)(kind);
    }
    (env.hooks.wake)();
}

pub(super) fn execute(env: &Env, job: &Job) -> Result<Report, PackageError> {
    let (grammars, servers) = (env.catalogs)();
    let manager = Manager::open(&env.dirs, &grammars, &servers, false)?
        .with_plugins(env.wanted.plugins.clone());
    let mut report = Report::default();
    let total = job.targets.len();
    let mut done = 0usize;
    for kind in [Kind::Server, Kind::Grammar, Kind::Plugin] {
        for (_, name) in job.targets.iter().filter(|(k, _)| *k == kind) {
            if total > 1 {
                let percentage = u32::try_from(done.saturating_mul(100) / total).ok();
                emit_progress(
                    &env.hooks,
                    ProgressKind::Report {
                        message: Some(format!("{}/{total}: {name}", done + 1)),
                        percentage,
                    },
                );
            }
            done += 1;
            let names = std::slice::from_ref(name);
            let step = match job.op {
                Op::Install => manager.install(kind, names),
                Op::Update => manager.update(kind, names),
                Op::Remove => env.services.remove(&manager, kind, names),
                Op::Rollback => manager.rollback(kind, names),
            }?;
            report.changes.extend(step.changes);
        }
    }
    Ok(report)
}

/// A message under the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Notice {
    pub(super) text: String,
    pub(super) error: bool,
}

impl Notice {
    pub(super) fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: false,
        }
    }

    pub(super) fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: true,
        }
    }
}

type FailureUpdates = Vec<(Key, Option<String>)>;

/// Turns a job's result into the footer message, failures to remember or
/// forget per package, and the kinds of package that changed on disk.
pub(super) fn summarize(
    job: &Job,
    result: &Result<Report, PackageError>,
    wanted: &Wanted,
) -> (Notice, FailureUpdates, Vec<Kind>) {
    let report = match result {
        Ok(report) => report,
        Err(PackageError::Busy) => {
            return (
                Notice::error(
                    "Another Ruvi is changing packages right now. Try again in a moment.",
                ),
                Vec::new(),
                Vec::new(),
            );
        }
        Err(e) => {
            return (
                Notice::error(format!("Failed: {e}")),
                Vec::new(),
                Vec::new(),
            );
        }
    };
    let mut failures: FailureUpdates = Vec::new();
    let mut texts: Vec<String> = Vec::new();
    let mut any_error = false;
    for change in &report.changes {
        let key = (change.kind, change.name.clone());
        if let Outcome::Failed(e) = &change.outcome {
            any_error = true;
            failures.push((key, Some(e.to_string())));
        } else {
            failures.push((key, None));
        }
        texts.push(capitalize(&change.to_string()));
    }
    if job.op == Op::Remove && !report.failed() {
        for (kind, name) in job.targets.iter().filter(|(k, n)| listed(wanted, *k, n)) {
            texts.push(match kind {
                Kind::Plugin => format!(
                    "{name} is a [plugin.<name>] table in config.toml, so Ruvi installs it again at the next start"
                ),
                _ => format!("{name} is in ensure_installed, so Ruvi installs it again at the next start"),
            });
        }
    }
    let text = if texts.is_empty() {
        "Nothing to do.".to_owned()
    } else {
        texts.join(". ")
    };
    let changed = [Kind::Server, Kind::Grammar, Kind::Plugin]
        .into_iter()
        .filter(|k| report.changed(*k))
        .collect();
    let notice = if any_error {
        Notice::error(text)
    } else {
        Notice::info(text)
    };
    (notice, failures, changed)
}

fn listed(wanted: &Wanted, kind: Kind, name: &str) -> bool {
    let list = match kind {
        Kind::Grammar => &wanted.grammars,
        Kind::Server => &wanted.servers,
        // Plugins are declared by `[plugin.<name>]` tables, not by a name list.
        Kind::Plugin => return wanted.plugins.iter().any(|p| p.name == name),
    };
    list.iter().any(|n| n == name)
}
