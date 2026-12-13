//! Completion source for the `:` command line (see `:help cmdline-completion`).
//!
//! Commands are listed with a short description, then the arguments each
//! command takes: files, help tags and `:set` options. Matching uses the
//! picker's in-house ranker, with exact and prefix matches first.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use ruvi_core::editor::EditorState;
use ruvi_modal::{CmdlineCompleter, CompletionItem, CompletionResult};

use crate::file_index::Ranker;
use crate::help;

/// What a command takes after its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Args {
    None,
    File,
    HelpTag,
    Option,
    Command,
}

/// One Ex command: canonical name, shorter aliases, description, arguments.
struct Command {
    name: &'static str,
    aliases: &'static [&'static str],
    desc: &'static str,
    args: Args,
}

const fn cmd(
    name: &'static str,
    aliases: &'static [&'static str],
    desc: &'static str,
    args: Args,
) -> Command {
    Command {
        name,
        aliases,
        desc,
        args,
    }
}

/// Every Ex command the parser knows (a test keeps this in step with it).
const COMMANDS: &[Command] = &[
    cmd("quit", &["q"], "Close the window or quit", Args::None),
    cmd("quit!", &["q!"], "Quit, discarding changes", Args::None),
    cmd("qall", &["qa"], "Quit all windows", Args::None),
    cmd(
        "qall!",
        &["qa!"],
        "Quit all, discarding changes",
        Args::None,
    ),
    cmd("write", &["w"], "Write the buffer to a file", Args::File),
    cmd("write!", &["w!"], "Write, overriding read-only", Args::File),
    cmd("wq", &[], "Write the buffer and quit", Args::None),
    cmd("wq!", &[], "Write and quit, forced", Args::None),
    cmd("wqall", &["wqa"], "Write all buffers and quit", Args::None),
    cmd("xit", &["x"], "Write if modified, then quit", Args::None),
    cmd(
        "xit!",
        &["x!"],
        "Write if modified, then quit, forced",
        Args::None,
    ),
    cmd("cquit", &["cq"], "Quit with an error code", Args::None),
    cmd(
        "nohlsearch",
        &["noh"],
        "Stop highlighting search matches",
        Args::None,
    ),
    cmd("edit", &["e"], "Edit a file", Args::File),
    cmd(
        "edit!",
        &["e!"],
        "Edit a file, discarding changes",
        Args::File,
    ),
    cmd("bnext", &["bn"], "Go to the next buffer", Args::None),
    cmd(
        "bprevious",
        &["bp", "bprev"],
        "Go to the previous buffer",
        Args::None,
    ),
    cmd("bdelete", &["bd"], "Delete the buffer", Args::None),
    cmd(
        "bdelete!",
        &["bd!"],
        "Delete the buffer, discarding changes",
        Args::None,
    ),
    cmd("buffers", &["ls"], "List the buffers", Args::None),
    cmd(
        "split",
        &["sp"],
        "Split the window horizontally",
        Args::File,
    ),
    cmd("vsplit", &["vs"], "Split the window vertically", Args::File),
    cmd("close", &["clo"], "Close the window", Args::None),
    cmd("only", &["on"], "Close all other windows", Args::None),
    cmd(
        "tabnew",
        &["tabe", "tabedit"],
        "Open a file in a new tab",
        Args::File,
    ),
    cmd("tabclose", &["tabc"], "Close the tab", Args::None),
    cmd("tabnext", &["tabn"], "Go to the next tab", Args::None),
    cmd(
        "tabprevious",
        &["tabp", "tabprev"],
        "Go to the previous tab",
        Args::None,
    ),
    cmd("cnext", &["cn"], "Next quickfix entry", Args::None),
    cmd(
        "cprevious",
        &["cp", "cprev"],
        "Previous quickfix entry",
        Args::None,
    ),
    cmd("cfirst", &["cfir"], "First quickfix entry", Args::None),
    cmd("clast", &["cla"], "Last quickfix entry", Args::None),
    cmd("cc", &[], "Go to a quickfix entry", Args::None),
    cmd("copen", &["cope"], "Open the quickfix list", Args::None),
    cmd("cclose", &["ccl"], "Close the quickfix list", Args::None),
    cmd("lnext", &["lne"], "Next location list entry", Args::None),
    cmd(
        "lprevious",
        &["lp", "lprev"],
        "Previous location list entry",
        Args::None,
    ),
    cmd("lfirst", &["lfir"], "First location list entry", Args::None),
    cmd("llast", &["lla"], "Last location list entry", Args::None),
    cmd("ll", &[], "Go to a location list entry", Args::None),
    cmd("lopen", &["lop"], "Open the location list", Args::None),
    cmd("lclose", &["lcl"], "Close the location list", Args::None),
    cmd(
        "diffthis",
        &[],
        "Make this window part of the diff",
        Args::None,
    ),
    cmd("diffoff", &[], "Turn diff mode off", Args::None),
    cmd(
        "diffoff!",
        &[],
        "Turn diff mode off in all windows",
        Args::None,
    ),
    cmd(
        "diffsplit",
        &["diffs"],
        "Diff with another file in a split",
        Args::File,
    ),
    cmd(
        "confirm",
        &["conf"],
        "Ask before discarding changes",
        Args::Command,
    ),
    cmd("help", &["h"], "Open the help", Args::HelpTag),
    cmd("Agent", &[], "Manage agent worktrees", Args::None),
    cmd("Packages", &[], "Manage packages", Args::None),
    cmd("set", &["se"], "Set an option", Args::Option),
];

