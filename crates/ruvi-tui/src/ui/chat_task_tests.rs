use std::collections::{BTreeMap, BTreeSet};

use ruvi_core::chat::{ChatLayout, ChatLog, ChatView};

use super::*;
use crate::ui::Color;
use crate::ui::chat::{ChatFrame, render_chat};

fn task(state: ChatTaskState, name: &str, note: &str) -> ChatTask {
    ChatTask {
        state,
        name: name.to_owned(),
        note: note.to_owned(),
        open: String::new(),
    }
}

/// Draws `blocks`, a kind, a text and a task each, with block `at` selected.
fn draw(
    blocks: &[(ChatBlockKind, &str, Option<ChatTask>)],
    at: usize,
    size: (u16, u16),
) -> (CellGrid, UiTheme) {
    let theme = UiTheme::default();
    (draw_themed(blocks, at, size, &theme), theme)
}

fn draw_themed(
    blocks: &[(ChatBlockKind, &str, Option<ChatTask>)],
    at: usize,
    (width, height): (u16, u16),
    theme: &UiTheme,
) -> CellGrid {
    let mut log = ChatLog::default();
    for (id, (kind, text, _)) in (0u64..).zip(blocks) {
        log.append(id, *kind, text).unwrap();
    }
    let layout = ChatLayout::new(log.blocks(), width);
    let mut view = ChatView::default();
    view.select_row(&layout, layout.starts[at], u16::MAX);
    let tasks = blocks.iter().enumerate();
    let tasks: BTreeMap<usize, &ChatTask> = tasks
        .filter_map(|(index, (_, _, task))| Some((index, task.as_ref()?)))
        .collect();
    let keys = ChatTaskKeys {
        open: Some("Enter".to_owned()),
        map: Some("m".to_owned()),
    };
    let mut grid = CellGrid::new(width, height);
    let area = Rect {
        row: 0,
        col: 0,
        width,
        height,
    };
    let frame = ChatFrame {
        marked: &BTreeSet::new(),
        cards: &BTreeMap::new(),
        tasks: &tasks,
        task_keys: &keys,
        blocks: log.blocks(),
        layout: &layout,
        view: &view,
        matches: &BTreeMap::new(),
    };
    render_chat(&mut grid, area, &frame, theme);
    grid
}

fn rows(grid: &CellGrid, count: u16) -> Vec<String> {
    let row = |row| grid.row_text(row).trim_end().to_owned();
    (0..count).map(row).collect()
}

#[test]
fn tasks_hang_from_the_answer_above_them() {
    use ChatBlockKind::{Agent, Subtask, User};
    let working = task(ChatTaskState::Working, "a-4", "working");
    let done = task(ChatTaskState::Done, "a-5", "review ready");
    let blocks = [
        (User, "Two things", None),
        (Agent, "Both it is.", None),
        (Subtask, "Ignore accents", Some(working)),
        (Subtask, "Shortcuts in the README", Some(done)),
        (User, "And now?", None),
    ];
    let (grid, theme) = draw(&blocks, 0, (52, 11));
    assert_eq!(
        rows(&grid, 11)[3..],
        [
            "",
            "  ● Both it is.",
            "  ├─ ● a-4  Ignore accents                 working",
            "  ╰─ ✓ a-5  Shortcuts in the README   review ready",
            "",
            "▎",
            "▎ And now?",
            "▎",
        ]
        .map(str::to_owned)
    );
    let fg = |row, col| grid.get(row, col).unwrap().fg;
    assert_eq!(fg(5, 2), theme.plugin_fg(PluginRole::Muted));
    assert_eq!(fg(5, 5), theme.plugin_fg(PluginRole::Info));
    assert_eq!(fg(6, 5), theme.plugin_fg(PluginRole::Ok));
    assert_eq!(fg(6, 45), theme.plugin_fg(PluginRole::Muted));
    let name = grid.get(5, 7).unwrap();
    assert!(name.modifiers.contains(CellModifiers::BOLD));
}

