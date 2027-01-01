//! Unit tests for the responsive modern statusline layout.

use super::*;

#[test]
fn a_view_shows_only_its_name() {
    let mut view = input(120);
    view.view = true;
    view.git_head = None;
    view.full_path = Some("Chat demo-1");
    view.relative_path = Some("Chat demo-1");
    let text: String = modern_pieces(&view).into_iter().map(|p| p.text).collect();
    assert!(text.contains("Chat demo-1"), "{text:?}");
    assert!(!text.contains("rust") && !text.contains("12:"), "{text:?}");
}

fn input(width: u16) -> ModernInput<'static> {
    ModernInput {
        instead_of_name: None,
        git_counts: GitCounts::default(),
        width,
        active: true,
        mode: "NORMAL",
        macro_recording: None,
        icons: false,
        git_head: Some("main"),
        diagnostics: [0; 4],
        full_path: Some("/home/rue/ruvi/src/main.rs"),
        relative_path: Some("src/main.rs"),
        view: false,
        debug: "",
        dirty: false,
        readonly: false,
        truncated: false,
        large_file_guard: false,
        binary_guard: false,
        encoding_lossy: false,
        filetype: Some("rust"),
        line_ending: LineEnding::Lf,
        size_bytes: 4311,
        search: None,
        line: 12,
        virtual_col: 5,
    }
}

fn line(pieces: &[Piece]) -> String {
    pieces.iter().map(|p| p.text.as_str()).collect()
}

fn roles(pieces: &[Piece], role: Role) -> Vec<&str> {
    let of_role = pieces.iter().filter(|p| p.role == role);
    of_role.map(|p| p.text.as_str()).collect()
}

/// The counts of errors and warnings are blocks after the file's name, with a
/// blank between them; the other two are plain text.
#[test]
fn problems_are_blocks_after_the_name() {
    let mut i = input(150);
    i.diagnostics = [2, 1, 3, 0];
    let pieces = modern_pieces(&i);
    let text = line(&pieces);
    assert!(text.contains("/main.rs  E2   W1  I3 "), "{text:?}");
    assert_eq!(
        roles(&pieces, Role::Problems(DiagnosticSeverity::Error)),
        [" E2 "]
    );
    assert_eq!(
        roles(&pieces, Role::Problems(DiagnosticSeverity::Warn)),
        [" W1 "]
    );
}

#[test]
fn single_severity_problems_keep_their_letter_prefix() {
    let mut errors_only = input(150);
    errors_only.diagnostics = [2, 0, 0, 0];
    let pieces = modern_pieces(&errors_only);
    let text = line(&pieces);
    assert!(text.contains("/main.rs  E2  "), "{text:?}");
    assert_eq!(
        roles(&pieces, Role::Problems(DiagnosticSeverity::Error)),
        [" E2 "]
    );
    assert_eq!(
        roles(&pieces, Role::Problems(DiagnosticSeverity::Warn)),
        [""; 0]
    );

    let mut warns_only = input(150);
    warns_only.diagnostics = [0, 3, 0, 0];
    let pieces = modern_pieces(&warns_only);
    let text = line(&pieces);
    assert!(text.contains("/main.rs  W3  "), "{text:?}");
    assert_eq!(
        roles(&pieces, Role::Problems(DiagnosticSeverity::Error)),
        [""; 0]
    );
    assert_eq!(
        roles(&pieces, Role::Problems(DiagnosticSeverity::Warn)),
        [" W3 "]
    );
}

#[test]
fn git_counts_follow_the_name_each_in_its_color() {
    let mut i = input(150);
    i.git_counts = GitCounts {
        added: 4,
        changed: 0,
        removed: 1,
    };
    let pieces = modern_pieces(&i);
    assert!(line(&pieces).contains("/main.rs  +4 -1 "));
    assert_eq!(roles(&pieces, Role::Git(GitCount::Added)), ["+4"]);
    assert_eq!(roles(&pieces, Role::Git(GitCount::Removed)), ["-1"]);
    assert_eq!(roles(&pieces, Role::Git(GitCount::Changed)), [""; 0]);
}

#[test]
fn wide_window_shows_every_section() {
    let mut i = input(150);
    i.dirty = true;
    i.search = Some((3, 7));
    let pieces = modern_pieces(&i);
    let text = line(&pieces);
    assert_eq!(text_width(&text), 150);
    assert!(
        text.starts_with(" Normal ┃ Git main  /home/rue/ruvi/src/main.rs ● "),
        "{text:?}"
    );
    assert!(
        text.ends_with(" 3/7  rust utf-8[unix] 4.21KiB  12:5  "),
        "{text:?}"
    );
    assert_eq!(pieces[0].role, Role::Mode(ModeKind::Normal));
    assert_eq!(pieces[1].role, Role::Stripe(ModeKind::Normal));
    let last = pieces.last().unwrap();
    assert_eq!(last.role, Role::Mode(ModeKind::Normal));
    assert_eq!(last.text, " 12:5  ");
}

