use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use ruvi_core::editor::{EditorState, MemoryClipboard, TabId, WindowOptions};
use ruvi_core::plugin_api::Capability;
use ruvi_core::tab_context::TabContextMap;
use ruvi_protocols::jsonrpc::error_codes;
use ruvi_protocols::plugin::{PERMISSION_DENIED, TabFocusParams, TabOpenParams, TabRef};
use tempfile::tempdir;

use super::*;

fn new_editor() -> EditorState {
    EditorState::with_options(WindowOptions::default(), Box::new(MemoryClipboard::new()))
}

fn run_git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_AUTHOR_NAME", "test")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "test")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .output()
        .expect("git must be installed to run tab/open worktree tests");
    assert!(
        out.status.success(),
        "git {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

fn init_repo_with_commit(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    run_git(dir, &["init", "--quiet", "--initial-branch=main"]);
    fs::write(dir.join("main.rs"), "fn main() {}\n").unwrap();
    run_git(dir, &["add", "main.rs"]);
    run_git(dir, &["commit", "--quiet", "-m", "initial"]);
}

fn add_worktree(main_repo: &Path, wt_dir: &Path, branch: &str) {
    fs::create_dir_all(wt_dir.parent().unwrap()).unwrap();
    let wt_str = wt_dir.to_string_lossy().into_owned();
    run_git(
        main_repo,
        &["worktree", "add", "--quiet", "-b", branch, "--", &wt_str],
    );
}

/// `tab/open` of an ordinary tab.
fn plain() -> TabOpenParams {
    TabOpenParams {
        root: String::new(),
        title: None,
        focus: true,
        transcript: false,
        chat: false,
        home: false,
        at_start: false,
    }
}

#[test]
fn tab_open_focus_true_and_false_preserve_or_switch_active_tab() {
    let tmp = tempdir().unwrap();
    let project = tmp.path().join("project");
    let sub_a = project.join("crate-a");
    let sub_b = project.join("crate-b");
    let data_dir = tmp.path().join("plugin-data");
    fs::create_dir_all(&sub_a).unwrap();
    fs::create_dir_all(&sub_b).unwrap();
    fs::create_dir_all(&data_dir).unwrap();

    let mut editor = new_editor();
    let mut tabs = TabContextMap::new();
    let initial_tab = editor.active_tab_id();
    let scope = TabOpenScope {
        plugin: "explorer",
        project_root: &Root::resolve(&project),
        plugin_data_dir: &Root::resolve(&data_dir),
        can_access_worktrees: false,
    };

    // focus = false keeps initial_tab active while recording the new tab's context.
    let res_bg = open(
        &mut editor,
        &mut tabs,
        scope,
        &TabOpenParams {
            root: sub_a.to_string_lossy().into_owned(),
            title: Some("  Crate A  ".to_owned()),
            focus: false,
            ..plain()
        },
    )
    .unwrap();
    let bg_tab = TabId(res_bg.tab.0);
    assert_ne!(bg_tab, initial_tab);
    assert_eq!(editor.active_tab_id(), initial_tab);
    assert_eq!(editor.tab_count(), 2);
    assert_eq!(effective_root(&tabs, initial_tab, &project), project);
    assert_eq!(
        effective_root(&tabs, bg_tab, &project),
        fs::canonicalize(&sub_a).unwrap()
    );
    assert_eq!(tabs.title(bg_tab), Some("Crate A"));
    // The title names the tab on the tabline, not its empty buffer.
    let label = |editor: &EditorState, tab: TabId| {
        let snapshots = editor.tab_snapshots();
        snapshots
            .iter()
            .find(|t| t.id == tab)
            .unwrap()
            .label
            .clone()
    };
    assert_eq!(label(&editor, bg_tab), "Crate A");
    assert_eq!(
        tabs.get(bg_tab).and_then(|c| c.owner_plugin.as_deref()),
        Some("explorer")
    );

    // focus = true switches focus to the new tab, and blank title becomes None.
    let res_fg = open(
        &mut editor,
        &mut tabs,
        scope,
        &TabOpenParams {
            root: "crate-b".to_owned(),
            title: Some("   ".to_owned()),
            focus: true,
            ..plain()
        },
    )
    .unwrap();
    let fg_tab = TabId(res_fg.tab.0);
    assert_eq!(editor.active_tab_id(), fg_tab);
    assert_eq!(editor.tab_count(), 3);
    assert_eq!(
        effective_root(&tabs, fg_tab, &project),
        fs::canonicalize(&sub_b).unwrap()
    );
    assert_eq!(tabs.title(fg_tab), None);
    assert_eq!(label(&editor, fg_tab), "[No Name]");
}

#[test]
fn tab_open_allows_plugin_data_dir_and_blocks_outside_dirs() {
    let tmp = tempdir().unwrap();
    let project = tmp.path().join("project");
    let data_dir = tmp.path().join("data/my-plugin");
    let data_sub = data_dir.join("scratch");
    let outside = tmp.path().join("secret");
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&data_sub).unwrap();
    fs::create_dir_all(&outside).unwrap();

    let mut editor = new_editor();
    let mut tabs = TabContextMap::new();
    let scope = TabOpenScope {
        plugin: "my-plugin",
        project_root: &Root::resolve(&project),
        plugin_data_dir: &Root::resolve(&data_dir),
        can_access_worktrees: can_access_worktrees(&[Capability::Ui]),
    };

    // Inside plugin_data_dir is permitted even for a ui-only plugin.
    let res = open(
        &mut editor,
        &mut tabs,
        scope,
        &TabOpenParams {
            root: data_sub.to_string_lossy().into_owned(),
            title: Some("Scratch".to_owned()),
            focus: true,
            ..plain()
        },
    )
    .unwrap();
    assert_eq!(
        effective_root(&tabs, TabId(res.tab.0), &project),
        fs::canonicalize(&data_sub).unwrap()
    );

    // Outside both project and data_dir fails with PERMISSION_DENIED and opens no tab.
    let count_before = editor.tab_count();
    let err = open(
        &mut editor,
        &mut tabs,
        scope,
        &TabOpenParams {
            root: outside.to_string_lossy().into_owned(),
            title: None,
            focus: true,
            ..plain()
        },
    )
    .unwrap_err();
    assert_eq!(err.code, PERMISSION_DENIED);
    assert_eq!(editor.tab_count(), count_before);

    // A missing folder and a regular file in the project fail with INVALID_PARAMS.
    let err_missing = open(
        &mut editor,
        &mut tabs,
        scope,
        &TabOpenParams {
            root: project
                .join("does-not-exist")
                .to_string_lossy()
                .into_owned(),
            title: None,
            focus: true,
            ..plain()
        },
    )
    .unwrap_err();
    assert_eq!(err_missing.code, error_codes::INVALID_PARAMS);

    let file = project.join("Cargo.toml");
    fs::write(&file, "[package]\n").unwrap();
    let err_file = open(
        &mut editor,
        &mut tabs,
        scope,
        &TabOpenParams {
            root: file.to_string_lossy().into_owned(),
            title: None,
            focus: true,
            ..plain()
        },
    )
    .unwrap_err();
    assert_eq!(err_file.code, error_codes::INVALID_PARAMS);
    assert_eq!(editor.tab_count(), count_before);
}

