//! What `i`, `u`, `U`, `X` and `r` do with the selected row.

use std::fmt::Write as _;

use ruvi_core::packages::manager::Kind;
use ruvi_core::packages::status::{Entry, State};

use super::jobs::{Job, Notice, Op};
use super::rows::{Key, Row, join_names, key};
use super::{Confirm, Packages, lock};

fn keys(entries: &[&Entry]) -> Vec<Key> {
    entries.iter().map(|e| key(e)).collect()
}

/// "grammar c, grammar cpp and server clangd".
fn named(entries: &[&Entry]) -> String {
    let names: Vec<String> = entries
        .iter()
        .map(|e| format!("{} {}", e.kind, e.name))
        .collect();
    join_names(&names)
}

/// What a row with several languages adds to a question about removing it.
fn who_loses(row: &Row) -> String {
    match row {
        Row::Language(l) if l.languages.len() > 1 => {
            let pronoun = if l.grammars.len() + l.servers.len() > 1 {
                "them"
            } else {
                "it"
            };
            format!(" {} lose {pronoun}.", row.title())
        }
        _ => String::new(),
    }
}

/// Where a package that is installed but unlisted would have to be listed.
const fn unlisted_where(kind: Kind) -> &'static str {
    match kind {
        Kind::Plugin => "config.toml as a [plugin.<name>] table",
        Kind::Grammar | Kind::Server => "the catalog",
    }
}

/// Why `i` has nothing to install on this row.
fn nothing_to_install(e: &Entry) -> Notice {
    let name = &e.name;
    match e.state {
        State::Outdated => Notice::info(format!("{name} is installed. Press u to update it.")),
        State::Unsupported => {
            Notice::error(format!("Ruvi has no build of {name} for this platform."))
        }
        State::Unlisted => Notice::error(format!(
            "{name} is not in {}, so it cannot be installed again.",
            unlisted_where(e.kind)
        )),
        _ => Notice::info(format!("{name} is already installed and up to date.")),
    }
}

/// Why `u` has nothing to update on this row.
fn nothing_to_update(e: &Entry) -> Notice {
    let name = &e.name;
    match e.state {
        State::Installed => Notice::info(format!("{name} is already up to date.")),
        State::Unlisted => Notice::error(format!(
            "{name} is not in {}, so there is nothing to update it to.",
            unlisted_where(e.kind)
        )),
        _ => Notice::error(format!("{name} is not installed. Press i to install it.")),
    }
}

impl Packages {
    /// Asks before `job`, or says why it cannot start now.
    fn ask(&mut self, job: Job, question: String) {
        let running = lock(&self.shared).busy.clone();
        if let Some(running) = running {
            self.set_notice(Notice::error(format!(
                "Busy, {running} Wait for it to finish."
            )));
            return;
        }
        self.clear_notice();
        self.confirm = Some(Confirm { job, question });
    }

    pub(super) fn install_selected(&mut self) {
        let Some(row) = self.selected_row() else {
            return;
        };
        let parts = row.parts();
        let mut targets: Vec<&Entry> = parts
            .iter()
            .copied()
            .filter(|e| e.state == State::Available)
            .collect();
        if targets.is_empty() {
            targets = parts
                .iter()
                .copied()
                .filter(|e| matches!(e.state, State::InPath(_)))
                .collect();
        }
        let job = Job {
            op: Op::Install,
            targets: keys(&targets),
        };
        match targets.len() {
            0 => {
                if let Some(e) = parts.first() {
                    self.set_notice(nothing_to_install(e));
                }
            }
            1 => self.start(job),
            _ => self.ask(job, format!("Install {}?", named(&targets))),
        }
    }

    pub(super) fn update_selected(&mut self) {
        let Some(row) = self.selected_row() else {
            return;
        };
        let parts = row.parts();
        // Whether a newer plugin release exists is only known by asking the
        // repository, which the list never does.
        let targets: Vec<&Entry> = parts
            .iter()
            .copied()
            .filter(|e| {
                e.state == State::Outdated
                    || (e.kind == Kind::Plugin && e.state == State::Installed)
            })
            .collect();
        if targets.is_empty() {
            let shown = parts.iter().find(|e| e.is_installed()).or(parts.first());
            if let Some(e) = shown {
                self.set_notice(nothing_to_update(e));
            }
            return;
        }
        self.start(Job {
            op: Op::Update,
            targets: keys(&targets),
        });
    }

    pub(super) fn update_all(&self) {
        let outdated: Vec<Key> = lock(&self.shared)
            .entries
            .iter()
            .filter(|e| {
                e.state == State::Outdated
                    || (e.kind == Kind::Plugin && e.state == State::Installed)
            })
            .map(key)
            .collect();
        if outdated.is_empty() {
            self.set_notice(Notice::info("Everything is up to date."));
        } else {
            self.start(Job {
                op: Op::Update,
                targets: outdated,
            });
        }
    }

    pub(super) fn remove_selected(&mut self) {
        let Some(row) = self.selected_row() else {
            return;
        };
        let targets: Vec<&Entry> = row
            .parts()
            .into_iter()
            .filter(|e| e.is_installed())
            .collect();
        if targets.is_empty() {
            self.set_notice(Notice::error(format!(
                "{} is not installed by Ruvi, so there is nothing to remove.",
                row.title()
            )));
            return;
        }
        let job = Job {
            op: Op::Remove,
            targets: keys(&targets),
        };
        let question = format!("Remove {}?{}", named(&targets), who_loses(&row));
        self.ask(job, question);
    }

    pub(super) fn rollback_selected(&mut self) {
        let Some(row) = self.selected_row() else {
            return;
        };
        let (targets, others): (Vec<&Entry>, Vec<&Entry>) =
            row.parts().into_iter().partition(|e| e.previous);
        if targets.is_empty() {
            self.set_notice(Notice::error(format!(
                "{} has no previous version to roll back to.",
                row.title()
            )));
            return;
        }
        let job = Job {
            op: Op::Rollback,
            targets: keys(&targets),
        };
        let kept: Vec<&Entry> = others.into_iter().filter(|e| e.is_installed()).collect();
        if targets.len() == 1 && kept.is_empty() {
            self.start(job);
            return;
        }
        let mut question = format!("Roll back {}?", named(&targets));
        if !kept.is_empty() {
            let _ = write!(question, " No previous version of {}.", named(&kept));
        }
        self.ask(job, question);
    }
}
