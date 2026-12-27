//! Pure text formatting helpers for the modern statusline layout.

use ruvi_core::buffer::LineEnding;
use unicode_width::UnicodeWidthStr;

use crate::ui::icons::file_icon;
use crate::ui::sanitize::sanitize_text;

use super::ModernInput;

/// Width below which the full path switches to the relative path.
const FILENAME_TRUNC: u16 = 140;
/// Search counts above this show as `>99`, like Neovim's `searchcount()` default.
const SEARCH_MAX_COUNT: usize = 99;

/// Human file size like mini.statusline: `512B`, `4.21KiB`, `1.50MiB`.
pub(crate) fn format_size(bytes: usize) -> String {
    #[expect(clippy::cast_precision_loss, reason = "display only")]
    let size = bytes as f64;
    if bytes < 1024 {
        format!("{bytes}B")
    } else if bytes < 1024 * 1024 {
        format!("{:.2}KiB", size / 1024.0)
    } else {
        format!("{:.2}MiB", size / (1024.0 * 1024.0))
    }
}

pub(super) fn format_count(n: usize) -> String {
    if n > SEARCH_MAX_COUNT {
        format!(">{SEARCH_MAX_COUNT}")
    } else {
        n.to_string()
    }
}

pub(super) fn text_width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// ` a b ` for the non-empty strings of a group, or nothing when all are empty.
pub(super) fn group(strings: &[String]) -> String {
    let parts: Vec<&str> = strings
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!(" {} ", parts.join(" "))
    }
}

/// Keeps the end of `text` within `max` columns, marking the cut with `<`
/// like Neovim's `%<`.
pub(super) fn truncate_start(text: &str, max: usize) -> String {
    if text_width(text) <= max {
        return text.to_owned();
    }
    if max == 0 {
        return String::new();
    }
    let mut kept: Vec<char> = Vec::new();
    let mut used = 1; // the `<` marker
    for ch in text.chars().rev() {
        let w = text_width(ch.encode_utf8(&mut [0; 4]));
        if used + w > max {
            break;
        }
        used += w;
        kept.push(ch);
    }
    let mut out = String::from("<");
    out.extend(kept.into_iter().rev());
    out
}

pub(super) fn format_diagnostics(counts: [usize; 4]) -> String {
    ['E', 'W', 'I', 'H']
        .iter()
        .zip(counts)
        .filter(|&(_, n)| n > 0)
        .map(|(sign, n)| format!("{sign}{n}"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn format_fileinfo(input: &ModernInput<'_>, detailed: bool) -> String {
    let Some(ft) = input.filetype.filter(|ft| !ft.is_empty() && !input.view) else {
        return String::new();
    };
    let mut parts = Vec::new();
    if input.icons {
        let name = input
            .full_path
            .and_then(|p| std::path::Path::new(p).file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("");
        parts.push(file_icon(name).0.to_owned());
    }
    parts.push(ft.to_owned());
    if detailed {
        let format = match input.line_ending {
            LineEnding::Lf => "unix",
            LineEnding::CrLf => "dos",
        };
        parts.push(format!("utf-8[{format}]"));
        parts.push(format_size(input.size_bytes));
    }
    group(&[parts.join(" ")])
}

pub(super) fn format_raw_filename(input: &ModernInput<'_>) -> String {
    let path = if input.width < FILENAME_TRUNC {
        input.relative_path.or(input.full_path)
    } else {
        input.full_path
    };
    let mut name = path.unwrap_or("[No Name]").to_owned();
    if input.dirty {
        name.push_str("[+]");
    }
    if input.readonly {
        name.push_str("[RO]");
    }
    if input.truncated {
        name.push_str("[TRUNC 10MiB]");
    } else if input.large_file_guard {
        name.push_str("[LARGE]");
    }
    if input.binary_guard {
        name.push_str("[BIN]");
    }
    if input.encoding_lossy {
        name.push_str("[LOSSY]");
    }
    name
}

/// `3/7` while search highlighting is on.
pub(super) fn format_search(input: &ModernInput<'_>) -> String {
    match input.search {
        Some((cur, tot)) if tot > 0 => format!("{}/{}", format_count(cur), format_count(tot)),
        _ => String::new(),
    }
}

/// The cursor's line and column, for a window with a file.
pub(super) fn format_location(input: &ModernInput<'_>) -> String {
    if input.view {
        String::new()
    } else {
        format!("{:>2}:{:<2}", input.line, input.virtual_col)
    }
}

pub(super) fn format_macro_recording(reg: Option<char>) -> String {
    reg.map_or_else(String::new, |r| {
        let label = sanitize_text(&format!("REC @{r}")).into_owned();
        group(&[label])
    })
}