/// `:set` options: name, short name, boolean or not, description.
pub(crate) const OPTIONS: &[(&str, &str, &str)] = &[
    ("wrap", "", "Soft-wrap long lines"),
    ("number", "nu", "Show line numbers"),
    ("relativenumber", "rnu", "Show relative line numbers"),
    ("ignorecase", "ic", "Ignore case in searches"),
    (
        "smartcase",
        "scs",
        "Match case when the pattern has capitals",
    ),
    ("hlsearch", "hls", "Highlight search matches"),
    ("wrapscan", "ws", "Searches wrap around the end"),
    ("list", "", "Show whitespace characters"),
    ("cursorline", "cul", "Highlight the cursor line"),
    ("scrollbind", "scb", "Scroll windows together"),
    ("expandtab", "et", "Use spaces for Tab"),
    ("confirm", "cf", "Ask before discarding changes"),
    ("autoread", "ar", "Reload files changed outside"),
    ("inccommand", "icm", "Preview :s while typing (split)"),
    ("tabstop", "ts", "Width of a Tab"),
    ("shiftwidth", "sw", "Indent width"),
    ("scrolloff", "so", "Lines kept around the cursor"),
];

/// Most entries read from one directory while completing a path.
const MAX_DIR_ENTRIES: usize = 5000;

/// The completion source installed in the modal engine.
#[derive(Default)]
pub struct ExCompleter {
    ranker: Mutex<Ranker>,
    help_tags: Mutex<Option<Vec<(String, &'static str)>>>,
}

impl ExCompleter {
    /// Creates the completer; nothing is computed until `:` is typed.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Ranks `(text, label, detail, extra_names)` entries against `query`:
    /// exact and prefix matches first, then by fuzzy score, then shorter.
    fn rank(
        &self,
        query: &str,
        entries: impl Iterator<Item = (String, String, String, Vec<String>)>,
        max_items: usize,
    ) -> Vec<CompletionItem> {
        let mut ranker = self
            .ranker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let lower = query.to_lowercase();
        let mut scored: Vec<(u8, i32, usize, CompletionItem)> = Vec::new();
        for (text, label, detail, extra) in entries {
            let mut best: Option<(u8, i32)> = None;
            for name in std::iter::once(&text).chain(extra.iter()) {
                let Some(score) = ranker.score(name, query) else {
                    continue;
                };
                let lname = name.to_lowercase();
                let tier = if query.is_empty() || lname == lower {
                    0
                } else if lname.starts_with(&lower) {
                    1
                } else {
                    2
                };
                if best.is_none_or(|(t, s)| (tier, -score) < (t, -s)) {
                    best = Some((tier, score));
                }
            }
            if let Some((tier, score)) = best {
                let len = text.len();
                scored.push((
                    tier,
                    score,
                    len,
                    CompletionItem {
                        text,
                        label,
                        detail,
                    },
                ));
            }
        }
        if !query.is_empty() {
            scored.sort_by(|a, b| {
                (a.0, std::cmp::Reverse(a.1), a.2).cmp(&(b.0, std::cmp::Reverse(b.1), b.2))
            });
        }
        scored.truncate(max_items);
        scored.into_iter().map(|s| s.3).collect()
    }

