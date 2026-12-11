//! Rename (`grn`) and code actions (`gra`): the keys, the code action menu
//! and the application of the servers' edits to the buffers.
//!
//! The servers are asked on the sync thread ([`LspSync`]); this module turns
//! what comes back into editor changes. An [`EditPlan`] is applied to all of
//! its files or to none: every edit is resolved against the text the editor
//! has before the first one is committed. A file that is not open is loaded
//! into a hidden buffer, so the change can be undone there and is written
//! with `:wa`.
//!
//! [`LspSync`]: crate::lsp_sync::LspSync

use std::path::Path;

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{ByteIdx, CharIdx};
use ruvi_core::editor::{BufferId, EditorState, VisualSelectionKind, VisualSelectionSnapshot};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_modal::{KeyCode, KeyPress};
use ruvi_protocols::lsp::edits::resolve_edits;
use ruvi_protocols::lsp::refactor::{ActionItem, EditPlan};

/// Command id of `grn`: ask for the new name on the command line.
pub const RENAME_COMMAND: &str = "lsp.rename";
/// Command id of `gra`: list the code actions.
pub const CODE_ACTION_COMMAND: &str = "lsp.code_action";

/// Longest action title shown in the menu, in characters.
const MENU_TITLE_CHARS: usize = 72;

/// The keys of this module: `(keys, command, normal only, description)`.
const COMMANDS: [(&str, &str, bool, &str); 2] = [
    ("grn", RENAME_COMMAND, true, "LSP: [R]e[n]ame"),
    (
        "gra",
        CODE_ACTION_COMMAND,
        false,
        "LSP: [G]oto Code [A]ction",
    ),
];

/// Binds `grn` (Normal) and `gra` (Normal and Visual).
pub fn register_keymaps(registry: &mut ruvi_modal::KeymapRegistry) {
    use ruvi_modal::{Action, CommandId, KeyScope, Mode, VisualKind};
    for (keys, command, normal_only, desc) in COMMANDS {
        let mut scopes = vec![KeyScope::Global(Mode::Normal)];
        if !normal_only {
            scopes.extend(
                [VisualKind::Char, VisualKind::Line, VisualKind::Block]
                    .map(|kind| KeyScope::Global(Mode::Visual(kind))),
            );
        }
        for scope in scopes {
            let _ =
                registry.bind_notation(scope, keys, Action::Custom(CommandId::new(command)), desc);
        }
    }
}

/// The new name from a `:LspRename {name}` command id.
#[must_use]
pub fn rename_target(command: &str) -> Option<&str> {
    command.strip_prefix(ruvi_modal::LSP_RENAME_TO_PREFIX)
}

/// The command-line text `grn` starts with: the rename command and the word
/// under the cursor, ready to edit.
#[must_use]
pub fn rename_prefill(editor: &EditorState) -> Option<String> {
    let word = ruvi_modal::word_under_cursor(editor.active_buffer(), editor.cursor())?;
    Some(format!("LspRename {word}"))
}

/// The bytes a code action request covers: the Visual selection, or the
/// cursor. A line-wise selection covers its whole lines.
#[must_use]
pub fn request_range(
    editor: &EditorState,
    selection: Option<&VisualSelectionSnapshot>,
) -> (usize, usize) {
    let rope = editor.active_buffer().rope();
    let to_byte = |c: CharIdx| rope.char_to_byte(c.0.min(rope.len_chars()));
    let Some(sel) = selection else {
        let at = to_byte(editor.cursor());
        return (at, at);
    };
    let (first, last) = if sel.anchor <= sel.cursor {
        (sel.anchor, sel.cursor)
    } else {
        (sel.cursor, sel.anchor)
    };
    match sel.kind {
        VisualSelectionKind::Line => {
            let row_of = |c: CharIdx| rope.char_to_line(c.0.min(rope.len_chars()));
            let start = rope.line_to_byte(row_of(first));
            let end_row = row_of(last);
            let end = if end_row + 1 < rope.len_lines() {
                rope.line_to_byte(end_row + 1)
            } else {
                rope.len_bytes()
            };
            (start, end)
        }
        // The selection includes the character under its last end.
        _ => (to_byte(first), to_byte(CharIdx(last.0 + 1))),
    }
}

