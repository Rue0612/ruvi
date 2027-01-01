use std::path::PathBuf;

use tempfile::tempdir;

use super::*;
use std::fs;

#[test]
fn packages_run_gets_its_own_longer_timeout() {
    let cfg = PluginHostConfig::default();
    assert_eq!(cfg.long_request_timeout_ms, 600_000);
    let host = cfg.host_options();
    assert!(host.long_request_timeout > host.request_timeout);
    let custom = PluginHostConfig {
        long_request_timeout_ms: 1234,
        ..PluginHostConfig::default()
    };
    assert_eq!(
        custom.host_options().long_request_timeout,
        std::time::Duration::from_millis(1234)
    );
}

#[test]
fn layer1_defaults_match_rue_nvim_config() {
    let cfg = RuviConfig::default();
    assert_eq!(cfg.leader, " ");
    assert_eq!(cfg.localleader, " ");
    assert!(cfg.have_nerd_font);
    assert!(cfg.number);
    assert!(!cfg.relativenumber);
    assert!(cfg.mouse);
    assert!(!cfg.showmode);
    assert_eq!(cfg.clipboard, "unnamedplus");
    assert!(cfg.wrap);
    assert!(cfg.breakindent);
    assert_eq!(cfg.tabstop, 8);
    assert!(!cfg.keeps_undo());
    assert!(cfg.ignorecase);
    assert!(cfg.smartcase);
    assert_eq!(cfg.signcolumn, "yes");
    assert_eq!(cfg.updatetime, 250);
    assert_eq!(cfg.timeoutlen, 300);
    assert_eq!(cfg.question_delay, 500);
    assert!(cfg.splitright);
    assert!(cfg.splitbelow);
    assert!(cfg.list);
    assert_eq!(cfg.listchars.tab, "» ");
    assert_eq!(cfg.listchars.trail, '·');
    assert_eq!(cfg.listchars.nbsp, '␣');
    assert_eq!(cfg.foldlevel, 99);
    assert_eq!(cfg.foldlevelstart, 99);
    assert_eq!(cfg.inccommand, "split");
    assert!(cfg.cursorline);
    assert_eq!(cfg.scrolloff, 10);
    assert!(cfg.confirm);
    assert!(cfg.autoread);
    assert_eq!(cfg.theme, "ruvi-dark");
    assert_eq!(cfg.transparent_background, None);
    assert!(cfg.which_key);
    assert!(cfg.file_tree);
    assert!(cfg.lsp);
    assert_eq!(
        cfg.external_terminal,
        ["alacritty", "--working-directory={dir}"]
    );
    assert_eq!(cfg.browser, [super::BROWSER_OPENER, "{url}"]);
    assert_eq!(cfg.showtabline, 1);
    assert_eq!(cfg.statusline.style, StatuslineStyleName::Modern);

    let wopts = cfg.to_window_options();
    // Ruvi's own addition: clickable fold markers (core default is off).
    assert_eq!(
        wopts,
        WindowOptions {
            foldcolumn: true,
            mark_signs: true,
            indent_guides: true,
            indent_scope: true,
            todo_comments: true,
            ..WindowOptions::default()
        }
    );
}

