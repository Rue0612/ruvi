//! Which window a deferred `:wq` closes when focus moved while formatting.

use ruvi_core::layout::SplitAxis;

use super::tests::{
    FORMATTED, UNFORMATTED, setup_editor_with_file, spawn_fake_lsp, type_ex_command,
};
use super::*;
use crate::app::services::lsp_tick;

/// Runs `:wq`, applies `move_focus` while the server formats, then waits for
/// the write. `None` without Python.
fn write_quit_after(
    move_focus: impl FnOnce(&mut EditorState),
) -> Option<(EditorState, WindowId, String, Option<i32>)> {
    let dir = tempfile::tempdir().unwrap();
    let (lsp, wake_rx) = spawn_fake_lsp(dir.path(), 50)?;
    let (mut editor, path) = setup_editor_with_file(dir.path(), "a.rs", UNFORMATTED);
    let mut modal = ModalEngine::new();
    let mut config = RuviConfig::default();
    config.format.timeout_ms = 5_000;
    let mut grid = CellGrid::new(80, 24);
    let mut services = RuntimeServices::bare(PluginHost::new());
    services.lsp = Some(lsp);
    lsp_tick(&mut editor, &mut modal, &config, &mut services);

    type_ex_command(&mut modal, &mut editor, "wq");
    let origin = editor.active_window().id;
    let submit = Action::SubmitCommand;
    assert_eq!(
        try_defer(submit, &mut editor, &mut modal, &config, &mut services),
        Deferral::Parked
    );
    move_focus(&mut editor);

    let deadline = Instant::now() + Duration::from_secs(5);
    let (mut redraw, mut exit_code) = (false, None);
    while services.pending_save.is_some() {
        assert!(Instant::now() < deadline, "formatter did not reply in time");
        let _ = wake_rx.recv_timeout(Duration::from_millis(200));
        lsp_tick(&mut editor, &mut modal, &config, &mut services);
        exit_code = tick(
            &mut editor,
            &mut modal,
            &config,
            &mut grid,
            None,
            &mut services,
            &mut redraw,
        )
        .unwrap();
    }
    let written = std::fs::read_to_string(&path).unwrap();
    Some((editor, origin, written, exit_code))
}

#[test]
fn a_late_write_quit_closes_the_window_it_was_asked_in() {
    let mut other = None;
    let Some((editor, origin, written, exit_code)) = write_quit_after(|editor| {
        let window = editor.split_active(SplitAxis::Vertical, true);
        editor.focus_window(window);
        other = Some(window);
    }) else {
        return;
    };
    assert_eq!(written, FORMATTED);
    assert_eq!(exit_code, None);
    assert!(editor.window(origin).is_none());
    assert_eq!(Some(editor.active_window().id), other);
}

#[test]
fn a_late_write_quit_closes_nothing_once_its_window_shows_another_file() {
    let Some((editor, origin, written, exit_code)) = write_quit_after(|editor| {
        let other = editor.open_text("other\n", None);
        editor.go_to_buffer(other);
        let showing = editor.active_window().id;
        editor.split_active(SplitAxis::Vertical, true);
        assert!(editor.window(showing).is_some());
    }) else {
        return;
    };
    assert_eq!(written, FORMATTED);
    assert_eq!(exit_code, None);
    assert!(editor.window(origin).is_some());
}

/// Types `line`, runs it and what waits behind its `|`, and gives the file.
fn run_line(line: &str) -> Option<(EditorState, String)> {
    let dir = tempfile::tempdir().unwrap();
    let (lsp, wake_rx) = spawn_fake_lsp(dir.path(), 50)?;
    let (mut editor, path) = setup_editor_with_file(dir.path(), "a.rs", UNFORMATTED);
    let mut modal = ModalEngine::new();
    let mut config = RuviConfig::default();
    config.format.timeout_ms = 5_000;
    let mut grid = CellGrid::new(80, 24);
    let mut services = RuntimeServices::bare(PluginHost::new());
    services.lsp = Some(lsp);
    lsp_tick(&mut editor, &mut modal, &config, &mut services);

    type_ex_command(&mut modal, &mut editor, line);
    let step = run_action(
        Action::SubmitCommand,
        &mut editor,
        &mut modal,
        &config,
        &mut grid,
        None,
        &mut services,
    );
    assert_eq!(step.unwrap(), Step::Next);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut redraw = false;
    loop {
        let exit = tick_with_lsp(
            &mut editor,
            &mut modal,
            &config,
            &mut grid,
            None,
            &mut services,
            &mut redraw,
        );
        assert_eq!(exit.unwrap(), None);
        if services.pending_save.is_none() {
            break;
        }
        assert!(Instant::now() < deadline, "formatter did not reply in time");
        let _ = wake_rx.recv_timeout(Duration::from_millis(200));
    }
    Some((editor, std::fs::read_to_string(&path).unwrap()))
}

#[test]
fn a_write_among_other_commands_is_formatted_and_the_rest_waits_for_it() {
    for line in ["w|1d", "t.|2d|w|1d"] {
        let Some((editor, written)) = run_line(line) else {
            return;
        };
        assert_eq!(written, FORMATTED, ":{line}");
        let text = editor.active_buffer().rope().to_string();
        assert_eq!(text, "", ":{line}: the last command runs after the write");
        assert!(editor.active_buffer().is_dirty());
    }
}
