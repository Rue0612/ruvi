use super::tests::Rig;
use super::*;
use ruvi_modal::KeyModifiers;
use ruvi_tui::ui::{CellModifiers, SELECTION_GLYPH};

#[test]
fn an_installed_plugin_missing_from_config_is_labelled_and_not_reinstallable() {
    let mut rig = Rig::new(Wanted::default());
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
    assert!(rig.text().contains("not in config"));
    rig.press('G');
    rig.press('i');
    let notice = rig.screen.notice().unwrap();
    assert!(notice.contains("[plugin.<name>]"), "{notice}");
    rig.press('u');
    let notice = rig.screen.notice().unwrap();
    assert!(notice.contains("nothing to update"), "{notice}");
}

#[test]
fn selected_package_renders_marker_bold_name_and_aligned_columns() {
    let mut rig = Rig::new(Wanted::default());
    rig.open();
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(110, 30);
    rig.screen.render_into_grid(&mut grid, &theme);

    let find_row = |needle: &str| -> u16 {
        (0..30)
            .find(|&r| grid.row_text(r).contains(needle))
            .unwrap_or_else(|| panic!("{needle} not found"))
    };
    let row_sel = find_row("alpha");
    let row_unsel = find_row("omega");
    let text_sel = grid.row_text(row_sel);
    let text_unsel = grid.row_text(row_unsel);

    assert!(text_sel.contains("│❯ alpha"), "{text_sel:?}");
    assert!(text_unsel.contains("│  omega"), "{text_unsel:?}");

    let marker_col = u16::try_from(text_sel.chars().position(|c| c == '❯').unwrap()).unwrap();
    let marker = grid.get(row_sel, marker_col).unwrap();
    assert_eq!(grid.resolve_grapheme(&marker.grapheme), SELECTION_GLYPH);
    assert_eq!(marker.fg, theme.dialog_key_fg);
    assert_eq!(marker.bg, theme.cursorline_bg);
    assert!(marker.modifiers.contains(CellModifiers::BOLD));

    // Name is bold on selected row, non-bold on unselected row, and aligned.
    let alpha_col = u16::try_from(text_sel.find("alpha").unwrap()).unwrap();
    let omega_col = u16::try_from(text_unsel.find("omega").unwrap()).unwrap();
    assert_eq!(
        text_sel[..usize::from(alpha_col)].chars().count(),
        text_unsel[..usize::from(omega_col)].chars().count()
    );
    let alpha_cell_col = u16::try_from(text_sel[..usize::from(alpha_col)].chars().count()).unwrap();
    assert!(
        grid.get(row_sel, alpha_cell_col)
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );
    assert_eq!(
        grid.get(row_unsel, alpha_cell_col).unwrap().modifiers,
        CellModifiers::NONE
    );

    // Kind and state columns do not overlap the name.
    assert!(
        text_sel.contains("server") && text_sel.contains("not installed"),
        "{text_sel:?}"
    );
    assert!(
        text_unsel.contains("server") && text_unsel.contains("no build for this platform"),
        "{text_unsel:?}"
    );
}

