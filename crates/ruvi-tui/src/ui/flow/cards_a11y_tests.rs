use super::*;
use crate::ui::selection::SELECTION_GLYPH;

fn linearize(channel: u8) -> f64 {
    let s = f64::from(channel) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(color: Color) -> f64 {
    let Color::Rgb(r, g, b) = color else {
        panic!("expected RGB color, got {color:?}");
    };
    0.2126 * linearize(r) + 0.7152 * linearize(g) + 0.0722 * linearize(b)
}

fn contrast_ratio(a: Color, b: Color) -> f64 {
    let l1 = relative_luminance(a);
    let l2 = relative_luminance(b);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

#[test]
fn selected_bordered_and_borderless_cards_render_marker_and_bold_title() {
    let mut store = store(vec![project("wordcount"), agent("claude-1")], "wordcount");
    let theme = UiTheme::default();

    // Default selection is the bordered project card ("wordcount").
    let drawn = draw(&store, &MapView::default(), AREA, &keys());
    let text = drawn.text();
    assert!(text.contains("❯ wordcount"), "{text}");
    assert!(!text.contains("❯ AGENT claude-1"), "{text}");

    let marker = drawn.cell(SELECTION_GLYPH);
    assert_eq!(marker.fg, theme.dialog_key_fg);
    assert_eq!(marker.bg, theme.map.selected_bg);
    assert_eq!(marker.modifiers, CellModifiers::BOLD);

    let selected_title = drawn.cell("wordcount");
    assert_eq!(selected_title.fg, theme.fg);
    assert_eq!(selected_title.modifiers, CellModifiers::BOLD);

    let unselected_title = drawn.cell("claude-1");
    assert_eq!(unselected_title.fg, theme.fg);
    assert_eq!(unselected_title.modifiers, CellModifiers::NONE);

    // Switch selection to the borderless agent card ("claude-1").
    let flow_id = store.sessions()[0].id;
    assert!(store.activate_node(flow_id, "claude-1"));
    let drawn = draw(&store, &MapView::default(), AREA, &keys());
    let text = drawn.text();
    assert!(text.contains("❯ AGENT claude-1"), "{text}");
    assert!(text.contains("waiting"), "{text}");
    assert!(!text.contains("❯ wordcount"), "{text}");

    let marker = drawn.cell(SELECTION_GLYPH);
    assert_eq!(marker.fg, theme.dialog_key_fg);
    assert_eq!(marker.bg, theme.map.selected_bg);
    assert_eq!(marker.modifiers, CellModifiers::BOLD);

    let selected_title = drawn.cell("claude-1");
    assert_eq!(selected_title.fg, theme.fg);
    assert_eq!(selected_title.modifiers, CellModifiers::BOLD);

    let unselected_title = drawn.cell("wordcount");
    assert_eq!(unselected_title.fg, theme.fg);
    assert_eq!(unselected_title.modifiers, CellModifiers::NONE);
}

#[test]
fn plain_text_output_distinguishes_selection_under_no_color() {
    let mut store = store(vec![project("wordcount"), agent("claude-1")], "wordcount");
    let first_plain = draw(&store, &MapView::default(), AREA, &keys()).text();

    let flow_id = store.sessions()[0].id;
    assert!(store.activate_node(flow_id, "claude-1"));
    let second_plain = draw(&store, &MapView::default(), AREA, &keys()).text();

    assert_ne!(first_plain, second_plain);
    assert!(first_plain.contains("❯ wordcount"));
    assert!(!first_plain.contains("❯ AGENT claude-1"));
    assert!(second_plain.contains("❯ AGENT claude-1"));
    assert!(!second_plain.contains("❯ wordcount"));
}

#[test]
fn borderless_labels_and_selection_marker_meet_wcag_contrast() {
    let mut store = store(vec![project("wordcount"), agent("claude-1")], "wordcount");
    let theme = UiTheme::default();

    // Unselected borderless card label.
    let unselected = draw(&store, &MapView::default(), AREA, &keys());
    let label_unsel = unselected.cell("AGENT");
    assert_eq!(label_unsel.fg, theme.fg);
    assert_eq!(label_unsel.bg, theme.map.node_bg);
    let ratio_unsel = contrast_ratio(label_unsel.fg, label_unsel.bg);
    assert!(
        ratio_unsel >= 4.5,
        "unselected borderless label contrast was {ratio_unsel:.2}:1, expected >= 4.5:1"
    );

    // Selected borderless card label and selection marker.
    let flow_id = store.sessions()[0].id;
    assert!(store.activate_node(flow_id, "claude-1"));
    let selected = draw(&store, &MapView::default(), AREA, &keys());
    let label_sel = selected.cell("AGENT");
    assert_eq!(label_sel.fg, theme.fg);
    assert_eq!(label_sel.bg, theme.map.selected_bg);
    let ratio_sel = contrast_ratio(label_sel.fg, label_sel.bg);
    assert!(
        ratio_sel >= 4.5,
        "selected borderless label contrast was {ratio_sel:.2}:1, expected >= 4.5:1"
    );

    let marker_ratio = contrast_ratio(theme.dialog_key_fg, theme.map.selected_bg);
    assert!(
        marker_ratio >= 3.0,
        "selection marker contrast was {marker_ratio:.2}:1, expected >= 3.0:1"
    );
}
