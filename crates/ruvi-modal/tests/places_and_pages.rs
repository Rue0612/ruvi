#![forbid(unsafe_code)]
//! `gx`, `<C-g>`, `:marks` and `:jumps`: what `oracle/told.rs` can't compare
//! with Neovim, or where Ruvi differs on purpose.

use ruvi_core::editor::{BufferId, EditorState};
use ruvi_modal::{DispatchOutcome, KeySequence, ModalEngine, OPEN_PAGE_COMMAND, ScopeContext};

struct Rig {
    editor: EditorState,
    modal: ModalEngine,
}

impl Rig {
    fn new(text: &str) -> Self {
        let mut editor = EditorState::new();
        editor.open_text(text, None);
        let modal = ModalEngine::new();
        Self { editor, modal }
    }

    /// What the last action of `keys` did, or its error.
    fn keys(&mut self, keys: &str) -> Result<DispatchOutcome, String> {
        let ctx = ScopeContext::new(BufferId(1));
        let mut last = Ok(DispatchOutcome::Continue);
        for &key in KeySequence::parse(keys).unwrap().as_slice() {
            for action in self.modal.handle_key(key, &ctx) {
                last = self.modal.execute_action(action, &mut self.editor);
            }
        }
        last.map_err(|err| err.to_string())
    }

    fn told(&self) -> &str {
        self.modal.status_message().unwrap_or_default()
    }
}

/// The page `gx` asks for in `line`, with the cursor at `column`.
fn page(line: &str, column: usize) -> Option<String> {
    let mut rig = Rig::new(line);
    let keys = format!("{}gx", "l".repeat(column));
    match rig.keys(&keys) {
        Ok(DispatchOutcome::Custom(id)) => {
            let page = id.as_str().strip_prefix(OPEN_PAGE_COMMAND);
            Some(page.unwrap().trim_start().to_owned())
        }
        _ => None,
    }
}

#[test]
fn gx_takes_the_address_at_the_cursor_or_after_it() {
    let two = "see https://a.org/x, or https://b.org.";
    assert_eq!(page(two, 0).as_deref(), Some("https://a.org/x"));
    assert_eq!(page(two, 18).as_deref(), Some("https://a.org/x"));
    assert_eq!(page(two, 19).as_deref(), Some("https://b.org"));
    assert_eq!(page(two, 37), None);
    assert_eq!(page("nothing here", 0), None);
    assert_eq!(page("", 0), None);
    // An address without `https` is not one that Ruvi opens, and says so.
    assert_eq!(page("http://a.org", 0).as_deref(), Some("http://a.org"));
}

#[test]
fn gx_leaves_out_what_is_around_an_address() {
    for (line, address) in [
        ("[text](https://a.org/b)", "https://a.org/b"),
        ("<https://a.org/b>", "https://a.org/b"),
        ("\"https://a.org/b\",", "https://a.org/b"),
        ("(https://a.org/b).", "https://a.org/b"),
        ("https://a.org/b_(c)", "https://a.org/b_(c)"),
        ("(https://a.org/b_(c))", "https://a.org/b_(c)"),
        ("https://a.org/?q=1&r=2#top!", "https://a.org/?q=1&r=2#top"),
        ("`https://a.org`", "https://a.org"),
        ("https://a.org/\u{e9}", "https://a.org/\u{e9}"),
    ] {
        assert_eq!(page(line, 0).as_deref(), Some(address), "{line}");
    }
}

#[test]
fn gx_says_when_there_is_no_address() {
    let error = Rig::new("nothing").keys("gx").unwrap_err();
    assert_eq!(error, "No web address under the cursor");
}

#[test]
fn ctrl_g_tells_the_whole_path_and_the_number_with_a_count() {
    let mut rig = Rig::new("");
    let path = std::env::current_dir().unwrap().join("no-such-file.txt");
    rig.editor.open_file(&path).unwrap();
    let number = rig.editor.active_buffer_id().0;
    rig.keys("<C-g>").unwrap();
    assert_eq!(rig.told(), "\"no-such-file.txt\" --No lines in buffer--");
    rig.keys("1<C-g>").unwrap();
    let whole = format!("\"{}\" --No lines in buffer--", path.display());
    assert_eq!(rig.told(), whole);
    rig.keys("2<C-g>").unwrap();
    assert_eq!(rig.told(), format!("buf {number}: {whole}"));
}

/// They quote the text, so `:messages` doesn't keep them.
#[test]
fn marks_and_jumps_name_the_other_file_and_stay_out_of_the_history() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("other");
    std::fs::write(&path, "secret\n").unwrap();
    let mut rig = Rig::new("one\ntwo\n");
    let first = rig.editor.active_buffer_id().0;
    rig.editor.open_file(&path).unwrap();
    rig.keys("mA").unwrap();
    rig.keys(&format!(":b {first}<CR>")).unwrap();
    rig.keys(":marks A<CR>").unwrap();
    let shown = format!(
        "mark line  col file/text\n A      1    0 {}",
        path.display()
    );
    assert_eq!(rig.told(), shown);
    rig.keys(":jumps<CR>").unwrap();
    assert!(rig.told().contains(&*path.display().to_string()));
    assert!(!rig.modal.message_history().any(|m| m.contains("other")));

    let error = rig.keys(":marks q<CR>").unwrap_err();
    assert!(error.contains("E283: No marks matching \"q\""), "{error}");
}

/// Neovim writes before the last letter here: decision 0143.
#[test]
fn append_after_dollar_goes_to_the_end_of_the_line() {
    for (keys, want) in [
        ("v$AX<Esc>", "ab cdX\nef\n"),
        ("wv$AX<Esc>", "ab cdX\nef\n"),
        ("$v$AX<Esc>", "ab cdX\nef\n"),
        ("V$AX<Esc>", "ab cdX\nef\n"),
        ("vj$AX<Esc>", "ab cd\nefX\n"),
        ("v2$AX<Esc>", "ab cd\nefX\n"),
    ] {
        let mut rig = Rig::new("ab cd\nef\n");
        rig.keys(keys).unwrap();
        assert_eq!(
            rig.editor.active_buffer().rope().to_string(),
            want,
            "{keys}"
        );
    }
}
