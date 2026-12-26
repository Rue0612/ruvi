use super::*;

#[test]
fn all_topics_are_embedded_and_non_empty() {
    let topics = all_topics();
    assert_eq!(topics.len(), 17);
    for topic in topics {
        assert_ne!(topic.name, "");
        assert_ne!(topic.title, "");
        assert_ne!(topic.markdown.trim(), "");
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
    assert_eq!(search_help_lines(""), [] as [_; 0]);
    assert_eq!(search_help_lines("   "), [] as [_; 0]);

    let hits = search_help_lines("inccommand");
    assert_ne!(hits, [] as [_; 0]);
    assert!(hits.iter().any(|(topic, line_no, text)| {
        *topic == "search" && *line_no >= 1 && text.to_ascii_lowercase().contains("inccommand")
    }));

    let tree_hits = search_help_lines("File Tree");
    assert!(tree_hits.iter().any(|(topic, _, _)| *topic == "files"));
}

/// Every documented name must be reachable with `:help <name>`.
fn assert_documented(kind: &str, names: &[String]) {
    let missing: Vec<&String> = names
        .iter()
        .filter(|n| resolve_help(Some(n)).is_err())
        .collect();
    assert!(
        missing.is_empty(),
        "{kind} without :help entry: {missing:?}"
    );
}

fn collect_keys(prefix: &str, value: &toml::Value, out: &mut Vec<String>) {
    if let toml::Value::Table(table) = value {
        for (key, inner) in table {
            let path = if prefix.is_empty() {
                key.clone()
            } else {
                format!("{prefix}.{key}")
            };
            if inner.is_table() {
                collect_keys(&path, inner, out);
            } else {
                out.push(path);
            }
        }
    }
}

#[test]
fn every_config_option_has_a_help_entry() {
    let value = toml::Value::try_from(crate::config::RuviConfig::default()).unwrap();
    let mut keys = Vec::new();
    collect_keys("", &value, &mut keys);
    assert!(keys.len() > 30);
    assert_documented("config option", &keys);
}

#[test]
fn every_theme_key_has_a_help_entry() {
    let src = include_str!("theme_file.rs");
    let body = &src[src.find("pub struct ThemeFile").unwrap()..];
    let body = &body[..body.find("\n}\n").unwrap()];
    let keys: Vec<String> = body
        .lines()
        .filter_map(|l| l.trim().strip_prefix("pub "))
        .filter(|l| !l.starts_with("struct"))
        .filter_map(|l| l.split(':').next())
        .map(str::to_owned)
        .collect();
    assert!(keys.len() > 60);
    assert_documented("theme key", &keys);
}

#[test]
fn every_ex_command_has_a_help_entry() {
    let src = include_str!("../../ruvi-modal/src/ex.rs");
    let start = src.find("    match cmd {").unwrap();
    let end = start
        + src[start..]
            .find("_ => Err(ModalError::UnknownCommand")
            .unwrap();
    let mut names = Vec::new();
    for line in src[start..end].lines() {
        let line = line.trim();
        if let Some((pat, _)) = line.split_once("=>")
            && pat.starts_with('"')
        {
            names.extend(
                pat.split('|')
                    .map(|p| format!(":{}", p.trim().trim_matches('"')))
                    .filter(|n| !n.ends_with('!')),
            );
        }
    }
    assert!(names.len() > 40, "{names:?}");
    assert_documented("ex command", &names);
}

#[test]
fn every_default_key_and_cli_flag_has_a_help_entry() {
    use clap::CommandFactory;

    let keys: Vec<String> = ruvi_modal::keymap_spec::BUILTIN_DEFAULTS
        .iter()
        .map(|d| d.keys)
        .filter(|k| k.starts_with('<'))
        .map(str::to_owned)
        .collect();
    assert!(keys.len() >= 8, "{keys:?}");
    for key in &keys {
        assert!(
            search_help_lines(&format!("`{key}`"))
                .iter()
                .any(|(t, _, _)| *t == "keys"),
            "key {key} missing in keys topic"
        );
    }

    let flags: Vec<String> = crate::cli::CliArgs::command()
        .get_arguments()
        .filter_map(|a| a.get_long().map(|l| format!("--{l}")))
        .collect();
    assert!(flags.len() >= 7);
    for flag in &flags {
        assert!(
            search_help_lines(flag).iter().any(|(t, _, _)| *t == "cli"),
            "flag {flag} missing in cli topic"
        );
    }
}

#[test]
fn tag_lookup_jumps_to_the_defining_line() {
    let hit = lookup_tag("scrolloff").unwrap();
    assert_eq!(hit.topic.name, "options");
    assert!(
        hit.topic
            .markdown
            .lines()
            .nth(hit.line)
            .unwrap()
            .contains("scrolloff")
    );
    assert!(hit.char_offset() > 0);
    assert_eq!(lookup_tag("'scrolloff'"), Some(hit));
    assert_eq!(
        lookup_tag("statusline.style").unwrap().topic.name,
        "options"
    );
    assert_eq!(lookup_tag(":wq").unwrap().topic.name, "ex");
    assert_eq!(lookup_tag("--list-grammars").unwrap().topic.name, "cli");
    assert_eq!(resolve_help(Some("ex")).unwrap().line, 0);
    assert_eq!(resolve_help(Some("options")).unwrap().topic.name, "options");
    assert!(resolve_help(Some("no_such_thing")).is_err());
}

#[test]
fn the_unsandboxed_opt_in_has_a_help_entry() {
    // The Windows opt-in is named in the refusal message, so
    // `:help allow_unsandboxed` must find it.
    let key = ruvi_core::sandbox::ALLOW_UNSANDBOXED_KEY;
    assert!(lookup_tag(key).is_some(), "no help entry for {key}");
}

/// `:help install` and its aliases reach the install guide, which documents
/// both scripts (decision 0030).
#[test]
fn install_topic_documents_both_scripts() {
    for query in ["install", "uninstall", "install.sh", "install.ps1"] {
        assert_eq!(lookup_help(Some(query)).unwrap().name, "install", "{query}");
    }
    let markdown = lookup_help(Some("install")).unwrap().markdown;
    assert!(markdown.contains("install.sh") && markdown.contains("install.ps1"));
}

#[test]
fn review_topic_documents_bindings_commands_and_pending_hunks() {
    for query in ["review", "code-review", "hunk", "hunks"] {
        assert_eq!(lookup_help(Some(query)).unwrap().name, "review", "{query}");
    }
    let markdown = lookup_help(Some("review")).unwrap().markdown;
    for expected in [
        "<leader>hah",
        "<leader>hrh",
        "<leader>haf",
        "<leader>hrf",
        "<leader>hf",
        "<leader>hq",
        "<leader>htv",
        "]c",
        "[c",
        ":ReviewRejectHunk",
        ":ReviewRejectFile",
        "Keep reviewing",
    ] {
        assert!(
            markdown.contains(expected),
            "review help missing {expected:?}"
        );
    }
}
