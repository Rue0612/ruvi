
use tempfile::tempdir;

use super::*;

#[test]
fn packages_run_gets_its_own_longer_timeout() {
    let cfg = PluginsConfig::default();
    assert_eq!(cfg.long_request_timeout_ms, 600_000);
    let host = cfg.host_options();
    assert!(host.long_request_timeout > host.request_timeout);
    let custom = PluginsConfig {
        long_request_timeout_ms: 1234,
        ..PluginsConfig::default()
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
    assert!(cfg.undofile);
    assert!(cfg.ignorecase);
    assert!(cfg.smartcase);
    assert_eq!(cfg.signcolumn, "yes");
    assert_eq!(cfg.updatetime, 250);
    assert_eq!(cfg.timeoutlen, 300);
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
    assert_eq!(cfg.theme, "catppuccin-mocha");
    assert!(cfg.transparent_background);
    assert!(cfg.which_key);
    assert!(cfg.file_tree);
    assert!(cfg.lsp);
    assert_eq!(
        cfg.external_terminal,
        ["alacritty", "--working-directory={dir}"]
    );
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
    assert_eq!(cfg_missing, RuviConfig::default());
    assert!(warn_missing.is_none());

    let partial = dir.path().join("config.toml");
    fs::write(
        &partial,
        r#"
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
    assert!(!cfg_override.transparent_background);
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
fn tracing_log_file_permissions() {
    let dir = tempdir().unwrap();
    let state_dir = dir.path().join("state");
    let log_file = state_dir.join("ruvi.log");

    init_tracing_to_path(&log_file).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let dir_mode = fs::metadata(&state_dir).unwrap().permissions().mode() & 0o777;
        let file_mode = fs::metadata(&log_file).unwrap().permissions().mode() & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(file_mode, 0o600);
    }
}

/// `[windows]` parses per-kind overrides; unset kinds follow `open`.
#[test]
fn windows_section_parses_overrides() {
    use ruvi_core::placement::{WindowKind, WindowOpen};
    let cfg: RuviConfig = toml::from_str("[windows]\nopen = \"split\"\nlists = \"tab\"\n").unwrap();
    assert_eq!(cfg.windows.mode_for(WindowKind::Split), WindowOpen::Split);
    assert_eq!(cfg.windows.mode_for(WindowKind::List), WindowOpen::Tab);
    // The default keeps one window on screen.
    let default = RuviConfig::default().windows;
    assert_eq!(default.mode_for(WindowKind::Help), WindowOpen::Tab);
    assert_eq!(default.mode_for(WindowKind::Diff), WindowOpen::Split);
}
