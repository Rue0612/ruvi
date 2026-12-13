//! Integration tests for Wave 2B T2.5: ignore-safe watcher, project root detection,
//! and `.editorconfig` resolution.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use tempfile::{NamedTempFile, tempdir};

use ruvi_core::buffer::{Buffer, LineEnding};
use ruvi_core::coords::ByteIdx;
use ruvi_core::editor::WindowOptions;
use ruvi_core::project::{
    EditorCharset, EditorConfigOptions, IndentStyle, apply_editorconfig, detect_project_root,
    find_git_dir, resolve_editorconfig,
};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_core::watcher::{
    DEFAULT_DEBOUNCE, DEFAULT_SELF_SAVE_SUPPRESS, DebounceQueue, FileChangeDecision, FileWatcher,
    WatchCategory, WatchEvent, evaluate_external_change, normalize_watch_path,
};

fn wait_for_watch_events<F>(
    watcher: &mut FileWatcher,
    timeout: Duration,
    mut pred: F,
) -> Vec<WatchEvent>
where
    F: FnMut(&[WatchEvent]) -> bool,
{
    let start = Instant::now();
    let mut collected = Vec::new();
    while start.elapsed() < timeout {
        let mut batch = watcher.poll_events(Instant::now());
        collected.append(&mut batch);
        if pred(&collected) {
            return collected;
        }
        thread::sleep(Duration::from_millis(25));
    }
    collected
}

#[test]
fn debounce_queue_coalesces_deterministically_and_returns_none_when_idle() {
    assert_eq!(DEFAULT_DEBOUNCE, Duration::from_millis(250));

    let mut q = DebounceQueue::new(DEFAULT_DEBOUNCE);
    assert!(q.is_empty());
    assert_eq!(q.next_deadline(), None);

    let t0 = Instant::now();
    let p1 = PathBuf::from("/tmp/a.rs");
    let p2 = PathBuf::from("/tmp/b.rs");

    q.push(WatchCategory::BufferFile, p1.clone(), false, t0);
    assert_eq!(q.len(), 1);
    assert_eq!(q.next_deadline(), Some(t0 + DEFAULT_DEBOUNCE));

    // Coalesce p1 at t0 + 100ms -> deadline shifts to t0 + 350ms.
    q.push(
        WatchCategory::BufferFile,
        p1.clone(),
        false,
        t0 + Duration::from_millis(100),
    );
    q.push(
        WatchCategory::ThemeFile,
        p2.clone(),
        false,
        t0 + Duration::from_millis(50),
    );
    assert_eq!(q.len(), 2);
    assert_eq!(q.next_deadline(), Some(t0 + Duration::from_millis(300)));

    // Before p2 deadline (t0 + 299ms): nothing drains.
    assert_eq!(q.drain_ready(t0 + Duration::from_millis(299)), [] as [_; 0]);

    // At t0 + 300ms: only p2 drains; p1 remains pending until t0 + 350ms.
    let first = q.drain_ready(t0 + Duration::from_millis(300));
    assert_eq!(first, vec![WatchEvent::ThemeChanged(p2)]);
    assert_eq!(q.next_deadline(), Some(t0 + Duration::from_millis(350)));

    // At t0 + 350ms: p1 drains and queue returns to idle (next_deadline == None).
    let second = q.drain_ready(t0 + Duration::from_millis(350));
    assert_eq!(second, vec![WatchEvent::BufferFileChanged(p1)]);
    assert!(q.is_empty());
    assert_eq!(q.next_deadline(), None);
}

