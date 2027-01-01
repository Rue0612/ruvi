use super::*;
use crate::plugin::PluginHost;
use ruvi_core::editor::{EditorState, FloatId};
use ruvi_modal::{CommandId, KeyModifiers, KeymapRegistry};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

struct Rig {
    _dir: tempfile::TempDir,
    root: PathBuf,
    host: PluginHost,
    editor: EditorState,
    registry: KeymapRegistry,
    wakes: Arc<AtomicUsize>,
}

impl Rig {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        for rel in ["src/main.rs", "src/lib.rs", "docs/guide.md", "Cargo.toml"] {
            let p = root.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, "").unwrap();
        }
        fs::write(root.join(".gitignore"), "ignored.txt\n").unwrap();
        fs::write(root.join("ignored.txt"), "").unwrap();
        let wakes = Arc::new(AtomicUsize::new(0));
        let wake_count = Arc::clone(&wakes);
        let mut host = PluginHost::new();
        host.register(plugin_spec(
            root.clone(),
            false,
            PickerLayout::default(),
            Hooks {
                wake: Arc::new(move || {
                    wake_count.fetch_add(1, Ordering::Relaxed);
                }),
            },
        ));
        Self {
            _dir: dir,
            root,
            host,
            editor: EditorState::new(),
            registry: KeymapRegistry::new(),
            wakes,
        }
    }

    fn open_nowait(&mut self) {
        let reqs = self.host.dispatch_command(
            &CommandId::new(FILES_COMMAND),
            &self.editor,
            &self.registry,
            (100, 30),
        );
        assert_eq!(reqs, Some(vec![]));
        self.picker().set_grep_debounce(Duration::ZERO);
    }

    fn open(&mut self) {
        self.open_nowait();
        self.picker().wait_for_idle();
    }

    fn key(&mut self, key: KeyPress) -> Vec<HostRequest> {
        self.host
            .handle_key(key, &self.editor, &self.registry, (100, 30))
            .expect("picker has focus")
    }

    fn open_grep_nowait(&mut self) {
        let reqs = self.host.dispatch_command(
            &CommandId::new(GREP_COMMAND),
            &self.editor,
            &self.registry,
            (100, 30),
        );
        assert_eq!(reqs, Some(vec![]));
        self.picker().set_grep_debounce(Duration::ZERO);
    }

    fn open_grep(&mut self) {
        self.open_grep_nowait();
        self.picker().wait_for_idle();
    }

    fn type_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.key(KeyPress::char(ch));
        }
        self.picker().wait_for_idle();
    }

    fn render_text(&self) -> String {
        let mut grid = CellGrid::new(100, 30);
        self.host.render(&mut grid, &UiTheme::default());
        (0..30)
            .map(|r| grid.row_text(r))
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn picker(&mut self) -> &mut Picker {
        self.host.get_mut::<Picker>().unwrap()
    }
}

fn special(code: KeyCode) -> KeyPress {
    KeyPress::new(code, KeyModifiers::NONE)
}

#[test]
fn nothing_is_loaded_or_scanned_until_the_first_open() {
    let rig = Rig::new();
    assert!(!rig.host.is_loaded(PLUGIN_NAME));
    assert!(!rig.host.has_focus());
}

#[test]
fn opens_with_all_unignored_files_and_filters_as_you_type() {
    let mut rig = Rig::new();
    rig.open();
    assert!(rig.host.has_focus());
    assert_eq!(
        rig.picker().visible_files(),
        ["Cargo.toml", "docs/guide.md", "src/lib.rs", "src/main.rs"]
    );
    rig.type_text("main");
    assert_eq!(rig.picker().visible_files().first(), Some(&"src/main.rs"));
    rig.key(special(KeyCode::Backspace));
    assert_eq!(rig.picker().query(), "mai");
    rig.key(KeyPress::ctrl('u'));
    assert_eq!(rig.picker().visible_files().len(), 4);
}

#[test]
fn enter_opens_the_selected_file_and_closes() {
    let mut rig = Rig::new();
    rig.open();
    rig.type_text("guide");
    let reqs = rig.key(special(KeyCode::Enter));
    assert_eq!(
        reqs,
        vec![HostRequest::OpenFile(rig.root.join("docs/guide.md"))]
    );
    assert!(!rig.host.has_focus());
}

#[test]
fn selection_moves_with_ctrl_n_p_and_stays_in_range() {
    let mut rig = Rig::new();
    rig.open();
    rig.key(KeyPress::ctrl('p'));
    assert_eq!(rig.picker().selected(), 0);
    rig.key(KeyPress::ctrl('n'));
    rig.key(special(KeyCode::Down));
    assert_eq!(rig.picker().selected(), 2);
    for _ in 0..10 {
        rig.key(KeyPress::ctrl('n'));
    }
    assert_eq!(rig.picker().selected(), 3);
    let reqs = rig.key(special(KeyCode::Enter));
    assert_eq!(
        reqs,
        vec![HostRequest::OpenFile(rig.root.join("src/main.rs"))]
    );
}