#[test]
fn a_task_alone_shows_its_keys_only_while_selected() {
    use ChatBlockKind::{Agent, Task};
    let done = ChatTask {
        open: "open the review".to_owned(),
        ..task(ChatTaskState::Done, "a-5", "finished · 1 file")
    };
    let blocks = [(Agent, "Yes.", None), (Task, "README", Some(done))];
    let (grid, theme) = draw(&blocks, 1, (44, 5));
    assert_eq!(
        rows(&grid, 4)[2..],
        [
            "▎ ✓ a-5  README          finished · 1 file",
            "    Enter open the review   m map",
        ]
        .map(str::to_owned)
    );
    assert_eq!(grid.get(2, 10).unwrap().bg, theme.chat_selected_bg());
    assert_eq!(grid.get(3, 10).unwrap().bg, theme.bg);
    let (grid, _) = draw(&blocks, 0, (44, 5));
    assert_eq!(rows(&grid, 4)[3], "");
}

#[test]
fn a_narrow_chat_cuts_the_title_and_then_drops_the_note() {
    use ChatBlockKind::Subtask;
    let lines = |width| {
        let working = task(ChatTaskState::Working, "a-4", "working");
        let blocks = [(Subtask, "Ignore accents", Some(working))];
        rows(&draw(&blocks, 0, (width, 1)).0, 1).remove(0)
    };
    assert_eq!(lines(32), "▎ ╰─ ● a-4  Ignore a…  working");
    assert_eq!(lines(18), "▎ ╰─ ● a-4  Ign…");
    assert_eq!(lines(9), "▎ ╰─ ● a…");
    for width in 1..9 {
        let _ = lines(width);
    }
}

#[test]
fn what_waits_for_the_user_is_in_the_color_of_a_warning() {
    let waiting = task(ChatTaskState::Waiting, "a-4", "needs you");
    let blocks = [(ChatBlockKind::Subtask, "Accents", Some(waiting))];
    let (grid, theme) = draw(&blocks, 0, (40, 1));
    let warn = theme.plugin_fg(PluginRole::Warn);
    assert_eq!(grid.get(0, 5).unwrap().fg, warn);
    assert_eq!(grid.get(0, 32).unwrap().fg, warn);
}

#[test]
fn a_selected_task_takes_the_text_color_of_the_theme() {
    let night = Color::Rgb(21, 21, 21);
    let sand = Color::Rgb(174, 167, 152);
    let mut theme = UiTheme::default();
    theme.transcript.selected_bg = Some(sand);
    theme.transcript.selected_fg = Some(night);
    let work = task(ChatTaskState::Failed, "Tester", "failed");
    let blocks = [(ChatBlockKind::Task, "Run the tests", Some(work))];
    let grid = draw_themed(&blocks, 0, (60, 3), &theme);
    let row = (0..3).find(|&row| grid.row_text(row).contains("Tester"));
    for col in 1..60 {
        let cell = grid.get(row.unwrap(), col).unwrap();
        if !grid.resolve_grapheme(&cell.grapheme).trim().is_empty() {
            assert_eq!((cell.fg, cell.bg), (night, sand), "column {col}");
        }
    }
}

#[test]
fn task_rows_highlight_search_matches_via_put_text() {
    let mut log = ChatLog::default();
    let work = task(ChatTaskState::Working, "a-4", "working");
    log.append(1, ChatBlockKind::Task, "alpha beta alpha")
        .unwrap();
    let layout = ChatLayout::new(log.blocks(), 60);
    let view = ChatView::default();
    let tasks = BTreeMap::from([(0usize, &work)]);
    let matches = BTreeMap::from([(
        0usize,
        vec![
            ChatMatch {
                block: 0,
                start: 0,
                end: 5,
                current: true,
            },
            ChatMatch {
                block: 0,
                start: 11,
                end: 16,
                current: false,
            },
        ],
    )]);
    let theme = UiTheme::default();
    let mut grid = CellGrid::new(60, 2);
    let area = Rect {
        row: 0,
        col: 0,
        width: 60,
        height: 2,
    };
    let frame = ChatFrame {
        marked: &BTreeSet::new(),
        cards: &BTreeMap::new(),
        tasks: &tasks,
        task_keys: &ChatTaskKeys::default(),
        blocks: log.blocks(),
        layout: &layout,
        view: &view,
        matches: &matches,
    };
    render_chat(&mut grid, area, &frame, &theme);

    let row = grid.row_text(0);
    let first = u16::try_from(row.find("alpha").unwrap()).unwrap();
    let second = u16::try_from(row.rfind("alpha").unwrap()).unwrap();
    assert_eq!(grid.get(0, first).unwrap().bg, theme.cursearch_bg);
    assert_eq!(grid.get(0, second).unwrap().bg, theme.search_bg);
}