#[test]
fn debounce_queue_preserves_removed_flag_and_updates_on_recreate() {
    let mut q = DebounceQueue::new(Duration::from_millis(100));
    let t0 = Instant::now();
    let p = PathBuf::from("/tmp/deleted.txt");

    q.push(WatchCategory::BufferFile, p.clone(), true, t0);
    assert_eq!(
        q.drain_ready(t0 + Duration::from_millis(100)),
        vec![WatchEvent::BufferFileRemoved(p.clone())]
    );

    // Removed then recreated before debounce expires -> BufferFileChanged.
    q.push(WatchCategory::BufferFile, p.clone(), true, t0);
    q.push(
        WatchCategory::BufferFile,
        p.clone(),
        false,
        t0 + Duration::from_millis(20),
    );
    assert_eq!(
        q.drain_ready(t0 + Duration::from_millis(120)),
        vec![WatchEvent::BufferFileChanged(p)]
    );
}

#[test]
fn ignore_safe_watcher_ignores_target_and_sibling_unwatched_dirs() {
    let dir = tempdir().unwrap();
    let src_dir = dir.path().join("src");
    let target_dir = dir.path().join("target").join("debug");
    let node_modules = dir.path().join("node_modules").join("pkg");
    fs::create_dir_all(&src_dir).unwrap();
    fs::create_dir_all(&target_dir).unwrap();
    fs::create_dir_all(&node_modules).unwrap();

    let watched = src_dir.join("main.rs");
    let sibling_unwatched = src_dir.join("other.rs");
    fs::write(&watched, "fn main() {}\n").unwrap();
    fs::write(&sibling_unwatched, "pub fn other() {}\n").unwrap();

    let wake_count = Arc::new(AtomicUsize::new(0));
    let wake_cb = {
        let wake_count = Arc::clone(&wake_count);
        Arc::new(move || {
            wake_count.fetch_add(1, Ordering::SeqCst);
        })
    };

    let mut watcher = FileWatcher::new(Duration::from_millis(60), Some(wake_cb)).unwrap();
    watcher.watch_buffer_file(&watched).unwrap();
    assert_eq!(watcher.active_dir_watch_count(), 1);

    // Writes to target/, node_modules/, and an unwatched sibling file must emit zero events.
    fs::write(target_dir.join("artifact.bin"), b"12345").unwrap();
    fs::write(node_modules.join("index.js"), "module.exports = {};").unwrap();
    fs::write(&sibling_unwatched, "pub fn changed_other() {}\n").unwrap();

    thread::sleep(Duration::from_millis(200));
    let spurious = watcher.poll_events(Instant::now());
    assert!(
        spurious.is_empty(),
        "expected zero events for unwatched/ignored paths, got: {spurious:?}"
    );

    // Atomic NamedTempFile::persist on the watched file MUST emit BufferFileChanged.
    let tmp = NamedTempFile::new_in(&src_dir).unwrap();
    fs::write(tmp.path(), "fn main() { println!(\"hi\"); }\n").unwrap();
    tmp.persist(&watched).unwrap();

    let norm_watched = normalize_watch_path(&watched);
    let events = wait_for_watch_events(&mut watcher, Duration::from_secs(3), |evs| {
        evs.contains(&WatchEvent::BufferFileChanged(norm_watched.clone()))
    });
    assert!(
        events.contains(&WatchEvent::BufferFileChanged(norm_watched)),
        "expected BufferFileChanged for atomic persist, got: {events:?}"
    );
    assert!(wake_count.load(Ordering::SeqCst) > 0);
}