#[test]
fn tab_open_real_git_worktree_requires_capability_and_rejects_spoof() {
    let tmp = tempdir().unwrap();
    let main_repo = tmp.path().join("repos/project");
    let other_repo = tmp.path().join("repos/other");
    let data_dir = tmp.path().join("plugin-data");
    init_repo_with_commit(&main_repo);
    init_repo_with_commit(&other_repo);
    fs::create_dir_all(&data_dir).unwrap();

    // Real worktrees outside the main repository (simulating `~/.local/share/ruvi/worktrees/...`).
    let project_wt = tmp.path().join("worktrees/project-agent-1");
    let other_wt = tmp.path().join("worktrees/other-agent-1");
    add_worktree(&main_repo, &project_wt, "agent-1");
    add_worktree(&other_repo, &other_wt, "other-1");

    // Spoofed directory copying `.git` from the real worktree without a back-pointer.
    let spoof_wt = tmp.path().join("worktrees/spoofed");
    fs::create_dir_all(&spoof_wt).unwrap();
    fs::copy(project_wt.join(".git"), spoof_wt.join(".git")).unwrap();

    let mut editor = new_editor();
    let mut tabs = TabContextMap::new();

    // UI-only plugin CANNOT open the worktree outside project_root.
    assert!(!can_access_worktrees(&[Capability::Ui]));
    let ui_only = TabOpenScope {
        plugin: "ui-only",
        project_root: &Root::resolve(&main_repo),
        plugin_data_dir: &Root::resolve(&data_dir),
        can_access_worktrees: can_access_worktrees(&[Capability::Ui]),
    };
    let err = open(
        &mut editor,
        &mut tabs,
        ui_only,
        &TabOpenParams {
            root: project_wt.to_string_lossy().into_owned(),
            title: None,
            focus: true,
            ..plain()
        },
    )
    .unwrap_err();
    assert_eq!(err.code, PERMISSION_DENIED);

    // Plugin with GitWrite or ProjectRead CAN open verified worktrees of `main_repo`.
    assert!(can_access_worktrees(&[
        Capability::Ui,
        Capability::GitWrite
    ]));
    assert!(can_access_worktrees(&[
        Capability::Ui,
        Capability::ProjectRead
    ]));
    let agent_scope = TabOpenScope {
        plugin: "agent",
        project_root: &Root::resolve(&main_repo),
        plugin_data_dir: &Root::resolve(&data_dir),
        can_access_worktrees: can_access_worktrees(&[Capability::Ui, Capability::GitWrite]),
    };
    let opened = open(
        &mut editor,
        &mut tabs,
        agent_scope,
        &TabOpenParams {
            root: project_wt.to_string_lossy().into_owned(),
            title: Some("agent-1".to_owned()),
            focus: true,
            ..plain()
        },
    )
    .unwrap();
    assert_eq!(
        effective_root(&tabs, TabId(opened.tab.0), &main_repo),
        fs::canonicalize(&project_wt).unwrap()
    );

    // Even with GitWrite, a worktree of a DIFFERENT repo is rejected.
    let err_other = open(
        &mut editor,
        &mut tabs,
        agent_scope,
        &TabOpenParams {
            root: other_wt.to_string_lossy().into_owned(),
            title: None,
            focus: true,
            ..plain()
        },
    )
    .unwrap_err();
    assert_eq!(err_other.code, PERMISSION_DENIED);

    // And a spoofed `.git` file pointing to `main_repo` is rejected.
    let err_spoof = open(
        &mut editor,
        &mut tabs,
        agent_scope,
        &TabOpenParams {
            root: spoof_wt.to_string_lossy().into_owned(),
            title: None,
            focus: true,
            ..plain()
        },
    )
    .unwrap_err();
    assert_eq!(err_spoof.code, PERMISSION_DENIED);
}

