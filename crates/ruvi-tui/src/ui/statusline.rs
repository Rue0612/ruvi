//! Layout of the `modern` statusline style (like Neovim's `mini.statusline`).
//!
//! [`modern_pieces`] turns plain data about one window into colored pieces that
//! exactly fill the window width; the renderer only paints them.

use ruvi_core::buffer::LineEnding;
use unicode_width::UnicodeWidthStr;

use crate::ui::icons::file_icon;

/// Window widths below which a section is shortened or hidden (mini.statusline defaults).
const MODE_TRUNC: u16 = 120;
const GIT_TRUNC: u16 = 40;
const SEARCH_TRUNC: u16 = 75;
const DIAGNOSTICS_TRUNC: u16 = 75;
const FILENAME_TRUNC: u16 = 140;
const FILEINFO_TRUNC: u16 = 120;
/// Search counts above this show as `>99`, like Neovim's `searchcount()` default.
const SEARCH_MAX_COUNT: usize = 99;

/// Mode color family: picks the color of the mode and location blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ModeKind {
    Normal,
    Insert,
    Visual,
    Replace,
    Command,
    Other,
}

/// What a piece of the statusline is, which decides its colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// Mode block and the search + location block, in the mode color.
    Mode(ModeKind),
    /// Git, diff, diagnostics and LSP block.
    Devinfo,
    /// File name and the fill after it.
    Filename,
    /// File type, encoding, format and size block.
    Fileinfo,
    /// Whole bar of a window without focus.
    Inactive,
}

/// One colored run of text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    pub text: String,
    pub role: Role,
}

/// Everything the modern statusline shows for one window.
#[derive(Clone, Debug)]
pub(crate) struct ModernInput<'a> {
    pub width: u16,
    pub active: bool,
    /// Mode label from the snapshot (`NORMAL`, `V-LINE`, ...).
    pub mode: &'a str,
    pub icons: bool,
    pub git_head: Option<&'a str>,
    /// Diagnostics of the buffer by severity (`E`, `W`, `I`, `H`).
    pub diagnostics: [usize; 4],
    /// Absolute path (`%F`), `None` for an unnamed buffer.
    pub full_path: Option<&'a str>,
    /// Path relative to the working directory (`%f`).
    pub relative_path: Option<&'a str>,
    /// A view ruvi draws (a plugin's chat): only its name shows, no file
    /// details or cursor position.
    pub view: bool,
    pub dirty: bool,
    pub readonly: bool,
    pub truncated: bool,
    pub large_file_guard: bool,
    pub binary_guard: bool,
    pub encoding_lossy: bool,
    pub filetype: Option<&'a str>,
    pub line_ending: LineEnding,
    pub size_bytes: usize,
    /// `(current, total)` search matches while search highlighting is on.
    pub search: Option<(usize, usize)>,
    /// 1-based line and virtual (screen) column of the cursor.
    pub line: usize,
    pub virtual_col: usize,
}

/// Long and short mode labels plus color family for a snapshot mode label.
pub(crate) fn mode_info(mode: &str) -> (String, String, ModeKind) {
    let known = match mode {
        "NORMAL" | "O-PENDING" => Some(("Normal", "N", ModeKind::Normal)),
        "INSERT" => Some(("Insert", "I", ModeKind::Insert)),
        "VISUAL" => Some(("Visual", "V", ModeKind::Visual)),
        "V-LINE" => Some(("V-Line", "V-L", ModeKind::Visual)),
        "V-BLOCK" => Some(("V-Block", "V-B", ModeKind::Visual)),
        "REPLACE" => Some(("Replace", "R", ModeKind::Replace)),
        "COMMAND" => Some(("Command", "C", ModeKind::Command)),
        "SELECT" => Some(("Select", "S", ModeKind::Other)),
        "TERMINAL" => Some(("Terminal", "T", ModeKind::Other)),
        _ => None,
    };
    if let Some((long, short, kind)) = known {
        return (long.to_owned(), short.to_owned(), kind);
    }
    let mut chars = mode.chars();
    let long = chars.next().map_or_else(String::new, |first| {
        first
            .to_uppercase()
            .chain(chars.flat_map(char::to_lowercase))
            .collect()
    });
    let short = long.chars().next().map(String::from).unwrap_or_default();
    (long, short, ModeKind::Other)
}

/// Human file size like mini.statusline: `512B`, `4.21KiB`, `1.50MiB`.
pub(crate) fn format_size(bytes: usize) -> String {
    #[allow(clippy::cast_precision_loss)] // display only
    let size = bytes as f64;
    if bytes < 1024 {
        format!("{bytes}B")
    } else if bytes < 1024 * 1024 {
        format!("{:.2}KiB", size / 1024.0)
    } else {
        format!("{:.2}MiB", size / (1024.0 * 1024.0))
    }
}

fn format_count(n: usize) -> String {
    if n > SEARCH_MAX_COUNT {
        format!(">{SEARCH_MAX_COUNT}")
    } else {
        n.to_string()
    }
}