#[test]
fn watcher_refcounts_shared_parent_directory_and_detects_removal() {
    let dir = tempdir().unwrap();
    let file_a = dir.path().join("a.txt");
    let file_b = dir.path().join("b.txt");
    fs::write(&file_a, "a\n").unwrap();
    fs::write(&file_b, "b\n").unwrap();

    let mut watcher = FileWatcher::new(Duration::from_millis(50), None).unwrap();
    watcher.watch_buffer_file(&file_a).unwrap();
    watcher.watch_buffer_file(&file_b).unwrap();
    // Idempotent re-watch does not leak refcounts.
    watcher.watch_buffer_file(&file_a).unwrap();
    assert_eq!(watcher.active_dir_watch_count(), 1);

    // Unwatching file_a must keep parent directory watched for file_b!
    watcher.unwatch_buffer_file(&file_a).unwrap();
    assert_eq!(watcher.active_dir_watch_count(), 1);

    fs::write(&file_b, "b updated\n").unwrap();
    let norm_b = normalize_watch_path(&file_b);
    let events = wait_for_watch_events(&mut watcher, Duration::from_secs(3), |evs| {
        evs.contains(&WatchEvent::BufferFileChanged(norm_b.clone()))
    });
    assert!(events.contains(&WatchEvent::BufferFileChanged(norm_b.clone())));

    // Removing file_b emits BufferFileRemoved.
    fs::remove_file(&file_b).unwrap();
    let rm_events = wait_for_watch_events(&mut watcher, Duration::from_secs(3), |evs| {
        evs.contains(&WatchEvent::BufferFileRemoved(norm_b.clone()))
    });
    assert!(rm_events.contains(&WatchEvent::BufferFileRemoved(norm_b)));

    watcher.unwatch_buffer_file(&file_b).unwrap();
    assert_eq!(watcher.active_dir_watch_count(), 0);
}

#[test]
fn watcher_git_and_themes_dirs_filter_strictly_and_missing_dirs_noop() {
    let dir = tempdir().unwrap();
    let missing_git = dir.path().join("no_git");
    let missing_themes = dir.path().join("no_themes");

    let mut watcher = FileWatcher::new(Duration::from_millis(50), None).unwrap();
    // Missing directories return Ok(()) as clean no-ops.
    watcher.watch_git_dir(&missing_git).unwrap();
    watcher.watch_themes_dir(&missing_themes).unwrap();
    assert_eq!(watcher.active_dir_watch_count(), 0);

    let git_dir = dir.path().join(".git");
    let git_objects = git_dir.join("objects");
    let themes_dir = dir.path().join("themes");
    fs::create_dir_all(&git_objects).unwrap();
    fs::create_dir_all(&themes_dir).unwrap();
    fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();

    watcher.watch_git_dir(&git_dir).unwrap();
    watcher.watch_themes_dir(&themes_dir).unwrap();
    assert_eq!(watcher.active_dir_watch_count(), 2);

    // Noise inside git/objects and non-toml files in themes/ must be ignored.
    fs::write(git_objects.join("pack.tmp"), "noise").unwrap();
    fs::write(git_dir.join("index.lock"), "lock").unwrap();
    fs::write(themes_dir.join("README.md"), "# themes").unwrap();
    thread::sleep(Duration::from_millis(180));
    assert_eq!(watcher.poll_events(Instant::now()), [] as [_; 0]);

    // Writing HEAD and a .toml theme file must emit GitStateChanged and ThemeChanged.
    let head_path = git_dir.join("HEAD");
    let theme_path = themes_dir.join("catppuccin.toml");
    fs::write(&head_path, "ref: refs/heads/feat\n").unwrap();
    fs::write(&theme_path, "bg = \"#1e1e2e\"\n").unwrap();

    let norm_head = normalize_watch_path(&head_path);
    let norm_theme = normalize_watch_path(&theme_path);
    let events = wait_for_watch_events(&mut watcher, Duration::from_secs(3), |evs| {
        evs.contains(&WatchEvent::GitStateChanged(norm_head.clone()))
            && evs.contains(&WatchEvent::ThemeChanged(norm_theme.clone()))
    });
    assert!(events.contains(&WatchEvent::GitStateChanged(norm_head)));
    assert!(events.contains(&WatchEvent::ThemeChanged(norm_theme)));
}

