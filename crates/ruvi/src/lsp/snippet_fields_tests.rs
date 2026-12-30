//! Filling in the fields of a snippet.

use ruvi_modal::{KeySequence, indent_step};
use ruvi_protocols::lsp::PositionEncoding;
use ruvi_protocols::lsp::completion::accept;
use ruvi_protocols::lsp::lsp_types::{CompletionItem, InsertTextFormat};

use super::*;
use crate::build_scope_context;

struct Rig {
    editor: EditorState,
    modal: ModalEngine,
    fields: SnippetFields,
}

impl Rig {
    /// `text` with the cursor after its `|`, in Insert mode.
    fn new(text: &str) -> Self {
        let at = text.find('|').unwrap();
        let mut editor = EditorState::new();
        editor.open_text(&text.replacen('|', "", 1), None);
        let mut rig = Self {
            editor,
            modal: ModalEngine::new(),
            fields: SnippetFields::default(),
        };
        rig.editor.set_cursor(CharIdx(text[..at].chars().count()));
        rig.press("i");
        rig
    }

    fn accept(&mut self, snippet: &str) {
        let item = CompletionItem {
            insert_text: Some(snippet.to_owned()),
            insert_text_format: Some(InsertTextFormat::SNIPPET),
            ..CompletionItem::default()
        };
        let editor = &mut self.editor;
        let rope = editor.active_buffer().rope().clone();
        let cursor = cursor_byte(editor);
        let step = indent_step(editor);
        let accepted = accept(&item, &rope, cursor, &step, PositionEncoding::Utf8).unwrap();
        let edits = accepted.edits.iter().map(|e| {
            let (start, end) = (ByteIdx(e.range.start), ByteIdx(e.range.end));
            Edit::new(start, end, e.new_text.as_str())
        });
        let changes = ChangeSet::from_edits(edits.collect(), &rope).unwrap();
        let before = Some(editor.cursor());
        let tx = Transaction::new(changes, before, None, None, TxOrigin::User);
        editor.commit_active(tx).unwrap();
        self.fields.start(editor, &mut self.modal, &accepted);
    }

    fn press(&mut self, keys: &str) {
        for &key in KeySequence::parse(keys).unwrap().as_slice() {
            self.fields.update(&mut self.editor, &self.modal);
            let taken = self.fields.key(&mut self.editor, &mut self.modal, key);
            if taken.is_none() {
                let ctx = build_scope_context(&self.editor);
                for action in self.modal.handle_key(key, &ctx) {
                    self.modal.execute_action(action, &mut self.editor).unwrap();
                }
            }
        }
        self.fields.update(&mut self.editor, &self.modal);
    }

    /// The text with `|` at the cursor, or `[` and `]` around a selection.
    fn shown(&self) -> String {
        let mut text = self.editor.active_buffer().rope().to_string();
        let at = |char: CharIdx| self.editor.active_buffer().rope().char_to_byte(char.0);
        if let Some(selection) = self.modal.visual_selection_snapshot(&self.editor) {
            let (start, end) = (at(selection.anchor), at(selection.cursor));
            let last = text[end..].chars().next().map_or(0, char::len_utf8);
            text.insert(end + last, ']');
            text.insert(start, '[');
        } else {
            text.insert(at(self.editor.cursor()), '|');
        }
        text
    }

    fn check(&mut self, keys: &str, shown: &str) {
        self.press(keys);
        assert_eq!(self.shown(), shown, "after {keys:?}");
    }

    fn marks(&self) -> usize {
        self.editor.active_buffer().extmarks().len()
    }
}

#[test]
fn tab_goes_through_the_fields_and_types_a_tab_after_the_last() {
    let mut rig = Rig::new("x = |;\n");
    rig.accept("add(${1:left}, ${2:right})$0");
    rig.check("", "x = add([left], right);\n");
    rig.check("one", "x = add(one|, right);\n");
    rig.check("<Tab>", "x = add(one, [right]);\n");
    rig.check("<S-Tab>", "x = add([one], right);\n");
    rig.check("<S-Tab>", "x = add([one], right);\n");
    rig.check("<Tab>é<Tab>", "x = add(one, é)|;\n");
    assert_eq!(rig.marks(), 0, "a filled snippet leaves nothing behind");
    rig.check("<Tab>", "x = add(one, é) |;\n");
}