#[test]
fn layer2_partial_override_and_malformed_fallback() {
    let dir = tempdir().unwrap();
    let missing = dir.path().join("missing.toml");
    let (cfg_missing, warn_missing) = RuviConfig::load_from_path(&missing);
    assert_eq!(cfg_missing, shipped::shipped_config());
    assert!(warn_missing.is_none());

    let partial = dir.path().join("config.toml");
    fs::write(
        &partial,
        r#"
config_version = 6
relativenumber = true
timeoutlen = 450
transparent_background = false
file_tree = false
lsp = false
showtabline = 2
yank_highlight = 0
autopairs = false
guess_indent = false

[statusline]
style = "classic"

[textobjects]
n_lines = 50

[surround]
enabled = false

[indent_guides]
enabled = false

[todo_comments]
enabled = false

[cmdline_completion]
enabled = false
visible_rows = 5

[lsp_progress]
linger_ms = 500
"#,
    )
    .unwrap();
    let (cfg_override, warn_ok) = RuviConfig::load_from_path(&partial);
    assert!(warn_ok.is_none());
    assert!(cfg_override.relativenumber);
    assert_eq!(cfg_override.timeoutlen, 450);
    assert_eq!(cfg_override.transparent_background, Some(false));
    assert!(!cfg_override.file_tree);
    assert!(!cfg_override.lsp);
    assert_eq!(cfg_override.showtabline, 2);
    assert_eq!(cfg_override.yank_highlight, 0);
    assert!(!cfg_override.autopairs);
    assert!(!cfg_override.guess_indent);
    assert_eq!(cfg_override.statusline.style, StatuslineStyleName::Classic);
    assert!(cfg_override.textobjects.ai);
    assert_eq!(cfg_override.textobjects.n_lines, 50);
    assert!(!cfg_override.cmdline_completion.enabled);
    assert_eq!(cfg_override.cmdline_completion.visible_rows, 5);
    assert_eq!(cfg_override.cmdline_completion.max_items, 200);
    assert!(cfg_override.lsp_progress.enabled);
    assert_eq!(cfg_override.lsp_progress.linger_ms, 500);
    assert!(!cfg_override.surround.enabled);
    assert!(!cfg_override.indent_guides.enabled);
    assert!(!cfg_override.todo_comments.enabled);
    assert_eq!(cfg_override.surround.n_lines, 20);
    assert!(cfg_override.number);
    assert_eq!(cfg_override.scrolloff, 10);

    let broken = dir.path().join("broken.toml");
    fs::write(&broken, "number = [unclosed").unwrap();
    let (cfg_broken, warn_broken) = RuviConfig::load_from_path(&broken);
    assert_eq!(cfg_broken, RuviConfig::default());
    assert!(warn_broken.is_some());
}

#[test]
fn trusted_roots_roundtrip_and_permissions() {
    let dir = tempdir().unwrap();
    let data_dir = dir.path().join("ruvi_data");
    let trust_file = data_dir.join("trusted_roots.toml");

    let workspace = dir.path().join("repo");
    let nested = workspace.join("crates/ruvi");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir(workspace.join(".git")).unwrap();

    let mut roots = TrustedRoots::default();
    assert!(!roots.is_trusted(&nested));
    roots.trust(&workspace);
    assert!(roots.is_trusted(&workspace));
    assert!(roots.is_trusted(&nested));

    roots.save_to_path(&trust_file).unwrap();
    let reloaded = TrustedRoots::load_from_path(&trust_file).unwrap();
    assert!(reloaded.is_trusted(&nested));

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = fs::metadata(&data_dir).unwrap().permissions().mode() & 0o777;
        let file_mode = fs::metadata(&trust_file).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }
}

#[test]
fn log_file_permissions() {
    let dir = tempdir().unwrap();
    let state_dir = dir.path().join("state");
    let log_file = state_dir.join("ruvi.log");

    init_logging_to_path(&log_file).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = fs::metadata(&state_dir).unwrap().permissions().mode() & 0o777;
        let file_mode = fs::metadata(&log_file).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }
}

/// `[windows]` parses per-kind overrides, and only `diff` takes `"split"`:
/// the terminal never splits the screen (decision 0051).
#[test]
fn windows_section_refuses_splits_but_for_diff() {
    use ruvi_core::placement::{WindowKind, WindowOpen};
    let cfg: RuviConfig = toml::from_str("[windows]\ndiff = \"tab\"\nlists = \"tab\"\n").unwrap();
    assert_eq!(cfg.windows.mode_for(WindowKind::Diff), WindowOpen::Tab);
    for key in ["open", "help", "lists", "split"] {
        let asked = format!("[windows]\n{key} = \"split\"\n");
        assert!(toml::from_str::<RuviConfig>(&asked).is_err(), "{key}");
    }
    // The default keeps one window on screen.
    let default = RuviConfig::default().windows;
    assert_eq!(default.mode_for(WindowKind::Help), WindowOpen::Tab);
    assert_eq!(default.mode_for(WindowKind::Diff), WindowOpen::Split);
}

/// `:set` options that are not settings: `scrollbind` ties two windows
/// together for one session, so a config.toml default would mean nothing.
const SET_OPTIONS_WITHOUT_TOML_KEY: &[&str] = &["scrollbind"];

/// Rule (Rue, 2026-12-13): every setting lives in config.toml; `:set` only
/// overrides it until Ruvi exits. A new `:set` option needs a config key.
#[test]
fn every_set_option_has_a_config_toml_key() {
    let keys = toml::Table::try_from(RuviConfig::default()).unwrap();
    let missing: Vec<_> = crate::cmdline_completion::OPTIONS
        .iter()
        .map(|&(name, _, _)| name)
        .filter(|name| !SET_OPTIONS_WITHOUT_TOML_KEY.contains(name))
        .filter(|name| !keys.contains_key(*name))
        .collect();
    assert!(
        missing.is_empty(),
        "`:set` options with no config.toml key: {missing:?}"
    );
}