#[test]
fn self_save_suppression_exceeds_debounce_and_filters_own_writes() {
    const {
        assert!(DEFAULT_SELF_SAVE_SUPPRESS.as_millis() > DEFAULT_DEBOUNCE.as_millis());
    }
    assert_eq!(DEFAULT_SELF_SAVE_SUPPRESS, Duration::from_millis(750));

    let dir = tempdir().unwrap();
    let file = dir.path().join("notes.md");
    fs::write(&file, "initial\n").unwrap();

    let mut watcher = FileWatcher::new(Duration::from_millis(50), None).unwrap();
    watcher.watch_buffer_file(&file).unwrap();

    let now = Instant::now();
    watcher.suppress_self_save_at(&file, now, DEFAULT_SELF_SAVE_SUPPRESS);
    assert!(watcher.is_suppressed(&file, now + Duration::from_millis(200)));
    assert!(watcher.is_suppressed(&file, now + Duration::from_millis(700)));
    assert!(!watcher.is_suppressed(&file, now + Duration::from_millis(750)));

    // Perform a real write while suppressed and poll after debounce (> 50ms) but < 750ms.
    fs::write(&file, "self saved\n").unwrap();
    thread::sleep(Duration::from_millis(180));
    let events = watcher.poll_events(Instant::now());
    assert!(
        events.is_empty(),
        "suppressed self-save leaked event: {events:?}"
    );
}

#[test]
fn evaluate_external_change_implements_autoread_and_dirty_policy() {
    let p = Path::new("src/lib.rs");

    assert_eq!(
        evaluate_external_change(p, false, true, true),
        FileChangeDecision::IgnoreSelfSave
    );
    assert_eq!(
        evaluate_external_change(p, true, true, true),
        FileChangeDecision::IgnoreSelfSave
    );
    assert_eq!(
        evaluate_external_change(p, false, true, false),
        FileChangeDecision::Reload
    );

    match evaluate_external_change(p, true, true, false) {
        FileChangeDecision::WarnDirty(msg) => {
            assert!(msg.starts_with("WARN:"));
            assert!(msg.contains("src/lib.rs"));
            assert!(msg.contains("unsaved changes"));
        }
        other => panic!("expected WarnDirty for dirty buffer, got {other:?}"),
    }

    match evaluate_external_change(p, false, false, false) {
        FileChangeDecision::WarnDirty(msg) => {
            assert!(msg.starts_with("WARN:"));
            assert!(msg.contains("src/lib.rs"));
        }
        other => panic!("expected WarnDirty when autoread=false, got {other:?}"),
    }
}

#[test]
fn detect_project_root_respects_priority_and_worktree_gitfile() {
    let dir = tempdir().unwrap();

    // 1. Fallback to starting directory when no markers exist.
    let plain_sub = dir.path().join("plain").join("nested");
    fs::create_dir_all(&plain_sub).unwrap();
    let plain_file = plain_sub.join("scratch.txt");
    assert_eq!(detect_project_root(&plain_sub), plain_sub);
    assert_eq!(detect_project_root(&plain_file), plain_sub);

    // 2. .editorconfig beats plain fallback.
    let ec_root = dir.path().join("ec_proj");
    let ec_sub = ec_root.join("a").join("b");
    fs::create_dir_all(&ec_sub).unwrap();
    fs::write(ec_root.join(".editorconfig"), "root = true\n").unwrap();
    assert_eq!(detect_project_root(&ec_sub.join("file.txt")), ec_root);

    // 3. Cargo.toml beats .editorconfig at a higher ancestor.
    let cargo_root = ec_root.join("rust_crate");
    let cargo_src = cargo_root.join("src");
    fs::create_dir_all(&cargo_src).unwrap();
    fs::write(
        cargo_root.join("Cargo.toml"),
        "[package]\nname = \"demo\"\n",
    )
    .unwrap();
    assert_eq!(detect_project_root(&cargo_src.join("lib.rs")), cargo_root);

    // 4. .git directory at workspace root beats nested Cargo.toml and .editorconfig.
    let git_ws = dir.path().join("workspace");
    let nested_crate = git_ws.join("crates").join("inner");
    let nested_src = nested_crate.join("src");
    fs::create_dir_all(git_ws.join(".git")).unwrap();
    fs::create_dir_all(&nested_src).unwrap();
    fs::write(
        nested_crate.join("Cargo.toml"),
        "[package]\nname = \"inner\"\n",
    )
    .unwrap();
    fs::write(nested_crate.join(".editorconfig"), "root = true\n").unwrap();
    assert_eq!(detect_project_root(&nested_src.join("mod.rs")), git_ws);
    assert_eq!(find_git_dir(&git_ws), Some(git_ws.join(".git")));

    // 5. .git worktree gitfile resolves relative gitdir target.
    let wt_repo = dir.path().join("worktree_repo");
    let wt_src = wt_repo.join("src");
    let actual_gitdir = dir.path().join("bare.git").join("worktrees").join("wt1");
    fs::create_dir_all(&wt_src).unwrap();
    fs::create_dir_all(&actual_gitdir).unwrap();
    fs::write(wt_repo.join(".git"), "gitdir: ../bare.git/worktrees/wt1\n").unwrap();
    assert_eq!(detect_project_root(&wt_src.join("main.rs")), wt_repo);
    assert_eq!(find_git_dir(&wt_repo), Some(actual_gitdir));
}

