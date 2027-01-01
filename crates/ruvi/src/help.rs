//! Embedded Markdown documentation and `:help` lookup (`T2.4`).

/// Single embedded `:help` documentation topic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HelpTopic {
    /// Canonical topic name (`"index"`, `"motions"`, etc.).
    pub name: &'static str,
    /// Human-readable topic title.
    pub title: &'static str,
    /// Alternative lookup aliases (matched case-insensitively).
    pub aliases: &'static [&'static str],
    /// Embedded Markdown documentation body (`include_str!`).
    pub markdown: &'static str,
}

const TOPICS: &[HelpTopic] = &[
    HelpTopic {
        name: "index",
        title: "Ruvi Help Index",
        aliases: &["help", "index", "overview"],
        markdown: include_str!("../docs/index.md"),
    },
    HelpTopic {
        name: "motions",
        title: "Motions, Navigation & Text Objects",
        aliases: &["motions", "navigation", "text-objects", "marks", "jumps"],
        markdown: include_str!("../docs/motions.md"),
    },
    HelpTopic {
        name: "editing",
        title: "Editing, Visual Mode, Registers & Undo",
        aliases: &[
            "editing",
            "insert",
            "visual",
            "macros",
            "registers",
            "reg",
            "undo",
            "redo",
            "surround",
            "autopairs",
            "syntax_indent",
            "indent",
            "invisible",
        ],
        markdown: include_str!("../docs/editing.md"),
    },
    HelpTopic {
        name: "search",
        title: "Search, :substitute & inccommand=split",
        aliases: &[
            "search",
            "substitute",
            "s",
            "regex",
            "inccommand",
            "hlsearch",
        ],
        markdown: include_str!("../docs/search.md"),
    },
    HelpTopic {
        name: "ex",
        title: "Ex Commands, :confirm, :cq & :set",
        aliases: &[
            "ex",
            "commands",
            "confirm",
            "cq",
            "cquit",
            "set",
            "bn",
            "bp",
            "bd",
            "buffer",
            "earlier",
            "later",
            "global",
            "g",
            "normal",
            "norm",
            "sort",
            "ranges",
            "!",
            "shell",
            "read",
            "cd",
            "pwd",
            "checkhealth",
            "health",
        ],
        markdown: include_str!("../docs/ex.md"),
    },
    HelpTopic {
        name: "splits",
        title: "Splits, Tabpages, Quickfix & Diff Mode",
        aliases: &[
            "splits", "windows", "tabs", "tabpages", "quickfix", "loclist", "diff",
        ],
        markdown: include_str!("../docs/splits.md"),
    },
    HelpTopic {
        name: "files",
        title: "File Tree, File Picker, Persistence, Watcher & .editorconfig",
        aliases: &[
            "files",
            "file_tree",
            "file-tree",
            "guess_indent",
            "guess-indent",
            "tree",
            "picker",
            "file-picker",
            "file_picker",
            "persistence",
            "history",
            "recovery",
            "swapfile",
            "editorconfig",
            "watcher",
        ],
        markdown: include_str!("../docs/files.md"),
    },
    HelpTopic {
        name: "debug",
        title: "Debugging",
        aliases: &["debug", "debugger", "breakpoint", "breakpoints", "logpoint"],
        markdown: include_str!("../docs/debug.md"),
    },
    HelpTopic {
        name: "config",
        title: "Configuration, Themes & Keymaps",
        aliases: &[
            "config",
            "config-reload",
            "images",
            "images.max_bytes",
            "images.open",
            "images.paste",
            "images.paste_key",
            "themes",
            "keymaps",
            "xdg",
            "options",
            "indent_guides",
            "ibl",
            "git-signs",
            "git_signs",
            "git_signs.blame_line",
            "todo_comments",
            "todo-comments",
            "todo",
            "lsp",
            "servers",
            "install-server",
        ],
        markdown: include_str!("../docs/config.md"),
    },
    HelpTopic {
        name: "options",
        title: "Options Reference (config.toml)",
        aliases: &["options-reference", "config.toml", "option"],
        markdown: include_str!("../docs/options.md"),
    },
    HelpTopic {
        name: "theme",
        title: "Themes & Theme Keys",
        aliases: &["theme-keys", "colors", "highlights", "syntax-groups"],
        markdown: include_str!("../docs/theme.md"),
    },
    HelpTopic {
        name: "keys",
        title: "Key Reference",
        aliases: &["keymap", "key-reference", "mappings", "bindings"],
        markdown: include_str!("../docs/keys.md"),
    },
    HelpTopic {
        name: "packages",
        title: "Packages",
        aliases: &[
            "package-manager",
            "packages.lock",
            "lockfile",
            "sync",
            "rollback",
            "plugin",
            "plugins",
        ],
        markdown: include_str!("../docs/packages.md"),
    },
    HelpTopic {
        name: "plugin-api",
        title: "Plugin API",
        aliases: &[
            "plugin-protocol",
            "ruvi-plugin.toml",
            "capabilities",
            "permissions",
            "rpc",
            "plugin-supervisor",
            "quarantine",
            "plugin-sandbox",
            "sandbox",
            "landlock",
            "plugin-limits",
            "plugin-env",
            "plugin-config-file",
            "plugin-field",
            "plugin-copy",
            "plugin-details",
            "plugin-cards",
            "plugin-page",
            "plugin-sites",
            "sites",
            "plugin-keys",
            "plugin-help",
            "help-read",
            "plugin-release",
            "plugin-sidecars",
            "sidecars",
            "ruvi-sidecar.toml",
            "plugin-programs",
            "plugin-service",
            "service",
            "service-sandbox",
            "service-protocol",
            "service-sign-in",
            "tray-icon",
        ],
        markdown: include_str!("../docs/plugin-api.md"),
    },
    HelpTopic {
        name: "agents",
        title: "Agent Worktrees",
        aliases: &["agent", "worktrees", "worktree", "ai-agents"],
        markdown: include_str!("../docs/agents.md"),
    },
    HelpTopic {
        name: "cli",
        title: "Command Line",
        aliases: &[
            "command-line",
            "flags",
            "install-grammar",
            "grammars",
            "debuggers",
            "install-debugger",
            "codelldb",
        ],
        markdown: include_str!("../docs/cli.md"),
    },
    HelpTopic {
        name: "install",
        title: "Installing Ruvi",
        aliases: &["installing", "uninstall", "install.sh", "install.ps1"],
        markdown: include_str!("../docs/install.md"),
    },
];

