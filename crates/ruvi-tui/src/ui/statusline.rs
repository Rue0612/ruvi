//! Layout of the `modern` statusline style (like Neovim's `mini.statusline`).
//!
//! [`modern_pieces`] turns plain data about one window into colored pieces that
//! exactly fill the window width; the renderer only paints them.

use ruvi_core::buffer::LineEnding;
use ruvi_core::diagnostics::DiagnosticSeverity;
use ruvi_core::git_signs::GitCounts;

use crate::ui::responsive::{BudgetItem, WidthTier, allocate_horizontal_budget};

#[path = "statusline_counts.rs"]
mod counts;
#[path = "statusline_format.rs"]
mod format;

use self::counts::{git_pieces, problem_pieces};

#[cfg(test)]
pub(crate) use self::format::format_size;
use self::format::{
    format_fileinfo, format_location, format_macro_recording, format_raw_filename, format_search,
    group, text_width, truncate_start,
};

/// After the mode's block: the gap and the stripe in the mode's color.
const STRIPE: &str = "┃";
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

/// Which lines a Git count is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GitCount {
    Added,
    Changed,
    Removed,
}

/// What a piece of the statusline is, which decides its colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// Mode block and the location block, in the mode color.
    Mode(ModeKind),
    /// The stripe that sets the mode apart from the bar, in the mode color.
    Stripe(ModeKind),
    /// Active macro recording badge (`REC @a`).
    Recording,
    /// The Git branch.
    Devinfo,
    /// How many problems of a severity the file has, as a block.
    Problems(DiagnosticSeverity),
    /// Lines of the file that changed since the index.
    Git(GitCount),
    /// File name and the fill after it.
    Filename,
    /// Where the debugged program stopped.
    Debug,
    /// The search count, and the file's type, encoding, format and size.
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
    /// There are no colors: letters say the severity of a count.
    pub letters: bool,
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

/// The blanks around a group.
const GROUP_PADDING: usize = 2;

fn pieces_width(pieces: &[Piece]) -> usize {
    pieces.iter().map(|piece| text_width(&piece.text)).sum()
}

struct ModernSections {
    kind: ModeKind,
    mode: String,
    macro_rec: String,
    devinfo: String,
    raw_filename: String,
    /// Problems and Git counts, after the name.
    counts: Vec<Piece>,
    search: String,
    fileinfo: String,
    location: String,
}

