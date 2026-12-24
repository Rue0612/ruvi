#![forbid(unsafe_code)]
//! Black-box escape-injection and `BiDi` control-character sanitization tests.

use std::borrow::Cow;
use std::path::PathBuf;

use ruvi_core::editor::{
    CmdlineSnapshot, EditorState, FloatId, FloatSnapshot, ListChars, WindowOptions,
};
use ruvi_tui::tui::FrameSerializer;
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, UiTheme, draw_rounded_box, is_unsafe_control,
    render_snapshot_to_grid, sanitize_char, sanitize_grapheme, sanitize_text, viewport_text_size,
};

const MALICIOUS_PAYLOAD: &str = concat!(
    "\x1b[31mCSI",
    "\x1b[2JCLEAR",
    "\x1b]0;pwned-title\x07OSC",
    "\x1bP1$q\x1b\\DCS",
    "\x00NUL\x07BEL\x08BS\x7fDEL",
    "\u{0080}C1A\u{009B}31mC1CSI\u{009D}0;x\u{009C}C1OSC\u{009F}",
    "\u{202E}RLO\u{2066}LRI\u{2069}PDI\u{061C}ALM\u{200E}LRM\u{200F}RLM",
);

fn assert_grid_contains_no_unsafe_controls(grid: &CellGrid) {
    for (idx, cell) in grid.cells().iter().enumerate() {
        let g = grid.resolve_grapheme(&cell.grapheme);
        assert!(
            !g.chars().any(is_unsafe_control),
            "unsafe control char leaked into CellGrid at cell {idx}: {g:?}"
        );
    }
}

/// Parses every ESC byte in `bytes` and verifies it belongs strictly to
/// `FrameSerializer`'s own framing/SGR/cursor sequences — never injected payloads.
fn assert_serialized_ansi_has_no_injected_sequences(bytes: &[u8]) {
    let text = std::str::from_utf8(bytes).expect("FrameSerializer output must be valid UTF-8");

    // No raw C0 (except ESC 0x1b), DEL, C1, or BiDi characters may exist anywhere.
    for ch in text.chars() {
        if ch == '\x1b' {
            continue;
        }
        assert!(
            !is_unsafe_control(ch),
            "unsafe control/BiDi char {ch:?} leaked into serialized frame"
        );
    }

    // Known-injected payload fragments must never appear as escape sequences.
    assert!(!text.contains("\x1b[31m"));
    assert!(!text.contains("\x1b[2J"));
    assert!(!text.contains("\x1b]0;"));
    assert!(!text.contains("\x1bP"));
    assert!(!text.contains("\x1b\\"));
    assert!(!text.contains('\x07'));
    assert!(!text.contains('\x7f'));

    // Every ESC must start a valid DEC 2026, DECTCEM, DECSCUSR, CUP, or SGR sequence.
    let mut rest = text;
    while let Some(pos) = rest.find('\x1b') {
        let after = &rest[pos + 1..];
        assert!(
            after.starts_with('['),
            "unexpected non-CSI escape sequence in serialized output: {:?}",
            &after[..after.len().min(16)]
        );
        let csi_body = &after[1..];
        let end_idx = csi_body
            .find(|c: char| ('@'..='~').contains(&c))
            .expect("unterminated CSI sequence");
        let seq = &csi_body[..=end_idx];
        let is_allowed = matches!(
            seq,
            "?2026h"
                | "?2026l"
                | "?25l"
                | "?25h"
                | "0m"
                | "1m"
                | "2m"
                | "3m"
                | "4m"
                | "4:3m"
                | "7m"
                | "39m"
                | "49m"
                | "59m"
                | "0 q"
                | "2 q"
                | "4 q"
                | "6 q"
        ) || (seq.ends_with('H')
            && seq[..seq.len() - 1]
                .bytes()
                .all(|b| b.is_ascii_digit() || b == b';'))
            || (seq.starts_with("38;2;") && seq.ends_with('m'))
            || (seq.starts_with("48;2;") && seq.ends_with('m'))
            || (seq.starts_with("58;2;") && seq.ends_with('m'))
            || (seq.starts_with("38;5;") && seq.ends_with('m'))
            || (seq.starts_with("48;5;") && seq.ends_with('m'))
            || (seq.starts_with("58;5;") && seq.ends_with('m'));
        assert!(is_allowed, "unexpected CSI sequence emitted: \\x1b[{seq}");
        rest = &csi_body[end_idx + 1..];
    }
}

