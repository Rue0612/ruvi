use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use ruvi_core::editor::EditorState;
use ruvi_modal::{CommandId, KeyCode, KeyModifiers, KeyPress, KeymapRegistry};
use ruvi_tui::ui::{BlockRow, CellGrid, UiTheme};

use super::*;
use crate::plugin::PluginHost;

struct AsyncRig {
    dir: tempfile::TempDir,
    host: PluginHost,
    editor: EditorState,
    registry: KeymapRegistry,
    wakes: Arc<AtomicUsize>,
}

impl AsyncRig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {\n    alpha();\n}\n").unwrap();
        fs::write(root.join("src/lib.rs"), "pub fn beta() {}\n").unwrap();
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_cb = Arc::clone(&wakes);
        let mut host = PluginHost::new();
        host.register(plugin_spec(
            root,
            false,
            PickerLayout::default(),
            Hooks {
                wake: Arc::new(move || {
                    wakes_cb.fetch_add(1, Ordering::Relaxed);
                }),
            },
        ));
        Self {
            dir,
            host,
            editor: EditorState::new(),
            registry: KeymapRegistry::new(),
            wakes,
        }
    }

    fn load_picker(&mut self) {
        assert!(self.host.load(PLUGIN_NAME));
    }

    fn picker(&mut self) -> &mut Picker {
        self.host.get_mut::<Picker>().unwrap()
    }

    fn dispatch(&mut self, cmd: &str) {
        let reqs = self.host.dispatch_command(
            &CommandId::new(cmd),
            &self.editor,
            &self.registry,
            (100, 30),
        );
        assert_eq!(reqs, Some(vec![]));
    }

    fn type_raw(&mut self, text: &str) {
        for ch in text.chars() {
            self.host
                .handle_key(KeyPress::char(ch), &self.editor, &self.registry, (100, 30))
                .expect("picker has focus");
        }
    }

    fn render_screen(&self, cols: u16, rows: u16) -> (CellGrid, String) {
        let mut grid = CellGrid::new(cols, rows);
        self.host.render(&mut grid, &UiTheme::default());
        let screen = (0..rows)
            .map(|r| grid.row_text(r))
            .collect::<Vec<_>>()
            .join("\n");
        (grid, screen)
    }
}

#[test]
fn files_open_shows_indexing_preserves_typing_and_wakes_on_completion() {
    let mut rig = AsyncRig::new();
    rig.load_picker();
    rig.picker().set_worker_paused(true);

    rig.dispatch(FILES_COMMAND);
    let (_, screen) = rig.render_screen(100, 30);
    assert!(screen.contains("Indexing files..."), "{screen}");

    // Typing while indexing is preserved and applied once the scan finishes.
    rig.type_raw("lib");
    assert_eq!(rig.picker().query(), "lib");

    rig.picker().set_worker_paused(false);
    rig.picker().wait_for_idle();

    assert_eq!(rig.picker().visible_files(), ["src/lib.rs"]);
    assert!(rig.wakes.load(Ordering::Relaxed) >= 1);
}

#[test]
fn the_chosen_file_stays_chosen_when_a_scan_ends() {
    let mut rig = AsyncRig::new();
    rig.load_picker();
    rig.dispatch(FILES_COMMAND);
    rig.picker().wait_for_idle();
    rig.picker().close();
    rig.picker().invalidate_all();
    fs::write(rig.dir.path().join("a.rs"), "").unwrap();

    rig.picker().set_worker_paused(true);
    rig.dispatch(FILES_COMMAND);
    rig.picker().move_selection(1);
    rig.picker().set_worker_paused(false);
    rig.picker().wait_for_idle();

    let files = ["a.rs", "src/lib.rs", "src/main.rs"];
    assert_eq!(rig.picker().visible_files(), files);
    assert_eq!(rig.picker().selected(), 2);
}

