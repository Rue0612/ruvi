//! Completion source for the `:` command line (see `:help cmdline-completion`).
//!
//! Commands are listed with a short description (built-ins, then the
//! commands plugins add), then the arguments each command takes: files,
//! help tags, `:set` options and the values of plugin command arguments. Matching uses the
//! picker's in-house ranker, with exact and prefix matches first.

use std::path::PathBuf;
use std::sync::Mutex;

use ruvi_modal::{
    CmdlineCompleter, CompletionContext, CompletionItem, CompletionQuery, CompletionResult,
    UserCommands, canonical_ex_name, find_user_command,
};

use crate::file_index::Ranker;
use crate::help;

mod files;
mod line_commands;
mod listed;
mod plugin_args;
mod themes;

use line_commands::all_commands;
pub(crate) use listed::listed_commands;

/// What a command takes after its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Args {
    None,
    File,
    OpenFile,
    HelpTag,
    Option,
    Command,
    Theme,
}

/// One Ex command: canonical name, shorter aliases, description, arguments.
pub(crate) struct Command {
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

/// The Ex commands, but for the ones that work on lines.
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
    cmd("wall", &["wa"], "Write all modified buffers", Args::None),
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
    cmd("bnext", &["bn"], "Go to the next tab", Args::None),
    cmd(
        "bprevious",
        &["bp", "bprev"],
        "Go to the previous tab",
        Args::None,
    ),
    cmd("bdelete", &["bd"], "Close the file", Args::None),
    cmd(
        "bdelete!",
        &["bd!"],
        "Close the file, discarding changes",
        Args::None,
    ),
    cmd("buffers", &["ls"], "List the open files", Args::None),
    cmd("buffer", &["b"], "Go to an open file", Args::OpenFile),
    cmd("buffer!", &["b!"], "Go to an open file", Args::OpenFile),
    cmd(
        "registers",
        &["reg", "di", "display"],
        "Show what the registers hold",
        Args::None,
    ),
    cmd("marks", &[], "Show the marks", Args::None),
    cmd("jumps", &["ju"], "Show the jump list", Args::None),
    cmd("saveas", &["sav"], "Save as another file", Args::File),
    cmd(
        "saveas!",
        &["sav!"],
        "Save as another file, replacing it",
        Args::File,
    ),
    cmd("enew", &["ene"], "Open an empty tab", Args::None),
    cmd("enew!", &["ene!"], "Open an empty tab", Args::None),
    cmd("retab", &["ret"], "Rewrite tabs and spaces", Args::None),
    cmd("undo", &["u", "un"], "Undo a change", Args::None),
    cmd("redo", &["red"], "Redo a change", Args::None),
    cmd("earlier", &["ea"], "Go to an older text", Args::None),
    cmd("later", &["lat"], "Go to a newer text", Args::None),
    cmd("messages", &["mes"], "Show the message history", Args::None),
    cmd("split", &["sp"], "Go to a file's tab", Args::File),
    cmd("vsplit", &["vs"], "Go to a file's tab", Args::File),
    cmd("close", &["clo"], "Close the window", Args::None),
    cmd("only", &["on"], "Close all other windows", Args::None),
    cmd("pin", &[], "Keep the preview tab", Args::None),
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
        &["tabp", "tabprev", "tabN"],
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
        "Diff with another file, side by side",
        Args::File,
    ),
    cmd("windo", &[], "Run a command in all windows", Args::Command),
    cmd(
        "confirm",
        &["conf"],
        "Ask before discarding changes",
        Args::Command,
    ),
    cmd("help", &["h"], "Open the help", Args::HelpTag),
    cmd("lsprename", &[], "Rename symbol under cursor", Args::None),
    cmd(
        "checkhealth",
        &["che"],
        "Find what doesn't work",
        Args::None,
    ),
    cmd("lspinfo", &[], "Show language server status", Args::None),
    cmd("lsprestart", &[], "Restart language servers", Args::None),
    cmd("trust", &[], "Trust workspace for LSP", Args::File),
    cmd("plugins", &[], "Show external plugin status", Args::None),
    cmd(
        "pluginrestart",
        &[],
        "Restart an external plugin",
        Args::None,
    ),
    cmd("packages", &[], "Manage packages", Args::None),
    cmd(
        "colorscheme",
        &["colo"],
        "Show or switch the color theme",
        Args::Theme,
    ),
    cmd("set", &["se"], "Set an option", Args::Option),
];

