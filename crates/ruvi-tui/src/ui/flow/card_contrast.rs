//! Muted text that can still be read on the background it is on. How faint
//! a theme's muted color is depends on what is behind it, and a card's
//! background is nearer to it than the map's.

use crate::ui::PluginRole;
use crate::ui::grid::Color;
use crate::ui::render::UiTheme;
use crate::ui::render::contrast::{LEAST_CONTRAST, contrast};
use crate::ui::render::mix;

/// How far each try goes from the muted color to the text's, in
/// thousandths.
const STEP: usize = 50;
const WHOLE: u16 = 1000;

/// The theme's muted color, nearer to its text's as far as it must be to be
/// read on `bg`. The terminal's own background isn't known, so there a card's
/// stands for it: that one is nearer to the text, so what reads on it reads
/// on the terminal's too.
pub(super) fn muted_on(bg: Color, theme: &UiTheme) -> Color {
    let muted = theme.plugin_fg(PluginRole::Muted);
    let known = matches!(bg, Color::Rgb(..));
    let bg = if known { bg } else { theme.map.node_bg };
    let nearer = (0..=WHOLE)
        .step_by(STEP)
        .map(|share| mix(muted, theme.fg, share));
    let reads = |color: &Color| contrast(*color, bg).is_none_or(|found| found >= LEAST_CONTRAST);
    let mut nearer = nearer.filter(reads);
    nearer.next().unwrap_or(muted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn muted_text_reads_on_every_background_of_a_map() {
        let theme = UiTheme::default();
        for bg in [theme.map.node_bg, theme.map.selected_bg] {
            let found = contrast(muted_on(bg, &theme), bg).unwrap();
            assert!(found >= LEAST_CONTRAST, "{found} on {bg:?}");
        }
        assert_eq!(theme.bg, Color::Reset);
        assert_eq!(
            muted_on(theme.bg, &theme),
            muted_on(theme.map.node_bg, &theme)
        );
    }
}
