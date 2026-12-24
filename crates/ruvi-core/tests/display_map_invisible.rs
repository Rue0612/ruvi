#![forbid(unsafe_code)]
//! The display map gives an invisible character the columns of its code.

use ropey::Rope;
use ruvi_core::coords::{BufferPoint, BufferRow, DisplayCol, VisualPoint, VisualRow};
use ruvi_core::display_map::DisplayMap;

const WIDTH: u16 = 40;
const TABSTOP: u8 = 4;

#[test]
fn a_code_takes_its_columns_and_maps_both_ways() {
    let rope = Rope::from_str("a\u{202E}b");
    let mut map = DisplayMap::new();
    map.rebuild(&rope, WIDTH, true, true, TABSTOP);
    let row = map.visual_row(VisualRow(0)).unwrap();
    assert_eq!(row.display_width, "a<U+202E>b".len());

    let b = VisualPoint::new(VisualRow(0), DisplayCol("a<U+202E>".len()));
    let byte = "a\u{202E}".len();
    assert_eq!(map.buffer_to_visual(BufferRow(0), byte, &rope), b);
    assert_eq!(
        map.visual_to_buffer(b.row, b.col, &rope),
        BufferPoint::new(BufferRow(0), byte)
    );
}