#[test]
fn search_and_indent_settings_come_from_config_toml() {
    let defaults = RuviConfig::default();
    assert!(defaults.to_search_options().hlsearch);
    assert!(defaults.to_search_options().wrapscan);
    assert_eq!(defaults.expandtab, BufferOptions::default().expandtab);
    assert_eq!(defaults.shiftwidth, BufferOptions::default().shiftwidth);

    let cfg: RuviConfig =
        toml::from_str("hlsearch = false\nwrapscan = false\nexpandtab = false\nshiftwidth = 2\n")
            .unwrap();
    assert!(!cfg.to_search_options().hlsearch);
    assert!(!cfg.to_search_options().wrapscan);
    let mut options = BufferOptions::default();
    cfg.apply_buffer_defaults(&mut options);
    assert!(!options.expandtab);
    assert_eq!(options.shiftwidth, 2);

    for (toml, ends_last_line) in [("", true), ("fixendofline = false", false)] {
        let cfg: RuviConfig = toml::from_str(toml).unwrap();
        cfg.apply_buffer_defaults(&mut options);
        assert_eq!(options.insert_final_newline, ends_last_line, "{toml:?}");
    }
}

/// New buffers get the config.toml indent, and a later `:set` on a buffer is
/// not undone by the next sync (it lasts for the session).
#[test]
fn new_buffers_start_with_the_config_indent() {
    let config: RuviConfig = toml::from_str("expandtab = false\nshiftwidth = 3\n").unwrap();
    let mut services = crate::RuntimeServices::bare(crate::PluginHost::new());
    let mut editor = crate::EditorState::new();
    let mut modal = crate::ModalEngine::new();
    let sync = |editor: &mut crate::EditorState,
                modal: &mut crate::ModalEngine,
                services: &mut crate::RuntimeServices| {
        crate::sync_buffer_services(editor, modal, services, &config);
    };

    sync(&mut editor, &mut modal, &mut services);
    let scratch = editor.active_buffer().options();
    assert_eq!((scratch.expandtab, scratch.shiftwidth), (false, 3));

    let bid = editor.open_text("x\n", None);
    sync(&mut editor, &mut modal, &mut services);
    assert_eq!(editor.active_buffer().options().shiftwidth, 3);

    editor.buffer_mut(bid).unwrap().options_mut().shiftwidth = 8;
    sync(&mut editor, &mut modal, &mut services);
    assert_eq!(editor.active_buffer().options().shiftwidth, 8);
}

#[test]
fn completion_defaults_and_overrides() {
    // Why: the menu is on out of the box, and each key of `[completion]`
    // changes only itself.
    let defaults = CompletionConfig::default();
    assert!(defaults.enabled);
    assert_eq!((defaults.max_items, defaults.min_chars), (10, 1));
    let cfg: RuviConfig = toml::from_str("[completion]\nenabled = false\nmax_items = 4").unwrap();
    assert!(!cfg.completion.enabled);
    assert_eq!(cfg.completion.max_items, 4);
    assert_eq!(cfg.completion.min_chars, 1);
}

/// Trusting the home for a loose file must not trust every project in it.
#[test]
fn a_trusted_home_covers_only_itself() {
    let tmp = tempdir().unwrap();
    let home = tmp.path().join("user");
    let projects = home.join("code");
    let project = projects.join("app");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir(home.join(".git")).unwrap();

    let mut roots = TrustedRoots::default();
    roots.trust(&home);
    roots.trust(tmp.path());
    assert!(roots.is_trusted_with_home(&home, Some(&home)));
    assert!(!roots.is_trusted_with_home(&project, Some(&home)));

    roots.trust(&projects);
    assert!(roots.is_trusted_with_home(&project, Some(&home)));
}

/// Something cloned into a trusted folder came from somewhere else.
#[test]
fn trust_stops_at_another_repository() {
    let tmp = tempdir().unwrap();
    let repo = tmp.path().join("repo");
    let (own, cloned) = (repo.join("crates/a"), repo.join("vendor/other/src"));
    let submodule = repo.join("libs/sub");
    for dir in [&repo.join(".git"), &own, &cloned, &submodule] {
        fs::create_dir_all(dir).unwrap();
    }
    fs::create_dir(repo.join("vendor/other/.git")).unwrap();
    fs::write(submodule.join(".git"), "gitdir: ../../.git/modules/sub").unwrap();

    let mut roots = TrustedRoots::default();
    roots.trust(&repo);
    assert!(roots.is_trusted(&own));
    assert!(!roots.is_trusted(&cloned));
    assert!(!roots.is_trusted(&submodule));
    roots.trust(&submodule);
    assert!(roots.is_trusted(&submodule));
}

