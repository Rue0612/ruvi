//! The plugin review in the event loop (decision 0031): its commands, the
//! questions before accepting a file whose changes were not all opened and
//! before applying files that can run on their own (decision 0038), and
//! `]c` / `[c` going on to the next or previous file.

use std::fmt::Write as _;
use std::path::Path;

use ruvi_core::overlays::{DialogChoice, DialogKind, DialogLook, DialogPart, DialogSnapshot};

use super::dialog::{DialogOwner, DialogResolution};
use super::review_pull::{self, Finish, FinishTarget};
use crate::external_plugins::review_pull::PullRequest;
use crate::external_plugins::review_runs::RunningFile;
use crate::external_plugins::{ReviewAt, ReviewCommand, Tally};
use crate::*;

/// Title of the question before accepting a whole file.
const ACCEPT_FILE_TITLE: &str = "Accept file";
/// Index of "Accept all" among the answers.
const ACCEPT_ALL: usize = 0;
/// Index of "Cancel" among the answers; cancelling the dialog picks it.
const KEEP_REVIEWING: usize = 1;
/// Title of the question before applying a review.
const FINISH_TITLE: &str = "Finish review";
/// Index of "Apply" among the answers; the other is [`KEEP_REVIEWING`].
const APPLY: usize = 0;
/// Files the message after a review names before it counts the rest.
const MAX_NAMED: usize = 3;
/// Told when a question can't open because another one is on the screen.
const OTHER_QUESTION: &str = "Answer the open question first";

/// The file a pending "accept file" question is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AcceptFileTarget {
    pub(crate) review: ReviewAt,
    pub(crate) file: usize,
}

/// Runs review command `cmd` on the review in the active tab.
pub(crate) fn run_command(
    cmd: &str,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
    config: &RuviConfig,
) {
    let Some(externals) = services.externals.as_mut() else {
        return;
    };
    let args = modal.take_custom_args();
    // What an earlier answer said is no longer about what is on the screen.
    modal.set_status_message(None);
    let command = externals.plugin_ui_mut().review_command(cmd, &args, editor);
    handle_command(command, editor, modal, services, config);
}

fn handle_command(
    command: ReviewCommand,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
    config: &RuviConfig,
) {
    match command {
        ReviewCommand::Done(message) if message.is_some() => modal.set_status_message(message),
        ReviewCommand::Done(_) => {}
        ReviewCommand::EndReading(end) => {
            if !super::pull_read::show_end(*end, editor, services) {
                modal.set_status_message(Some(OTHER_QUESTION.to_owned()));
            }
        }
        ReviewCommand::AskReason { prefill } => {
            let typed = prefill.chars().map(Action::CommandInput);
            for action in std::iter::once(Action::EnterCommand).chain(typed) {
                let _ = modal.execute_action(action, editor);
            }
        }
        ReviewCommand::ConfirmAcceptFile {
            review,
            file,
            path,
            unopened,
        } => {
            let owner = DialogOwner::ReviewAcceptFile(AcceptFileTarget { review, file });
            let dialog = accept_file_dialog(&path, unopened);
            if !services.dialog.open_host_question(editor, owner, dialog) {
                modal.set_status_message(Some(OTHER_QUESTION.to_owned()));
            }
        }
        finish @ ReviewCommand::ConfirmFinish { .. } => ask_finish(finish, editor, modal, services),
    }
    note_saved(editor, services, config);
    tell_trashed(modal, services);
}

/// Asks about the end of a review, as `command` says.
pub(super) fn ask_finish(
    command: ReviewCommand,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    let ReviewCommand::ConfirmFinish {
        review,
        files,
        going,
        unsaved,
        answers,
        by_itself,
        pull,
    } = command
    else {
        return;
    };
    let dialog = finish_dialog(&files, &going, &unsaved, answers, pull.as_deref());
    let owner = DialogOwner::ReviewFinish(FinishTarget { review, pull });
    if services.dialog.is_open() {
        modal.set_status_message(Some(OTHER_QUESTION.to_owned()));
        return;
    }
    if by_itself {
        // It opens by itself: a key meant for the code is not its answer.
        services.questions.opened(Instant::now());
    }
    if !services.dialog.open_host_question(editor, owner, dialog) {
        modal.set_status_message(Some(OTHER_QUESTION.to_owned()));
    }
}

