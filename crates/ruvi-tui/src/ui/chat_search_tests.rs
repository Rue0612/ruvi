use std::collections::BTreeMap;

use ruvi_core::chat::{ChatBlockKind, ChatLog, ChatMatch, ChatView};

use super::tests::draw_found;
use crate::tui::FrameSerializer;

#[test]
fn put_text_cursor_handles_adjacent_utf8_and_dense_matches() {
    let text = "éé🚀日本語foobarfoobar";
    let (e1, e2, rocket, jp) = (2, 4, 8, 17);
    let m = |start, end, current| ChatMatch {
        block: 0,
        start,
        end,
        current,
    };
    let found = vec![
        m(0, e1, true),
        m(e1, e2, false),
        m(e2, rocket, false),
        m(jp, jp + 3, false),
        m(jp + 3, jp + 6, true),
        m(jp + 9, jp + 12, false),
    ];
    let mut log = ChatLog::default();
    log.append(1, ChatBlockKind::Agent, text).unwrap();
    let matches = BTreeMap::from([(0, found)]);
    let (grid, theme) = draw_found(&log, ChatView::default(), (16, 4), &matches);

    assert_eq!(grid.get(0, 4).unwrap().bg, theme.cursearch_bg);
    assert_eq!(grid.get(0, 5).unwrap().bg, theme.search_bg);
    assert_eq!(grid.get(0, 6).unwrap().bg, theme.search_bg);
    assert_eq!(grid.get(0, 8).unwrap().bg, theme.chat_selected_bg());

    let mut no_color = FrameSerializer::with_no_color(true);
    let nc_out = String::from_utf8_lossy(no_color.serialize(&grid)).into_owned();
    assert!(nc_out.contains("\x1b[7m"), "current match uses REVERSE");
    assert!(nc_out.contains("\x1b[4m"), "matches use UNDERLINE");
}