#[test]
fn tab_roots_prune_closed_tabs_and_drop_plugin_tabs() {
    let tmp = tempdir().unwrap();
    let project = tmp.path().join("project");
    let dir_a = project.join("a");
    let dir_b = project.join("b");
    let data_dir = tmp.path().join("data");
    fs::create_dir_all(&dir_a).unwrap();
    fs::create_dir_all(&dir_b).unwrap();
    fs::create_dir_all(&data_dir).unwrap();

    let mut editor = new_editor();
    let mut tabs = TabContextMap::new();
    let scope_alpha = TabOpenScope {
        plugin: "alpha",
        project_root: &Root::resolve(&project),
        plugin_data_dir: &Root::resolve(&data_dir),
        can_access_worktrees: false,
    };
    let scope_beta = TabOpenScope {
        plugin: "beta",
        project_root: &Root::resolve(&project),
        plugin_data_dir: &Root::resolve(&data_dir),
        can_access_worktrees: false,
    };

    let t1 = open(
        &mut editor,
        &mut tabs,
        scope_alpha,
        &TabOpenParams {
            root: dir_a.to_string_lossy().into_owned(),
            title: Some("A1".to_owned()),
            focus: true,
            ..plain()
        },
    )
    .unwrap()
    .tab;
    let t2 = open(
        &mut editor,
        &mut tabs,
        scope_alpha,
        &TabOpenParams {
            root: dir_a.to_string_lossy().into_owned(),
            title: Some("A2".to_owned()),
            focus: true,
            ..plain()
        },
    )
    .unwrap()
    .tab;
    let t3 = open(
        &mut editor,
        &mut tabs,
        scope_beta,
        &TabOpenParams {
            root: dir_b.to_string_lossy().into_owned(),
            title: Some("B".to_owned()),
            focus: true,
            ..plain()
        },
    )
    .unwrap()
    .tab;

    let canon_a: PathBuf = fs::canonicalize(&dir_a).unwrap();
    let canon_b: PathBuf = fs::canonicalize(&dir_b).unwrap();
    let roots =
        |tabs: &TabContextMap, plugin: &str| -> Vec<PathBuf> { tab_roots(tabs, plugin).collect() };
    // A plugin reaches only the tabs it opened.
    assert_eq!(
        roots(&tabs, "alpha"),
        vec![canon_a.clone(), canon_a.clone()]
    );
    assert_eq!(roots(&tabs, "beta"), vec![canon_b.clone()]);

    // Closing tab t3 in editor and pruning removes only t3 from TabContextMap.
    assert_eq!(editor.active_tab_id(), TabId(t3.0));
    editor.close_tab().unwrap();
    prune_closed_tabs(&mut tabs, &editor);
    assert!(!tabs.contains(TabId(t3.0)));
    assert!(tabs.contains(TabId(t1.0)));
    assert!(tabs.contains(TabId(t2.0)));
    assert_eq!(roots(&tabs, "alpha"), vec![canon_a.clone(), canon_a]);
    assert_eq!(roots(&tabs, "beta"), [] as [PathBuf; 0]);

    // Dropping plugin "alpha" clears its remaining tab contexts without touching unrelated plugins.
    let t4: TabRef = open(
        &mut editor,
        &mut tabs,
        scope_beta,
        &TabOpenParams {
            root: dir_b.to_string_lossy().into_owned(),
            title: None,
            focus: false,
            ..plain()
        },
    )
    .unwrap()
    .tab;
    drop_plugin_tabs(&mut tabs, "alpha");
    assert!(!tabs.contains(TabId(t1.0)));
    assert!(!tabs.contains(TabId(t2.0)));
    assert!(tabs.contains(TabId(t4.0)));
    assert_eq!(roots(&tabs, "alpha"), [] as [PathBuf; 0]);
    assert_eq!(roots(&tabs, "beta"), vec![canon_b]);
}