#[test]
fn sanitize_helpers_zero_copy_and_escape_all_dangerous_ranges() {
    assert!(matches!(
        sanitize_text("clean_file.rs"),
        Cow::Borrowed("clean_file.rs")
    ));
    assert!(matches!(sanitize_grapheme("🦀"), Cow::Borrowed("🦀")));

    let cleaned = sanitize_text(MALICIOUS_PAYLOAD);
    assert!(!cleaned.chars().any(is_unsafe_control));
    assert!(cleaned.contains("CSI"));
    assert!(cleaned.contains("OSC"));
    assert!(cleaned.contains("<U+202E>RLO"));

    for cp in 0x00u32..=0x1F {
        let ch = char::from_u32(cp).unwrap();
        assert!(is_unsafe_control(ch));
        assert_eq!(sanitize_char(ch), None);
    }
    assert_eq!(sanitize_char('\x7f'), None);
    for cp in 0x80u32..=0x9F {
        let ch = char::from_u32(cp).unwrap();
        assert!(is_unsafe_control(ch));
        assert_eq!(sanitize_char(ch), None);
    }
    for bidi in [
        '\u{061C}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}',
        '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
    ] {
        assert!(is_unsafe_control(bidi));
        assert_eq!(sanitize_char(bidi), None);
    }
}

#[test]
fn injection_across_all_ui_surfaces_never_reaches_grid_or_ansi_stream() {
    let mut editor = EditorState::new();
    let opts = WindowOptions {
        list: true,
        listchars: ListChars {
            tab: "\x1b\u{202E}".into(),
            trail: '\x07',
            nbsp: '\u{009B}',
        },
        ..WindowOptions::default()
    };
    editor.set_window_options(opts.clone());

    // Inject into buffer text AND file name
    let buffer_payload = format!("line0 {MALICIOUS_PAYLOAD}\n\t\u{00A0}line1 ");
    let bad_filename = format!("evil_{MALICIOUS_PAYLOAD}.rs");
    editor.open_text(&buffer_payload, Some(PathBuf::from(bad_filename)));

    let term_cols = 80;
    let term_rows = 16;
    let (vcols, vrows) = viewport_text_size(term_cols, term_rows, 2, &opts);
    editor.set_viewport(vcols, vrows);

    // Inject into float title and float lines
    editor.set_floats(vec![FloatSnapshot {
        id: FloatId(1),
        title: Some(format!("FloatTitle{MALICIOUS_PAYLOAD}")),
        lines: vec![
            format!("FloatLine1{MALICIOUS_PAYLOAD}"),
            format!("FloatLine2{MALICIOUS_PAYLOAD}"),
        ],
        row: 2,
        col: 8,
        width: 50,
        height: 6,
    }]);

    let theme = UiTheme::default();
    let mut grid = CellGrid::new(term_cols, term_rows);
    let mut serializer = FrameSerializer::new();

    // Case 1: Status message injection
    let snap_status = editor.render_snapshot(
        &format!("NORMAL{MALICIOUS_PAYLOAD}"),
        None,
        Some(&format!("Status{MALICIOUS_PAYLOAD}")),
    );
    render_snapshot_to_grid(&snap_status, &mut grid, &theme);
    assert_grid_contains_no_unsafe_controls(&grid);
    let bytes_status = serializer.serialize(&grid);
    assert_serialized_ansi_has_no_injected_sequences(bytes_status);

    // Case 2: Command-line prompt + text injection
    let snap_cmd = editor.render_snapshot(
        "COMMAND",
        Some(CmdlineSnapshot {
            prompt: '\x1b',
            text: format!("e {MALICIOUS_PAYLOAD}"),
            cursor_byte: 5,
            completion: None,
        }),
        None,
    );
    render_snapshot_to_grid(&snap_cmd, &mut grid, &theme);
    assert_grid_contains_no_unsafe_controls(&grid);
    // Unsafe prompt '\x1b' falls back to ':'. The long payload wraps the
    // command line, so the prompt sits on its top row, before "e ".
    assert!(
        (0..term_rows).any(|row| grid.row_text(row).starts_with(":e ")),
        "sanitized ':' prompt not found"
    );
    let bytes_cmd = serializer.serialize(&grid);
    assert_serialized_ansi_has_no_injected_sequences(bytes_cmd);
}

