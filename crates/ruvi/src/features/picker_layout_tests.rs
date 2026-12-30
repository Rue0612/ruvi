use super::*;

const KEYS: &[KeyHint] = &[("Enter", "open"), ("Esc", "close")];

fn at(layout: PickerLayout, cols: u16, rows: u16) -> Places<'static> {
    places(layout, (cols, rows), 12, ("Files", KEYS))
}

const fn end(rect: Rect) -> (u16, u16) {
    (rect.row + rect.height, rect.col + rect.width)
}

#[test]
fn a_small_screen_gets_the_next_smaller_layout() {
    use PickerLayout::{Palette, Side, Stacked};
    let shape = |layout, cols, rows| {
        let places = at(layout, cols, rows);
        let Some(text) = places.preview else {
            return Palette;
        };
        if text.col > places.list.col {
            Side
        } else {
            Stacked
        }
    };
    assert_eq!(shape(Side, 100, 28), Side);
    assert_eq!(shape(Side, 89, 28), Stacked);
    assert_eq!(shape(Side, 100, 15), Palette);
    assert_eq!(shape(Stacked, 100, 28), Stacked);
    assert_eq!(shape(Stacked, 100, 19), Palette);
    assert_eq!(shape(Stacked, 49, 28), Palette);
    assert_eq!(shape(Palette, 200, 60), Palette);
}

#[test]
fn the_parts_are_in_the_box_and_apart_on_every_screen() {
    for layout in [PickerLayout::Side, PickerLayout::Stacked] {
        for (cols, rows) in (50..260).flat_map(|cols| (16..90).map(move |rows| (cols, rows))) {
            let places = at(layout, cols, rows);
            let Some(text) = places.preview else {
                continue;
            };
            let (bottom, right) = end(places.area);
            assert!(bottom <= rows && right <= cols, "{cols}x{rows}");
            for part in [places.field, places.list, text] {
                assert!(part.height > 0 && part.width >= 20, "{cols}x{rows}");
                let (part_bottom, part_right) = end(part);
                assert!(part.row > places.area.row && part.col > places.area.col);
                // The keys, and the empty rows around them.
                assert!(part_bottom + 3 <= bottom && part_right < right);
            }
            let beside = end(places.row).1 < text.col;
            let under = end(places.list).0 < text.row;
            assert!(beside || under, "{cols}x{rows}");
            assert!(end(places.field).0 < places.list.row);
        }
    }
}
