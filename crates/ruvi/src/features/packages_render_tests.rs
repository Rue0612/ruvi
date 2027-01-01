use super::tests::{Rig, both_wanted};
use super::*;
use crate::packages::PROGRESS_GROUP;
use ruvi_core::packages::status::State;
use ruvi_modal::KeyCode;
use ruvi_modal::KeyModifiers;
use ruvi_protocols::lsp::progress::ProgressKind;
use ruvi_tui::ui::{CellModifiers, MouseButton, MouseKind};

#[test]
fn an_installed_plugin_missing_from_config_is_labelled_and_not_reinstallable() {
    let mut rig = Rig::new(both_wanted());
    let pkg = rig.dirs.plugins.join("old");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("installed.toml"),
        format!(
            "format = 1\nname = \"old\"\nurl = \"https://example.invalid/old\"\nrev = \"{}\"\n",
            "e".repeat(40)
        ),
    )
    .unwrap();
    rig.open();
    assert_eq!(rig.state_of("old"), State::Unlisted);
    rig.press('G');
    assert!(rig.text().contains("not in config"));
    rig.press('i');
    let notice = rig.screen.notice().unwrap();
    assert!(notice.contains("[plugin.<name>]"), "{notice}");
    rig.press('u');
    let notice = rig.screen.notice().unwrap();
    assert!(notice.contains("nothing to update"), "{notice}");
}

#[test]
fn the_selected_row_is_filled_and_bold_without_a_marker() {
    let rig = languages();
    let theme = UiTheme::default();
    let (grid, text) = screen(&rig, 110, 30);
    assert!(!text.contains('❯'), "{text}");
    let (row, col) = grid.cursor_pos().unwrap();
    assert!(grid.row_text(row).contains("C and C++"), "{text}");
    let cell = grid.get(row, col).unwrap();
    assert_eq!(cell.bg, theme.dialog_selected_bg);
    assert!(cell.modifiers.contains(CellModifiers::BOLD));
    // The fill stops at the list: the details keep their own color.
    assert_eq!(grid.get(row, 100).map(|c| c.bg), Some(theme.float_bg));
}

#[test]
fn a_language_is_one_row_with_its_server_and_the_details_beside() {
    let rig = languages();
    let (_, text) = screen(&rig, 110, 30);
    for want in [
        "Languages",
        "C and C++",
        "✓ clangd",
        "Rust",
        "✓ rust_analyzer",
        "Errors, completion, docs and rename.",
        "Version  23.1.0",
        "crates.io: clangd",
        "X remove",
        "Tab hide details",
    ] {
        assert!(text.contains(want), "{want}:\n{text}");
    }
}

#[test]
fn tab_hides_the_details_and_the_window_narrows_to_the_list() {
    let mut rig = languages();
    let (_, with) = screen(&rig, 110, 30);
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Tab, KeyModifiers::NONE));
    let (_, without) = screen(&rig, 110, 30);
    assert!(!without.contains("Errors, completion"), "{without}");
    for want in ["Tab show details", "X remove", "r go back"] {
        assert!(without.contains(want), "{want}:\n{without}");
    }
    let left = |text: &str| text.lines().find_map(|l| l.find('▎')).unwrap();
    assert!(left(&without) > left(&with), "{with}\n{without}");

    // Opening again follows `[packages] details`.
    rig.screen.close();
    rig.open();
    assert!(screen(&rig, 110, 30).1.contains("Errors, completion"));
    rig.screen.details_at_open = false;
    rig.open();
    assert!(!screen(&rig, 110, 30).1.contains("Errors, completion"));
}

#[test]
fn a_narrow_window_puts_the_details_under_the_list() {
    let rig = languages();
    let (_, text) = screen(&rig, 70, 30);
    let row_of = |needle: &str| text.lines().position(|l| l.contains(needle));
    assert!(
        row_of("Errors, completion") > row_of("✓ rust_analyzer"),
        "{text}"
    );
}

#[test]
fn removing_a_server_of_two_languages_names_them_and_keeps_the_row() {
    let mut rig = languages();
    rig.press('X');
    let (_, prompt) = screen(&rig, 110, 30);
    assert!(
        prompt.contains("Remove server clangd? C and C++ lose it."),
        "{prompt}"
    );
    rig.press('y');
    rig.wait_idle();
    // Still listed, so `r` can bring it back, until the screen closes.
    assert!(screen(&rig, 110, 30).1.contains("C and C++"));
    rig.press('r');
    rig.wait_idle();
    assert_eq!(rig.state_of("clangd"), State::Installed);
    rig.press('X');
    rig.press('y');
    rig.wait_idle();
    rig.screen.close();
    rig.open();
    assert!(!screen(&rig, 110, 30).1.contains("C and C++"));
}

