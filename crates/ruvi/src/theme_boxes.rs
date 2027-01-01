//! The colors of boxes and of the selected message that a theme file may
//! leave out (decisions 0128 and 0131).

use ruvi_tui::ui::{Color, UiTheme};

use super::theme_color::parse_color;
use super::{ThemeError, ThemeFile};

/// Applies the optional colors of boxes and `transcript_selected_fg`. A file
/// that leaves one out and sets the general color it was picked for has none:
/// its parent's was for another color.
pub(super) fn apply_boxes(theme: &mut UiTheme, file: &ThemeFile) -> Result<(), ThemeError> {
    let floats = file.float_bg.is_some();
    let boxes = floats || file.dialog_bg.is_some();
    let matches = boxes || file.statusline_mode_bg.is_some();
    let keys = [
        (&mut theme.boxes.bg, &file.dialog_bg, floats, "dialog_bg"),
        (
            &mut theme.boxes.card_bg,
            &file.dialog_card_bg,
            boxes,
            "dialog_card_bg",
        ),
        (
            &mut theme.boxes.match_fg,
            &file.dialog_match_fg,
            matches,
            "dialog_match_fg",
        ),
        (
            &mut theme.boxes.selected_fg,
            &file.dialog_selected_fg,
            file.dialog_selected_bg.is_some(),
            "dialog_selected_fg",
        ),
        (
            &mut theme.transcript.selected_fg,
            &file.transcript_selected_fg,
            file.transcript_selected_bg.is_some(),
            "transcript_selected_fg",
        ),
    ];
    for (target, raw, general, field) in keys {
        apply_or_drop(target, raw.as_deref(), general, field)?;
    }
    Ok(())
}

/// Sets `target` to the color in `raw`, or to none when the file leaves it
/// out and sets the `general` color.
fn apply_or_drop(
    target: &mut Option<Color>,
    raw: Option<&str>,
    general: bool,
    field: &'static str,
) -> Result<(), ThemeError> {
    if let Some(raw) = raw {
        *target = Some(parse_color(raw, field)?);
    } else if general {
        *target = None;
    }
    Ok(())
}