/// Goes on with the end of a review that waited for a plugin to say how its
/// earlier pull request stands, when a question may open. Returns whether the
/// screen changed.
pub(crate) fn resume(
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) -> bool {
    if !super::questions::may_open(editor, modal, services) {
        return false;
    }
    let Some(externals) = services.externals.as_mut() else {
        return false;
    };
    let Some(command) = externals.plugin_ui_mut().resume_finish(editor) else {
        return false;
    };
    // It said that it waits.
    modal.set_status_message(None);
    match command {
        ReviewCommand::Done(message) => modal.set_status_message(message),
        finish => ask_finish(finish, editor, modal, services),
    }
    true
}

/// Applies a completed background manifest scan, updating map marks and
/// resuming any still-current pending finish request.
pub(crate) fn manifests_scanned(
    result: crate::external_plugins::manifest_cache::ManifestScanResult,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
    config: &RuviConfig,
) -> bool {
    let Some(externals) = services.externals.as_mut() else {
        return false;
    };
    let (redraw, command) = externals
        .plugin_ui_mut()
        .on_manifests_scanned(result, editor);
    if let Some(command) = command {
        modal.set_status_message(None);
        handle_command(command, editor, modal, services, config);
    }
    redraw
}

/// Tells the services about each file a finished review wrote, as after `:w`:
/// the watcher must not take it for someone else's change.
fn note_saved(editor: &EditorState, services: &mut RuntimeServices, config: &RuviConfig) {
    let Some(externals) = services.externals.as_mut() else {
        return;
    };
    for id in externals.plugin_ui_mut().take_saved() {
        super::buffers::on_buffer_saved(id, editor, services, config);
    }
}

/// Says which files a finished review moved to the trash, where the user
/// finds them.
fn tell_trashed(modal: &mut ModalEngine, services: &mut RuntimeServices) {
    let Some(externals) = services.externals.as_mut() else {
        return;
    };
    let trashed = externals.plugin_ui_mut().take_trashed();
    if trashed.is_empty() {
        return;
    }
    let paths: Vec<&Path> = trashed.iter().map(PathBuf::as_path).collect();
    if let Some(watcher) = &mut services.watcher {
        for path in &paths {
            let _ = watcher.unwatch_buffer_file(path);
        }
    }
    super::buffers::invalidate_picker_paths(services, &paths);
    // Why a review stays open matters more.
    if modal.status_message().is_none() {
        modal.set_status_message(Some(trashed_message(&paths)));
    }
}

fn trashed_message(paths: &[&Path]) -> String {
    let name = |path: &&Path| path.file_name().map(|n| n.to_string_lossy().into_owned());
    let mut names: Vec<String> = paths.iter().filter_map(name).take(MAX_NAMED).collect();
    if paths.len() > names.len() {
        names.push(format!("{} more", paths.len() - names.len()));
    }
    format!("Moved to the trash: {}", names.join(", "))
}

/// The question before accepting every change of `path`, of which
/// `unopened` were never under the cursor.
fn accept_file_dialog(path: &str, unopened: usize) -> DialogSnapshot {
    let changes = if unopened == 1 { "change" } else { "changes" };
    DialogSnapshot::new(
        ACCEPT_FILE_TITLE,
        vec![
            format!("{path} has {unopened} {changes} you have not opened."),
            "Accept every change of this file anyway?".to_owned(),
        ],
        vec![
            DialogChoice::approve("Accept all"),
            DialogChoice::new("Keep reviewing", Some('r')),
        ],
        KEEP_REVIEWING,
    )
    .select(KEEP_REVIEWING)
    .of_kind(DialogKind::Caution)
}

/// What a review's answers were, in words.
fn answers_text(tally: Tally) -> String {
    let mut text = format!("{} accepted, {} rejected", tally.accepted, tally.rejected);
    if tally.pending > 0 {
        let _ = write!(text, ", {} not answered", tally.pending);
    }
    text
}

/// The text of a question: Ruvi's own paragraphs, and the parts that hold what
/// others wrote, such as the names of files.
#[derive(Debug, Default)]
pub(super) struct Body {
    pub(super) paragraphs: Vec<String>,
    pub(super) parts: Vec<DialogPart>,
}

