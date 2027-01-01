//! Every text in a box of a built-in theme can be read (WCAG 2.2, AA).

use ruvi_core::diagnostics::DiagnosticSeverity;
use ruvi_core::editor::{CursorFloatSnapshot, FloatInk, FloatSpan, FloatStyle};
use ruvi_core::layout::Rect;
use ruvi_core::overlays::{ContextMenu, DialogChoice, DialogSnapshot, MenuGroup, MenuItem};

use super::*;
use crate::ui::render::cursor_float::render_cursor_float;
use crate::ui::{Block, CellGrid, draw_block, draw_context_menu, render_dialog};

/// Lines and bars say nothing that a text doesn't.
const DRAWING: [&str; 5] = ["", " ", "\u{258e}", "\u{2503}", "\u{2500}"];

fn themes() -> [(&'static str, UiTheme); 2] {
    [
        ("catppuccin-mocha", UiTheme::catppuccin_mocha_transparent()),
        ("high-contrast", UiTheme::high_contrast_transparent()),
    ]
}

fn assert_box_reads(name: &str, draw: impl Fn(&mut CellGrid, &UiTheme)) {
    for (theme_name, theme) in themes() {
        let mut grid = CellGrid::new(80, 24);
        draw(&mut grid, &theme);
        let mut texts = 0;
        for (row, col) in (0..24).flat_map(|row| (0..80).map(move |col| (row, col))) {
            let cell = grid.get(row, col).unwrap();
            let text = grid.resolve_grapheme(&cell.grapheme);
            if DRAWING.contains(&text) || cell.bg == Color::Reset {
                continue;
            }
            texts += 1;
            let found = contrast_ratio(cell.fg, cell.bg);
            assert!(
                found >= WCAG_AA_TEXT,
                "{theme_name}: {text:?} of {name} at {row}:{col} has {found:.2}:1"
            );
        }
        assert!(texts > 0, "{theme_name}: {name} has no text");
    }
}

#[test]
fn the_head_and_the_keys_of_a_box_read() {
    let block = Block {
        title: "Packages",
        beside: "1 of 4",
        keys: &[("Enter", "choose"), ("Esc", "cancel")],
        ..Block::default()
    };
    let area = Rect {
        row: 2,
        col: 2,
        width: 60,
        height: 8,
    };
    assert_box_reads("a box", |grid, theme| {
        draw_block(grid, area, &block, theme);
    });
}

#[test]
fn a_menu_reads() {
    let group = |name, label| MenuGroup::new(name, vec![MenuItem::new(label, "a")]);
    let groups = vec![group(None, "Open"), group(Some("File"), "New")];
    let menu = ContextMenu::new(groups, (0, 0));
    assert_box_reads("a menu", |grid, theme| {
        draw_context_menu(grid, theme, &menu);
    });
}

#[test]
fn a_question_that_must_be_read_first_reads() {
    let lines = (0..60).map(|line| format!("Line {line}")).collect();
    let choices = vec![
        DialogChoice::new("Trust", Some('y')),
        DialogChoice::new("Not now", Some('n')),
    ];
    let dialog = DialogSnapshot::new("Trust this folder?", lines, choices, 1);
    assert_box_reads("a question", |grid, theme| {
        render_dialog(&dialog, grid, theme);
    });
}

#[test]
fn a_list_at_the_cursor_reads_on_every_row() {
    let span = |line, bytes, style| FloatSpan { line, bytes, style };
    let of = |line| {
        [
            span(line, 0..2, FloatStyle::Match),
            span(line, 6..10, FloatStyle::Muted),
        ]
    };
    let lines = (0..40).map(|_| (FloatInk::Plain, "alpha type".to_owned()));
    let float = CursorFloatSnapshot {
        title: String::new(),
        lines: lines.collect(),
        selected: Some(0),
        scroll_offset: 0,
        spans: (0..2).flat_map(of).collect(),
    };
    assert_box_reads("a list", |grid, theme| {
        render_cursor_float(&float, (1, 2), grid, theme);
    });
}

#[test]
fn a_problem_reads() {
    let head = FloatInk::Diagnostic {
        severity: DiagnosticSeverity::Error,
        head: true,
    };
    let float = CursorFloatSnapshot {
        title: String::new(),
        lines: vec![(head, "mismatched types".to_owned())],
        selected: None,
        scroll_offset: 0,
        spans: Vec::new(),
    };
    assert_box_reads("a problem", |grid, theme| {
        render_cursor_float(&float, (1, 2), grid, theme);
    });
}