#[test]
fn editorconfig_resolution_inheritance_root_true_tab_and_apply() {
    let dir = tempdir().unwrap();
    let outer = dir.path().join("outer");
    let repo = outer.join("repo");
    let sub = repo.join("sub");
    fs::create_dir_all(&sub).unwrap();

    // Outer config should be blocked by `root = true` in `repo/.editorconfig`.
    fs::write(
        outer.join(".editorconfig"),
        "[*]\nindent_style = tab\nindent_size = 8\n",
    )
    .unwrap();

    fs::write(
        repo.join(".editorconfig"),
        "root = true\n\
         \n\
         [*]\n\
         charset = utf-8\n\
         end_of_line = lf\n\
         trim_trailing_whitespace = true\n\
         insert_final_newline = true\n\
         indent_style = space\n\
         indent_size = 4\n\
         \n\
         [*.rs]\n\
         indent_size = 2\n\
         \n\
         [Makefile]\n\
         indent_style = tab\n\
         indent_size = tab\n\
         tab_width = 4\n",
    )
    .unwrap();

    // Subdirectory overrides end_of_line and charset for *.txt, and unsets trim_trailing_whitespace.
    fs::write(
        sub.join(".editorconfig"),
        "[*.txt]\n\
         end_of_line = crlf\n\
         charset = utf-8-bom\n\
         trim_trailing_whitespace = unset\n",
    )
    .unwrap();

    // 1. Inherited + overridden *.rs file.
    let rs_opts = resolve_editorconfig(&sub.join("main.rs")).unwrap();
    assert_eq!(
        rs_opts,
        EditorConfigOptions {
            indent_style: Some(IndentStyle::Spaces),
            indent_size: Some(2),
            tab_width: Some(2),
            end_of_line: Some(LineEnding::Lf),
            charset: Some(EditorCharset::Utf8),
            trim_trailing_whitespace: Some(true),
            insert_final_newline: Some(true),
        }
    );

    let mut win_opts = WindowOptions::default();
    let mut clean_buf = Buffer::from_text("fn main() {}\n");
    apply_editorconfig(&rs_opts, &mut win_opts, &mut clean_buf);
    assert_eq!(win_opts.tabstop, 2);
    assert!(clean_buf.options().expandtab);
    assert_eq!(clean_buf.options().shiftwidth, 2);
    assert_eq!(clean_buf.options().tab_width, Some(2));
    assert!(clean_buf.options().trim_trailing_whitespace);
    assert!(clean_buf.options().insert_final_newline);
    assert_eq!(clean_buf.line_ending(), LineEnding::Lf);
    assert!(!clean_buf.has_bom());

    // 2. Makefile with `indent_style = tab`, `indent_size = tab`, `tab_width = 4`.
    let mk_opts = resolve_editorconfig(&repo.join("Makefile")).unwrap();
    assert_eq!(mk_opts.indent_style, Some(IndentStyle::Tabs));
    assert_eq!(mk_opts.indent_size, Some(4));
    assert_eq!(mk_opts.tab_width, Some(4));
    apply_editorconfig(&mk_opts, &mut win_opts, &mut clean_buf);
    assert!(!clean_buf.options().expandtab);
    assert_eq!(clean_buf.options().shiftwidth, 4);
    assert_eq!(win_opts.tabstop, 4);

    // 3. Subdirectory *.txt applies CRLF + UTF-8 BOM on clean buffer, and `unset` clears trim.
    let txt_opts = resolve_editorconfig(&sub.join("notes.txt")).unwrap();
    assert_eq!(txt_opts.end_of_line, Some(LineEnding::CrLf));
    assert_eq!(txt_opts.charset, Some(EditorCharset::Utf8Bom));
    assert_eq!(txt_opts.trim_trailing_whitespace, None);

    let mut txt_clean = Buffer::from_text("hello\n");
    apply_editorconfig(&txt_opts, &mut win_opts, &mut txt_clean);
    assert_eq!(txt_clean.line_ending(), LineEnding::CrLf);
    assert!(txt_clean.has_bom());

    // 4. Dirty buffer preserves existing line_ending and has_bom while still updating BufferOptions.
    let mut dirty_buf = Buffer::from_text("hello\n");
    let tx = Transaction::new(
        ChangeSet::single(
            Edit::new(ByteIdx(5), ByteIdx(5), " world"),
            dirty_buf.rope(),
        )
        .unwrap(),
        None,
        None,
        None,
        TxOrigin::User,
    );
    dirty_buf.commit(tx).unwrap();
    assert!(dirty_buf.is_dirty());
    apply_editorconfig(&txt_opts, &mut win_opts, &mut dirty_buf);
    assert_eq!(dirty_buf.line_ending(), LineEnding::Lf);
    assert!(!dirty_buf.has_bom());
    assert_eq!(dirty_buf.options().shiftwidth, 4);
}