impl Body {
    pub(super) fn say(&mut self, paragraph: impl Into<String>) {
        self.paragraphs.push(paragraph.into());
    }

    /// Adds `items` as a list under the last paragraph.
    pub(super) fn list(&mut self, items: impl IntoIterator<Item = String>) {
        self.part(DialogLook::List, items);
    }

    /// Adds `items` together as a part that looks like `look`.
    pub(super) fn part(&mut self, look: DialogLook, items: impl IntoIterator<Item = String>) {
        let first = self.paragraphs.len();
        self.paragraphs.extend(items);
        self.parts.push((first..self.paragraphs.len(), look));
    }
}

/// The question before applying a review that writes `files`, which can run
/// on their own, moves the ones `going` to the trash and saves the user's own
/// changes of the ones `unsaved`. `answers` is how the review was answered.
/// One that can become `pull` says all that would leave the computer.
fn finish_dialog(
    files: &[RunningFile],
    going: &[String],
    unsaved: &[String],
    answers: Option<Tally>,
    pull: Option<&PullRequest>,
) -> DialogSnapshot {
    let mut body = Body::default();
    let answers_text = answers.map(answers_text);
    if let Some(pull) = pull {
        review_pull::describe(pull, answers_text, &mut body);
    } else if let Some(text) = answers_text {
        body.say(format!("{text}."));
    }
    match files.len() {
        0 => {}
        1 => body.say("This file can run without you calling it:"),
        _ => body.say("These files can run without you calling them:"),
    }
    body.list(files.iter().map(|f| format!("{} ({})", f.path, f.when)));
    if pull.is_some() && !(going.is_empty() && unsaved.is_empty()) {
        body.say("If you only change your files:");
    }
    match going.len() {
        0 => {}
        1 => body.say("This file goes to the trash, where you can get it back:"),
        _ => body.say("These files go to the trash, where you can get them back:"),
    }
    body.list(going.iter().cloned());
    if !unsaved.is_empty() {
        body.say("This also saves your own unsaved changes in:");
    }
    body.list(unsaved.iter().cloned());
    if let Some(pull) = pull {
        let choices = review_pull::choices(pull);
        // The last one keeps reviewing: a stray `<CR>` sends nothing.
        let keep = choices.len() - 1;
        return DialogSnapshot::new(FINISH_TITLE, body.paragraphs, choices, keep)
            .with_parts(body.parts)
            .select(keep)
            .of_kind(DialogKind::Caution);
    }
    let nothing = answers.is_some_and(|tally| tally.accepted == 0);
    body.say(if nothing {
        "Finish the review and apply nothing?"
    } else {
        "Apply the review?"
    });
    let kind = if files.is_empty() {
        DialogKind::Plain
    } else {
        DialogKind::Caution
    };
    DialogSnapshot::new(
        FINISH_TITLE,
        body.paragraphs,
        vec![
            DialogChoice::approve(if nothing { "Finish" } else { "Apply" }),
            DialogChoice::new("Keep reviewing", Some('r')),
        ],
        KEEP_REVIEWING,
    )
    .with_parts(body.parts)
    .select(KEEP_REVIEWING)
    .of_kind(kind)
}

/// Carries out the answer to the question at the end of the review of
/// `target`.
pub(crate) fn answer_finish(
    target: FinishTarget,
    resolution: DialogResolution,
    editor: &mut EditorState,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
    config: &RuviConfig,
) {
    let review = target.review;
    let wanted = match target.pull {
        Some(pull) => review_pull::answer(*pull, resolution),
        None if resolution == DialogResolution::Chosen(APPLY) => Finish::Files,
        None => Finish::Nothing,
    };
    match wanted {
        Finish::Nothing => return,
        Finish::Send(pull) => return review_pull::send(review, *pull, modal, services),
        Finish::Edit => return super::pull_text::open(review, editor, services),
        Finish::Files => {}
    }
    if let Some(externals) = services.externals.as_mut()
        && let Some(refused) = externals.plugin_ui_mut().confirm_finish(review, editor)
    {
        modal.set_status_message(Some(refused));
    }
    note_saved(editor, services, config);
    tell_trashed(modal, services);
}