#[test]
fn grep_shows_indexing_idle_prompt_searching_and_zero_matches() {
    let mut rig = AsyncRig::new();
    rig.load_picker();
    rig.picker().set_grep_debounce(Duration::ZERO);
    rig.picker().set_worker_paused(true);

    rig.dispatch(GREP_COMMAND);
    let (_, screen) = rig.render_screen(100, 30);
    assert!(screen.contains("Indexing files..."), "{screen}");

    // Finish initial file index scan -> idle prompt.
    rig.picker().set_worker_paused(false);
    rig.picker().wait_for_idle();
    let (_, screen) = rig.render_screen(100, 30);
    assert!(screen.contains("Type to search project files"), "{screen}");

    // Pause before typing -> searching state and stale query cancellation.
    rig.picker().set_worker_paused(true);
    rig.type_raw("alpha");
    let (_, screen) = rig.render_screen(100, 30);
    assert!(screen.contains("Searching..."), "{screen}");

    // Replace with a newer query before the worker runs -> only latest wins.
    rig.host
        .handle_key(KeyPress::ctrl('u'), &rig.editor, &rig.registry, (100, 30))
        .unwrap();
    rig.type_raw("beta");
    rig.picker().set_worker_paused(false);
    rig.picker().wait_for_idle();
    assert_eq!(rig.picker().grep_lines(), [("src/lib.rs", 1)]);

    // Query with zero matches renders a clear muted empty state.
    rig.type_raw("_nope");
    rig.picker().wait_for_idle();
    let (_, screen) = rig.render_screen(100, 30);
    assert!(screen.contains("No matches for \"beta_nope\""), "{screen}");
}

#[test]
fn files_zero_matches_renders_muted_message() {
    let mut rig = AsyncRig::new();
    rig.dispatch(FILES_COMMAND);
    rig.picker().wait_for_idle();
    rig.type_raw("doesnotexist");
    let theme = UiTheme::default();
    let (grid, screen) = rig.render_screen(100, 30);
    assert!(
        screen.contains("No matches for \"doesnotexist\""),
        "{screen}"
    );
    let msg_row = (0..30)
        .find(|&r| grid.row_text(r).contains("No matches for"))
        .unwrap();
    let row_text = grid.row_text(msg_row);
    let col = u16::try_from(row_text.chars().position(|c| c == 'N').unwrap()).unwrap();
    assert_eq!(
        grid.get(msg_row, col).unwrap().fg,
        theme.muted_on(theme.block_bg())
    );
}

#[test]
fn long_query_scrolls_horizontally_with_ellipsis_and_never_overlaps_count() {
    let mut rig = AsyncRig::new();
    rig.dispatch(FILES_COMMAND);
    rig.picker().wait_for_idle();

    let long_query = "abcdefghijklmnopqrstuvwxyz0123456789_very_long_tail";
    rig.type_raw(long_query);

    // On a 40x12 terminal the field is much shorter than long_query.
    let (grid, screen) = rig.render_screen(40, 12);
    let input_row = (0..12)
        .find(|&r| grid.row_text(r).contains('…'))
        .unwrap_or_else(|| panic!("expected scrolled input with ellipsis:\n{screen}"));
    let row_text = grid.row_text(input_row);
    assert!(row_text.contains("long_tail"), "{row_text}");
    assert!(row_text.contains("Files  0 of 2"), "{row_text}");

    // The cursor stays in the field, before the list's name.
    let (cur_row, cur_col) = grid.cursor_pos().expect("picker sets cursor");
    assert_eq!(cur_row, input_row);
    let name_byte = row_text.find("Files").unwrap();
    let name_col = u16::try_from(row_text[..name_byte].chars().count()).unwrap();
    assert!(
        cur_col < name_col,
        "cursor {cur_col} overlapped the name at {name_col}"
    );
}