#[test]
fn narrow_window_shortens_and_hides_sections() {
    let mut i = input(80);
    i.search = Some((3, 7));
    let text = line(&modern_pieces(&i));
    assert!(text.starts_with(" N ┃ Git main  src/main.rs "), "{text:?}");
    assert!(text.ends_with(" 3/7  rust  12:5  "), "{text:?}");

    let mut i = input(60);
    i.search = Some((3, 7));
    let text = line(&modern_pieces(&i));
    assert!(text.ends_with(" 3/7  rust  12:5  "), "{text:?}");
    assert_eq!(text_width(&text), 60);

    let text = line(&modern_pieces(&input(30)));
    assert!(text.starts_with(" N ┃ src/main.rs"), "{text:?}");
    assert_eq!(text_width(&text), 30);
}

#[test]
fn narrow_windows_keep_problems_and_search_counts() {
    for width in [30, 50, 70] {
        let mut i = input(width);
        i.diagnostics = [2, 1, 0, 0];
        i.search = Some((3, 7));
        let text = line(&modern_pieces(&i));
        assert_eq!(text_width(&text), usize::from(width), "{width}: {text:?}");
        assert!(text.contains(" E2   W1  "), "{width}: {text:?}");
        assert!(text.contains(" 3/7 "), "{width}: {text:?}");
        assert!(text.ends_with(" 12:5  "), "{width}: {text:?}");
    }
}

/// Whatever there is to say, the pieces fill the bar and nothing more.
#[test]
fn every_width_is_filled_exactly() {
    for width in 0..200 {
        let mut i = input(width);
        i.dirty = true;
        i.diagnostics = [12, 3, 1, 1];
        i.search = Some((3, 7));
        i.macro_recording = Some('a');
        i.debug = "Stopped at line 3";
        i.git_counts = GitCounts {
            added: 4,
            changed: 2,
            removed: 1,
        };
        let text = line(&modern_pieces(&i));
        assert_eq!(text_width(&text), usize::from(width), "{text:?}");
    }
}

#[test]
fn very_narrow_window_keeps_the_location() {
    let mut i = input(40);
    i.git_head = Some("feature/statusline-wide");
    let text = line(&modern_pieces(&i));
    assert_eq!(text_width(&text), 40);
    assert!(text.ends_with(" 12:5  "), "{text:?}");
    assert!(text.contains('<'), "{text:?}");
}

#[test]
fn long_file_name_is_cut_from_the_start() {
    let mut i = input(40);
    i.relative_path = Some("a/very/long/path/to/some/deeply/nested/file.rs");
    let text = line(&modern_pieces(&i));
    assert_eq!(text_width(&text), 40);
    assert!(text.contains(" <"), "{text:?}");
    assert!(text.contains("file.rs "), "{text:?}");
}

#[test]
fn mode_colors_and_labels() {
    assert_eq!(mode_info("INSERT").2, ModeKind::Insert);
    assert_eq!(mode_info("V-BLOCK").0, "V-Block");
    assert_eq!(mode_info("V-BLOCK").1, "V-B");
    assert_eq!(mode_info("COMMAND").2, ModeKind::Command);
    assert_eq!(mode_info("O-PENDING").0, "O-Pending");
    assert_eq!(mode_info("O-PENDING").1, "O");
    assert_eq!(mode_info("O-PENDING").2, ModeKind::Other);
    assert_eq!(mode_info("SELECT").2, ModeKind::Other);
    assert_eq!(mode_info("WEIRD").0, "Weird");
}

#[test]
fn unnamed_buffer_and_no_filetype_and_no_repo() {
    let mut i = input(150);
    i.full_path = None;
    i.relative_path = None;
    i.filetype = None;
    i.git_head = None;
    let pieces = modern_pieces(&i);
    let text = line(&pieces);
    assert!(text.starts_with(" Normal ┃ [No Name] "), "{text:?}");
    assert!(text.ends_with(" 12:5  "), "{text:?}");
    assert!(
        !pieces
            .iter()
            .any(|p| p.role == Role::Devinfo || p.role == Role::Fileinfo)
    );
}

