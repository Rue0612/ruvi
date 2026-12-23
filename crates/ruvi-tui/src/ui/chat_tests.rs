use ruvi_core::chat::{ChatBlockKind, ChatLayout, ChatLog, ChatView};
use ruvi_core::layout::Rect;

use super::*;

fn draw(log: &ChatLog, view: ChatView, width: u16, height: u16) -> (CellGrid, UiTheme) {
    let theme = UiTheme::default();
    let layout = ChatLayout::new(log.blocks(), width);
    let mut view = view;
    view.settle(&layout, height);
    let mut grid = CellGrid::new(width, height);
    let area = Rect {
        row: 0,
        col: 0,
        width,
        height,
    };
    render_chat(&mut grid, area, log.blocks(), &layout, &view, &theme);
    (grid, theme)
}

#[test]
fn panels_have_a_bar_and_plain_blocks_an_indent() {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::User, "hi").unwrap();
    log.append(2, ChatBlockKind::Tool, "Edit src/lib.rs")
        .unwrap();
    let (grid, theme) = draw(&log, ChatView::default(), 30, 6);
    assert_eq!(grid.row_text(1).trim_end(), "▎ hi");
    assert_eq!(grid.row_text(4).trim_end(), "  ∵ Edit src/lib.rs");
    assert_eq!(
        grid.get(1, 0).unwrap().fg,
        theme.plugin_fg(PluginRole::Info)
    );
    assert_eq!(
        grid.get(1, 5).unwrap().bg,
        theme.chat_selected_bg(),
        "selected block"
    );
    assert_eq!(grid.get(4, 2).unwrap().fg, theme.plugin_fg(PluginRole::Key));
}

#[test]
fn a_panel_not_selected_uses_the_panel_background() {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Review, "Review 1").unwrap();
    log.append(2, ChatBlockKind::Agent, "ok").unwrap();
    let (grid, theme) = draw(&log, ChatView::following(), 30, 6);
    assert_eq!(grid.get(1, 10).unwrap().bg, theme.chat_panel_bg());
    assert!(
        grid.get(1, 2)
            .unwrap()
            .modifiers
            .contains(CellModifiers::BOLD)
    );
}

#[test]
fn plugin_text_cannot_draw_escapes() {
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Agent, "\x1b[2Jboom").unwrap();
    let (grid, _) = draw(&log, ChatView::default(), 30, 2);
    assert_eq!(grid.row_text(0).trim_end(), "  [2Jboom");
}