#[test]
fn a_click_on_a_row_selects_it_and_elsewhere_does_nothing() {
    let mut rig = languages();
    let (_, text) = screen(&rig, 110, 30);
    let row = text
        .lines()
        .position(|l| l.contains("✓ rust_analyzer"))
        .unwrap();
    let line = text.lines().nth(row).unwrap();
    let col = line.chars().position(|c| c == 'R').unwrap();
    let click = |row: usize, column: usize| MouseEvent {
        kind: MouseKind::Down(MouseButton::Left),
        row: u16::try_from(row).unwrap(),
        column: u16::try_from(column).unwrap(),
        modifiers: ruvi_tui::ui::KeyModifiers::default(),
    };
    assert!(!rig.screen.mouse(click(0, 0)));
    assert!(rig.screen.mouse(click(row, col)));
    assert_eq!(rig.screen.selected(), 1);
}

fn install_server(dirs: &Dirs, name: &str, version: &str) {
    let pkg = dirs.servers.join(name);
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join(name), "").unwrap();
    std::fs::write(
        pkg.join("server.toml"),
        format!(
            "name = \"{name}\"\nversion = \"{version}\"\nbin = \"{name}\"\n\
             [cargo]\ncrate = \"{name}\"\nversion = \"{version}\"\n"
        ),
    )
    .unwrap();
}

const LANGUAGE_CATALOG: &str = r#"
    [[server]]
    name = "rust_analyzer"
    languages = ["rust"]
    command = ["ruvi-test-no-such-ra"]
    version = "2026-04-01"
    [server.cargo]
    crate = "ra"
    version = "2026-04-01"

    [[server]]
    name = "clangd"
    languages = ["c", "cpp"]
    command = ["ruvi-test-no-such-clangd"]
    version = "23.1.0"
    [server.cargo]
    crate = "clangd"
    version = "23.1.0"
"#;

pub(super) fn languages() -> Rig {
    let mut rig = Rig::with_catalogs(Wanted::default(), LANGUAGE_CATALOG);
    install_server(&rig.dirs, "rust_analyzer", "2026-04-01");
    install_server(&rig.dirs, "clangd", "23.1.0");
    rig.open();
    rig
}

pub(super) fn screen(rig: &Rig, cols: u16, rows: u16) -> (CellGrid, String) {
    let mut grid = CellGrid::new(cols, rows);
    rig.screen.render_into_grid(&mut grid, &UiTheme::default());
    let text = (0..rows)
        .map(|r| grid.row_text(r))
        .collect::<Vec<_>>()
        .join("\n");
    (grid, text)
}

#[test]
fn empty_catalog_transitions_from_loading_to_empty_state() {
    let mut rig = Rig::with_catalogs(Wanted::default(), "");
    // Before refresh completes, `loaded` is false and the header shows loading.
    rig.screen.open = true;
    let loading = rig.text();
    assert!(loading.contains("Reading packages..."), "{loading}");

    // Once `read_entries` completes with zero entries, an empty-state message shows.
    rig.open();
    let empty = rig.text();
    assert!(!empty.contains("Reading packages..."), "{empty}");
    assert!(empty.contains("No packages installed."), "{empty}");
}