/// Whether `command` is one of ours (see [`run_command`]).
#[must_use]
pub fn is_refactor_command(command: &str) -> bool {
    command == RENAME_COMMAND || command == CODE_ACTION_COMMAND || rename_target(command).is_some()
}

/// Runs one of our commands. `grn` opens the command line with
/// `:LspRename {word}` for the user to edit; `:LspRename` and `gra` ask the
/// servers. Returns a message to show right away.
pub fn run_command(
    command: &str,
    editor: &mut EditorState,
    modal: &mut ruvi_modal::ModalEngine,
    lsp: Option<&mut crate::lsp_sync::LspSync>,
) -> Option<String> {
    use ruvi_modal::Action;
    if command == RENAME_COMMAND {
        let Some(text) = rename_prefill(editor) else {
            return Some("No identifier under the cursor".to_owned());
        };
        let typed = text.chars().map(Action::CommandInput);
        for action in std::iter::once(Action::EnterCommand).chain(typed) {
            let _ = modal.execute_action(action, editor);
        }
        return None;
    }
    let Some(lsp) = lsp else {
        return Some("Language servers are turned off (lsp = false)".to_owned());
    };
    if let Some(name) = rename_target(command) {
        return lsp.rename(editor, name);
    }
    let selection = modal.visual_selection_snapshot(editor);
    let (start, end) = request_range(editor, selection.as_ref());
    if selection.is_some() {
        let _ = modal.execute_action(Action::ExitVisual, editor);
    }
    lsp.code_actions(editor, start, end)
}

/// What applying an [`EditPlan`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Applied {
    /// Edits made.
    pub edits: usize,
    /// Files changed.
    pub files: usize,
    /// Files that were not open and now hold unsaved changes.
    pub unsaved: usize,
}

impl Applied {
    /// A one-line summary for the command line.
    #[must_use]
    pub fn summary(&self, what: &str) -> String {
        let mut out = format!(
            "{what}: {} change{} in {} file{}",
            self.edits,
            plural(self.edits),
            self.files,
            plural(self.files)
        );
        if self.unsaved > 0 {
            out.push_str(&format!(" ({} not saved, :wa writes them)", self.unsaved));
        }
        out
    }
}

const fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// One file of a plan, resolved against the editor's text.
struct Resolved {
    buffer: BufferId,
    changes: ChangeSet,
}

/// Applies `plan` to the buffers: all of it, or nothing.
///
/// # Errors
/// A message when a file cannot be read, an open file changed since the
/// server looked at it, or the edits do not fit the text.
pub fn apply_plan(editor: &mut EditorState, plan: &EditPlan) -> Result<Applied, String> {
    let mut loaded: Vec<BufferId> = Vec::new();
    match resolve_all(editor, plan, &mut loaded) {
        Ok(resolved) => Ok(commit_all(editor, resolved, loaded.len())),
        Err(why) => {
            for id in loaded {
                let _ = editor.delete_buffer(id, true);
            }
            Err(why)
        }
    }
}