/// Returns all built-in embedded [`HelpTopic`] entries.
#[must_use]
pub const fn all_topics() -> &'static [HelpTopic] {
    TOPICS
}

/// Looks up a [`HelpTopic`] by optional topic name or alias.
///
/// `None` or whitespace-only queries return the `"index"` topic. Unknown topics
/// return `Err("E149: Sorry, no help for <topic>")`.
pub fn lookup_help(query: Option<&str>) -> Result<&'static HelpTopic, String> {
    let raw = query.unwrap_or("").trim();
    if raw.is_empty() {
        return Ok(&TOPICS[0]);
    }

    let normalized = raw.strip_prefix(':').unwrap_or(raw).trim();
    if normalized.is_empty() {
        return Ok(&TOPICS[0]);
    }

    // Topic names win over aliases of earlier topics.
    if let Some(topic) = TOPICS
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(normalized))
    {
        return Ok(topic);
    }
    for topic in TOPICS {
        if topic
            .aliases
            .iter()
            .any(|alias| alias.eq_ignore_ascii_case(normalized))
        {
            return Ok(topic);
        }
    }

    Err(format!("E149: Sorry, no help for {raw}"))
}

/// A help tag: a topic plus the 0-based line it points at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HelpTarget {
    /// Topic holding the tag.
    pub topic: &'static HelpTopic,
    /// 0-based line of the heading or list item that defines the tag.
    pub line: usize,
}

impl HelpTarget {
    /// Character offset of the start of [`Self::line`] in the topic text.
    #[must_use]
    pub fn char_offset(&self) -> usize {
        self.topic
            .markdown
            .split_inclusive('\n')
            .take(self.line)
            .map(|l| l.chars().count())
            .sum()
    }
}

