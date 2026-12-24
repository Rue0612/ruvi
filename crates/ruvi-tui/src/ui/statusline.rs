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
mod tests {
    use super::*;

    #[test]
    fn a_view_shows_only_its_name() {
        let mut view = input(120);
        view.view = true;
        view.git_head = None;
        view.full_path = Some("Chat demo-1");
        view.relative_path = Some("Chat demo-1");
        let text: String = modern_pieces(&view).into_iter().map(|p| p.text).collect();
        assert!(text.contains("Chat demo-1"), "{text:?}");
        assert!(!text.contains("rust") && !text.contains("12:"), "{text:?}");
    }

    fn input(width: u16) -> ModernInput<'static> {
        ModernInput {
            width,
            active: true,
            mode: "NORMAL",
            icons: false,
            git_head: Some("main"),
            diagnostics: [0; 4],
            full_path: Some("/home/rue/ruvi/src/main.rs"),
            relative_path: Some("src/main.rs"),
            view: false,
            dirty: false,
            readonly: false,
            filetype: Some("rust"),
            line_ending: LineEnding::Lf,
            size_bytes: 4311,
            search: None,
            line: 12,
            virtual_col: 5,
        }
    }

    fn line(pieces: &[Piece]) -> String {
        pieces.iter().map(|p| p.text.as_str()).collect()
    }

    #[test]
    fn diagnostics_counts_show_after_git_when_there_is_room() {
        let mut i = input(150);
        i.diagnostics = [2, 0, 1, 0];
        assert!(line(&modern_pieces(&i)).contains(" Git main Diag E2 I1 "));
        i.diagnostics = [0; 4];
        assert!(!line(&modern_pieces(&i)).contains("Diag"));
        i.diagnostics = [1, 0, 0, 0];
        i.width = 60;
        assert!(!line(&modern_pieces(&i)).contains("Diag"));
    }

    #[test]
    fn wide_window_shows_every_section() {
        let mut i = input(150);
        i.dirty = true;
        i.search = Some((3, 7));
        let pieces = modern_pieces(&i);
        let text = line(&pieces);
        assert_eq!(text_width(&text), 150);
        assert!(
            text.starts_with(" Normal  Git main  /home/rue/ruvi/src/main.rs[+] "),
            "{text:?}"
        );
        assert!(
            text.ends_with(" rust utf-8[unix] 4.21KiB  3/7 12:5  "),
            "{text:?}"
        );
        assert_eq!(pieces[0].role, Role::Mode(ModeKind::Normal));
        assert_eq!(pieces.last().unwrap().role, Role::Mode(ModeKind::Normal));
    }

    #[test]
    fn narrow_window_shortens_and_hides_sections() {
        let mut i = input(80);
        i.search = Some((3, 7));
        let text = line(&modern_pieces(&i));
        assert!(text.starts_with(" N  Git main  src/main.rs "), "{text:?}");
        assert!(text.ends_with(" rust  3/7 12:5  "), "{text:?}");

        let mut i = input(60);
        i.search = Some((3, 7));
        let text = line(&modern_pieces(&i));
        assert!(text.ends_with(" rust  12:5  "), "{text:?}");
        assert_eq!(text_width(&text), 60);

        let text = line(&modern_pieces(&input(30)));
        assert!(text.starts_with(" N  src/main.rs"), "{text:?}");
        assert_eq!(text_width(&text), 30);
    }

    #[test]
    fn very_narrow_window_keeps_the_location() {
        let mut i = input(40);
        i.git_head = Some("feature/statusline-wide");
        let text = line(&modern_pieces(&i));
        assert_eq!(text_width(&text), 40);
        assert!(text.ends_with(" 12:5  "), "{text:?}");
        assert!(text.contains('<'), "{text:?}");
    }

    #[test]
    fn long_file_name_is_cut_from_the_start() {
        let mut i = input(40);
        i.relative_path = Some("a/very/long/path/to/some/deeply/nested/file.rs");
        let text = line(&modern_pieces(&i));
        assert_eq!(text_width(&text), 40);
        assert!(text.contains(" <"), "{text:?}");
        assert!(text.contains("file.rs "), "{text:?}");
    }

    #[test]
    fn mode_colors_and_labels() {
        assert_eq!(mode_info("INSERT").2, ModeKind::Insert);
        assert_eq!(mode_info("V-BLOCK").0, "V-Block");
        assert_eq!(mode_info("V-BLOCK").1, "V-B");
        assert_eq!(mode_info("COMMAND").2, ModeKind::Command);
        assert_eq!(mode_info("O-PENDING").0, "Normal");
        assert_eq!(mode_info("SELECT").2, ModeKind::Other);
        assert_eq!(mode_info("WEIRD").0, "Weird");
    }

    #[test]
    fn unnamed_buffer_and_no_filetype_and_no_repo() {
        let mut i = input(150);
        i.full_path = None;
        i.relative_path = None;
        i.filetype = None;
        i.git_head = None;
        let pieces = modern_pieces(&i);
        let text = line(&pieces);
        assert!(text.starts_with(" Normal  [No Name] "), "{text:?}");
        assert!(text.ends_with(" 12:5  "), "{text:?}");
        assert!(
            !pieces
                .iter()
                .any(|p| p.role == Role::Devinfo || p.role == Role::Fileinfo)
        );
    }

    #[test]
    fn icons_counts_and_sizes() {
        let mut i = input(150);
        i.icons = true;
        i.search = Some((150, 300));
        i.line_ending = LineEnding::CrLf;
        let text = line(&modern_pieces(&i));
        assert!(text.contains("\u{e725} main"), "{text:?}");
        assert!(text.contains("\u{e7a8} rust utf-8[dos]"), "{text:?}");
        assert!(text.contains(">99/>99"), "{text:?}");
        assert_eq!(format_size(512), "512B");
        assert_eq!(format_size(1536), "1.50KiB");
        assert_eq!(format_size(3 * 1024 * 1024), "3.00MiB");
    }

    #[test]
    fn inactive_window_shows_full_path_on_one_bar() {
        let mut i = input(50);
        i.active = false;
        let pieces = modern_pieces(&i);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].role, Role::Inactive);
        assert!(pieces[0].text.starts_with("/home/rue/ruvi/src/main.rs "));
        assert_eq!(text_width(&pieces[0].text), 50);
    }
}
