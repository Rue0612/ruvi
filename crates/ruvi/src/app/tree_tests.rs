use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::editor::{EditorState, FloatId};
use ruvi_modal::CommandId;
use ruvi_tui::ui::{CellGrid, KeyModifiers, UiTheme};

use super::*;
use crate::features::file_preview::FilePreview;

const SCREEN: (u16, u16) = (100, 28);

/// A tree with the preview over a folder `src` and two files.
fn tree() -> (tempfile::TempDir, FileTree, EditorState) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    let long: String = (1..=60).map(|n| format!("alpha line {n}\n")).collect();
    fs::write(dir.path().join("a.txt"), long).unwrap();
    fs::write(dir.path().join("b.txt"), "bravo text\n").unwrap();
    let mut tree = FileTree::new(dir.path().to_path_buf(), FloatId(1), false);
    tree.set_pane(Box::new(FilePreview::new(Arc::new(|| {}))));
    tree.set_preview(true);
    tree.open(None);
    (dir, tree, EditorState::new())
}

fn screen(tree: &FileTree, (cols, rows): (u16, u16)) -> Vec<String> {
    let mut grid = CellGrid::new(cols, rows);
    tree.render_into_grid(&mut grid, &UiTheme::default());
    (0..rows)
        .map(|row| {
            (0..cols)
                .filter_map(|col| grid.get(row, col))
                .map(|cell| grid.resolve_grapheme(&cell.grapheme).to_string())
                .collect()
        })
        .collect()
}

fn find(lines: &[String], text: &str) -> Option<(u16, u16)> {
    lines.iter().enumerate().find_map(|(row, line)| {
        let col = line[..line.find(text)?].chars().count();
        Some((u16::try_from(row).ok()?, u16::try_from(col).ok()?))
    })
}

/// Ticks and draws until `text` is on the screen.
fn wait_for(tree: &mut FileTree, editor: &EditorState, text: &str) -> Vec<String> {
    let start = Instant::now();
    loop {
        tree.tick(editor, Instant::now());
        let lines = screen(tree, SCREEN);
        if find(&lines, text).is_some() {
            return lines;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "no {text:?} on the screen:\n{}",
            lines.join("\n")
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn select(tree: &mut FileTree, name: &str) {
    let _ = tree.handle_command(&CommandId::new("file_tree.top"));
    for _ in 0..3 {
        if tree
            .selected_path()
            .is_some_and(|path| path.ends_with(name))
        {
            return;
        }
        let _ = tree.handle_command(&CommandId::new("file_tree.down"));
    }
}

fn mouse(kind: MouseKind, (row, column): (u16, u16)) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

#[test]
fn the_selected_files_text_is_beside_the_list() {
    let (_dir, mut tree, editor) = tree();
    select(&mut tree, "b.txt");
    let lines = wait_for(&mut tree, &editor, "bravo text");
    let name = find(&lines, "b.txt").unwrap();
    let text = find(&lines, "bravo text").unwrap();
    assert!(text.1 > name.1 + 20, "{name:?} {text:?}");
}

#[test]
fn a_folder_and_a_small_screen_show_no_text() {
    let (_dir, mut tree, editor) = tree();
    select(&mut tree, "a.txt");
    wait_for(&mut tree, &editor, "alpha line 1");
    assert_eq!(find(&screen(&tree, (80, 24)), "alpha line"), None);
    select(&mut tree, "b.txt");
    wait_for(&mut tree, &editor, "bravo text");
    select(&mut tree, "src");
    tree.tick(&editor, Instant::now());
    let lines = screen(&tree, SCREEN);
    assert_eq!(find(&lines, "bravo text"), None);
    assert_eq!(find(&lines, "alpha line"), None);
}

#[test]
fn the_wheel_over_the_text_scrolls_it_and_a_click_there_selects_nothing() {
    let (_dir, mut tree, editor) = tree();
    select(&mut tree, "a.txt");
    let lines = wait_for(&mut tree, &editor, "alpha line 1");
    let at = find(&lines, "alpha line 3").unwrap();
    let selected = tree.selected_path().map(std::path::Path::to_path_buf);
    let (cols, rows) = SCREEN;
    let _ = tree.handle_mouse(mouse(MouseKind::ScrollDown, at), cols, rows);
    assert_eq!(find(&screen(&tree, SCREEN), "alpha line 1 "), None);
    let left = MouseKind::Down(MouseButton::Left);
    for row in at.0 - 2..at.0 + 4 {
        let _ = tree.handle_mouse(mouse(left, (row, at.1)), cols, rows);
    }
    assert!(tree.is_open());
    assert_eq!(
        tree.selected_path().map(std::path::Path::to_path_buf),
        selected
    );
}

/// A frame marks what is wrong in the open files and in those that only a
/// server knows about, and a file that went takes its mark along.
#[test]
fn a_frame_marks_the_problems_of_open_and_closed_files() {
    use ruvi_core::diagnostics::{Diagnostic, DiagnosticSeverity::Error};
    use ruvi_protocols::lsp::sync::{ClosedFileProblems, SyncHandle};

    let (dir, tree, mut editor) = tree();
    let root = dir.path().to_path_buf();
    let mut plugins = PluginHost::new();
    plugins.register(crate::plugin::PluginSpec {
        name: file_tree::PLUGIN_NAME,
        load_on: crate::plugin::LoadOn::Lazy,
        events: &[],
        command_prefix: None,
        factory: Box::new(move || Box::new(tree)),
    });
    assert!(plugins.load(file_tree::PLUGIN_NAME));
    let mut services = RuntimeServices::bare(plugins);
    let setup = Box::new(|| (Vec::new(), Arc::new(|_: &std::path::Path| true) as Arc<_>));
    let mut lsp = crate::lsp::sync::LspSync::for_tests(SyncHandle::spawn(setup).unwrap());
    lsp.files.record(ClosedFileProblems {
        path: root.join("src/deep.rs"),
        server: "ls".into(),
        worst: Some(Error),
    });
    services.lsp = Some(lsp);
    let id = editor.open_text("alpha\n", Some(root.join("a.txt")));
    let base = editor.buffer(id).unwrap().version();
    let item = Diagnostic {
        range: 0..5,
        severity: Error,
        message: "wrong".into(),
        source: None,
        code: None,
        server: "plugin".into(),
    };
    assert!(editor.publish_diagnostics(id, "plugin", base, vec![item]));

    let marked = |editor: &mut EditorState, services: &RuntimeServices| {
        crate::app::side_panel::place(editor, services, SCREEN);
        let lines = screen(services.plugins.get::<FileTree>().unwrap(), SCREEN);
        ["src", "a.txt", "b.txt"].map(|name| {
            let (row, _) = find(&lines, name).unwrap();
            lines[usize::from(row)].contains('\u{2022}')
        })
    };
    assert_eq!(marked(&mut editor, &services), [true, true, false]);

    forget_problems(&mut services, &root.join("src"));
    assert_eq!(marked(&mut editor, &services), [false, true, false]);
}
