//! The `[syntax]` table of a theme file: the colors of code.

use std::collections::BTreeMap;

use ruvi_core::highlight::HighlightGroup;
use ruvi_tui::ui::{CellModifiers, SyntaxPalette, SyntaxStyle};

use super::ThemeError;
use super::theme_color::parse_color;

/// The value that gives a group the normal text color.
const NO_COLOR: &str = "none";

/// Applies `table` over the colors of the parent theme.
///
/// A theme that sets a group, but not one that follows it, drops the parent's
/// color of the second: both have the new color.
pub(crate) fn apply_syntax(
    palette: &mut SyntaxPalette,
    table: &BTreeMap<String, String>,
) -> Result<(), ThemeError> {
    for group in HighlightGroup::ALL {
        let sets = |group: HighlightGroup| table.contains_key(group.name());
        if group.fallback().is_some_and(sets) && !sets(group) {
            palette.set(group, None);
        }
    }
    for (name, value) in table {
        let group = HighlightGroup::from_name(name)
            .ok_or_else(|| ThemeError::UnknownSyntaxGroup(name.clone()))?;
        let style = if value.trim().eq_ignore_ascii_case(NO_COLOR) {
            // An empty style, or the group would have the color of the one it follows.
            group.fallback().map(|_| SyntaxStyle {
                fg: None,
                modifiers: CellModifiers::NONE,
            })
        } else {
            let modifiers = palette
                .get(group)
                .map_or(CellModifiers::NONE, |style| style.modifiers);
            Some(SyntaxStyle::with(parse_color(value, "syntax")?, modifiers))
        };
        palette.set(group, style);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use ruvi_tui::ui::Color;

    use super::*;

    const RED: Color = Color::Rgb(255, 0, 0);
    const BLUE: Color = Color::Rgb(0, 0, 255);

    /// The colors of constructors and enum variants after each table in turn.
    fn colors(tables: &[&[(&str, &str)]]) -> (Option<Color>, Option<Color>) {
        let mut palette = SyntaxPalette::catppuccin_mocha();
        for table in tables {
            let owned = |&(name, value): &(&str, &str)| (name.to_owned(), value.to_owned());
            apply_syntax(&mut palette, &table.iter().map(owned).collect()).unwrap();
        }
        let color = |group| palette.get(group).and_then(|style| style.fg);
        (
            color(HighlightGroup::Constructor),
            color(HighlightGroup::EnumVariant),
        )
    }

    #[test]
    fn a_group_left_out_follows_its_general_one() {
        let (constructor, variant) = colors(&[]);
        assert!(constructor.is_some());
        assert_eq!(constructor, variant);
        assert_eq!(
            colors(&[&[("constructor", "#FF0000")]]),
            (Some(RED), Some(RED))
        );
    }

    #[test]
    fn a_group_can_have_its_own_color_or_none() {
        let own = [("constructor", "#FF0000"), ("enum_variant", "#0000FF")];
        assert_eq!(colors(&[&own]), (Some(RED), Some(BLUE)));
        let none = [("constructor", "#FF0000"), ("enum_variant", "none")];
        assert_eq!(colors(&[&none]), (Some(RED), None));
    }

    #[test]
    fn a_child_that_sets_the_general_color_drops_the_parents_other_one() {
        let parent: &[(&str, &str)] = &[("enum_variant", "#0000FF")];
        assert_eq!(
            colors(&[parent, &[("constructor", "#FF0000")]]),
            (Some(RED), Some(RED))
        );
        assert_eq!(colors(&[parent, &[("keyword", "#FF0000")]]).1, Some(BLUE));
    }
}