#[test]
fn fields_side_by_side_keep_to_themselves() {
    let mut rig = Rig::new("|\n");
    rig.accept("$1${2:b}$3");
    rig.check("one<Tab>", "one[b]\n");
    rig.check("two<Tab>", "onetwo|\n");
    rig.check("three<S-Tab>", "one[two]three\n");
    rig.check("<S-Tab>", "[one]twothree\n");
}

#[test]
fn a_repeated_field_gets_the_text_while_it_is_typed() {
    let mut rig = Rig::new("|\n");
    rig.accept("for $1 = 0; ${1:i} < $2; $1++ {$0}");
    rig.check("", "for i = 0; [i] < ; i++ {}\n");
    rig.check("né", "for né = 0; né| < ; né++ {}\n");
    rig.check("<BS><BS>", "for  = 0; | < ; ++ {}\n");
    rig.check("k<Tab>9<Tab>", "for k = 0; k < 9; k++ {|}\n");
    // One `u` takes back a field and where it is repeated.
    rig.check("<Esc>uu", "for i = 0; |i < ; i++ {}\n");
}

#[test]
fn a_repeated_field_beside_the_current_one_does_not_grow_it() {
    let mut rig = Rig::new("|\n");
    rig.accept("$1$1");
    rig.check("abc", "abc|abc\n");
}

#[test]
fn typing_over_a_field_takes_the_fields_inside_it_away() {
    let mut rig = Rig::new("|\n");
    rig.accept("${1:Vec<${2:u8}>} $3");
    rig.check("", "[Vec<u8>] \n");
    rig.check("<Tab>", "Vec<[u8]> \n");
    rig.check("i<Tab>", "Vec<i> |\n");

    let mut rig = Rig::new("|\n");
    rig.accept("${1:Vec<${2:u8}>} $3");
    rig.check("x<Tab>", "x |\n");
}

#[test]
fn a_snippet_inside_a_field_is_filled_first() {
    let mut rig = Rig::new("|\n");
    rig.accept("f(${1:a}, ${2:b})$0");
    rig.press("g");
    rig.accept("go(${1:n})$0");
    rig.check("", "f(go([n]), b)\n");
    rig.check("1<Tab>", "f(go(1)|, b)\n");
    rig.check("<Tab>", "f(go(1), [b])\n");
    rig.check("<S-Tab>", "f([go(1)], b)\n");
}

#[test]
fn a_snippet_ends_when_the_cursor_leaves_it() {
    let mut rig = Rig::new("|\nend\n");
    rig.accept("f(${1:a}, ${2:b})");
    rig.check("<Esc>jA", "f(a, b)\nend|\n");
    assert_eq!(rig.marks(), 0);
    rig.check("<Tab>", "f(a, b)\nend     |\n");
}

#[test]
fn a_snippet_goes_on_after_normal_mode_inside_it() {
    let mut rig = Rig::new("|\n");
    rig.accept("f(${1:a}, ${2:b})");
    rig.check("x<Esc>", "f(|x, b)\n");
    rig.check("a<Tab>", "f(x, [b])\n");
}

#[test]
fn an_undone_snippet_ends() {
    // Why: its marks would stay on text that has nothing to do with it.
    let mut rig = Rig::new("one |two\n");
    rig.accept("f(${1:a}, ${2:b})");
    rig.check("<Esc>u", "one |two\n");
    assert_eq!(rig.marks(), 0);
}

#[test]
fn a_snippet_without_fields_leaves_the_cursor_at_its_end() {
    let mut rig = Rig::new("|;\n");
    rig.accept("new($0)");
    rig.check("x", "new(x|);\n");
    assert_eq!(rig.marks(), 0);
}