/// A plain folder says nothing about what is put in it later.
#[test]
fn a_trusted_folder_outside_git_covers_only_itself() {
    let tmp = tempdir().unwrap();
    let project = tmp.path().join("downloads/project");
    fs::create_dir_all(&project).unwrap();

    let mut roots = TrustedRoots::default();
    roots.trust(project.parent().unwrap());
    assert!(!roots.is_trusted(&project));
    assert!(roots.is_trusted(project.parent().unwrap()));
}

#[test]
fn unknown_top_level_and_nested_keys_warn_without_resetting_siblings() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(
        &path,
        r#"
config_version = 6
scrolloff = 7
scroll_off = 5

[completion]
enabled = false
max_items = 4
bogus_opt = true

[windows]
open = "tab"
lists = "tab"
extra_win = "tab"
"#,
    )
    .unwrap();
    let (cfg, warnings) = RuviConfig::load_from_path_warnings(&path);
    assert_eq!(cfg.scrolloff, 7);
    assert!(!cfg.completion.enabled);
    assert_eq!(cfg.completion.max_items, 4);
    assert_eq!(warnings.len(), 3, "{warnings:?}");
    assert!(warnings.iter().any(|w| w.contains("`scroll_off`")));
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("`completion.bogus_opt`"))
    );
    assert!(warnings.iter().any(|w| w.contains("`windows.extra_win`")));
    for w in &warnings {
        assert!(!w.contains('\n'), "must be one line: {w}");
    }

    let (_, summary) = RuviConfig::load_from_path(&path);
    let summary = summary.unwrap();
    assert!(summary.contains("(+2 more, see the log)"), "{summary}");
}

#[test]
fn plugin_config_and_keymaps_tables_do_not_trigger_unknown_key_warnings() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(
        &path,
        r#"
config_version = 6

[plugin.demo]
url = "https://github.com/example/demo"
version = "0.1"
allow = ["ui"]

[plugin.demo.config]
custom_flag = true
nested = { anything = "goes" }

[keymaps.normal]
"<leader>x" = "fold.toggle"

[keymaps.filetype.rust.normal]
"<leader>r" = ":write"
"#,
    )
    .unwrap();
    let (_, warning) = RuviConfig::load_from_path(&path);
    assert_eq!(warning, None);
}

#[test]
fn invalid_semantic_options_warn_and_apply_safe_fallbacks() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(
        &path,
        r#"
config_version = 6
leader = "ab"
localleader = ""
signcolumn = "maybe"
inccommand = "bogus"
"#,
    )
    .unwrap();
    let (cfg, warnings) = RuviConfig::load_from_path_warnings(&path);
    assert_eq!(warnings.len(), 4, "{warnings:?}");
    assert!(warnings.iter().any(|w| w.contains("`leader`")));
    assert!(warnings.iter().any(|w| w.contains("`localleader`")));
    assert!(warnings.iter().any(|w| w.contains("`signcolumn`")));
    assert!(warnings.iter().any(|w| w.contains("`inccommand`")));
    assert_eq!(cfg.leaders(), ruvi_modal::Leaders::DEFAULT);
    assert!(cfg.to_window_options().signcolumn);
    assert_eq!(cfg.inccommand_mode(), ruvi_modal::IncCommandMode::Split);

    let (_, summary) = RuviConfig::load_from_path(&path);
    let summary = summary.unwrap();
    assert!(summary.contains("(+3 more, see the log)"), "{summary}");
    assert!(!summary.contains('\n'), "{summary}");
}

#[test]
fn normalize_trust_path_clamps_root_parent_traversal() {
    assert_eq!(
        trusted_roots::normalize_trust_path(Path::new("/..")),
        PathBuf::from("/")
    );
    assert_eq!(
        trusted_roots::normalize_trust_path(Path::new("/nonexistent_ruvi_root/../..")),
        PathBuf::from("/")
    );
    assert_eq!(
        trusted_roots::normalize_trust_path(Path::new("/../nonexistent_ruvi_dir")),
        PathBuf::from("/nonexistent_ruvi_dir")
    );
}
