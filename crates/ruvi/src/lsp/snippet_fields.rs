//! The fields of accepted snippets: `<Tab>` and `<S-Tab>` go through them.
//!
//! Each field is a mark of the buffer, so it follows the text as it is typed.
//! A field that repeats another (`$1` twice) gets its text while it is typed.
//! A snippet accepted inside a field of another is filled first, then the
//! outer one goes on. A snippet ends at its last field, or when the cursor
//! leaves its text.

use std::ops::Range;

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{ByteIdx, CharIdx};
use ruvi_core::editor::{BufferId, EditorState};
use ruvi_core::extmarks::{Extmark, ExtmarkId, Gravity, NamespaceId};
use ruvi_core::tx::{BufferVersion, ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress, ModalEngine, Mode};
use ruvi_protocols::lsp::completion::Accept;
use ruvi_protocols::lsp::snippet::{LAST_STOP, SnippetStop};

/// Marks of the snippets ("SNIP").
const SNIPPET_NAMESPACE: NamespaceId = NamespaceId(0x534e_4950);

/// The snippets being filled, the innermost last.
#[derive(Debug, Default)]
pub(super) struct SnippetFields {
    open: Vec<Filling>,
}

impl SnippetFields {
    /// Goes to the first field of the snippet that was just inserted.
    pub(super) fn start(
        &mut self,
        editor: &mut EditorState,
        modal: &mut ModalEngine,
        accepted: &Accept,
    ) {
        let filling = Filling::new(editor, accepted);
        self.open.push(filling);
        self.go(editor, modal, Direction::First);
    }

    /// `<Tab>` and `<S-Tab>` while a snippet is being filled. `None` for
    /// another key; otherwise whether the screen needs a redraw.
    pub(super) fn key(
        &mut self,
        editor: &mut EditorState,
        modal: &mut ModalEngine,
        key: KeyPress,
    ) -> Option<bool> {
        if self.open.is_empty() || !matches!(modal.mode(), Mode::Insert | Mode::Select) {
            return None;
        }
        let KeyPress { code, modifiers } = key.normalized();
        let plain = modifiers == KeyModifiers::NONE;
        let direction = match code {
            KeyCode::Tab if plain => Direction::Next,
            KeyCode::BackTab if !modifiers.ctrl && !modifiers.alt => Direction::Previous,
            _ => return None,
        };
        Some(self.go(editor, modal, direction))
    }

    /// Takes in what was typed: repeats it where the field is repeated, and
    /// ends the snippets the cursor left. Returns whether the text changed.
    pub(super) fn update(&mut self, editor: &mut EditorState, modal: &ModalEngine) -> bool {
        let mut ended = Vec::new();
        self.open.retain_mut(|filling| {
            let stays = filling.holds_cursor(editor);
            if !stays {
                ended.append(&mut filling.marks());
            }
            stays
        });
        for (buffer, mark) in ended {
            remove_mark(editor, buffer, mark);
        }
        if modal.mode() != Mode::Insert {
            return false;
        }
        let mut changed = false;
        for filling in &mut self.open {
            filling.note_typed_over(editor);
            changed |= filling.repeat_text(editor, modal);
        }
        changed
    }

