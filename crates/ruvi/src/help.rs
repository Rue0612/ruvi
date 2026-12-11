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
            "undo",
            "redo",
            "surround",
            "autopairs",
        ],
        markdown: include_str!("../docs/editing.md"),
    },
    HelpTopic {
        name: "search",
        title: "Search, :substitute & inccommand=split",
        aliases: &["search", "substitute", "s", "regex", "inccommand", "hlsearch"],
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
        ],
        markdown: include_str!("../docs/ex.md"),
    },
    HelpTopic {
        name: "splits",
        title: "Splits, Tabpages, Quickfix & Diff Mode",
        aliases: &[
            "splits",
            "windows",
            "tabs",
            "tabpages",
            "quickfix",
            "loclist",
            "diff",
        ],
        markdown: include_str!("../docs/splits.md"),
    },
    HelpTopic {
        name: "files",
        title: "File Tree, Persistence, Watcher & .editorconfig",
        aliases: &[
            "files",
            "file_tree",
            "file-tree",
            "guess_indent",
            "guess-indent",
            "tree",
            "persistence",
            "undofile",
            "recovery",
            "editorconfig",
            "watcher",
        ],
        markdown: include_str!("../docs/files.md"),
    },
    HelpTopic {
        name: "config",
        title: "Configuration, Themes & Keymaps",
        aliases: &[
            "config",
            "themes",
            "keymaps",
            "xdg",
            "options",
            "indent_guides",
            "ibl",
            "lsp",
            "servers",
            "install-server",
        ],
        markdown: include_str!("../docs/config.md"),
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

    for topic in TOPICS {
        if topic.name.eq_ignore_ascii_case(normalized)
            || topic
                .aliases
                .iter()
                .any(|alias| alias.eq_ignore_ascii_case(normalized))
        {
            return Ok(topic);
        }
    }

    Err(format!("E149: Sorry, no help for {raw}"))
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
mod tests {
    use super::*;

    #[test]
    fn all_topics_are_embedded_and_non_empty() {
        let topics = all_topics();
        assert_eq!(topics.len(), 8);
        for topic in topics {
            assert!(!topic.name.is_empty());
            assert!(!topic.title.is_empty());
            assert!(!topic.markdown.trim().is_empty());
            assert_eq!(lookup_help(Some(topic.name)).unwrap().name, topic.name);
        }
    }

    #[test]
    fn lookup_resolves_default_aliases_case_insensitively_and_reports_e149() {
        assert_eq!(lookup_help(None).unwrap().name, "index");
        assert_eq!(lookup_help(Some("   ")).unwrap().name, "index");
        assert_eq!(lookup_help(Some("overview")).unwrap().name, "index");
        assert_eq!(lookup_help(Some("TEXT-OBJECTS")).unwrap().name, "motions");
        assert_eq!(lookup_help(Some("inccommand")).unwrap().name, "search");
        assert_eq!(lookup_help(Some(":s")).unwrap().name, "search");
        assert_eq!(lookup_help(Some("cquit")).unwrap().name, "ex");
        assert_eq!(lookup_help(Some("quickfix")).unwrap().name, "splits");
        assert_eq!(lookup_help(Some("file_tree")).unwrap().name, "files");
        assert_eq!(lookup_help(Some("themes")).unwrap().name, "config");

        let err = lookup_help(Some("nonexistent_topic")).unwrap_err();
        assert_eq!(err, "E149: Sorry, no help for nonexistent_topic");
    }

    #[test]
    fn search_help_lines_finds_expected_references() {
        assert!(search_help_lines("").is_empty());
        assert!(search_help_lines("   ").is_empty());

        let hits = search_help_lines("inccommand");
        assert!(!hits.is_empty());
        assert!(hits.iter().any(|(topic, line_no, text)| {
            *topic == "search" && *line_no >= 1 && text.to_ascii_lowercase().contains("inccommand")
        }));

        let tree_hits = search_help_lines("File Tree");
        assert!(tree_hits.iter().any(|(topic, _, _)| *topic == "files"));
    }
}
