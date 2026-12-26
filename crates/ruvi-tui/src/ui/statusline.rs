//! Layout of the `modern` statusline style (like Neovim's `mini.statusline`).
//!
//! [`modern_pieces`] turns plain data about one window into colored pieces that
//! exactly fill the window width; the renderer only paints them.

use ruvi_core::buffer::LineEnding;
use unicode_width::UnicodeWidthStr;

use crate::ui::icons::file_icon;
use crate::ui::responsive::{BudgetItem, WidthTier, allocate_horizontal_budget};

/// Width below which the full path switches to the relative path.
const FILENAME_TRUNC: u16 = 140;
/// Width at or above which diagnostics include the `Diag`/icon prefix.
const DIAG_LABEL_MIN: u16 = 75;
/// Fewest columns kept for the file name, with its padding.
const FILENAME_MIN: usize = 6;
/// Columns the file name gets before Git and the file type.
const FILENAME_PREFERRED: usize = 13;
/// Width below which a Git branch that does not fit is left out, not cut.
const GIT_CUT_MIN: u16 = 40;
/// Fewest columns worth showing of a cut Git branch.
const GIT_HEAD_MIN: usize = 4;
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

fn format_diagnostics(counts: [usize; 4]) -> String {
    ['E', 'W', 'I', 'H']
        .iter()
        .zip(counts)
        .filter(|&(_, n)| n > 0)
        .map(|(sign, n)| format!("{sign}{n}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_fileinfo(input: &ModernInput<'_>, detailed: bool) -> String {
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

fn format_raw_filename(input: &ModernInput<'_>) -> String {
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

fn group_delta(item: &str, sibling_empty: bool) -> usize {
    if item.is_empty() {
        0
    } else if sibling_empty {
        text_width(item) + 2
    } else {
        text_width(item) + 1
    }
}

struct ModernSections {
    kind: ModeKind,
    mode: String,
    devinfo: String,
    raw_filename: String,
    fileinfo: String,
    right_mode: String,
}

fn compact_git(
    full: String,
    head: Option<&str>,
    prefix: &str,
    admitted: bool,
    width: u16,
    diag_empty: bool,
    remaining: usize,
) -> String {
    if admitted && !full.is_empty() {
        return full;
    }
    if let Some(head) = head.filter(|_| width >= GIT_CUT_MIN) {
        let pad = if diag_empty { 2 } else { 1 };
        let avail = remaining.saturating_sub(text_width(prefix) + pad);
        if avail >= GIT_HEAD_MIN {
            return format!("{prefix}{}", truncate_start(head, avail));
        }
    }
    String::new()
}

/// `3/7` while search highlighting is on.
fn format_search(input: &ModernInput<'_>) -> String {
    match input.search {
        Some((cur, tot)) if tot > 0 => format!("{}/{}", format_count(cur), format_count(tot)),
        _ => String::new(),
    }
}

/// The cursor's line and column, for a window with a file.
fn format_location(input: &ModernInput<'_>) -> String {
    if input.view {
        String::new()
    } else {
        format!("{:>2}:{:<2}", input.line, input.virtual_col)
    }
}

/// `text` when it fits, else nothing.
fn keep_if(fits: bool, text: String) -> String {
    if fits { text } else { String::new() }
}

fn select_modern_sections(input: &ModernInput<'_>) -> ModernSections {
    let width = usize::from(input.width);
    let tier = WidthTier::for_cols(input.width);
    let (long, short, kind) = mode_info(input.mode);
    let (mode_short, mode_long) = (group(&[short]), group(&[long]));
    let diag_compact = format_diagnostics(input.diagnostics);
    let diag_prefix = if input.icons { "\u{f0536} " } else { "Diag " };
    let git_prefix = if input.icons { "\u{e725} " } else { "Git " };
    let git_head = input.git_head.map(|h| if h.is_empty() { "-" } else { h });
    let git_full = git_head
        .map(|h| format!("{git_prefix}{h}"))
        .unwrap_or_default();

    let raw_filename = format_raw_filename(input);
    let fn_full = if raw_filename.is_empty() {
        0
    } else {
        text_width(&raw_filename) + 2
    };
    let fn_min = fn_full.min(FILENAME_MIN);
    let fn_pref = fn_full.min(FILENAME_PREFERRED).saturating_sub(fn_min);

    let fileinfo_short = format_fileinfo(input, false);
    let fileinfo_full = format_fileinfo(input, true);
    let search_str = format_search(input);
    let location = format_location(input);

    let diag_lbl_w = if diag_compact.is_empty() || input.width < DIAG_LABEL_MIN {
        0
    } else {
        text_width(diag_prefix)
    };
    let mode_ext = if tier.is_wide() {
        text_width(&mode_long).saturating_sub(text_width(&mode_short))
    } else {
        0
    };
    let fi_ext = if tier.is_wide() {
        text_width(&fileinfo_full).saturating_sub(text_width(&fileinfo_short))
    } else {
        0
    };

    let items = [
        BudgetItem::new(0, text_width(&mode_short)),
        BudgetItem::new(0, group_delta(&location, true)),
        BudgetItem::new(1, group_delta(&search_str, location.is_empty())),
        BudgetItem::new(2, group_delta(&diag_compact, true)),
        BudgetItem::new(3, fn_min),
        BudgetItem::new(3, fn_pref),
        BudgetItem::new(4, group_delta(&git_full, diag_compact.is_empty())),
        BudgetItem::new(5, text_width(&fileinfo_short)),
        BudgetItem::new(6, diag_lbl_w),
        BudgetItem::new(7, mode_ext),
        BudgetItem::new(8, fi_ext),
    ];
    let (fits, remaining) = allocate_horizontal_budget(&items, width);
    let [
        _,
        _,
        search_fits,
        diag_fits,
        _,
        _,
        git_fits,
        fileinfo_fits,
        diag_label_fits,
        mode_long_fits,
        fileinfo_full_fits,
    ] = fits;

    let mode = if mode_long_fits && mode_ext > 0 {
        mode_long
    } else {
        mode_short
    };
    let diag = if diag_label_fits && diag_lbl_w > 0 {
        format!("{diag_prefix}{diag_compact}")
    } else {
        diag_compact
    };
    let diag = keep_if(diag_fits, diag);
    let git = compact_git(
        git_full,
        git_head,
        git_prefix,
        git_fits,
        input.width,
        diag.is_empty(),
        remaining,
    );
    let fileinfo = if fileinfo_full_fits && fi_ext > 0 {
        fileinfo_full
    } else {
        fileinfo_short
    };
    let fileinfo = keep_if(fileinfo_fits, fileinfo);
    let search = keep_if(search_fits, search_str);
    ModernSections {
        kind,
        mode,
        devinfo: group(&[git, diag]),
        raw_filename,
        fileinfo,
        right_mode: group(&[search, location]),
    }
}

/// Builds the pieces of one window's statusline; their widths add up to `width`.
pub(crate) fn modern_pieces(input: &ModernInput<'_>) -> Vec<Piece> {
    let width = usize::from(input.width);
    if !input.active {
        let text = truncate_start(input.full_path.unwrap_or(""), width);
        let fill = width.saturating_sub(text_width(&text));
        return vec![Piece {
            text: format!("{text}{}", " ".repeat(fill)),
            role: Role::Inactive,
        }];
    }

    let ModernSections {
        kind,
        mode,
        devinfo,
        raw_filename,
        mut fileinfo,
        mut right_mode,
    } = select_modern_sections(input);

    let fixed =
        text_width(&mode) + text_width(&devinfo) + text_width(&fileinfo) + text_width(&right_mode);
    let room = width.saturating_sub(fixed);
    let filename = if room >= 3 {
        format!(" {} ", truncate_start(&raw_filename, room - 2))
    } else {
        String::new()
    };
    let fill = room.saturating_sub(text_width(&filename));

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