#[test]
fn footer_shows_hints_on_normal_terminals_and_hides_on_tiny_heights() {
    let mut rig = AsyncRig::new();
    rig.dispatch(FILES_COMMAND);
    rig.picker().wait_for_idle();

    let theme = UiTheme::default();
    let (grid, screen) = rig.render_screen(100, 30);
    let expected = "Enter open   Ctrl-n/p move   Ctrl-t tree   Esc close";
    assert!(screen.contains(expected), "{screen}");
    let footer_row = (0..30)
        .find(|&r| grid.row_text(r).contains(expected))
        .unwrap();
    let footer_text = grid.row_text(footer_row);
    let col = u16::try_from(footer_text.chars().position(|c| c == 'E').unwrap()).unwrap();
    assert_eq!(grid.get(footer_row, col).unwrap().fg, theme.dialog_key_fg);

    // Tiny terminals: the keys give way to the list.
    for (w, h) in [(8, 4), (20, 6), (9, 30)] {
        let (_, tiny_screen) = rig.render_screen(w, h);
        if h == 4 {
            assert!(!tiny_screen.contains("Enter open"), "{tiny_screen}");
        }
    }
}

#[test]
fn closing_cancels_in_flight_work_and_debounce_coalesces_grep() {
    let mut rig = AsyncRig::new();
    rig.load_picker();
    rig.picker().set_worker_paused(true);
    rig.dispatch(FILES_COMMAND);

    // Close before worker finishes: resuming must not resurrect results.
    rig.host
        .handle_key(
            KeyPress::new(KeyCode::Esc, KeyModifiers::NONE),
            &rig.editor,
            &rig.registry,
            (100, 30),
        )
        .unwrap();
    rig.picker().set_worker_paused(false);
    rig.picker().wait_for_idle();
    assert!(!rig.picker().is_open());
    assert_eq!(rig.picker().visible_files(), [] as [&str; 0]);

    // Debounce coalesces rapid typing into the final grep query.
    rig.picker().set_grep_debounce(Duration::from_millis(50));
    rig.dispatch(GREP_COMMAND);
    rig.picker().wait_for_idle();
    rig.type_raw("alp");
    rig.type_raw("ha");
    rig.picker().wait_for_idle();
    assert_eq!(rig.picker().grep_lines(), [("src/main.rs", 2)]);
}

#[test]
fn old_grep_results_stay_muted_and_closed_to_enter_until_the_new_ones_arrive() {
    let mut rig = AsyncRig::new();
    rig.load_picker();
    rig.picker().set_grep_debounce(Duration::ZERO);
    rig.dispatch(GREP_COMMAND);
    rig.type_raw("alp");
    rig.picker().wait_for_idle();
    assert_eq!(rig.picker().grep_lines(), [("src/main.rs", 2)]);

    rig.picker().set_worker_paused(true);
    rig.type_raw("h");
    let muted = BlockRow::selected(&UiTheme::default()).bg;
    let muted = UiTheme::default().muted_on(muted);
    let colors = |rig: &AsyncRig| {
        let (grid, screen) = rig.render_screen(100, 30);
        let row = (0..30)
            .find(|&r| grid.row_text(r).contains("src/main.rs:2"))
            .unwrap_or_else(|| panic!("the old result left the screen:\n{screen}"));
        let text = grid.row_text(row);
        let start = text[..text.find("src/main.rs").unwrap()].chars().count();
        let end = text[..text.find("alpha();").unwrap()].chars().count();
        [start, end].map(|col| grid.get(row, u16::try_from(col).unwrap()).unwrap().fg)
    };
    assert_eq!(colors(&rig), [muted, muted]);

    let enter = KeyPress::new(KeyCode::Enter, KeyModifiers::NONE);
    let press = |rig: &mut AsyncRig| {
        rig.host
            .handle_key(enter, &rig.editor, &rig.registry, (100, 30))
            .expect("picker has focus")
    };
    assert_eq!(press(&mut rig), [], "an old result opened");
    assert!(rig.picker().is_open());

    rig.picker().set_worker_paused(false);
    rig.picker().wait_for_idle();
    assert!(!colors(&rig).contains(&muted));
    assert_eq!(press(&mut rig).len(), 1);
}