fn resolve_all(
    editor: &mut EditorState,
    plan: &EditPlan,
    loaded: &mut Vec<BufferId>,
) -> Result<Vec<Resolved>, String> {
    let mut resolved = Vec::new();
    for file in &plan.files {
        let open = buffer_for(editor, &file.path);
        let id = match open {
            Some(id) => id,
            None => {
                let id = editor
                    .open_file_hidden(&file.path)
                    .map_err(|err| format!("cannot open {}: {err}", file.path.display()))?;
                loaded.push(id);
                id
            }
        };
        let buf = editor
            .buffer(id)
            .ok_or_else(|| format!("{} is gone", file.path.display()))?;
        if open.is_some() {
            match plan.versions.get(&file.path) {
                Some(version) if *version == buf.version() => {}
                Some(_) => {
                    return Err(format!(
                        "{} changed while the server worked; try again",
                        file.path.display()
                    ));
                }
                None if buf.is_dirty() => {
                    return Err(format!(
                        "{} has changes the language server has not seen",
                        file.path.display()
                    ));
                }
                None => {}
            }
        }
        let edits = resolve_edits(buf.rope(), &file.edits, plan.encoding)
            .map_err(|err| format!("{}: {err}", file.path.display()))?;
        let edits = edits
            .into_iter()
            .map(|e| Edit::new(ByteIdx(e.range.start), ByteIdx(e.range.end), e.new_text))
            .collect();
        let changes = ChangeSet::from_edits(edits, buf.rope())
            .map_err(|err| format!("{}: {err}", file.path.display()))?;
        resolved.push(Resolved {
            buffer: id,
            changes,
        });
    }
    Ok(resolved)
}

fn commit_all(editor: &mut EditorState, resolved: Vec<Resolved>, unsaved: usize) -> Applied {
    let active = editor.active_buffer_id();
    let cursor = editor.cursor();
    let mut applied = Applied {
        edits: 0,
        files: 0,
        unsaved,
    };
    for Resolved { buffer, changes } in resolved {
        let count = changes.edits().len();
        let new_byte = (buffer == active).then(|| {
            let rope = editor.active_buffer().rope();
            map_cursor(&changes, rope.char_to_byte(cursor.0.min(rope.len_chars())))
        });
        let tx = Transaction::new(
            changes,
            (buffer == active).then_some(cursor),
            None,
            None,
            TxOrigin::User,
        );
        if editor.commit_buffer(buffer, tx).is_ok() {
            applied.edits += count;
            applied.files += 1;
            if let Some(byte) = new_byte {
                let rope = editor.active_buffer().rope();
                let byte = byte.min(rope.len_bytes());
                editor.set_cursor(CharIdx(rope.byte_to_char(byte)));
            }
        }
    }
    applied
}

/// Where byte `byte` of the old text is after `changes`. A cursor inside a
/// replaced range keeps its distance from the start of the range, up to the
/// end of the new text (the cursor stays on the renamed word).
fn map_cursor(changes: &ChangeSet, byte: usize) -> usize {
    let mut delta: isize = 0;
    for edit in changes.edits() {
        if byte < edit.start.0 {
            break;
        }
        let shifted = edit.start.0.saturating_add_signed(delta);
        if byte < edit.old_end.0 {
            let mut keep = (byte - edit.start.0).min(edit.replacement.len());
            while !edit.replacement.is_char_boundary(keep) {
                keep -= 1;
            }
            return shifted + keep;
        }
        delta += isize::try_from(edit.replacement.len()).unwrap_or(0)
            - isize::try_from(edit.old_end.0 - edit.start.0).unwrap_or(0);
    }
    byte.saturating_add_signed(delta)
}

/// The open buffer that shows `path`, if any.
fn buffer_for(editor: &EditorState, path: &Path) -> Option<BufferId> {
    editor.buffer_ids().find(|id| {
        editor
            .buffer(*id)
            .and_then(Buffer::path)
            .and_then(|p| std::path::absolute(p).ok())
            .is_some_and(|p| p == path)
    })
}

/// What a key did to the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKey {
    /// Nothing to do, the menu stays.
    Stay,
    /// The menu is redrawn (the selection moved).
    Moved,
    /// The menu closes without a choice.
    Close,
    /// The user chose this entry.
    Pick(usize),
}

/// The code action list on the screen.
#[derive(Clone, Debug)]
pub struct ActionMenu {
    items: Vec<ActionItem>,
    selected: usize,
}

impl ActionMenu {
    /// A menu over `items`, with the first entry selected.
    #[must_use]
    pub fn new(items: Vec<ActionItem>) -> Self {
        Self { items, selected: 0 }
    }