fn text_width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// ` a b ` for the non-empty strings of a group, or nothing when all are empty.
fn group(strings: &[String]) -> String {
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
fn truncate_start(text: &str, max: usize) -> String {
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

/// Builds the pieces of one window's statusline; their widths add up to `width`.
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
pub(crate) fn modern_pieces(input: &ModernInput<'_>) -> Vec<Piece> {
    let width = usize::from(input.width);
    if !input.active {
        let text = input.full_path.unwrap_or("");
        let text = truncate_start(text, width);
        let fill = width.saturating_sub(text_width(&text));
        return vec![Piece {
            text: format!("{text}{}", " ".repeat(fill)),
            role: Role::Inactive,
        }];
    }

    let (long, short, kind) = mode_info(input.mode);
    let mode = group(&[if input.width < MODE_TRUNC {
        short
    } else {
        long
    }]);

    let git = match input.git_head {
        Some(head) if input.width >= GIT_TRUNC => {
            let head = if head.is_empty() { "-" } else { head };
            if input.icons {
                format!("\u{e725} {head}")
            } else {
                format!("Git {head}")
            }
        }
        _ => String::new(),
    };
    let diagnostics = if input.width >= DIAGNOSTICS_TRUNC {
        let parts: Vec<String> = ['E', 'W', 'I', 'H']
            .iter()
            .zip(input.diagnostics)
            .filter(|&(_, n)| n > 0)
            .map(|(sign, n)| format!("{sign}{n}"))
            .collect();
        if parts.is_empty() {
            String::new()
        } else {
            let icon = if input.icons { "\u{f0536}" } else { "Diag" };
            format!("{icon} {}", parts.join(" "))
        }
    } else {
        String::new()
    };
    let devinfo = group(&[git, diagnostics]);

    let path = if input.width < FILENAME_TRUNC {
        input.relative_path.or(input.full_path)
    } else {
        input.full_path
    };
    let mut filename = path.unwrap_or("[No Name]").to_owned();
    if input.dirty {
        filename.push_str("[+]");
    }
    if input.readonly {
        filename.push_str("[RO]");
    }
    if input.truncated {
        filename.push_str("[TRUNC 10MiB]");
    } else if input.large_file_guard {
        filename.push_str("[LARGE]");
    }
    if input.binary_guard {
        filename.push_str("[BIN]");
    }
    if input.encoding_lossy {
        filename.push_str("[LOSSY]");
    }

    let fileinfo = match input.filetype {
        _ if input.view => String::new(),
        Some(ft) if !ft.is_empty() => {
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
            if input.width >= FILEINFO_TRUNC {
                let format = match input.line_ending {
                    LineEnding::Lf => "unix",
                    LineEnding::CrLf => "dos",
                };
                parts.push(format!("utf-8[{format}]"));
                parts.push(format_size(input.size_bytes));
            }
            group(&[parts.join(" ")])
        }
        _ => String::new(),
    };

    let search = match input.search {
        Some((current, total)) if total > 0 && input.width >= SEARCH_TRUNC => {
            format!("{}/{}", format_count(current), format_count(total))
        }
        _ => String::new(),
    };
    let location = if input.view {
        String::new()
    } else {
        format!("{:>2}:{:<2}", input.line, input.virtual_col)
    };
    let right_mode = group(&[search, location]);

    let fixed =
        text_width(&mode) + text_width(&devinfo) + text_width(&fileinfo) + text_width(&right_mode);
    // The file name group gets what is left, cut from its start (`%<`).
    let room = width.saturating_sub(fixed);
    let filename = if room >= 3 {
        format!(" {} ", truncate_start(&filename, room - 2))
    } else {
        String::new()
    };
    let fill = room.saturating_sub(text_width(&filename));

    // Still too wide: like Neovim, keep cutting after `%<` from the start, so
    // the file info loses its start first and the location stays visible.
    let (mut fileinfo, mut right_mode) = (fileinfo, right_mode);
    let left = text_width(&mode) + text_width(&devinfo);
    let right_room = width.saturating_sub(left);
    if text_width(&fileinfo) + text_width(&right_mode) > right_room {
        let keep_info = right_room.saturating_sub(text_width(&right_mode));
        fileinfo = truncate_start(&fileinfo, keep_info);
        if keep_info == 0 {
            right_mode = truncate_start(&right_mode, right_room);
        }
    }

    let mut pieces = vec![
        Piece {
            text: mode,
            role: Role::Mode(kind),
        },
        Piece {
            text: devinfo,
            role: Role::Devinfo,
        },
        Piece {
            text: format!("{filename}{}", " ".repeat(fill)),
            role: Role::Filename,
        },
        Piece {
            text: fileinfo,
            role: Role::Fileinfo,
        },
        Piece {
            text: right_mode,
            role: Role::Mode(kind),
        },
    ];
    pieces.retain(|p| !p.text.is_empty());
    pieces
}

#[cfg(test)]
#[path = "statusline_tests.rs"]
mod tests;