#[test]
fn ctrl_t_reveals_in_tree_and_esc_closes_without_requests() {
    let mut rig = Rig::new();
    rig.open();
    rig.type_text("lib");
    let reqs = rig.key(KeyPress::ctrl('t'));
    assert_eq!(
        reqs,
        vec![HostRequest::RevealInTree(rig.root.join("src/lib.rs"))]
    );
    rig.open();
    assert_eq!(rig.key(special(KeyCode::Esc)), [] as [_; 0]);
    assert!(!rig.host.has_focus());
}

#[test]
fn no_match_means_enter_does_nothing_and_ctrl_w_deletes_a_word() {
    let mut rig = Rig::new();
    rig.open();
    rig.type_text("zzzz qqq");
    assert_eq!(rig.picker().visible_files(), [] as [&str; 0]);
    assert_eq!(rig.key(special(KeyCode::Enter)), [] as [_; 0]);
    assert!(rig.host.has_focus());
    rig.key(KeyPress::ctrl('w'));
    assert_eq!(rig.picker().query(), "zzzz ");
    rig.key(KeyPress::ctrl('w'));
    assert_eq!(rig.picker().query(), "");
}

#[test]
fn renders_input_list_and_theme_colors_only() {
    let mut rig = Rig::new();
    rig.open();
    rig.type_text("lib");
    let mut grid = CellGrid::new(100, 30);
    let theme = UiTheme::default();
    rig.host.render(&mut grid, &theme);
    let text: Vec<String> = (0..30).map(|r| grid.row_text(r)).collect();
    let joined = text.join("\n");
    assert!(joined.contains("▎  lib "), "{joined}");
    assert!(joined.contains("src/lib.rs"), "{joined}");
    assert!(joined.contains("Files  1 of 4"), "{joined}");
    assert!(!joined.contains("Cargo.toml"), "{joined}");
}

#[test]
fn tiny_terminals_do_not_panic() {
    let mut rig = Rig::new();
    rig.open();
    for (w, h) in [(1, 1), (8, 4), (20, 6), (9, 30)] {
        let mut grid = CellGrid::new(w, h);
        rig.host.render(&mut grid, &UiTheme::default());
    }
}

#[test]
fn closing_frees_the_index() {
    let mut rig = Rig::new();
    rig.open();
    rig.key(special(KeyCode::Esc));
    assert_eq!(rig.picker().visible_files(), [] as [&str; 0]);
}

#[test]
fn reveal_opens_the_tree_on_the_file_with_parents_expanded() {
    let rig = Rig::new();
    let mut tree = super::super::FileTree::new(rig.root.clone(), FloatId(1), false);
    tree.reveal(&rig.root.join("src/lib.rs"));
    assert!(tree.is_open());
    assert_eq!(
        tree.selected_path(),
        Some(rig.root.join("src/lib.rs").as_path())
    );
    let mut outside = super::super::FileTree::new(rig.root.clone(), FloatId(2), false);
    outside.reveal(Path::new("/definitely/elsewhere.rs"));
    assert!(!outside.is_open());
}

#[test]
fn grep_searches_live_and_enter_jumps_to_the_line() {
    let mut rig = Rig::new();
    fs::write(rig.root.join("src/main.rs"), "fn main() {\n    run();\n}\n").unwrap();
    fs::write(rig.root.join("src/lib.rs"), "pub fn run() {}\n").unwrap();
    rig.open_grep();
    assert!(rig.picker().is_grep());
    assert_eq!(rig.picker().grep_lines(), [] as [_; 0]);
    rig.type_text("run");
    assert_eq!(
        rig.picker().grep_lines(),
        [("src/lib.rs", 1), ("src/main.rs", 2)]
    );
    rig.type_text("()");
    assert_eq!(rig.picker().grep_lines().len(), 2);
    rig.type_text(";");
    assert_eq!(rig.picker().grep_lines(), [("src/main.rs", 2)]);
    let reqs = rig.key(special(KeyCode::Enter));
    assert_eq!(
        reqs,
        vec![HostRequest::OpenFileAt {
            path: rig.root.join("src/main.rs"),
            row: 1,
            col: 4,
        }]
    );
    assert!(!rig.host.has_focus());
}