#[test]
fn icons_counts_and_sizes() {
    let mut i = input(150);
    i.icons = true;
    i.search = Some((150, 300));
    i.line_ending = LineEnding::CrLf;
    let text = line(&modern_pieces(&i));
    assert!(text.contains("\u{e725} main"), "{text:?}");
    assert!(text.contains("\u{e7a8} rust utf-8[dos]"), "{text:?}");
    assert!(text.contains(">99/>99"), "{text:?}");
    assert_eq!(format_size(512), "512B");
    assert_eq!(format_size(1536), "1.50KiB");
    assert_eq!(format_size(3 * 1024 * 1024), "3.00MiB");
}

#[test]
fn inactive_window_shows_full_path_on_one_bar() {
    let mut i = input(50);
    i.active = false;
    let pieces = modern_pieces(&i);
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].role, Role::Inactive);
    assert!(pieces[0].text.starts_with("/home/rue/ruvi/src/main.rs "));
    assert_eq!(text_width(&pieces[0].text), 50);
}

#[test]
fn guard_badges_render_for_each_flag() {
    let mut trunc = input(150);
    trunc.readonly = true;
    trunc.truncated = true;
    trunc.large_file_guard = true;
    let text = line(&modern_pieces(&trunc));
    assert!(text.contains("[RO][TRUNC 10MiB]"), "{text:?}");
    assert!(!text.contains("[LARGE]"), "{text:?}");

    let mut large = input(150);
    large.readonly = true;
    large.large_file_guard = true;
    let text = line(&modern_pieces(&large));
    assert!(text.contains("[RO][LARGE]"), "{text:?}");
    assert!(!text.contains("[TRUNC 10MiB]"), "{text:?}");

    let mut bin = input(150);
    bin.readonly = true;
    bin.binary_guard = true;
    let text = line(&modern_pieces(&bin));
    assert!(text.contains("[RO][BIN]"), "{text:?}");

    let mut lossy = input(150);
    lossy.readonly = true;
    lossy.encoding_lossy = true;
    let text = line(&modern_pieces(&lossy));
    assert!(text.contains("[RO][LOSSY]"), "{text:?}");

    let mut all = input(160);
    all.readonly = true;
    all.truncated = true;
    all.large_file_guard = true;
    all.binary_guard = true;
    all.encoding_lossy = true;
    let text = line(&modern_pieces(&all));
    assert!(text.contains("[RO][TRUNC 10MiB][BIN][LOSSY]"), "{text:?}");
}

#[test]
fn classic_statusline_renders_guard_badges_from_snapshot() {
    use crate::ui::UiTheme;
    use crate::ui::grid::CellGrid;
    use crate::ui::render::render_snapshot_to_grid;
    use ruvi_core::editor::EditorState;
    use ruvi_core::statusline::StatuslineStyle;

    let mut editor = EditorState::new();
    let mut settings = editor.statusline_settings().clone();
    settings.style = StatuslineStyle::Classic;
    editor.set_statusline_settings(settings);
    // A full path: a relative one is shown with the current folder, and a long
    // one leaves no room for the badges.
    editor.open_bytes(b"abc\0\xFFdef", Some(std::path::PathBuf::from("/data.bin")));
    let mut snap = editor.render_snapshot("NORMAL", None, None);
    snap.truncated = true;
    if let Some(win) = snap.windows.first_mut() {
        win.truncated = true;
    }

    let mut grid = CellGrid::new(100, 6);
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());
    // Statusline is on row height - 2 (row 4)
    let row_text = grid.row_text(4);
    assert!(
        row_text.contains("[RO] [TRUNC 10MiB] [BIN] [LOSSY]"),
        "{row_text:?}"
    );
}

#[test]
fn modern_statusline_shows_macro_recording_in_wide_and_narrow_panes() {
    for width in [150, 80, 40] {
        let mut i = input(width);
        i.macro_recording = Some('a');
        let pieces = modern_pieces(&i);
        let text = line(&pieces);
        assert_eq!(text_width(&text), usize::from(width), "{width}: {text:?}");
        assert!(text.contains(" REC @a "), "{width}: {text:?}");
        assert!(
            pieces
                .iter()
                .any(|p| p.role == Role::Recording && p.text == " REC @a "),
            "{width}: {pieces:?}"
        );
    }

    // Inactive split panes must not repeat the macro recording badge.
    let mut inactive = input(60);
    inactive.active = false;
    inactive.macro_recording = Some('a');
    let text = line(&modern_pieces(&inactive));
    assert!(!text.contains("REC @a"), "{text:?}");
}