    fn go(
        &mut self,
        editor: &mut EditorState,
        modal: &mut ModalEngine,
        direction: Direction,
    ) -> bool {
        let Some(filling) = self.open.last_mut() else {
            return false;
        };
        let Some(field) = filling.target(direction) else {
            return false;
        };
        filling.enter(editor, modal, field);
        if filling.fields[field].number == LAST_STOP
            && let Some(done) = self.open.pop()
        {
            for (buffer, mark) in done.marks() {
                remove_mark(editor, buffer, mark);
            }
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    First,
    Next,
    Previous,
}

#[derive(Debug)]
struct Field {
    number: u32,
    parent: Option<usize>,
    /// The cursor goes here; the others repeat its text.
    main: bool,
    /// Its text was typed over with the field around it.
    gone: bool,
    mark: ExtmarkId,
}

/// A snippet being filled.
#[derive(Debug)]
struct Filling {
    buffer: BufferId,
    /// Mark of the whole snippet.
    area: ExtmarkId,
    /// It brought text, so without any left it was undone or deleted.
    has_text: bool,
    /// In the order of the text.
    fields: Vec<Field>,
    /// The field the cursor went to last.
    current: usize,
    /// The text when the current field was selected, until it is typed over.
    selected: Option<BufferVersion>,
    /// The text that the repeated fields are up to date with.
    repeated: BufferVersion,
}

impl Filling {
    fn new(editor: &mut EditorState, accepted: &Accept) -> Self {
        let buffer = editor.active_buffer_id();
        let area = add_mark(editor, &accepted.inserted);
        let stops = accepted.stops.iter();
        let fields = stops.map(|stop: &SnippetStop| Field {
            number: stop.number,
            parent: stop.parent,
            main: stop.main,
            gone: false,
            mark: add_mark(editor, &stop.range),
        });
        let fields = fields.collect();
        Self {
            buffer,
            area,
            has_text: !accepted.inserted.is_empty(),
            fields,
            current: 0,
            selected: None,
            repeated: editor.active_buffer().version(),
        }
    }

    fn marks(&self) -> Vec<(BufferId, ExtmarkId)> {
        let marks = self.fields.iter().map(|field| field.mark);
        marks
            .chain([self.area])
            .map(|mark| (self.buffer, mark))
            .collect()
    }

    /// Whether the snippet's text is still there, with the cursor in it.
    fn holds_cursor(&self, editor: &EditorState) -> bool {
        self.buffer == editor.active_buffer_id()
            && range_of(editor, self.area).is_some_and(|area| {
                !(self.has_text && area.is_empty()) && touches(&area, cursor_byte(editor))
            })
    }

    /// The field to go to: by number, with the last one at the end.
    fn target(&self, direction: Direction) -> Option<usize> {
        let order = |field: &Field| (field.number == LAST_STOP, field.number);
        let now = order(&self.fields[self.current]);
        let fields = self.fields.iter().enumerate();
        let fields = fields.filter(|(_, field)| field.main && !field.gone);
        let fields = fields.map(|(at, field)| (order(field), at));
        let target = match direction {
            Direction::First => fields.min(),
            Direction::Next => fields.filter(|&(order, _)| order > now).min(),
            Direction::Previous => fields.filter(|&(order, _)| order < now).max(),
        };
        target.map(|(_, at)| at)
    }

    fn enter(&mut self, editor: &mut EditorState, modal: &mut ModalEngine, field: usize) {
        self.current = field;
        self.follow_typing(editor);
        let Some(range) = range_of(editor, self.fields[field].mark) else {
            return;
        };
        let buffer = editor.active_buffer();
        let rope = buffer.rope();
        let start = CharIdx(rope.byte_to_char(range.start));
        let end = CharIdx(rope.byte_to_char(range.end));
        self.selected = (start < end).then(|| buffer.version());
        modal.go_to_field(editor, start..end);
    }

    /// Text typed at the edge of the current field belongs to it and to the
    /// fields around it, and to no other.
    fn follow_typing(&self, editor: &mut EditorState) {
        for (at, field) in self.fields.iter().enumerate() {
            let (start, end) = if at == self.current || self.is_inside(self.current, at) {
                (Gravity::Left, Gravity::Right)
            } else if at < self.current {
                (Gravity::Left, Gravity::Left)
            } else {
                (Gravity::Right, Gravity::Right)
            };
            set_gravity(editor, field.mark, start, end);
        }
        let end_of = |mark| range_of(editor, mark).map(|range| range.end);
        let at_the_end = end_of(self.area) == end_of(self.fields[self.current].mark);
        let end = if at_the_end {
            Gravity::Right
        } else {
            Gravity::Left
        };
        set_gravity(editor, self.area, Gravity::Left, end);
    }

    /// Whether field `inner` is part of the text of field `outer`.
    fn is_inside(&self, inner: usize, outer: usize) -> bool {
        let parent = |&at: &usize| self.fields[at].parent;
        std::iter::successors(parent(&inner), parent).any(|at| at == outer)
    }

    /// Typing over a selected field takes the fields inside it away.
    fn note_typed_over(&mut self, editor: &EditorState) {
        if self
            .selected
            .take()
            .is_some_and(|version| version != editor.active_buffer().version())
        {
            self.empty(self.current);
        }
    }

    fn empty(&mut self, outer: usize) {
        for at in 0..self.fields.len() {
            if self.is_inside(at, outer) {
                self.fields[at].gone = true;
            }
        }
    }

    /// Writes the text of the current field, and of those around it, where
    /// they are repeated. It is part of the insert that typed it.
    fn repeat_text(&mut self, editor: &mut EditorState, modal: &ModalEngine) -> bool {
        let version = editor.active_buffer().version();
        if std::mem::replace(&mut self.repeated, version) == version {
            return false;
        }
        let stale = self.stale_repeats(editor);
        if stale.is_empty() {
            return false;
        }
        let edits = stale.iter().map(|(_, range, text)| {
            let (start, end) = (ByteIdx(range.start), ByteIdx(range.end));
            Edit::new(start, end, text.as_str())
        });
        let Ok(changes) = ChangeSet::from_edits(edits.collect(), editor.active_buffer().rope())
        else {
            return false;
        };
        for &(at, ..) in &stale {
            self.empty(at);
            set_gravity(editor, self.fields[at].mark, Gravity::Left, Gravity::Right);
        }
        // What is written beside the current field isn't part of it.
        let current = self.fields[self.current].mark;
        set_gravity(editor, current, Gravity::Right, Gravity::Left);
        let done = commit(editor, modal, changes, range_of(editor, current));
        self.follow_typing(editor);
        self.repeated = editor.active_buffer().version();
        done
    }

    /// The repeated fields whose text is not that of their main one: where
    /// each is and the text it should have.
    fn stale_repeats(&self, editor: &EditorState) -> Vec<(usize, Range<usize>, String)> {
        let rope = editor.active_buffer().rope();
        let mut stale = Vec::new();
        for (main_at, main) in self.fields.iter().enumerate() {
            let typed_in = main_at == self.current || self.is_inside(self.current, main_at);
            if !main.main || main.gone || !typed_in {
                continue;
            }
            let Some(range) = range_of(editor, main.mark) else {
                continue;
            };
            let text = rope.byte_slice(range);
            for (at, field) in self.fields.iter().enumerate() {
                if field.main
                    || field.gone
                    || field.number != main.number
                    || self.is_inside(at, main_at)
                {
                    continue;
                }
                if let Some(range) = range_of(editor, field.mark)
                    && rope.byte_slice(range.clone()) != text
                {
                    stale.push((at, range, text.to_string()));
                }
            }
        }
        stale
    }
}

/// Commits `changes` with the cursor where it was in the text, which is in
/// `field` when it touches it.
fn commit(
    editor: &mut EditorState,
    modal: &ModalEngine,
    changes: ChangeSet,
    field: Option<Range<usize>>,
) -> bool {
    let cursor = cursor_byte(editor);
    let new_cursor = match field.filter(|field| touches(field, cursor)) {
        Some(field) => {
            let start = changes.map_offset(ByteIdx(field.start), Gravity::Right);
            start.0 + (cursor - field.start)
        }
        None => changes.map_offset(ByteIdx(cursor), Gravity::Left).0,
    };
    let before = editor.cursor();
    let group = modal.insert_undo_group();
    let tx = Transaction::new(changes, Some(before), None, group, TxOrigin::InsertGroup);
    if editor.commit_active(tx).is_err() {
        return false;
    }
    let rope = editor.active_buffer().rope();
    let cursor = CharIdx(rope.byte_to_char(new_cursor.min(rope.len_bytes())));
    editor.set_cursor(cursor);
    true
}

fn touches(range: &Range<usize>, at: usize) -> bool {
    (range.start..=range.end).contains(&at)
}

fn cursor_byte(editor: &EditorState) -> usize {
    let rope = editor.active_buffer().rope();
    rope.char_to_byte(editor.cursor().0.min(rope.len_chars()))
}

fn add_mark(editor: &mut EditorState, range: &Range<usize>) -> ExtmarkId {
    let mark = Extmark {
        id: ExtmarkId(0),
        ns: SNIPPET_NAMESPACE,
        start: ByteIdx(range.start),
        end: Some(ByteIdx(range.end)),
        start_gravity: Gravity::Left,
        end_gravity: Gravity::Right,
        hl_group: None,
        virt_text: None,
    };
    let buffer = editor.active_buffer_id();
    editor
        .buffer_mut(buffer)
        .map(|buffer| buffer.extmarks_mut().insert(mark))
        .unwrap_or_default()
}

fn remove_mark(editor: &mut EditorState, buffer: BufferId, mark: ExtmarkId) {
    if let Some(buffer) = editor.buffer_mut(buffer) {
        buffer.extmarks_mut().remove(mark);
    }
}

fn set_gravity(editor: &mut EditorState, mark: ExtmarkId, start: Gravity, end: Gravity) {
    let buffer = editor.active_buffer_id();
    let Some(marks) = editor.buffer_mut(buffer).map(Buffer::extmarks_mut) else {
        return;
    };
    if let Some(mut mark) = marks.remove(mark) {
        mark.start_gravity = start;
        mark.end_gravity = end;
        marks.insert(mark);
    }
}

/// The bytes of `mark` in the active buffer, when they are in its text.
fn range_of(editor: &EditorState, mark: ExtmarkId) -> Option<Range<usize>> {
    let buffer = editor.active_buffer();
    let mark = buffer.extmarks().get(mark)?;
    let range = mark.start.0..mark.end?.0;
    (range.end <= buffer.rope().len_bytes()).then_some(range)
}

#[cfg(test)]
#[path = "snippet_fields_tests.rs"]
mod tests;