#[test]
fn grep_renders_path_line_and_text_and_files_mode_is_unaffected() {
    let mut rig = Rig::new();
    fs::write(rig.root.join("src/lib.rs"), "    pub fn run() {}\n").unwrap();
    rig.open_grep();
    rig.type_text("run");
    let mut grid = CellGrid::new(100, 30);
    rig.host.render(&mut grid, &UiTheme::default());
    let joined: String = (0..30)
        .map(|r| grid.row_text(r))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(joined.contains("Grep"), "{joined}");
    assert!(joined.contains("src/lib.rs:1  pub fn run() {}"), "{joined}");
    rig.key(special(KeyCode::Esc));
    rig.open();
    assert!(!rig.picker().is_grep());
    assert_eq!(rig.picker().visible_files().len(), 4);
}

#[test]
fn open_is_non_blocking_shows_scanning_status_and_wakes_on_completion() {
    let mut rig = Rig::new();
    rig.open_nowait();
    assert!(rig.host.has_focus());
    let screen = rig.render_text();
    assert!(screen.contains("scanning..."), "{screen}");
    // Typing while scanning is accepted immediately and applied once scan finishes.
    for ch in "guide".chars() {
        rig.key(KeyPress::char(ch));
    }
    assert_eq!(rig.picker().query(), "guide");
    rig.picker().wait_for_idle();
    assert!(rig.wakes.load(Ordering::Relaxed) >= 1);
    assert_eq!(rig.picker().visible_files(), ["docs/guide.md"]);
}

#[test]
fn reopening_same_root_reuses_cache_and_invalidation_refreshes_in_background() {
    let mut rig = Rig::new();
    rig.open();
    let wakes_after_first = rig.wakes.load(Ordering::Relaxed);
    assert!(wakes_after_first >= 1);
    rig.key(special(KeyCode::Esc));

    // Reopening the same root reuses the cached index immediately with no new scan.
    rig.open_nowait();
    assert_eq!(rig.picker().visible_files().len(), 4);
    assert_eq!(rig.wakes.load(Ordering::Relaxed), wakes_after_first);
    rig.key(special(KeyCode::Esc));

    // Adding a file on disk and invalidating triggers a background refresh on next open.
    let added = rig.root.join("src/new_mod.rs");
    fs::write(&added, "pub fn fresh() {}\n").unwrap();
    rig.picker().invalidate_path(&added);
    rig.open_nowait();
    // Cached files are still shown immediately while the refresh runs.
    assert_eq!(rig.picker().visible_files().len(), 4);
    assert!(rig.render_text().contains("scanning..."));
    rig.picker().wait_for_idle();
    assert!(rig.picker().visible_files().contains(&"src/new_mod.rs"));
}

#[test]
fn live_grep_rapid_edits_cancel_stale_jobs_and_show_only_latest_matches() {
    let mut rig = Rig::new();
    fs::write(rig.root.join("src/main.rs"), "alpha\nbeta\ngamma\n").unwrap();
    fs::write(rig.root.join("src/lib.rs"), "alpha\ndelta\n").unwrap();
    rig.open_grep();

    // Send rapid consecutive edits without waiting between keystrokes.
    rig.key(KeyPress::char('a'));
    assert!(rig.render_text().contains("searching..."));
    rig.key(KeyPress::char('l'));
    rig.key(KeyPress::ctrl('u'));
    for ch in "gamma".chars() {
        rig.key(KeyPress::char(ch));
    }
    rig.picker().wait_for_idle();
    assert_eq!(rig.picker().grep_lines(), [("src/main.rs", 3)]);

    // Stale generation results are discarded even if applied directly.
    let stale_applied = rig
        .picker()
        .source_as_mut::<GrepSource>()
        .unwrap()
        .apply_results(
            crate::grep::Needle::new("alpha").unwrap(),
            crate::grep::GrepResults::default(),
            0,
        );
    assert!(!stale_applied);
    assert_eq!(rig.picker().grep_lines(), [("src/main.rs", 3)]);

    // Backspace and Ctrl-W remain non-blocking and update results accurately.
    rig.key(special(KeyCode::Backspace));
    rig.key(KeyPress::ctrl('w'));
    rig.picker().wait_for_idle();
    assert_eq!(rig.picker().query(), "");
    assert_eq!(rig.picker().grep_lines(), [] as [_; 0]);
}

#[test]
fn open_pending_does_not_spawn_worker_thread() {
    let mut rig = Rig::new();
    assert!(rig.host.load(PLUGIN_NAME));
    rig.picker().open_pending(Vec::new());
    assert!(!rig.picker().worker_started());
}