#[test]
fn tab_focus_reaches_only_open_tabs_of_the_plugin() {
    let project = tempdir().unwrap();
    let mut editor = new_editor();
    let mut tabs = TabContextMap::new();
    let first = editor.active_tab_id();
    let scope = TabOpenScope {
        plugin: "harness",
        project_root: &Root::resolve(project.path()),
        plugin_data_dir: &Root::resolve(project.path()),
        can_access_worktrees: false,
    };
    let params = TabOpenParams {
        root: project.path().to_string_lossy().into_owned(),
        focus: false,
        ..plain()
    };
    let tab = open(&mut editor, &mut tabs, scope, &params).unwrap().tab;
    let mine = TabFocusParams { tab, block: None };

    let other = focus(&mut editor, &tabs, "other", mine).unwrap_err();
    assert_eq!(other.code, PERMISSION_DENIED);
    let user = TabFocusParams {
        tab: TabRef(first.0),
        block: None,
    };
    assert!(focus(&mut editor, &tabs, "harness", user).is_err());
    assert_eq!(editor.active_tab_id(), first);

    focus(&mut editor, &tabs, "harness", mine).unwrap();
    assert_eq!(editor.active_tab_id(), TabId(tab.0));
    let _ = editor.close_tab_by_id(TabId(tab.0));
    assert!(focus(&mut editor, &tabs, "harness", mine).is_err());
}