#[test]
fn editorconfig_clamps_oversized_widths_and_handles_tab_without_tab_width() {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join(".editorconfig"),
        "root = true\n\
         \n\
         [*.big]\n\
         indent_size = 200\n\
         tab_width = 128\n\
         \n\
         [*.tabonly]\n\
         indent_style = tab\n\
         indent_size = tab\n",
    )
    .unwrap();

    let big = resolve_editorconfig(&dir.path().join("sample.big")).unwrap();
    assert_eq!(big.indent_size, Some(64));
    assert_eq!(big.tab_width, Some(64));

    let tabonly = resolve_editorconfig(&dir.path().join("sample.tabonly")).unwrap();
    assert_eq!(tabonly.indent_style, Some(IndentStyle::Tabs));
    assert_eq!(tabonly.indent_size, None);
    assert_eq!(tabonly.tab_width, None);

    let mut win_opts = WindowOptions::default(); // tabstop = 8
    let mut buf = Buffer::new();
    apply_editorconfig(&tabonly, &mut win_opts, &mut buf);
    assert!(!buf.options().expandtab);
    assert_eq!(win_opts.tabstop, 8);
    assert_eq!(buf.options().shiftwidth, 8);
}

#[test]
fn normalize_watch_path_handles_relative_and_nonexistent_tail() {
    let norm = normalize_watch_path(Path::new("crates/ruvi-core/src/../src/nonexistent_tail.rs"));
    assert!(norm.is_absolute());
    assert!(norm.ends_with(Path::new("crates/ruvi-core/src/nonexistent_tail.rs")));
}