    /// The entry `index`.
    #[must_use]
    pub fn item(&self, index: usize) -> Option<&ActionItem> {
        self.items.get(index)
    }

    /// The float's lines: a number, a marker on the selected entry, the title
    /// and the server when there is more than one.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let several = self.items.iter().any(|i| i.server != self.items[0].server);
        self.items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let marker = if i == self.selected { '>' } else { ' ' };
                let mut title: String = item.title.chars().take(MENU_TITLE_CHARS).collect();
                if item.title.chars().count() > MENU_TITLE_CHARS {
                    title.push('…');
                }
                let server = if several {
                    format!(" [{}]", item.server)
                } else {
                    String::new()
                };
                format!("{marker} {}. {title}{server}", i + 1)
            })
            .collect()
    }

    /// Reads one key: `j`/`k`, the arrows and `<C-n>`/`<C-p>` move, a digit
    /// or `<CR>` chooses, `<Esc>`/`q`/`<C-c>` close. Other keys are ignored.
    pub fn key(&mut self, key: KeyPress) -> MenuKey {
        let ctrl = key.modifiers.ctrl;
        let last = self.items.len().saturating_sub(1);
        match key.code {
            KeyCode::Esc => MenuKey::Close,
            KeyCode::Char('c') if ctrl => MenuKey::Close,
            KeyCode::Char('q') if !ctrl => MenuKey::Close,
            KeyCode::Enter => MenuKey::Pick(self.selected),
            KeyCode::Down => self.step(1, last),
            KeyCode::Up => self.step(-1, last),
            KeyCode::Char('n') if ctrl => self.step(1, last),
            KeyCode::Char('p') if ctrl => self.step(-1, last),
            KeyCode::Char('j') if !ctrl => self.step(1, last),
            KeyCode::Char('k') if !ctrl => self.step(-1, last),
            KeyCode::Char(c @ '1'..='9') if !ctrl => {
                let index = usize::from(u8::try_from(c).unwrap_or(b'1') - b'1');
                if index <= last {
                    MenuKey::Pick(index)
                } else {
                    MenuKey::Stay
                }
            }
            _ => MenuKey::Stay,
        }
    }

    fn step(&mut self, by: isize, last: usize) -> MenuKey {
        let next = self.selected.saturating_add_signed(by).min(last);
        if next == self.selected {
            return MenuKey::Stay;
        }
        self.selected = next;
        MenuKey::Moved
    }
}

#[cfg(test)]
mod tests {
    use ruvi_modal::{KeyModifiers, KeyPress};
    use ruvi_protocols::lsp::PositionEncoding;
    use ruvi_protocols::lsp::lsp_types::{
        CodeAction, CodeActionOrCommand, Position, Range, TextEdit,
    };
    use ruvi_protocols::lsp::refactor::FileEdits;

    use super::*;

    fn item(server: &str, title: &str) -> ActionItem {
        ActionItem {
            server: server.to_owned(),
            title: title.to_owned(),
            action: CodeActionOrCommand::CodeAction(CodeAction {
                title: title.to_owned(),
                ..CodeAction::default()
            }),
        }
    }

    fn press(code: KeyCode) -> KeyPress {
        KeyPress::new(code, KeyModifiers::default())
    }

    fn edit(line: u32, from: u32, to: u32, text: &str) -> TextEdit {
        TextEdit::new(
            Range::new(Position::new(line, from), Position::new(line, to)),
            text.to_owned(),
        )
    }

    fn plan(path: &Path, edits: Vec<TextEdit>, version: Option<u64>) -> EditPlan {
        EditPlan {
            files: vec![FileEdits {
                path: path.to_path_buf(),
                edits,
            }],
            encoding: PositionEncoding::Utf8,
            versions: version
                .map(|v| (path.to_path_buf(), ruvi_core::tx::BufferVersion(v)))
                .into_iter()
                .collect(),
        }
    }

