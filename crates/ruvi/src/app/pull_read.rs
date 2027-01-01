//! `:pullrequest` in the event loop (decision 0090): getting the code from
//! GitHub without stopping the editor, showing it, and the end of a reading.

use std::path::Path;

use ruvi_core::editor::TabId;
use ruvi_core::overlays::{DialogChoice, DialogSnapshot};
use ruvi_core::pull_request::{Destination, PullRequestCode, PullRequestText};
use ruvi_core::registers::RegisterName;

use super::dialog::{DialogOwner, DialogResolution};
use super::pull_comment;
use crate::external_plugins::browser;
use crate::external_plugins::pull_comment::CommentWay;
use crate::external_plugins::pull_explain::written_for;
use crate::external_plugins::pull_list_actions::WantedPull;
use crate::external_plugins::pull_read::{READ, ReadingEnd};
use crate::*;

const USAGE: &str = "Type its number, and another base if it has one: `:pullrequest 426 main`";
pub(super) const NO_PROJECT: &str = "Open a project first: this folder is not one";
pub(super) const NOT_ON_GITHUB: &str = "this project has no `origin` on GitHub";
/// The numbers of pull requests start with it, here and on GitHub.
const NUMBER_SIGN: char = '#';

/// The last line of the end of a reading.
const NOTHING_SENT: &str = "Ruvi sends nothing, merges nothing and changes none of your files.";
const NOTHING_SENT_YET: &str =
    "Nothing is sent before you see all of it. Nothing is merged, and your files stay as they are.";
const SENT: &str = "You sent these notes to GitHub. Nothing else was sent or merged.";
const TOO_LONG: &str = "The notes are too long for a comment on GitHub. Ruvi sends nothing.";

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
    /// Look at the comment first.
    Comment,
    Copy,
    Page,
    KeepReading,
}

const fn answers(end: &ReadingEnd) -> &'static [Answer] {
    if end.notes.is_empty() {
        &[Answer::Page, Answer::KeepReading]
    } else if matches!(end.comment_way, CommentWay::Plugin(_)) {
        &[
            Answer::Comment,
            Answer::Copy,
            Answer::Page,
            Answer::KeepReading,
        ]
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
    let get = move |to: Destination| to.code(number, base.as_deref(), None);
    modal.set_status_message(Some(get_code(number, get, editor, services)));
}

/// Gets the code of a pull request chosen in a list. Returns what to say
/// meanwhile.
pub(super) fn get_listed(
    wanted: WantedPull,
    editor: &EditorState,
    services: &RuntimeServices,
) -> String {
    let number = wanted.number;
    get_code(number, |to| code_of(wanted, &to), editor, services)
}

/// The code of `wanted`, while the project is still the one of the list.
pub(super) fn code_of(wanted: WantedPull, to: &Destination) -> Result<PullRequestCode, String> {
    if to.repository != wanted.repository {
        let (was, now) = (&wanted.repository, &to.repository);
        return Err(format!(
            "the list is of {was}, and this project is {now} now"
        ));
    }
    let text = PullRequestText {
        written_for: written_for(&wanted.text.body),
        ..wanted.text
    };
    to.code(wanted.number, Some(&wanted.base), Some(text))
}

/// Runs `get` with the project in the background; [`arrived`] shows the code.
/// Returns what to say meanwhile.
fn get_code(
    number: u32,
    get: impl FnOnce(Destination) -> Result<PullRequestCode, String> + Send + 'static,
    editor: &EditorState,
    services: &RuntimeServices,
) -> String {
    let Some(folder) = services.late_plugins.folder().map(Path::to_path_buf) else {
        return NO_PROJECT.to_owned();
    };
    let (events, from) = (services.event_tx.clone(), editor.active_tab_id());
    std::thread::spawn(move || {
        let to = Destination::find(&folder).ok_or_else(|| NOT_ON_GITHUB.to_owned());
        let result = to.and_then(get);
        let fetched = Fetched {
            number,
            result,
            from,
        };
        // It fails only when Ruvi is closing.
        let _ = events.send(AppEvent::PullRequest(Arc::new(fetched)));
    });
    format!("Getting pull request #{number} from GitHub…")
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
    body.push(
        match end.comment_way {
            CommentWay::Nobody => NOTHING_SENT,
            CommentWay::Plugin(_) => NOTHING_SENT_YET,
            CommentWay::Sent => SENT,
            CommentWay::TooLong => TOO_LONG,
        }
        .to_owned(),
    );
    let choice = |answer: &Answer| match answer {
        Answer::Comment => DialogChoice::new("Send the notes to GitHub…", Some('s')),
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
        .with_lists(vec![list])
        .select(0)
}

/// Does what the user chose at the end. The reading stays open.
pub(super) fn answer_end(
    end: ReadingEnd,
    resolution: DialogResolution,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    config: &RuviConfig,
    services: &mut RuntimeServices,
) {
    let DialogResolution::Chosen(chosen) = resolution else {
        return;
    };
    let message = match answers(&end).get(chosen) {
        Some(Answer::Comment) => return pull_comment::ask(end, editor, services),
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
        Some(Answer::Page) => match browser::start(&end.page, &config.browser) {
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