#[test]
fn remove_requires_inline_confirmation_and_cancels_on_enter() {
    let mut rig = Rig::new(both_wanted());
    install_server(&rig.dirs, "alpha", "1.0.0");
    rig.open();

    // Pressing `X` prompts in the footer without starting `Job::Remove`.
    rig.press('X');
    assert!(!rig.screen.is_busy());
    assert_eq!(rig.state_of("alpha"), State::Installed);
    let prompt = rig.text();
    assert!(
        prompt.contains("Remove server alpha? [y] confirm, [n/Enter/Esc] cancel"),
        "{prompt}"
    );

    // `n` cancels the confirmation.
    rig.press('n');
    assert_eq!(rig.state_of("alpha"), State::Installed);
    assert!(!rig.text().contains("Remove server alpha?"));

    // `Esc` cancels confirmation without closing `:packages`.
    rig.press('X');
    assert!(rig.text().contains("Remove server alpha?"));
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(rig.screen.is_open());
    assert_eq!(rig.state_of("alpha"), State::Installed);

    // `Enter` cancels confirmation without closing `:packages`.
    rig.press('X');
    assert!(rig.text().contains("Remove server alpha?"));
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(rig.screen.is_open());
    assert!(!rig.screen.is_busy());
    assert!(!rig.text().contains("Remove server alpha?"));
    assert_eq!(rig.state_of("alpha"), State::Installed);

    // Modified `y` (Ctrl+y / Alt+y) does not start removal.
    rig.press('X');
    for key in [
        KeyPress::new(KeyCode::Char('y'), KeyModifiers::CTRL),
        KeyPress::new(KeyCode::Char('y'), KeyModifiers::ALT),
    ] {
        rig.screen.handle_key_inner(key);
        assert!(!rig.screen.is_busy());
        assert!(rig.text().contains("Remove server alpha?"));
    }

    // `y` confirms and starts removal.
    rig.press('y');
    rig.wait_idle();
    assert_eq!(rig.state_of("alpha"), State::Available);
}

#[test]
fn cursor_movement_preserves_notice_until_new_action_or_dismiss() {
    let mut rig = Rig::new(both_wanted());
    install_server(&rig.dirs, "alpha", "1.0.0");
    rig.open();

    // Trigger an error notice on `omega`.
    rig.press('j');
    rig.press('i');
    let expected = rig.screen.notice().expect("error notice");
    assert!(expected.contains("no build of omega"), "{expected}");

    // Cursor movements must keep the notice visible in the footer.
    for key in [
        KeyPress::char('k'),
        KeyPress::char('j'),
        KeyPress::new(KeyCode::Up, KeyModifiers::NONE),
        KeyPress::new(KeyCode::Down, KeyModifiers::NONE),
        KeyPress::char('g'),
        KeyPress::char('G'),
    ] {
        rig.screen.handle_key_inner(key);
        assert_eq!(rig.screen.notice().as_deref(), Some(expected.as_str()));
        assert!(rig.text().contains(&expected));
    }

    // `Esc` dismisses the notice first without closing; second `Esc` closes.
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(rig.screen.is_open());
    assert_eq!(rig.screen.notice(), None);
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(!rig.screen.is_open());
}

#[test]
fn slash_filter_narrows_rows_by_name_kind_or_status_and_clamps_selection() {
    let wanted = Wanted {
        plugins: vec![ruvi_core::packages::plugins::PluginSpec {
            name: "toy".to_owned(),
            url: "https://example.invalid/toy".to_owned(),
            version: Some("1".to_owned()),
            rev: None,
            ..Default::default()
        }],
        servers: vec!["omega".to_owned()],
        ..Wanted::default()
    };
    let mut rig = Rig::new(wanted);
    install_server(&rig.dirs, "alpha", "1.0.0");
    rig.open();
    rig.press('G');
    assert_eq!(rig.screen.selected(), 2);

    // Filter by name: narrows to 1 row and clamps selection from 2 -> 0.
    rig.press('/');
    for ch in "alpha".chars() {
        rig.press(ch);
    }
    assert_eq!(rig.screen.selected(), 0);
    let text = rig.text();
    assert!(text.contains("alpha"), "{text}");
    assert!(!text.contains("Omega"), "{text}");
    assert!(!text.contains("toy"), "{text}");
    assert!(text.contains("[/alpha: 1/3]"), "{text}");

    // `Enter` keeps the filter active; `Esc` clears it.
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(rig.text().contains("[/alpha: 1/3]"));
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(rig.text().contains("Omega"));

    // Filter by kind ("plugin").
    rig.press('/');
    for ch in "plugin".chars() {
        rig.press(ch);
    }
    let by_kind = rig.text();
    assert!(by_kind.contains("toy"), "{by_kind}");
    assert!(!by_kind.contains("alpha"), "{by_kind}");

    // Clear via Esc while typing, then filter by status ("installed").
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
    rig.press('/');
    for ch in "installed".chars() {
        rig.press(ch);
    }
    let by_status = rig.text();
    assert!(by_status.contains("alpha"), "{by_status}");
    assert!(!by_status.contains("Omega"), "{by_status}");
}

