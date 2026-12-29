//! `:pullrequest` in the event loop (decision 0090): getting the code from
//! GitHub without stopping the editor, showing it, and the end of a reading.

use std::path::Path;

use ruvi_core::editor::TabId;
use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_core::pull_request::{Destination, PullRequestCode, PullRequestText};
use ruvi_core::registers::RegisterName;

use super::dialog::{DialogOwner, DialogResolution};
use crate::external_plugins::browser::open_page;
use crate::external_plugins::pull_explain::written_for;
use crate::external_plugins::pull_read::{READ, ReadingEnd};
use crate::*;

const USAGE: &str = "Type its number, and another base if it has one: `:pullrequest 426 main`";
const NO_PROJECT: &str = "Open a project first: this folder is not one";
const NOT_ON_GITHUB: &str = "this project has no `origin` on GitHub";
/// The numbers of pull requests start with it, here and on GitHub.
const NUMBER_SIGN: char = '#';

/// The code of a pull request, or why there is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fetched {
    number: u32,
    result: Result<PullRequestCode, String>,
    /// The tab that the user asked for it in.
    from: TabId,
}

/// The answers at the end of a reading, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    Copy,
    Page,
    KeepReading,
}

const fn answers(end: &ReadingEnd) -> &'static [Answer] {
    if end.notes.is_empty() {
        &[Answer::Page, Answer::KeepReading]
    } else {
        &[Answer::Copy, Answer::Page, Answer::KeepReading]
    }
}

/// Whether `id` is the command that reads a pull request.
pub(crate) fn is_command(id: &str) -> bool {
    id == READ
}

/// The number and the base in what the user typed after the command.
fn parse(args: &str) -> Option<(u32, Option<String>)> {
    let mut words = args.split_whitespace();
    let number = words.next()?;
    let number = number.strip_prefix(NUMBER_SIGN).unwrap_or(number);
    let digits = number.bytes().all(|b| b.is_ascii_digit());
    let number = number.parse().ok().filter(|n| digits && *n > 0)?;
    let base = words.next().map(str::to_owned);
    words.next().is_none().then_some((number, base))
}

/// Gets the code of a pull request of the project in `folder`. `text` is
/// what its author says about it, when a list brought it.
fn get(
    folder: &Path,
    (number, base): (u32, Option<&str>),
    text: Option<PullRequestText>,
) -> Result<PullRequestCode, String> {
    let to = Destination::find(folder).ok_or_else(|| NOT_ON_GITHUB.to_owned())?;
    let text = text.map(|text| PullRequestText {
        written_for: written_for(&text.body),
        ..text
    });
    to.code(number, base, text)
}

/// `:pullrequest {number} [base]`: gets the code in the background;
/// [`arrived`] shows it.
pub(crate) fn run_command(
    editor: &EditorState,
    modal: &mut ModalEngine,
    services: &RuntimeServices,
) {
    let args = modal.take_custom_args();
    let Some((number, base)) = parse(&args) else {
        return modal.set_status_message(Some(USAGE.to_owned()));
    };
    let Some(folder) = services.late_plugins.folder().map(Path::to_path_buf) else {
        return modal.set_status_message(Some(NO_PROJECT.to_owned()));
    };
    modal.set_status_message(Some(format!("Getting pull request #{number} from GitHub…")));
    let (events, from) = (services.event_tx.clone(), editor.active_tab_id());
    std::thread::spawn(move || {
        let result = get(&folder, (number, base.as_deref()), None);
        let fetched = Fetched {
            number,
            result,
            from,
        };
        // It fails only when Ruvi is closing.
        let _ = events.send(AppEvent::PullRequest(Arc::new(fetched)));
    });
}

/// Shows the code that arrived. The user goes there only if they still wait
/// where they asked for it. Returns that the screen changed.
pub(crate) fn arrived(
    fetched: Arc<Fetched>,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) -> bool {
    let fetched = Arc::unwrap_or_clone(fetched);
    let waits = editor.active_tab_id() == fetched.from
        && modal.mode() == Mode::Normal
        && editor.dialog().is_none();
    let message = match fetched.result {
        Err(why) => Some(format!("Pull request #{}: {why}", fetched.number)),
        Ok(code) => {
            super::late_plugins::without_plugins(config, services);
            let externals = services.externals.as_mut();
            externals.and_then(|ext| ext.plugin_ui_mut().read_pull(code, waits, editor))
        }
    };
    modal.set_status_message(message);
    true
}

/// Shows what the user thinks of the pull request they read.
pub(super) fn show_end(
    end: ReadingEnd,
    editor: &mut EditorState,
    services: &mut RuntimeServices,
) -> bool {
    if services.dialog.is_open() {
        return false;
    }
    if end.after_last {
        // It opens by itself: a key meant for the code is not its answer.
        services.questions.opened(Instant::now());
    }
    let dialog = end_dialog(&end);
    let owner = DialogOwner::ReadingEnd(Box::new(end));
    services.dialog.open_host_question(editor, owner, dialog)
}

fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn end_dialog(end: &ReadingEnd) -> DialogSnapshot {
    let tally = end.tally;
    let mut body = vec![format!(
        "✓ {} · ✗ {} · {} not read",
        counted(tally.accepted, "looks good", "look good"),
        counted(tally.rejected, "needs a change", "need a change"),
        tally.pending
    )];
    if !end.notes.is_empty() {
        body.push("Your notes:".to_owned());
    }
    let first = body.len();
    let notes = end.notes.iter();
    body.extend(notes.map(|(place, why)| format!("{place}: {why}")));
    let list = first..body.len();
    body.push("Ruvi sends nothing, merges nothing and changes none of your files.".to_owned());
    let choice = |answer: &Answer| match answer {
        Answer::Copy => DialogChoice::new("Copy the notes", Some('c')),
        Answer::Page => DialogChoice::new("Open it on GitHub", Some('g')),
        Answer::KeepReading => DialogChoice::new("Keep reading", Some('r')),
    };
    let choices: Vec<_> = answers(end).iter().map(choice).collect();
    let keep = choices.len() - 1;
    let title = match tally.pending {
        0 => format!("You read #{}", end.number),
        _ => format!("Reading #{}", end.number),
    };
    DialogSnapshot::new(title, body, choices, keep)
        .with_list(list)
        .select(0)
}

/// Does what the user chose at the end. The reading stays open.
pub(super) fn answer_end(
    end: &ReadingEnd,
    resolution: DialogResolution,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
) {
    let DialogResolution::Chosen(chosen) = resolution else {
        return;
    };
    let message = match answers(end).get(chosen) {
        Some(Answer::Copy) => {
            let entry = RegisterEntry {
                text: end.text(),
                kind: RegisterKind::Linewise,
                block_width: None,
            };
            // They are pasted outside of Ruvi, whatever `clipboard` says.
            editor.yank_to_register(Some(RegisterName::ClipboardPlus), entry);
            // Not a `TextYankPost`: nothing in a file was yanked.
            let _ = editor.take_yank_event();
            "Copied your notes. `<leader>hq` closes the pull request".to_owned()
        }
        Some(Answer::Page) => match open_page(&end.page, &config.browser) {
            Ok(()) => "Its page is in your browser".to_owned(),
            Err(why) => format!("{why}: {}", end.page),
        },
        Some(Answer::KeepReading) | None => return,
    };
    modal.set_status_message(Some(message));
}

#[cfg(test)]
#[path = "pull_read_tests.rs"]
mod tests;