#[test]
fn classic_statusline_shows_macro_recording_on_active_pane_only() {
    use crate::ui::UiTheme;
    use crate::ui::grid::CellGrid;
    use crate::ui::render::{gutter_width, render_snapshot_to_grid};
    use ruvi_core::editor::EditorState;
    use ruvi_core::layout::SplitAxis;
    use ruvi_core::statusline::StatuslineStyle;

    let mut editor = EditorState::new();
    let mut settings = editor.statusline_settings().clone();
    settings.style = StatuslineStyle::Classic;
    editor.set_statusline_settings(settings);
    editor.open_text("hello", None);
    editor.split_active(SplitAxis::Vertical, true);
    editor.sync_visible_viewports(80, 10, gutter_width);

    let mut snap = editor.render_snapshot("NORMAL", None, None);
    snap.macro_recording = Some('a');

    let mut grid = CellGrid::new(80, 10);
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());
    let status_row = grid.row_text(8);
    assert_eq!(
        status_row.matches("REC @a").count(),
        1,
        "expected REC @a only on active split statusline: {status_row:?}"
    );
}

#[test]
fn bottom_row_renders_right_aligned_pending_cmd_without_overlapping() {
    use crate::ui::UiTheme;
    use crate::ui::grid::CellGrid;
    use crate::ui::render::render_snapshot_to_grid;
    use ruvi_core::editor::{CmdlineSnapshot, EditorState};

    let mut editor = EditorState::new();
    editor.open_text("hello", None);

    // 1. Standalone right-aligned pending_cmd on bottom row.
    let mut snap = editor.render_snapshot("O-PENDING", None, None);
    snap.pending_cmd = Some("\"a2d".to_owned());
    let mut grid = CellGrid::new(40, 6);
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());
    let bottom = grid.row_text(5);
    assert!(bottom.ends_with("\"a2d"), "{bottom:?}");
    assert!(
        bottom.starts_with("   "),
        "expected right alignment: {bottom:?}"
    );

    // 2. Short status message + pending_cmd coexist without overwriting each other.
    let mut snap = editor.render_snapshot("NORMAL", None, Some("Saved file"));
    snap.pending_cmd = Some("2g".to_owned());
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());
    let bottom = grid.row_text(5);
    assert!(bottom.starts_with("Saved file"), "{bottom:?}");
    assert!(bottom.ends_with("2g"), "{bottom:?}");

    // 3. Long single-line status message is clipped before the pending_cmd slot.
    let long_msg = "a".repeat(38);
    let mut snap = editor.render_snapshot("NORMAL", None, Some(&long_msg));
    snap.pending_cmd = Some("\"a2d".to_owned());
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());
    let bottom = grid.row_text(5);
    assert!(bottom.ends_with(" \"a2d"), "{bottom:?}");

    // 4. Active cmdline suppresses pending_cmd.
    let cmd = CmdlineSnapshot {
        prompt: ':',
        text: "s/a/b".to_owned(),
        cursor_byte: 5,
        completion: None,
    };
    let mut snap = editor.render_snapshot("COMMAND", Some(cmd), None);
    snap.pending_cmd = Some("2d".to_owned());
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());
    let bottom = grid.row_text(5);
    assert!(bottom.starts_with(":s/a/b"), "{bottom:?}");
    assert!(!bottom.contains("2d"), "{bottom:?}");

    // 5. Active confirm_prompt suppresses pending_cmd.
    let mut snap = editor.render_snapshot("NORMAL", None, None);
    snap.confirm_prompt = Some("Replace? (y/n)".to_owned());
    snap.pending_cmd = Some("2d".to_owned());
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());
    let bottom = grid.row_text(5);
    assert!(bottom.starts_with("Replace? (y/n)"), "{bottom:?}");
    assert!(!bottom.contains("2d"), "{bottom:?}");

    // 6. Multi-line message pager prompt suppresses pending_cmd.
    let mut snap = editor.render_snapshot("NORMAL", None, Some("line1\nline2"));
    snap.pending_cmd = Some("2d".to_owned());
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());
    let bottom = grid.row_text(5);
    assert!(!bottom.contains("2d"), "{bottom:?}");
}

#[test]
fn what_the_debugger_does_follows_the_file_name() {
    let mut i = input(150);
    i.debug = "Stopped at line 3: b == 3";
    let pieces = modern_pieces(&i);
    assert!(line(&pieces).contains("/src/main.rs Stopped at line 3: b == 3 "));
    assert_eq!(text_width(&line(&pieces)), 150);
    i.width = 60;
    assert_eq!(text_width(&line(&modern_pieces(&i))), 60);
}
