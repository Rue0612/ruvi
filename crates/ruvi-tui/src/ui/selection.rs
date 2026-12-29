//! The mark of the selected card and layer on the review map. Boxes of
//! `block.rs` have none: their selected row has another background and bar.

/// The mark, one cell wide.
pub const SELECTION_GLYPH: &str = "❯";

/// Cells the mark and the blank after it take.
pub(super) const SELECTION_MARKER_WIDTH: usize = 2;

#[cfg(test)]
mod tests {
    use crate::ui::grid::Color;
    use crate::ui::render::UiTheme;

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
    fn marker_foreground_meets_wcag_non_text_contrast_on_all_selection_backgrounds() {
        let theme = UiTheme::default();
        let backgrounds = [
            ("cursorline_bg", theme.cursorline_bg),
            ("dialog_selected_bg", theme.dialog_selected_bg),
            ("chat_selected_bg", theme.chat_selected_bg()),
            ("float_bg", theme.float_bg),
        ];
        for (name, bg) in backgrounds {
            let ratio = contrast_ratio(theme.dialog_key_fg, bg);
            assert!(
                ratio >= 3.0,
                "dialog_key_fg contrast against {name} was {ratio:.2}:1, expected >= 3.0:1"
            );
        }
    }
}