/// Tags defined by one Markdown line: all backticked names of a heading, or
/// those before the ` — ` of a list item. `:w [file]` also defines `w`.
fn line_tags(line: &str) -> Vec<String> {
    let head = if line.starts_with('#') {
        line
    } else if let Some(item) = line.strip_prefix("- ") {
        item.split(" — ").next().unwrap_or(item)
    } else {
        return Vec::new();
    };
    let mut tags = Vec::new();
    for (i, part) in head.split('`').enumerate() {
        if i % 2 == 0 || part.is_empty() {
            continue;
        }
        tags.push(part.to_owned());
        if let Some(cmd) = part.strip_prefix(':') {
            let word = cmd.split_whitespace().next().unwrap_or(cmd);
            tags.push(word.to_owned());
            tags.push(cmd.to_owned());
        }
        if let Some((first, _)) = part.split_once(' ')
            && !first.is_empty()
        {
            tags.push(first.to_owned());
        }
    }
    tags
}

/// Every help tag with the name of the topic that defines it, sorted and
/// without duplicates. Tags with spaces and `:cmd` forms that also exist
/// without the colon are left out.
#[must_use]
pub fn all_tags() -> Vec<(String, &'static str)> {
    let mut tags: Vec<(String, &'static str)> = Vec::new();
    for topic in TOPICS {
        tags.push((topic.name.to_owned(), topic.name));
        tags.extend(topic.aliases.iter().map(|a| ((*a).to_owned(), topic.name)));
        for line in topic.markdown.lines() {
            tags.extend(
                line_tags(line)
                    .into_iter()
                    .filter(|t| !t.is_empty() && !t.contains(char::is_whitespace))
                    .map(|t| (t, topic.name)),
            );
        }
    }
    tags.sort();
    tags.dedup_by(|a, b| a.0 == b.0);
    let names: std::collections::HashSet<String> = tags.iter().map(|t| t.0.clone()).collect();
    tags.retain(|(t, _)| t.strip_prefix(':').is_none_or(|bare| !names.contains(bare)));
    tags
}

/// Finds the topic and line defining `query` as an option, key or command tag.
///
/// Exact matches win over case-insensitive ones; a leading `:` and `'` quotes
/// are ignored (`:help :s`, `:help 'scrolloff'`).
#[must_use]
pub fn lookup_tag(query: &str) -> Option<HelpTarget> {
    let q = query.trim().trim_matches('\'');
    if q.is_empty() {
        return None;
    }
    let candidates = [q, q.strip_prefix(':').unwrap_or(q)];
    for exact in [true, false] {
        for topic in TOPICS.iter().filter(|t| t.name != "index") {
            for (line, text) in topic.markdown.lines().enumerate() {
                let hit = line_tags(text).iter().any(|tag| {
                    candidates.iter().any(|c| {
                        if exact {
                            tag == c
                        } else {
                            tag.eq_ignore_ascii_case(c)
                        }
                    })
                });
                if hit {
                    return Some(HelpTarget { topic, line });
                }
            }
        }
    }
    None
}

/// Resolves a `:help` query to a topic (see [`lookup_help`]) or else to a tag
/// (see [`lookup_tag`]).
pub fn resolve_help(query: Option<&str>) -> Result<HelpTarget, String> {
    match lookup_help(query) {
        Ok(topic) => Ok(HelpTarget { topic, line: 0 }),
        Err(err) => lookup_tag(query.unwrap_or("")).ok_or(err),
    }
}

/// Searches all embedded help lines case-insensitively for `query`.
///
/// Returns `(topic_name, 1_based_line_number, line_text)` tuples.
#[must_use]
pub fn search_help_lines(query: &str) -> Vec<(&'static str, usize, &'static str)> {
    let needle = query.trim();
    if needle.is_empty() {
        return Vec::new();
    }
    let needle_lower = needle.to_ascii_lowercase();
    let mut hits = Vec::new();

    for topic in TOPICS {
        for (idx, line) in topic.markdown.lines().enumerate() {
            if line.to_ascii_lowercase().contains(&needle_lower) {
                hits.push((topic.name, idx + 1, line));
            }
        }
    }

    hits
}

#[cfg(test)]
#[path = "help_tests.rs"]
mod tests;