#[test]
fn direct_cell_grid_and_draw_rounded_box_sanitize_control_and_bidi() {
    let mut grid = CellGrid::new(30, 5);
    grid.set_cell(
        0,
        0,
        MALICIOUS_PAYLOAD,
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );
    grid.set_cell_with_char(
        0,
        1,
        '\u{202E}',
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );
    grid.set_cell_with_char(
        0,
        2,
        '\u{009B}',
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );
    draw_rounded_box(
        &mut grid,
        1,
        0,
        28,
        4,
        Some(MALICIOUS_PAYLOAD),
        Color::Rgb(137, 180, 250),
        Color::Reset,
    );

    assert_grid_contains_no_unsafe_controls(&grid);
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 1).unwrap().grapheme),
        " "
    );
    assert_eq!(
        grid.resolve_grapheme(&grid.get(0, 2).unwrap().grapheme),
        " "
    );

    let mut serializer = FrameSerializer::new();
    let bytes = serializer.serialize(&grid);
    assert_serialized_ansi_has_no_injected_sequences(bytes);
}

/// Draws `text` as a file in a window without a gutter or status line.
fn draw_file(text: &str, wrap: bool) -> CellGrid {
    let mut editor = EditorState::new();
    let opts = WindowOptions {
        number: false,
        relativenumber: false,
        signcolumn: false,
        foldcolumn: false,
        wrap,
        ..WindowOptions::default()
    };
    editor.set_window_options(opts.clone());
    editor.open_text(text, None);
    let (cols, rows) = (40, 6);
    let (vcols, vrows) = viewport_text_size(cols, rows, 1, &opts);
    editor.set_viewport(vcols, vrows);
    let mut grid = CellGrid::new(cols, rows);
    let snap = editor.render_snapshot("NORMAL", None, None);
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());
    grid
}

#[test]
fn a_file_shows_the_code_of_an_invisible_character() {
    let theme = UiTheme::default();
    for wrap in [true, false] {
        let grid = draw_file("ab\u{202E}c\u{200B}d e\u{301} \u{2764}\u{FE0F}\n", wrap);
        let row = grid.row_text(0);
        assert!(
            row.starts_with("ab<U+202E>c<U+200B>d e\u{301} \u{2764}\u{FE0F}"),
            "{row:?}"
        );
        let code = grid.get(0, 2).unwrap();
        assert_eq!(
            (code.fg, code.bg),
            (theme.diagnostic_error_fg, theme.diagnostic_error_bg)
        );
        assert_ne!(grid.get(0, 1).unwrap().fg, theme.diagnostic_error_fg);
        assert_ne!(grid.get(0, 10).unwrap().fg, theme.diagnostic_error_fg);
    }
}

#[test]
fn the_command_line_shows_codes_and_puts_the_cursor_after_them() {
    let mut editor = EditorState::new();
    editor.open_text("", None);
    let (cols, rows) = (40, 6);
    editor.set_viewport(cols, rows - 2);
    let text = "e a\u{200B}b";
    let snap = editor.render_snapshot(
        "COMMAND",
        Some(CmdlineSnapshot {
            prompt: ':',
            text: text.to_owned(),
            cursor_byte: text.len() - 1,
            completion: None,
        }),
        None,
    );
    let mut grid = CellGrid::new(cols, rows);
    render_snapshot_to_grid(&snap, &mut grid, &UiTheme::default());
    assert!(grid.row_text(rows - 1).starts_with(":e a<U+200B>b"));
    assert_eq!(grid.cursor_pos(), Some((rows - 1, 12)));
}