    fn commands(&self, word: &str, start: usize, max_items: usize) -> Option<CompletionResult> {
        let entries = COMMANDS.iter().map(|c| {
            let detail = if c.aliases.is_empty() {
                c.desc.to_owned()
            } else {
                format!("{}  [{}]", c.desc, c.aliases.join(", "))
            };
            (
                c.name.to_owned(),
                String::new(),
                detail,
                c.aliases.iter().map(|a| (*a).to_owned()).collect(),
            )
        });
        let items = self.rank(word, entries, max_items);
        (!items.is_empty()).then_some(CompletionResult { start, items })
    }

    fn options(&self, word: &str, start: usize, max_items: usize) -> Option<CompletionResult> {
        if word.contains('=') {
            return None;
        }
        let entries = OPTIONS.iter().map(|(name, short, desc)| {
            (
                (*name).to_owned(),
                String::new(),
                (*desc).to_owned(),
                if short.is_empty() {
                    Vec::new()
                } else {
                    vec![(*short).to_owned()]
                },
            )
        });
        let items = self.rank(word, entries, max_items);
        (!items.is_empty()).then_some(CompletionResult { start, items })
    }

    fn help_tags(&self, word: &str, start: usize, max_items: usize) -> Option<CompletionResult> {
        let tags = {
            let mut guard = self
                .help_tags
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.get_or_insert_with(help::all_tags).clone()
        };
        let entries = tags
            .into_iter()
            .map(|(tag, topic)| (tag, String::new(), topic.to_owned(), Vec::new()));
        let items = self.rank(word, entries, max_items);
        (!items.is_empty()).then_some(CompletionResult { start, items })
    }

    fn files(&self, arg: &str, start: usize, max_items: usize) -> Option<CompletionResult> {
        let (dir_part, name_part) = match arg.rfind('/') {
            Some(i) => (&arg[..=i], &arg[i + 1..]),
            None => ("", arg),
        };
        let dir = expand_dir(dir_part);
        let show_hidden = name_part.starts_with('.');
        let mut entries: Vec<(String, String, String, Vec<String>)> = Vec::new();
        for entry in std::fs::read_dir(&dir)
            .ok()?
            .flatten()
            .take(MAX_DIR_ENTRIES)
        {
            let mut name = entry.file_name().to_string_lossy().into_owned();
            if !show_hidden && name.starts_with('.') {
                continue;
            }
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir())
                || (entry.file_type().is_ok_and(|t| t.is_symlink()) && entry.path().is_dir());
            let detail = if is_dir { "directory" } else { "" };
            if is_dir {
                name.push('/');
            }
            entries.push((name, String::new(), detail.to_owned(), Vec::new()));
        }
        // Directories first when nothing narrows the list.
        if name_part.is_empty() {
            entries.sort_by(|a, b| {
                (a.2.is_empty(), a.0.to_lowercase()).cmp(&(b.2.is_empty(), b.0.to_lowercase()))
            });
        }
        let name_start = start + dir_part.len();
        let items = self.rank(name_part, entries.into_iter(), max_items);
        (!items.is_empty()).then_some(CompletionResult {
            start: name_start,
            items,
        })
    }
}

/// The directory a typed path prefix points at (`~/` is the home directory).
fn expand_dir(dir_part: &str) -> PathBuf {
    if dir_part.is_empty() {
        return PathBuf::from(".");
    }
    if let Some(rest) = dir_part.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return Path::new(&home).join(rest);
    }
    PathBuf::from(dir_part)
}

/// Looks a typed command name up, by name or alias.
fn find_command(name: &str) -> Option<&'static Command> {
    COMMANDS
        .iter()
        .find(|c| c.name == name || c.aliases.contains(&name))
}

impl CmdlineCompleter for ExCompleter {
    fn complete(
        &self,
        line: &str,
        _editor: &EditorState,
        max_items: usize,
    ) -> Option<CompletionResult> {
        self.complete_at(line, 0, max_items)
    }
}