#[test]
fn closing_screen_keeps_interactive_job_progress_events_flowing() {
    let mut rig = Rig::new(both_wanted());
    install_server(&rig.dirs, "alpha", "1.0.0");
    rig.open();

    rig.press('X');
    rig.press('y');
    rig.press('q');
    assert!(!rig.screen.is_open());
    rig.wait_idle();

    let events = rig.progress.lock().unwrap().clone();
    assert_eq!(events.len(), 2, "expected Begin and End: {events:?}");
    assert!(events.iter().all(|e| e.server == PROGRESS_GROUP));
    assert!(matches!(events[0].kind, ProgressKind::Begin { .. }));
    assert!(matches!(events[1].kind, ProgressKind::End { .. }));
}

#[test]
fn filter_mode_sets_bar_cursor_and_restores_block_cursor_on_exit_and_confirm() {
    let mut rig = Rig::new(both_wanted());
    install_server(&rig.dirs, "alpha", "1.0.0");
    rig.open();
    let cursor = |rig: &Rig| {
        let (grid, _) = screen(rig, 80, 24);
        let (row, col) = grid.cursor_pos().unwrap();
        (row, col, grid.cursor_shape(), grid.row_text(row))
    };
    let block = ruvi_tui::ui::CursorShape::Block;
    let bar = ruvi_tui::ui::CursorShape::Bar;

    // Browsing parks a Block cursor on the selected row and follows it.
    let (alpha_row, left, shape, line) = cursor(&rig);
    assert!(line.contains("Alpha") && shape == block, "{line}");
    rig.press('j');
    let (_, col, shape, line) = cursor(&rig);
    assert!(line.contains("Omega") && shape == block, "{line}");
    assert_eq!(col, left);
    rig.press('k');

    // `/` puts a Bar cursor right after it, past wide characters too.
    rig.press('/');
    let (footer, col, shape, _) = cursor(&rig);
    assert_eq!((col, shape), (left, bar));
    for ch in ['a', '日'] {
        rig.press(ch);
    }
    assert_eq!(cursor(&rig).1, left + 3);
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Backspace, KeyModifiers::NONE));
    assert_eq!(cursor(&rig).1, left + 1);

    // `Enter` and `Esc` go back to the row.
    for key in [KeyCode::Enter, KeyCode::Esc] {
        rig.screen
            .handle_key_inner(KeyPress::new(key, KeyModifiers::NONE));
        let (row, col, shape, _) = cursor(&rig);
        assert_eq!((row, col, shape), (alpha_row, left, block));
        rig.press('/');
    }

    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));

    // A question parks the Block cursor on itself.
    rig.press('X');
    let (row, col, shape, line) = cursor(&rig);
    assert!(
        row >= footer - 1 && line.contains("Remove server alpha?"),
        "{line}"
    );
    assert_eq!((col, shape), (left - 1, block));
}

#[test]
fn tiny_viewports_render_compact_fallback_and_remain_dismissible() {
    let theme = UiTheme::default();
    for (w, h, expected) in [(19, 7, "Esc/q"), (12, 4, "Esc/q"), (4, 2, "Esc")] {
        let mut rig = Rig::new(both_wanted());
        rig.open();
        let mut grid = CellGrid::new(w, h);
        rig.screen.render_into_grid(&mut grid, &theme);
        let text: String = (0..h).map(|r| grid.row_text(r) + "\n").collect();
        assert!(
            text.contains(expected),
            "{w}x{h} missing {expected:?}:\n{text}"
        );
        assert_eq!(grid.cursor_pos(), Some((0, 0)));
        assert_eq!(grid.cursor_shape(), ruvi_tui::ui::CursorShape::Block);
        rig.screen
            .handle_key_inner(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(
            !rig.screen.is_open(),
            "{w}x{h}: Esc did not close :packages"
        );
    }

    let mut rig = Rig::new(both_wanted());
    rig.open();
    let mut tiny = CellGrid::new(1, 1);
    rig.screen.render_into_grid(&mut tiny, &theme);
    assert_ne!(tiny.row_text(0).trim(), "");
    assert_eq!(tiny.cursor_pos(), Some((0, 0)));
    assert_eq!(tiny.cursor_shape(), ruvi_tui::ui::CursorShape::Block);
    rig.press('q');
    assert!(!rig.screen.is_open());
}

#[test]
fn the_list_and_the_details_read_in_every_theme() {
    let rig = languages();
    crate::features::readable_tests::assert_reads("the packages", |grid, theme| {
        rig.screen.render_into_grid(grid, theme);
    });
}