fn compact_git(
    full: String,
    head: Option<&str>,
    prefix: &str,
    admitted: bool,
    width: u16,
    remaining: usize,
) -> String {
    if admitted && !full.is_empty() {
        return full;
    }
    if let Some(head) = head.filter(|_| width >= GIT_CUT_MIN) {
        let avail = remaining.saturating_sub(text_width(prefix) + GROUP_PADDING);
        if avail >= GIT_HEAD_MIN {
            return format!("{prefix}{}", truncate_start(head, avail));
        }
    }
    String::new()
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
    let problems = problem_pieces(input.diagnostics, input.letters);
    let git_prefix = if input.icons { "\u{e725} " } else { "Git " };
    let git_head = input.git_head.map(|h| if h.is_empty() { "-" } else { h });
    let git_full = git_head
        .map(|h| format!("{git_prefix}{h}"))
        .unwrap_or_default();

    let changes = git_pieces(input.git_counts);
    // What stands in for the name matters more than Git and the file type.
    let (raw_filename, preferred) = match input.instead_of_name {
        Some(text) => (text.to_owned(), width),
        None => (format_raw_filename(input), FILENAME_PREFERRED),
    };
    let (fn_min, fn_pref) = filename_budget(&raw_filename, preferred);
    let fileinfo_short = format_fileinfo(input, false);
    let fileinfo_full = format_fileinfo(input, true);
    let search = group(&[format_search(input)]);
    let location = group(&[format_location(input)]);

    let mode_ext = extension_width(tier, &mode_long, &mode_short);
    let fi_ext = extension_width(tier, &fileinfo_full, &fileinfo_short);

    let items = [
        BudgetItem::new(0, text_width(&mode_short) + text_width(STRIPE)),
        BudgetItem::new(0, text_width(&location)),
        BudgetItem::new(1, text_width(&macro_rec_full)),
        BudgetItem::new(1, text_width(&search)),
        BudgetItem::new(2, pieces_width(&problems)),
        BudgetItem::new(3, fn_min),
        BudgetItem::new(3, fn_pref),
        BudgetItem::new(4, text_width(&group(std::slice::from_ref(&git_full)))),
        BudgetItem::new(4, pieces_width(&changes)),
        BudgetItem::new(5, text_width(&fileinfo_short)),
        BudgetItem::new(7, mode_ext),
        BudgetItem::new(8, fi_ext),
    ];
    let (fits, remaining) = allocate_horizontal_budget(&items, width);
    let [
        _,
        _,
        macro_fits,
        search_fits,
        problems_fit,
        _,
        _,
        git_fits,
        changes_fit,
        fileinfo_fits,
        mode_long_fits,
        fileinfo_full_fits,
    ] = fits;

    let mode = if mode_long_fits && mode_ext > 0 {
        mode_long
    } else {
        mode_short
    };
    let macro_rec = keep_if(macro_fits, macro_rec_full);
    let git = compact_git(
        git_full,
        git_head,
        git_prefix,
        git_fits,
        input.width,
        remaining,
    );
    let fileinfo = if fileinfo_full_fits && fi_ext > 0 {
        fileinfo_full
    } else {
        fileinfo_short
    };
    let mut counts = if problems_fit { problems } else { Vec::new() };
    if changes_fit {
        counts.extend(changes);
    }
    ModernSections {
        kind,
        mode,
        macro_rec,
        devinfo: group(&[git]),
        raw_filename,
        counts,
        search: keep_if(search_fits, search),
        fileinfo: keep_if(fileinfo_fits, fileinfo),
        location,
    }
}

/// Cuts what doesn't fit on a bar too narrow even for the mode and the
/// location, which are always there.
fn cut_to(pieces: &mut Vec<Piece>, width: usize) {
    let mut room = width;
    for piece in pieces.iter_mut() {
        piece.text = truncate_start(&piece.text, room);
        room -= text_width(&piece.text);
    }
    pieces.retain(|p| !p.text.is_empty());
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
        counts,
        search,
        fileinfo,
        location,
    } = select_modern_sections(input);

    let stripe = keep_if(width > text_width(&mode), STRIPE.to_owned());
    let left = [&mode, &stripe, &macro_rec, &devinfo].map(|text| text_width(text));
    let left: usize = left.iter().sum();
    let right = text_width(&search) + text_width(&fileinfo) + text_width(&location);
    let room = width.saturating_sub(left + pieces_width(&counts) + right);
    let filename = if room >= 3 {
        format!(" {} ", truncate_start(&raw_filename, room - 2))
    } else {
        String::new()
    };
    let left_over = room.saturating_sub(text_width(&filename));
    let debug = keep_if(!input.debug.is_empty(), format!("{} ", input.debug));
    let debug = keep_if(text_width(&debug) <= left_over, debug);
    let fill = left_over - text_width(&debug);

    let piece = |text: String, role: Role| Piece { text, role };
    let mut pieces = vec![
        piece(mode, Role::Mode(kind)),
        piece(stripe, Role::Stripe(kind)),
        piece(macro_rec, Role::Recording),
        piece(devinfo, Role::Devinfo),
        piece(filename, Role::Filename),
        piece(debug, Role::Debug),
    ];
    pieces.extend(counts);
    pieces.extend([
        piece(" ".repeat(fill), Role::Filename),
        piece(search, Role::Fileinfo),
        piece(fileinfo, Role::Fileinfo),
        piece(location, Role::Mode(kind)),
    ]);
    pieces.retain(|p| !p.text.is_empty());
    cut_to(&mut pieces, width);
    pieces
}

#[cfg(test)]
#[path = "statusline_tests.rs"]
mod tests;