/// Carries out the answer to the "accept file" question.
pub(crate) fn answer_accept_file(
    target: AcceptFileTarget,
    resolution: DialogResolution,
    modal: &mut ModalEngine,
    services: &mut RuntimeServices,
) {
    if resolution == DialogResolution::Chosen(ACCEPT_ALL)
        && let Some(externals) = services.externals.as_mut()
        && let Some(refused) = externals
            .plugin_ui_mut()
            .accept_review_file(target.review, target.file)
    {
        modal.set_status_message(Some(refused));
    }
}

/// After `]c` / `[c`: when the cursor did not move in a review tab, the
/// file has no further change that way, so the review goes on to the next
/// or previous file. `before` is the window and cursor before the jump.
pub(crate) fn after_diff_jump(
    before: (WindowId, CharIdx),
    forward: bool,
    editor: &mut EditorState,
    services: &mut RuntimeServices,
) {
    if (editor.active_window().id, editor.cursor()) != before {
        return;
    }
    if let Some(externals) = services.externals.as_mut() {
        let _ = externals.plugin_ui_mut().review_step_file(editor, forward);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The question names each file and starts on the answer that applies
    /// nothing, so a stray `<CR>` is harmless.
    #[test]
    fn the_finish_question_names_the_files_and_starts_on_keep_reviewing() {
        let file = |path: &str| RunningFile {
            path: path.to_owned(),
            when: "runs at the next build",
        };
        let dialog = finish_dialog(
            &[file("build.rs"), file("macros/src/lib.rs")],
            &[],
            &[],
            None,
            None,
        );
        assert_eq!(dialog.body[1], "build.rs (runs at the next build)");
        assert_eq!(dialog.body[2], "macros/src/lib.rs (runs at the next build)");
        assert_eq!(dialog.selected, KEEP_REVIEWING);
        assert_eq!(dialog.cancel, KEEP_REVIEWING);
        assert_eq!(dialog.choices[APPLY].label, "Apply");
    }

    /// After the last answer the question says what was answered, still
    /// names what runs, and still starts on the answer that applies nothing.
    #[test]
    fn the_question_after_the_last_answer_keeps_the_warning() {
        let tally = Tally {
            accepted: 2,
            rejected: 1,
            pending: 0,
        };
        let build = RunningFile {
            path: "build.rs".to_owned(),
            when: "runs at the next build",
        };
        let dialog = finish_dialog(&[build], &[], &[], Some(tally), None);
        assert_eq!(dialog.body[0], "2 accepted, 1 rejected.");
        assert_eq!(dialog.body[2], "build.rs (runs at the next build)");
        assert_eq!(dialog.selected, KEEP_REVIEWING);
        let plain = finish_dialog(&[], &[], &[], Some(tally), None);
        assert_eq!(plain.body, ["2 accepted, 1 rejected.", "Apply the review?"]);
    }

    /// Changes the user has not saved are named before they are.
    #[test]
    fn the_finish_question_names_the_unsaved_changes_it_saves() {
        let files = ["src/a.rs", "src/b.rs"].map(str::to_owned);
        let one = finish_dialog(&[], &[], &files[..1], None, None);
        let body = [
            "This also saves your own unsaved changes in:",
            "src/a.rs",
            "Apply the review?",
        ];
        assert_eq!(one.body, body);
        assert_eq!(one.selected, KEEP_REVIEWING);
        let two = finish_dialog(&[], &[], &files, None, None);
        assert_eq!(two.body[1..3], files);
    }

    /// Files that go are named, with where to get them back.
    #[test]
    fn the_finish_question_names_what_goes_to_the_trash() {
        let dialog = finish_dialog(&[], &["src/old.rs".to_owned()], &[], None, None);
        let body = [
            "This file goes to the trash, where you can get it back:",
            "src/old.rs",
            "Apply the review?",
        ];
        assert_eq!(dialog.body, body);
        assert_eq!(dialog.selected, KEEP_REVIEWING);
        let paths = ["a/1", "2", "3", "4", "5"].map(Path::new);
        assert_eq!(trashed_message(&paths[..1]), "Moved to the trash: 1");
        assert_eq!(
            trashed_message(&paths),
            "Moved to the trash: 1, 2, 3, 2 more"
        );
    }
}
