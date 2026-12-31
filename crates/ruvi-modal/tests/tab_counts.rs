#![forbid(unsafe_code)]
//! A count before `gt` and `gT`: `3gt` goes to the third tab, and `3gT` goes
//! three tabs back, as in Vim.

use ruvi_core::editor::EditorState;
use ruvi_modal::{KeySequence, ModalEngine, Mode, ScopeContext};

struct Rig {
    engine: ModalEngine,
    editor: EditorState,
}

impl Rig {
    /// Four tabs, with the cursor in the second.
    fn new() -> Self {
        let mut rig = Self {
            engine: ModalEngine::new(),
            editor: EditorState::new(),
        };
        rig.editor.open_text("one two\n", None);
        rig.keys(":tabnew<CR>:tabnew<CR>:tabnew<CR>gTgT");
        assert_eq!((rig.editor.tab_count(), rig.tab()), (4, 2));
        rig
    }

    fn keys(&mut self, keys: &str) {
        let ctx = ScopeContext::new(self.editor.active_buffer_id());
        for &key in KeySequence::parse(keys).expect("keys").as_slice() {
            for action in self.engine.handle_key(key, &ctx) {
                let _ = self.engine.execute_action(action, &mut self.editor);
            }
        }
    }

    /// The number of the current tab, from 1.
    fn tab(&self) -> usize {
        let tabs = self.editor.tab_snapshots();
        tabs.iter().position(|tab| tab.active).unwrap() + 1
    }
}

#[test]
fn gt_with_a_count_goes_to_the_tab_of_that_number() {
    let mut rig = Rig::new();
    for (keys, tab) in [("3gt", 3), ("1gt", 1), ("4gt", 4), ("gt", 1), ("gt", 2)] {
        rig.keys(keys);
        assert_eq!(rig.tab(), tab, "{keys}");
    }
}

#[test]
fn gt_to_a_tab_that_does_not_exist_changes_nothing() {
    let mut rig = Rig::new();
    rig.keys("v5gt");
    assert_eq!(rig.tab(), 2);
    assert!(rig.engine.mode().is_visual());
    rig.keys("3gt");
    assert_eq!((rig.tab(), rig.engine.mode()), (3, Mode::Normal));
}

#[test]
fn gt_backwards_with_a_count_goes_back_that_many_tabs() {
    let mut rig = Rig::new();
    for (keys, tab) in [("3gT", 3), ("2gT", 1), ("4gT", 1)] {
        rig.keys(keys);
        assert_eq!(rig.tab(), tab, "{keys}");
    }
}
