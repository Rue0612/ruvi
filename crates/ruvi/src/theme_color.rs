//! Parsing theme file colors (`"#RRGGBB"`, `"reset"`, `"transparent"`).

use ruvi_tui::ui::Color;

use super::ThemeError;

pub(super) fn apply_color(
    target: &mut Color,
    raw: Option<&str>,
    field: &'static str,
) -> Result<(), ThemeError> {
    if let Some(value) = raw {
        *target = parse_color(value, field)?;
    }
    Ok(())
}

/// [`apply_color`] for a color that may be missing: the word `nothing` takes
/// it away.
pub(super) fn apply_color_or(
    target: &mut Option<Color>,
    raw: Option<&str>,
    (nothing, field): (&str, &'static str),
) -> Result<(), ThemeError> {
    if let Some(raw) = raw {
        *target = if raw.trim().eq_ignore_ascii_case(nothing) {
            None
        } else {
            Some(parse_color(raw, field)?)
        };
    }
    Ok(())
}

/// Parses a color string (`"#RRGGBB"`, `"reset"`, or `"transparent"`) into [`Color`].
pub fn parse_color(raw: &str, field: &'static str) -> Result<Color, ThemeError> {
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("reset") || trimmed.eq_ignore_ascii_case("transparent") {
        return Ok(Color::Reset);
    }
    let hex = trimmed
        .strip_prefix('#')
        .ok_or_else(|| ThemeError::InvalidColor {
            field,
            value: raw.to_owned(),
        })?;
    if hex.len() != 6 || !hex.is_ascii() {
        return Err(ThemeError::InvalidColor {
            field,
            value: raw.to_owned(),
        });
    }
    let r = u8::from_str_radix(&hex[0..2], 16).map_err(|_| ThemeError::InvalidColor {
        field,
        value: raw.to_owned(),
    })?;
    let g = u8::from_str_radix(&hex[2..4], 16).map_err(|_| ThemeError::InvalidColor {
        field,
        value: raw.to_owned(),
    })?;
    let b = u8::from_str_radix(&hex[4..6], 16).map_err(|_| ThemeError::InvalidColor {
        field,
        value: raw.to_owned(),
    })?;
    Ok(Color::Rgb(r, g, b))
}