    #[test]
    fn the_menu_moves_picks_and_closes() {
        let mut menu =
            ActionMenu::new(vec![item("a", "One"), item("a", "Two"), item("a", "Three")]);
        assert_eq!(menu.lines()[0], "> 1. One");
        assert_eq!(menu.key(press(KeyCode::Char('j'))), MenuKey::Moved);
        assert_eq!(menu.key(press(KeyCode::Down)), MenuKey::Moved);
        assert_eq!(menu.key(press(KeyCode::Down)), MenuKey::Stay);
        assert_eq!(menu.lines()[2], "> 3. Three");
        assert_eq!(menu.key(press(KeyCode::Char('k'))), MenuKey::Moved);
        assert_eq!(menu.key(press(KeyCode::Enter)), MenuKey::Pick(1));
        assert_eq!(menu.key(press(KeyCode::Char('3'))), MenuKey::Pick(2));
        assert_eq!(menu.key(press(KeyCode::Char('9'))), MenuKey::Stay);
        assert_eq!(menu.key(press(KeyCode::Char('x'))), MenuKey::Stay);
        assert_eq!(menu.key(press(KeyCode::Esc)), MenuKey::Close);
        assert_eq!(menu.key(press(KeyCode::Char('q'))), MenuKey::Close);
    }

    #[test]
    fn the_server_is_named_only_when_there_are_several() {
        let one = ActionMenu::new(vec![item("a", "One"), item("a", "Two")]);
        assert!(!one.lines()[0].contains('['));
        let two = ActionMenu::new(vec![item("a", "One"), item("b", "Two")]);
        assert_eq!(two.lines()[1], "  2. Two [b]");
    }

    #[test]
    fn long_titles_are_cut() {
        let menu = ActionMenu::new(vec![item("a", &"x".repeat(100))]);
        assert!(menu.lines()[0].ends_with('…'));
        assert!(menu.lines()[0].chars().count() < 90);
    }

    #[test]
    fn grn_and_gra_reach_their_commands() {
        use ruvi_modal::{DispatchOutcome, KeySequence, ModalEngine, ScopeContext};
        let run = |keys: &str, visual: bool| {
            let mut engine = ModalEngine::new();
            register_keymaps(engine.registry_mut());
            let mut editor = EditorState::new();
            let id = editor.open_text("fn a() {}\n", None);
            let ctx = ScopeContext::new(id);
            let mut got = None;
            let mut all = KeySequence::parse(if visual { "v" } else { "" })
                .map(|s| s.as_slice().to_vec())
                .unwrap_or_default();
            all.extend(KeySequence::parse(keys).expect("keys").as_slice());
            for kp in all {
                for action in engine.handle_key(kp, &ctx) {
                    if let Ok(DispatchOutcome::Custom(cmd)) =
                        engine.execute_action(action, &mut editor)
                    {
                        got = Some(cmd.as_str().to_owned());
                    }
                }
            }
            got
        };
        assert_eq!(run("grn", false).as_deref(), Some(RENAME_COMMAND));
        assert_eq!(run("gra", false).as_deref(), Some(CODE_ACTION_COMMAND));
        assert_eq!(run("gra", true).as_deref(), Some(CODE_ACTION_COMMAND));
    }

    #[test]
    fn rename_prefills_the_word_and_parses_back() {
        let mut editor = EditorState::new();
        editor.open_text("let counter = 1;\n", None);
        editor.set_cursor(CharIdx(6));
        assert_eq!(
            rename_prefill(&editor).as_deref(),
            Some("LspRename counter")
        );
        assert_eq!(rename_target("lsp.rename_to total"), Some("total"));
        assert_eq!(rename_target("lsp.rename"), None);
    }