/// Every built-in command name and alias, with its description (the home
/// screen's `home/show`, decision 0024).
pub(crate) fn builtin_commands() -> impl Iterator<Item = (&'static str, &'static str)> {
    all_commands().flat_map(|c| {
        std::iter::once(c.name)
            .chain(c.aliases.iter().copied())
            .map(|name| (name, c.desc))
    })
}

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

/// The completion source installed in the modal engine.
#[derive(Default)]
pub struct ExCompleter {
    ranker: Mutex<Ranker>,
    help_tags: Mutex<Option<Vec<(String, &'static str)>>>,
    plugin_args: Mutex<plugin_args::Asked>,
    themes_dir: Option<PathBuf>,
}

impl ExCompleter {
    /// Creates the completer; nothing is computed until `:` is typed.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates the completer with a custom `themes_dir` for `:colorscheme` completion.
    #[must_use]
    pub fn with_themes_dir(themes_dir: Option<PathBuf>) -> Self {
        Self {
            themes_dir,
            ..Self::default()
        }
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
                let tier = if query.is_empty() || name == query {
                    0
                } else if lname == lower {
                    1
                } else if lname.starts_with(&lower) {
                    2
                } else {
                    3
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

    fn commands(
        &self,
        word: &str,
        start: usize,
        user: &UserCommands,
        max_items: usize,
    ) -> Option<CompletionResult> {
        let builtin = all_commands().map(|c| {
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
        let added = user.iter().map(|(name, c)| {
            let shown = name.to_ascii_lowercase();
            (shown, String::new(), c.desc.clone(), Vec::new())
        });
        // Names are lower case, and the ranker matches a capital exactly.
        let items = self.rank(&canonical_ex_name(word), builtin.chain(added), max_items);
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
}

/// Looks a typed command name up, by name or alias.
pub(crate) fn find_command(name: &str) -> Option<&'static Command> {
    let name = &*canonical_ex_name(name);
    all_commands().find(|c| c.name == name || c.aliases.contains(&name))
}

impl CmdlineCompleter for ExCompleter {
    fn complete(&self, line: &str, cx: &CompletionContext<'_>) -> Option<CompletionResult> {
        self.open_files(line, cx)
            .or_else(|| self.complete_at(line, 0, cx.user_commands, cx.max_items))
    }

    fn take_query(&self) -> Option<CompletionQuery> {
        plugin_args::lock(&self.plugin_args).take_query()
    }

    fn answer(&self, query: &CompletionQuery, items: Vec<CompletionItem>) {
        plugin_args::lock(&self.plugin_args).answer(query, items);
    }

    fn reset(&self) {
        plugin_args::lock(&self.plugin_args).reset();
    }
}

impl ExCompleter {
    /// Completes `line`, which starts at byte `base` of the whole line.
    fn complete_at(
        &self,
        line: &str,
        base: usize,
        user: &UserCommands,
        max_items: usize,
    ) -> Option<CompletionResult> {
        let trimmed = line.trim_start();
        let lead = line.len() - trimmed.len();
        let Some(split) = trimmed.find(char::is_whitespace) else {
            // Still typing the command name. Ranges and `:s/x/y/` have no
            // popup: a command name starts with a letter.
            if !trimmed.chars().next().is_none_or(char::is_alphabetic) {
                return None;
            }
            return self.commands(trimmed, base + lead, user, max_items);
        };
        let name = &trimmed[..split];
        let after = &trimmed[split..];
        let arg = after.trim_start();
        let arg_start = base + lead + split + (after.len() - arg.len());
        let Some(command) = find_command(name) else {
            let (name, command) = find_user_command(user, name)?;
            return self.plugin_args(name, command, arg, arg_start, max_items);
        };
        match command.args {
            // `open_files` has these: they need the editor.
            Args::None | Args::OpenFile => None,
            Args::Command => self.complete_at(arg, arg_start, user, max_items),
            // `:w !` and `:r !` take a program.
            Args::File
                if arg.starts_with('!') && matches!(command.name, "write" | "write!" | "read") =>
            {
                None
            }
            // Paths may hold spaces: the whole argument is the path.
            Args::File => self.files(arg, arg_start, max_items),
            Args::HelpTag => self.help_tags(arg, arg_start, max_items),
            Args::Option => {
                let word_start = arg.rfind(char::is_whitespace).map_or(0, |i| i + 1);
                self.options(&arg[word_start..], arg_start + word_start, max_items)
            }
            Args::Theme => self.themes(arg, arg_start, max_items),
        }
    }
}

#[cfg(test)]
#[path = "cmdline_completion_tests.rs"]
mod tests;