#[test]
fn open_grep_typing_while_scanning_searches_once_scan_completes() {
    let mut rig = Rig::new();
    fs::write(rig.root.join("src/main.rs"), "pub fn target_fn() {}\n").unwrap();
    rig.open_grep_nowait();
    assert!(rig.render_text().contains("scanning..."));
    for ch in "target_fn".chars() {
        rig.key(KeyPress::char(ch));
    }
    rig.picker().wait_for_idle();
    assert_eq!(rig.picker().grep_lines(), [("src/main.rs", 1)]);
}

#[test]
fn selected_row_renders_marker_bold_text_and_keeps_match_color() {
    use ruvi_tui::ui::CellModifiers;

    let mut rig = Rig::new();
    rig.open();
    rig.key(KeyPress::ctrl('n')); // select second item (docs/guide.md)
    let mut grid = CellGrid::new(100, 30);
    let mut theme = UiTheme::default();
    rig.host.render(&mut grid, &theme);

    let find_row = |needle: &str| -> u16 {
        (0..30)
            .find(|&r| grid.row_text(r).contains(needle))
            .unwrap_or_else(|| panic!("{needle} not found"))
    };
    let row0 = find_row("Cargo.toml");
    let row1 = find_row("docs/guide.md");
    let text0 = grid.row_text(row0);
    let text1 = grid.row_text(row1);
    // No marker: the selected row has its own background and bar.
    assert!(text0.contains("▎ Cargo.toml"), "{text0:?}");
    assert!(text1.contains("▎ docs/guide.md"), "{text1:?}");
    let bar_col = u16::try_from(text1.chars().position(|c| c == '▎').unwrap()).unwrap();
    let bar = grid.get(row1, bar_col).unwrap();
    assert_eq!(bar.fg, theme.float_border_fg);
    assert_eq!(bar.bg, theme.dialog_selected_bg);
    assert_eq!(grid.get(row0, bar_col).unwrap().bg, theme.block_bg());

    // Primary filename text ("guide.md") is bold on the selected row; unselected row is not.
    let sel_text_col = u16::try_from(text1.chars().position(|c| c == 'g').unwrap()).unwrap();
    assert!(
        grid.get(row1, sel_text_col)
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );
    let unsel_text_col = u16::try_from(text0.chars().position(|c| c == 'C').unwrap()).unwrap();
    assert_eq!(
        grid.get(row0, unsel_text_col).unwrap().modifiers,
        CellModifiers::NONE
    );

    // Fuzzy match highlights keep their hue on the selected row.
    rig.type_text("lib");
    let mut grid = CellGrid::new(100, 30);
    rig.host.render(&mut grid, &theme);
    let row_lib = (0..30)
        .find(|&r| grid.row_text(r).contains("src/lib.rs"))
        .unwrap();
    let lib_text = grid.row_text(row_lib);
    assert!(lib_text.contains("▎ src/lib.rs"), "{lib_text:?}");
    let l_col = u16::try_from(lib_text.chars().position(|c| c == 'l').unwrap()).unwrap();
    assert_eq!(
        grid.get(row_lib, l_col).unwrap().fg,
        ruvi_tui::ui::BlockRow::selected(&theme).found_fg(theme.statusline_mode_bg)
    );
    theme.boxes.match_fg = Some(theme.fg);
    rig.host.render(&mut grid, &theme);
    assert_eq!(grid.get(row_lib, l_col).unwrap().fg, theme.fg);
}

/// The rows of the screen that the palette covers.
fn palette_rows(rig: &mut Rig, (cols, rows): (u16, u16)) -> Vec<String> {
    let mut grid = CellGrid::new(cols, rows);
    rig.host.render(&mut grid, &UiTheme::default());
    (0..rows)
        .map(|r| grid.row_text(r))
        .filter(|row| row.contains('▎'))
        .collect()
}

#[test]
fn the_palette_is_only_as_tall_as_its_results() {
    let mut rig = Rig::new();
    rig.open();
    let all = palette_rows(&mut rig, (100, 30)).len();
    rig.type_text("lib");
    let one = palette_rows(&mut rig, (100, 30)).len();
    // Four files, then one.
    assert_eq!(all - one, 3);
}

#[test]
fn a_longer_list_says_which_part_is_shown() {
    let mut rig = Rig::new();
    for i in 0..30 {
        fs::write(rig.root.join(format!("f{i:02}.txt")), "").unwrap();
    }
    rig.open();
    let shown = palette_rows(&mut rig, (100, 20)).join("\n");
    assert!(shown.contains("1–7 of 34"), "{shown}");
    for _ in 0..33 {
        rig.key(KeyPress::ctrl('n'));
    }
    let shown = palette_rows(&mut rig, (100, 20)).join("\n");
    assert!(shown.contains("28–34 of 34"), "{shown}");
}