pub(super) fn install_server(dirs: &Dirs, name: &str, version: &str) {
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

const NARROW_CATALOG: &str = r#"
    [[server]]
    name = "typescript_language_server"
    command = ["ruvi-test-no-such-tsls"]
    version = "0.3.2100-alpha.1"
    [server.cargo]
    crate = "tsls"
    version = "0.3.2100-alpha.1"

    [[server]]
    name = "rust_analyzer"
    command = ["ruvi-test-no-such-ra"]
    version = "2026-04-01-dev"
    [server.cargo]
    crate = "ra"
    version = "2026-04-01-dev"

    [[server]]
    name = "omega"
    command = ["ruvi-test-no-such-omega"]
    version = "1.0.0"
"#;

#[test]
fn narrow_80x24_layout_reserves_version_columns_without_overlap_or_border_clip() {
    let mut rig = Rig::with_catalogs(Wanted::default(), NARROW_CATALOG);
    install_server(&rig.dirs, "typescript_language_server", "0.3.2100-alpha.1");
    install_server(&rig.dirs, "rust_analyzer", "2026-04-01-dev");
    rig.open();

    let mut grid = CellGrid::new(80, 24);
    rig.screen.render_into_grid(&mut grid, &UiTheme::default());
    let rows: Vec<String> = (0..24).map(|r| grid.row_text(r)).collect();

    let tsls_row = rows
        .iter()
        .find(|r| r.contains("typescript_language_server"))
        .unwrap_or_else(|| panic!("tsls row missing:\n{}", rows.join("\n")));
    assert!(tsls_row.contains("srv"), "{tsls_row:?}");
    assert!(tsls_row.contains("installed"), "{tsls_row:?}");
    // At least 12 characters of the 16-char version string must be visible.
    assert!(tsls_row.contains("0.3.2100-alp"), "{tsls_row:?}");
    // Right border box-drawing character must remain intact (not overwritten).
    assert_eq!(
        tsls_row.trim_end().chars().last(),
        Some('│'),
        "{tsls_row:?}"
    );

    let ra_row = rows
        .iter()
        .find(|r| r.contains("rust_analyzer"))
        .unwrap_or_else(|| panic!("ra row missing:\n{}", rows.join("\n")));
    assert!(ra_row.contains("srv"), "{ra_row:?}");
    assert!(ra_row.contains("installed"), "{ra_row:?}");
    assert!(ra_row.contains("2026-04-01-d"), "{ra_row:?}");
    assert_eq!(ra_row.trim_end().chars().last(), Some('│'), "{ra_row:?}");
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
    assert!(empty.contains("No packages found."), "{empty}");
}

#[test]
fn remove_requires_inline_confirmation_and_cancels_on_enter() {
    let mut rig = Rig::new(Wanted::default());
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
    let mut rig = Rig::new(Wanted::default());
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
    assert!(!text.contains("omega"), "{text}");
    assert!(!text.contains("toy"), "{text}");
    assert!(text.contains("[/alpha: 1/3]"), "{text}");

    // `Enter` keeps the filter active; `Esc` clears it.
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    assert!(rig.text().contains("[/alpha: 1/3]"));
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
    assert!(rig.text().contains("omega"));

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
    assert!(!by_status.contains("omega"), "{by_status}");
}

#[test]
fn closing_screen_keeps_interactive_job_progress_events_flowing() {
    let mut rig = Rig::new(Wanted::default());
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

/// Regression: a 40-column window cut every name to 4 letters to show the
/// version, so `markdown` and `markdown_inline` looked the same.
#[test]
fn narrow_windows_drop_the_version_and_the_kind_before_cutting_names() {
    let mut rig = Rig::with_catalogs(Wanted::default(), NARROW_CATALOG);
    rig.open();
    let row_at = |cols: u16| {
        let mut grid = CellGrid::new(cols, 20);
        rig.screen.render_into_grid(&mut grid, &UiTheme::default());
        (0..20)
            .map(|r| grid.row_text(r))
            .find(|r| r.contains("rust_an"))
            .unwrap_or_else(|| panic!("no rust_analyzer at {cols} columns"))
    };
    let wide = row_at(60);
    for text in ["rust_analyzer", "srv", "available", "2026-04-01-d"] {
        assert!(wide.contains(text), "{wide:?}");
    }
    let medium = row_at(40);
    assert!(
        medium.contains("rust_analyzer srv  available"),
        "{medium:?}"
    );
    assert!(!medium.contains("2026"), "{medium:?}");
    let narrow = row_at(28);
    assert!(narrow.contains("rust_an available"), "{narrow:?}");
    assert!(!narrow.contains("srv"), "{narrow:?}");
}

#[test]
fn filter_mode_sets_bar_cursor_and_restores_block_cursor_on_exit_and_confirm() {
    let mut rig = Rig::new(Wanted::default());
    install_server(&rig.dirs, "alpha", "1.0.0");
    rig.open();
    let theme = UiTheme::default();

    // List browsing parks a Block cursor on the selected row and tracks movement.
    let mut grid = CellGrid::new(80, 24);
    rig.screen.render_into_grid(&mut grid, &theme);
    let alpha_row = (0..24)
        .find(|&r| grid.row_text(r).contains("❯ alpha"))
        .unwrap();
    let marker_col = u16::try_from(
        grid.row_text(alpha_row)
            .chars()
            .position(|c| c == '❯')
            .unwrap(),
    )
    .unwrap();
    assert_eq!(grid.cursor_pos(), Some((alpha_row, marker_col)));
    assert_eq!(grid.cursor_shape(), ruvi_tui::ui::CursorShape::Block);

    rig.press('j');
    rig.screen.render_into_grid(&mut grid, &theme);
    let omega_row = (0..24)
        .find(|&r| grid.row_text(r).contains("❯ omega"))
        .unwrap();
    assert_eq!(grid.cursor_pos(), Some((omega_row, marker_col)));
    assert_eq!(grid.cursor_shape(), ruvi_tui::ui::CursorShape::Block);

    // `/` switches to a Bar cursor right after `/` in the footer and tracks wide chars.
    rig.press('/');
    rig.screen.render_into_grid(&mut grid, &theme);
    let footer_row = (0..24)
        .find(|&r| grid.row_text(r).contains("/  (Enter keep"))
        .unwrap();
    assert_eq!(grid.cursor_pos(), Some((footer_row, marker_col + 1)));
    assert_eq!(grid.cursor_shape(), ruvi_tui::ui::CursorShape::Bar);

    for ch in ['a', '日'] {
        rig.press(ch);
    }
    rig.screen.render_into_grid(&mut grid, &theme);
    // `/` (1) + `a` (1) + `日` (2) = 4 columns from base_col.
    assert_eq!(grid.cursor_pos(), Some((footer_row, marker_col + 4)));
    assert_eq!(grid.cursor_shape(), ruvi_tui::ui::CursorShape::Bar);

    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Backspace, KeyModifiers::NONE));
    rig.screen.render_into_grid(&mut grid, &theme);
    assert_eq!(grid.cursor_pos(), Some((footer_row, marker_col + 2)));
    assert_eq!(grid.cursor_shape(), ruvi_tui::ui::CursorShape::Bar);

    // `Enter` exits filter mode back to a Block cursor on the selected list row.
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Enter, KeyModifiers::NONE));
    rig.screen.render_into_grid(&mut grid, &theme);
    assert_eq!(grid.cursor_shape(), ruvi_tui::ui::CursorShape::Block);
    assert_eq!(grid.cursor_pos(), Some((alpha_row, marker_col)));

    // `Esc` from filter mode also restores Block cursor.
    rig.press('/');
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE));
    rig.screen.render_into_grid(&mut grid, &theme);
    assert_eq!(grid.cursor_shape(), ruvi_tui::ui::CursorShape::Block);
    assert_eq!(grid.cursor_pos(), Some((alpha_row, marker_col)));

    // `X` remove confirmation parks Block cursor on the footer prompt.
    rig.press('X');
    rig.screen.render_into_grid(&mut grid, &theme);
    assert_eq!(grid.cursor_pos(), Some((footer_row, marker_col)));
    assert_eq!(grid.cursor_shape(), ruvi_tui::ui::CursorShape::Block);
}

#[test]
fn tiny_viewports_render_compact_fallback_and_remain_dismissible() {
    let theme = UiTheme::default();
    for (w, h, expected) in [(19, 7, "Esc/q"), (12, 4, "Esc/q"), (4, 2, "Esc")] {
        let mut rig = Rig::new(Wanted::default());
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

    let mut rig = Rig::new(Wanted::default());
    rig.open();
    let mut tiny = CellGrid::new(1, 1);
    rig.screen.render_into_grid(&mut tiny, &theme);
    assert_ne!(tiny.row_text(0).trim(), "");
    assert_eq!(tiny.cursor_pos(), Some((0, 0)));
    assert_eq!(tiny.cursor_shape(), ruvi_tui::ui::CursorShape::Block);
    rig.press('q');
    assert!(!rig.screen.is_open());
}
