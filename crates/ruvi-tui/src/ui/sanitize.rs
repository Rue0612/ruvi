//! C0, C1, DEL, and `BiDi` control-character sanitizer for terminal safety.
//!
//! All untrusted text (buffer contents, file paths, float titles, status
//! messages, and command-line text) passes through this module before entering
//! [`crate::ui::CellGrid`], preventing ANSI CSI/OSC/DCS or `BiDi` spoofing
//! sequences from reaching the terminal.

use std::borrow::Cow;

/// Returns `true` if `ch` is a dangerous terminal or `BiDi` control character.
///
/// Matches:
/// - C0 control characters (`U+0000..=U+001F`)
/// - DEL (`U+007F`)
/// - C1 control characters (`U+0080..=U+009F`)
/// - Bidirectional override/isolate/mark controls (`U+061C`, `U+200E..=U+200F`,
///   `U+202A..=U+202E`, `U+2066..=U+2069`)
#[must_use]
pub const fn is_unsafe_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{0000}'..='\u{001F}'
            | '\u{007F}'
            | '\u{0080}'..='\u{009F}'
            | '\u{061C}'
            | '\u{200E}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

/// Sanitizes a single scalar value, returning `None` for unsafe control characters.
#[must_use]
pub const fn sanitize_char(ch: char) -> Option<char> {
    if is_unsafe_control(ch) {
        None
    } else {
        Some(ch)
    }
}

/// Strips all C0, DEL, C1, and `BiDi` control characters from `input`.
///
/// Returns [`Cow::Borrowed`] with zero allocation when `input` contains no
/// unsafe control characters.
#[must_use]
pub fn sanitize_text(input: &str) -> Cow<'_, str> {
    if input.is_ascii() && !input.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return Cow::Borrowed(input);
    }

    if !input.chars().any(is_unsafe_control) {
        return Cow::Borrowed(input);
    }

    let mut cleaned = String::with_capacity(input.len());
    for ch in input.chars() {
        if !is_unsafe_control(ch) {
            cleaned.push(ch);
        }
    }
    Cow::Owned(cleaned)
}

/// Strips all C0, DEL, C1, and `BiDi` control characters from a single grapheme cluster.
///
/// Returns [`Cow::Borrowed`] with zero allocation in the common safe case.
#[must_use]
pub fn sanitize_grapheme(grapheme: &str) -> Cow<'_, str> {
    sanitize_text(grapheme)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_ascii_and_unicode_borrow_zero_copy() {
        let ascii = "hello_world.rs:42";
        assert!(matches!(sanitize_text(ascii), Cow::Borrowed(s) if s == ascii));

        let unicode = "🦀 café 日本語";
        assert!(matches!(sanitize_text(unicode), Cow::Borrowed(s) if s == unicode));
    }

    #[test]
    fn strips_c0_del_c1_and_bidi_controls() {
        // CSI + OSC + DEL + C1 CSI (U+009B) + BiDi RLO (U+202E) + LRI (U+2066) + ALM (U+061C)
        let payload =
            "a\x1b[31mred\x1b]0;pwn\x07b\x7fc\u{009B}2Jd\u{202E}e\u{2066}f\u{061C}g\u{200E}h";
        let sanitized = sanitize_text(payload);
        assert_eq!(sanitized.as_ref(), "a[31mred]0;pwnbc2Jdefgh");
        assert!(!sanitized.chars().any(is_unsafe_control));
    }

    #[test]
    fn strips_all_c0_range() {
        for byte in 0u8..=0x1F {
            let ch = char::from(byte);
            assert!(is_unsafe_control(ch));
            assert_eq!(sanitize_char(ch), None);
        }
        assert_eq!(sanitize_char('\x7f'), None);
        for cp in 0x80u32..=0x9F {
            let ch = char::from_u32(cp).unwrap();
            assert!(is_unsafe_control(ch));
            assert_eq!(sanitize_char(ch), None);
        }
    }
}