impl ExCompleter {
    /// Completes `line`, which starts at byte `base` of the whole line.
    fn complete_at(&self, line: &str, base: usize, max_items: usize) -> Option<CompletionResult> {
        let trimmed = line.trim_start();
        let lead = line.len() - trimmed.len();
        let Some(split) = trimmed.find(char::is_whitespace) else {
            // Still typing the command name. Ranges and `:s/x/y/` have no
            // popup: a command name starts with a letter.
            if !trimmed.chars().next().is_none_or(char::is_alphabetic) {
                return None;
            }
            return self.commands(trimmed, base + lead, max_items);
        };
        let command = find_command(&trimmed[..split])?;
        let after = &trimmed[split..];
        let arg = after.trim_start();
        let arg_start = base + lead + split + (after.len() - arg.len());
        match command.args {
            Args::None => None,
            Args::Command => self.complete_at(arg, arg_start, max_items),
            // Paths may hold spaces: the whole argument is the path.
            Args::File => self.files(arg, arg_start, max_items),
            Args::HelpTag => self.help_tags(arg, arg_start, max_items),
            Args::Option => {
                let word_start = arg.rfind(char::is_whitespace).map_or(0, |i| i + 1);
                self.options(&arg[word_start..], arg_start + word_start, max_items)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvi_modal::{ModalError, parse_ex_command, parse_set_option};

    fn texts(r: Option<CompletionResult>) -> Vec<String> {
        r.map(|r| r.items.into_iter().map(|i| i.text).collect())
            .unwrap_or_default()
    }

    #[test]
    fn every_listed_command_and_alias_is_known_to_the_parser() {
        for c in COMMANDS {
            for name in std::iter::once(&c.name).chain(c.aliases.iter()) {
                let known = !matches!(parse_ex_command(name), Err(ModalError::UnknownCommand(_)));
                assert!(known, "`:{name}` is listed but the parser rejects it");
            }
        }
    }

    #[test]
    fn every_listed_option_is_known_to_the_parser() {
        for (name, short, _) in OPTIONS {
            for n in [name, short].into_iter().filter(|n| !n.is_empty()) {
                let arg = match *name {
                    "inccommand" => format!("{n}=split"),
                    "tabstop" | "shiftwidth" | "scrolloff" => format!("{n}=4"),
                    _ => (*n).to_owned(),
                };
                assert!(parse_set_option(&arg).is_ok(), "`:set {arg}` fails");
            }
        }
    }

    #[test]
    fn empty_line_lists_commands_in_table_order() {
        let c = ExCompleter::new();
        let got = texts(c.complete_at("", 0, 3));
        assert_eq!(got, ["quit", "quit!", "qall"]);
    }

    #[test]
    fn short_names_match_and_exact_beats_fuzzy() {
        let c = ExCompleter::new();
        assert_eq!(texts(c.complete_at("w", 0, 5))[0], "write");
        assert_eq!(texts(c.complete_at("bn", 0, 5))[0], "bnext");
        assert_eq!(texts(c.complete_at("wq", 0, 5))[0], "wq");
        // Prefix matches come before looser subsequence matches.
        let got = texts(c.complete_at("tabn", 0, 5));
        assert_eq!(got[0], "tabnext");
    }

    #[test]
    fn ranges_and_substitute_have_no_popup() {
        let c = ExCompleter::new();
        assert!(c.complete_at("%s/a/b/", 0, 5).is_none());
        assert!(c.complete_at("1,5", 0, 5).is_none());
    }

    #[test]
    fn set_completes_option_names_after_the_last_word() {
        let c = ExCompleter::new();
        let r = c.complete_at("set nu wr", 0, 5).unwrap();
        assert_eq!(r.start, 7);
        assert_eq!(r.items[0].text, "wrap");
        assert!(c.complete_at("set ts=", 0, 5).is_none());
    }

    #[test]
    fn help_completes_tags_and_confirm_nests() {
        let c = ExCompleter::new();
        let r = c.complete_at("help whic", 0, 5).unwrap();
        assert_eq!(r.start, 5);
        assert_ne!(r.items, [] as [_; 0]);
        let r = c.complete_at("confirm wq", 0, 5).unwrap();
        assert_eq!(r.start, 8);
        assert_eq!(r.items[0].text, "wq");
    }

    #[test]
    fn files_complete_the_last_path_segment() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/main.rs"), "").unwrap();
        std::fs::write(dir.path().join("src/.hidden"), "").unwrap();
        let c = ExCompleter::new();
        let line = format!("edit {}/src/ma", dir.path().display());
        let r = c.complete_at(&line, 0, 5).unwrap();
        assert_eq!(texts(Some(r.clone())), ["main.rs"]);
        assert_eq!(
            &line[..r.start],
            format!("edit {}/src/", dir.path().display())
        );
        let line = format!("e {}/src/", dir.path().display());
        assert_eq!(texts(c.complete_at(&line, 0, 5)), ["main.rs"]);
    }
}