    #[test]
    fn the_request_range_is_the_cursor_or_the_selection() {
        let mut editor = EditorState::new();
        editor.open_text("ab\ncd\nef\n", None);
        editor.set_cursor(CharIdx(4));
        assert_eq!(request_range(&editor, None), (4, 4));
        let sel = |kind, a, b| VisualSelectionSnapshot {
            kind,
            anchor: CharIdx(a),
            cursor: CharIdx(b),
            block_want_eol: false,
        };
        // "b" through "c", both included.
        assert_eq!(
            request_range(&editor, Some(&sel(VisualSelectionKind::Char, 4, 1))),
            (1, 5)
        );
        // Whole lines 1 and 2.
        assert_eq!(
            request_range(&editor, Some(&sel(VisualSelectionKind::Line, 4, 7))),
            (3, 9)
        );
    }

    #[test]
    fn a_plan_edits_every_file_and_can_be_undone_per_buffer() {
        let dir = tempfile::tempdir().unwrap();
        let open = dir.path().join("a.rs");
        let hidden = dir.path().join("b.rs");
        std::fs::write(&open, "let old = old;\n").unwrap();
        std::fs::write(&hidden, "use old;\n").unwrap();
        let mut editor = EditorState::new();
        editor.open_file(&open).unwrap();
        editor.set_cursor(CharIdx(11));
        let version = editor.active_buffer().version().0;
        let mut p = plan(
            &open,
            vec![edit(0, 4, 7, "new"), edit(0, 10, 13, "new")],
            Some(version),
        );
        p.files.push(FileEdits {
            path: hidden.clone(),
            edits: vec![edit(0, 4, 7, "new")],
        });
        let done = apply_plan(&mut editor, &p).unwrap();
        assert_eq!(
            done,
            Applied {
                edits: 3,
                files: 2,
                unsaved: 1
            }
        );
        assert_eq!(
            editor.active_buffer().rope().to_string(),
            "let new = new;\n"
        );
        // The cursor stayed on the same text.
        assert_eq!(editor.cursor(), CharIdx(11));
        let other = buffer_for(&editor, &hidden).unwrap();
        assert_eq!(
            editor.buffer(other).unwrap().rope().to_string(),
            "use new;\n"
        );
        assert!(editor.buffer(other).unwrap().is_dirty());
        // The file on disk waits for :wa.
        assert_eq!(std::fs::read_to_string(&hidden).unwrap(), "use old;\n");
    }

    #[test]
    fn a_stale_or_bad_plan_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let open = dir.path().join("a.rs");
        let other = dir.path().join("b.rs");
        std::fs::write(&open, "let x = 1;\n").unwrap();
        std::fs::write(&other, "use x;\n").unwrap();
        let mut editor = EditorState::new();
        editor.open_file(&open).unwrap();
        let version = editor.active_buffer().version().0;

        // The server saw another version of the open file.
        let stale = plan(&open, vec![edit(0, 4, 5, "y")], Some(version + 1));
        let err = apply_plan(&mut editor, &stale).unwrap_err();
        assert!(err.contains("changed while the server worked"), "{err}");

        // The second file's edit is out of order: the first file stays as it was.
        let mut bad = plan(&open, vec![edit(0, 4, 5, "y")], Some(version));
        bad.files.push(FileEdits {
            path: other.clone(),
            edits: vec![edit(0, 0, 2, "a"), edit(0, 1, 3, "b")],
        });
        assert!(apply_plan(&mut editor, &bad).is_err());
        assert_eq!(editor.active_buffer().rope().to_string(), "let x = 1;\n");
        assert!(
            buffer_for(&editor, &other).is_none(),
            "hidden buffer dropped"
        );
    }

    #[test]
    fn the_summary_counts_and_mentions_unsaved_files() {
        let done = Applied {
            edits: 1,
            files: 1,
            unsaved: 0,
        };
        assert_eq!(done.summary("Renamed"), "Renamed: 1 change in 1 file");
        let more = Applied {
            edits: 5,
            files: 3,
            unsaved: 2,
        };
        assert_eq!(
            more.summary("Renamed"),
            "Renamed: 5 changes in 3 files (2 not saved, :wa writes them)"
        );
    }
}
