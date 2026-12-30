//! Layout of the `modern` statusline style (like Neovim's `mini.statusline`).
//!
//! [`modern_pieces`] turns plain data about one window into colored pieces that
//! exactly fill the window width; the renderer only paints them.

use ruvi_core::buffer::LineEnding;
use ruvi_core::git_signs::GitCounts;

use crate::ui::responsive::{BudgetItem, WidthTier, allocate_horizontal_budget};

#[path = "statusline_format.rs"]
mod format;

#[cfg(test)]
pub(crate) use self::format::format_size;
use self::format::{
    format_diagnostics, format_fileinfo, format_location, format_macro_recording,
    format_raw_filename, format_search, group, text_width, truncate_start,
};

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
    /// Active macro recording badge (`REC @a`).
    Recording,
    /// Git, diff, diagnostics and LSP block.
    Devinfo,
    /// File name and the fill after it.
    Filename,
    /// Where the debugged program stopped.
    Debug,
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
    /// Active macro recording register (`q{reg}`), if recording.
    pub macro_recording: Option<char>,
    pub icons: bool,
    pub git_head: Option<&'a str>,
    /// Lines of the file added, changed and removed since the index.
    pub git_counts: GitCounts,
    /// Diagnostics of the buffer by severity (`E`, `W`, `I`, `H`).
    pub diagnostics: [usize; 4],
    /// Absolute path (`%F`), `None` for an unnamed buffer.
    pub full_path: Option<&'a str>,
    /// Path relative to the working directory (`%f`).
    pub relative_path: Option<&'a str>,
    /// What to show where the file's name goes.
    pub instead_of_name: Option<&'a str>,
    /// A view ruvi draws (a plugin's chat): only its name shows, no file
    /// details or cursor position.
    pub view: bool,
    /// What the debugger is doing, after the file name; empty for nothing.
    pub debug: &'a str,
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
        "NORMAL" => Some(("Normal", "N", ModeKind::Normal)),
        "O-PENDING" => Some(("O-Pending", "O", ModeKind::Other)),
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
    macro_rec: String,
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

/// `+1 ~2 -3`, without the zeros, as `mini.statusline` shows what gitsigns
/// counts.
fn format_git_counts(counts: GitCounts) -> String {
    let parts = [
        ('+', counts.added),
        ('~', counts.changed),
        ('-', counts.removed),
    ];
    let shown = parts.into_iter().filter(|&(_, count)| count > 0);
    let shown: Vec<String> = shown
        .map(|(sign, count)| format!("{sign}{count}"))
        .collect();
    shown.join(" ")
}

/// `text` when it fits, else nothing.
fn keep_if(fits: bool, text: String) -> String {
    if fits { text } else { String::new() }
}

fn filename_budget(raw_filename: &str, preferred: usize) -> (usize, usize) {
    let full = if raw_filename.is_empty() {
        0
    } else {
        text_width(raw_filename) + 2
    };
    let min = full.min(FILENAME_MIN);
    let pref = full.min(preferred).saturating_sub(min);
    (min, pref)
}

fn extension_width(tier: WidthTier, long: &str, short: &str) -> usize {
    if tier.is_wide() {
        text_width(long).saturating_sub(text_width(short))
    } else {
        0
    }
}

fn select_modern_sections(input: &ModernInput<'_>) -> ModernSections {
    let width = usize::from(input.width);
    let tier = WidthTier::for_cols(input.width);
    let (long, short, kind) = mode_info(input.mode);
    let (mode_short, mode_long) = (group(&[short]), group(&[long]));
    let macro_rec_full = format_macro_recording(input.macro_recording);
    let diag_compact = format_diagnostics(input.diagnostics);
    let diag_prefix = if input.icons { "\u{f0536} " } else { "Diag " };
    let git_prefix = if input.icons { "\u{e725} " } else { "Git " };
    let git_head = input.git_head.map(|h| if h.is_empty() { "-" } else { h });
    let git_full = git_head
        .map(|h| format!("{git_prefix}{h}"))
        .unwrap_or_default();

    let diff = format_git_counts(input.git_counts);
    // What stands in for the name matters more than Git and the file type.
    let (raw_filename, preferred) = match input.instead_of_name {
        Some(text) => (text.to_owned(), width),
        None => (format_raw_filename(input), FILENAME_PREFERRED),
    };
    let (fn_min, fn_pref) = filename_budget(&raw_filename, preferred);
    let fileinfo_short = format_fileinfo(input, false);
    let fileinfo_full = format_fileinfo(input, true);
    let search_str = format_search(input);
    let location = format_location(input);

    let diag_lbl_w = if diag_compact.is_empty() || input.width < DIAG_LABEL_MIN {
        0
    } else {
        text_width(diag_prefix)
    };
    let mode_ext = extension_width(tier, &mode_long, &mode_short);
    let fi_ext = extension_width(tier, &fileinfo_full, &fileinfo_short);

    let items = [
        BudgetItem::new(0, text_width(&mode_short)),
        BudgetItem::new(0, group_delta(&location, true)),
        BudgetItem::new(1, text_width(&macro_rec_full)),
        BudgetItem::new(1, group_delta(&search_str, location.is_empty())),
        BudgetItem::new(2, group_delta(&diag_compact, true)),
        BudgetItem::new(3, fn_min),
        BudgetItem::new(3, fn_pref),
        BudgetItem::new(4, group_delta(&git_full, diag_compact.is_empty())),
        BudgetItem::new(4, group_delta(&diff, false)),
        BudgetItem::new(5, text_width(&fileinfo_short)),
        BudgetItem::new(6, diag_lbl_w),
        BudgetItem::new(7, mode_ext),
        BudgetItem::new(8, fi_ext),
    ];
    let (fits, remaining) = allocate_horizontal_budget(&items, width);
    let [
        _,
        _,
        macro_fits,
        search_fits,
        diag_fits,
        _,
        _,
        git_fits,
        diff_fits,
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
    let macro_rec = keep_if(macro_fits, macro_rec_full);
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
    ModernSections {
        kind,
        mode,
        macro_rec,
        devinfo: group(&[git, keep_if(diff_fits, diff), diag]),
        raw_filename,
        fileinfo: keep_if(fileinfo_fits, fileinfo),
        right_mode: group(&[keep_if(search_fits, search_str), location]),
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
        macro_rec,
        devinfo,
        raw_filename,
        mut fileinfo,
        mut right_mode,
    } = select_modern_sections(input);

    let fixed = text_width(&mode)
        + text_width(&macro_rec)
        + text_width(&devinfo)
        + text_width(&fileinfo)
        + text_width(&right_mode);
    let room = width.saturating_sub(fixed);
    let filename = if room >= 3 {
        format!(" {} ", truncate_start(&raw_filename, room - 2))
    } else {
        String::new()
    };
    let left_over = room.saturating_sub(text_width(&filename));
    let debug = keep_if(text_width(input.debug) <= left_over, input.debug.to_owned());
    let fill = left_over - text_width(&debug);

    let left = text_width(&mode) + text_width(&macro_rec) + text_width(&devinfo);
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
            text: macro_rec,
            role: Role::Recording,
        },
        Piece {
            text: devinfo,
            role: Role::Devinfo,
        },
        Piece {
            text: filename,
            role: Role::Filename,
        },
        Piece {
            text: debug,
            role: Role::Debug,
        },
        Piece {
            text: " ".repeat(fill),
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
