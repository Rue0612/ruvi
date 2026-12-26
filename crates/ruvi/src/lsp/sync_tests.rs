use ruvi_core::coords::ByteIdx;
use ruvi_core::editor::{EditorState, MemoryClipboard};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_protocols::lsp::sync::{DocUpdate, SyncCommand};

use super::*;
use crate::lsp::trust::{NOT_NOW_CHOICE, TRUST_CHOICE, TrustAnswer, TrustPrompts};

fn editor() -> EditorState {
    EditorState::with_options(
        ruvi_core::editor::WindowOptions::default(),
        Box::new(MemoryClipboard::new()),
    )
}

fn type_text(editor: &mut EditorState, id: BufferId, at: usize, text: &str) {
    let buf = editor.buffer_mut(id).unwrap();
    let changes =
        ChangeSet::from_edits(vec![Edit::new(ByteIdx(at), ByteIdx(at), text)], buf.rope()).unwrap();
    buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();
}

#[test]
fn open_change_save_and_close_follow_the_buffers() {
    let mut ed = editor();
    let mut tracker = DocTracker::default();
    let path = PathBuf::from("/work/a.rs");
    let id = ed.open_text("fn a() {}\n", Some(path.clone()));

    let cmds = tracker.poll(&ed);
    assert!(
        matches!(&cmds[..], [SyncCommand::Open { path: p, language, .. }] if *p == path && language == "rust"),
        "{cmds:?}"
    );
    assert!(tracker.poll(&ed).is_empty(), "nothing changed");

    type_text(&mut ed, id, 0, "// hi\n");
    type_text(&mut ed, id, 0, "// ho\n");
    let cmds = tracker.poll(&ed);
    assert!(
        matches!(&cmds[..], [SyncCommand::Change { update: DocUpdate::Incremental(c), .. }] if c.len() == 2),
        "two edits in one burst become one didChange: {cmds:?}"
    );

    let cmds = tracker.saved(&ed, id);
    assert!(matches!(&cmds[..], [SyncCommand::Save { .. }]), "{cmds:?}");

    ed.buffer_mut(id)
        .unwrap()
        .set_path(Some(PathBuf::from("/work/b.rs")));
    let cmds = tracker.poll(&ed);
    assert!(
        matches!(&cmds[..], [SyncCommand::Close { path: old }, SyncCommand::Open { path: new, .. }]
            if old == &path && new == &PathBuf::from("/work/b.rs")),
        "{cmds:?}"
    );

    ed.buffer_mut(id).unwrap().set_path(None);
    assert!(matches!(
        &tracker.poll(&ed)[..],
        [SyncCommand::Close { .. }]
    ));
}

#[test]
fn each_root_is_asked_once_and_only_trust_trusts() {
    let mut prompts = TrustPrompts::default();
    assert!(
        prompts.answer(TRUST_CHOICE).is_none(),
        "no prompt to answer"
    );
    prompts.push("taplo".into(), PathBuf::from("/work"));
    prompts.push("lua_ls".into(), PathBuf::from("/work"));
    prompts.push("taplo".into(), PathBuf::from("/other"));
    assert_eq!(prompts.queue.len(), 2, "same root is asked once");
    let dialog = prompts.current().unwrap().dialog();
    assert!(dialog.body[0].contains("taplo"), "{:?}", dialog.body);
    assert!(dialog.body[0].contains("/work"), "{:?}", dialog.body);
    assert_eq!(dialog.choices[TRUST_CHOICE].label, "Trust");
    assert_eq!(dialog.choices[TRUST_CHOICE].shortcut, Some('y'));
    assert_eq!(dialog.choices[NOT_NOW_CHOICE].shortcut, Some('n'));
    assert_eq!(dialog.cancel, NOT_NOW_CHOICE, "Esc means not now");

    assert_eq!(
        prompts.answer(TRUST_CHOICE),
        Some(TrustAnswer::Yes(PathBuf::from("/work")))
    );
    assert_eq!(
        prompts.answer(NOT_NOW_CHOICE),
        Some(TrustAnswer::No(PathBuf::from("/other")))
    );
    prompts.push("taplo".into(), PathBuf::from("/work"));
    assert!(
        prompts.current().is_none(),
        "a declined root is not asked again"
    );
}

#[test]
fn forgetting_everything_announces_all_files_again() {
    let mut ed = editor();
    ed.open_text("fn a() {}\n", Some(PathBuf::from("/w/a.rs")));
    let mut tracker = DocTracker::default();
    assert_eq!(tracker.poll(&ed).len(), 1);
    assert!(tracker.poll(&ed).is_empty());
    tracker.forget_all();
    assert!(matches!(
        tracker.poll(&ed).as_slice(),
        [SyncCommand::Open { .. }]
    ));
}

#[test]
fn forgetting_a_root_announces_its_files_again() {
    let mut ed = editor();
    let mut tracker = DocTracker::default();
    ed.open_text("a", Some(PathBuf::from("/work/a.lua")));
    ed.open_text("b", Some(PathBuf::from("/other/b.lua")));
    assert_eq!(tracker.poll(&ed).len(), 2);
    tracker.forget_under(Path::new("/work"));
    let cmds = tracker.poll(&ed);
    assert!(
        matches!(&cmds[..], [SyncCommand::Open { path, .. }] if path == &PathBuf::from("/work/a.lua")),
        "{cmds:?}"
    );
}

#[test]
fn files_opened_by_a_relative_path_start_after_the_answer_too() {
    let mut ed = editor();
    let mut tracker = DocTracker::default();
    ed.open_text("a", Some(PathBuf::from("src/a.lua")));
    assert_eq!(tracker.poll(&ed).len(), 1);
    tracker.forget_under(&std::env::current_dir().unwrap());
    assert_eq!(tracker.poll(&ed).len(), 1, "announced again");
}

#[test]
fn a_long_burst_falls_back_to_the_full_text() {
    let mut ed = editor();
    let mut tracker = DocTracker::default();
    let id = ed.open_text("x\n", Some(PathBuf::from("/work/a.lua")));
    tracker.poll(&ed);
    for _ in 0..70 {
        type_text(&mut ed, id, 0, "y");
    }
    let cmds = tracker.poll(&ed);
    assert!(
        matches!(&cmds[..], [SyncCommand::Change { update: DocUpdate::Full(t), .. }] if t.len_chars() == 72),
        "{cmds:?}"
    );
}

#[test]
fn files_without_a_filetype_are_not_synced() {
    let mut ed = editor();
    let mut tracker = DocTracker::default();
    ed.open_text("data", Some(PathBuf::from("/work/LICENSE")));
    ed.open_text("scratch", None);
    assert!(tracker.poll(&ed).is_empty());
}

#[test]
fn declined_trust_can_be_trusted_later_in_session_and_persists() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs(
        tmp.path().join("config"),
        tmp.path().join("data"),
        tmp.path().join("state"),
    );
    let project = tmp.path().join("project");
    std::fs::create_dir_all(&project).unwrap();
    let file = project.join("main.rs");
    std::fs::write(&file, "fn main() {}\n").unwrap();

    let mut ed = editor();
    ed.open_text("fn main() {}\n", Some(file));

    let trusted = Arc::new(RwLock::new(TrustedRoots::default()));
    let gate = Arc::new(ServerGate {
        roots: Arc::clone(&trusted),
        plugin_data: paths.plugin_data_root(),
    });
    let shared_gate = Arc::clone(&gate);
    let handle = SyncHandle::spawn(Box::new(move || {
        (Vec::new(), shared_gate as Arc<dyn WorkspaceTrust>)
    }))
    .unwrap();
    let mut sync = LspSync::for_tests(handle);
    sync.trusted = trusted;
    sync.gate = gate;
    sync.trusted_file = paths.trusted_roots_file();
    sync.paths = paths.clone();

    // Initial sync records the file; simulate an untrusted prompt that the user declines.
    sync.sync(&mut ed, false);
    assert_eq!(sync.tracker.docs.len(), 1);
    sync.prompts.push("rust_analyzer".into(), project.clone());
    assert!(sync.take_prompt().is_some());
    let declined = sync.answer_trust(NOT_NOW_CHOICE).unwrap();
    assert!(declined.contains(":Trust"), "{declined}");
    assert!(!sync.gate.is_trusted(&project));

    // Running bare `:Trust` opens a confirmation dialog showing the exact path;
    // it does not trust until the user explicitly chooses Trust.
    let TrustOutcome::Confirm(dialog) = sync.trust_path(&ed, None) else {
        panic!("bare :Trust must ask before trusting");
    };
    assert!(
        dialog.body[0].contains(&project.display().to_string()),
        "{:?}",
        dialog.body
    );
    assert_eq!(dialog.selected, NOT_NOW_CHOICE);
    assert!(
        !sync.gate.is_trusted(&project),
        "must not trust before confirmation"
    );

    // Declining leaves trust off and names the folder path.
    let declined_again = sync.answer_trust(NOT_NOW_CHOICE).unwrap();
    assert!(
        declined_again.contains(&project.display().to_string()),
        "{declined_again}"
    );
    assert!(!sync.gate.is_trusted(&project));

    // Confirming persists the root and forgets tracked docs under it so the next sync re-opens.
    assert!(matches!(
        sync.trust_path(&ed, None),
        TrustOutcome::Confirm(_)
    ));
    let msg = sync.answer_trust(TRUST_CHOICE).unwrap();
    assert!(msg.contains("Trusted"), "{msg}");
    assert!(sync.gate.is_trusted(&project));
    assert!(
        sync.tracker.docs.is_empty(),
        "buffer under trusted root must be forgotten so next sync attaches servers"
    );
    let persisted = TrustedRoots::load_from_path(&paths.trusted_roots_file()).unwrap();
    assert!(persisted.is_trusted(&project));
    sync.shutdown();
}

#[test]
fn trust_refuses_plugin_data_directories_as_off_limits() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs(
        tmp.path().join("config"),
        tmp.path().join("data"),
        tmp.path().join("state"),
    );
    let worktree = paths.plugin_data_root().join("ruvi-harness/worktree");
    std::fs::create_dir_all(&worktree).unwrap();
    let file = worktree.join("lib.rs");
    std::fs::write(&file, "pub fn x() {}\n").unwrap();

    let mut ed = editor();
    ed.open_text("pub fn x() {}\n", Some(file));

    let trusted = Arc::new(RwLock::new(TrustedRoots::default()));
    let gate = Arc::new(ServerGate {
        roots: Arc::clone(&trusted),
        plugin_data: paths.plugin_data_root(),
    });
    let shared_gate = Arc::clone(&gate);
    let handle = SyncHandle::spawn(Box::new(move || {
        (Vec::new(), shared_gate as Arc<dyn WorkspaceTrust>)
    }))
    .unwrap();
    let mut sync = LspSync::for_tests(handle);
    sync.trusted = trusted;
    sync.gate = gate;
    sync.trusted_file = paths.trusted_roots_file();
    sync.paths = paths.clone();

    let TrustOutcome::Message(msg) = sync.trust_path(&ed, None) else {
        panic!("off-limits folder must be refused without prompting");
    };
    assert_eq!(msg, OFF_LIMITS_MESSAGE);
    assert!(!sync.gate.is_trusted(&worktree));
    assert!(!paths.trusted_roots_file().exists());

    let TrustOutcome::Message(explicit) = sync.trust_path(&ed, Some(&worktree.to_string_lossy()))
    else {
        panic!("explicit off-limits folder must be refused");
    };
    assert_eq!(explicit, OFF_LIMITS_MESSAGE);
    assert!(!paths.trusted_roots_file().exists());
    sync.shutdown();
}

#[test]
fn trust_refuses_a_folder_that_does_not_exist() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = tmp.path().join("tpyo");
    let handle =
        SyncHandle::spawn(Box::new(|| (Vec::new(), Arc::new(|_: &Path| true) as _))).unwrap();
    let mut sync = LspSync::for_tests(handle);
    sync.trusted_file = tmp.path().join("trusted_roots.toml");
    sync.gate = Arc::new(ServerGate {
        roots: Arc::clone(&sync.trusted),
        plugin_data: tmp.path().join("plugin-data"),
    });

    let TrustOutcome::Message(message) =
        sync.trust_path(&editor(), Some(&missing.to_string_lossy()))
    else {
        panic!("missing folder must return an error message");
    };
    assert_eq!(message, format!("No such folder: {}", missing.display()));
    assert!(!sync.trusted_file.exists());
    std::fs::create_dir(&missing).unwrap();
    assert!(
        !sync.gate.is_trusted(&missing),
        "it was trusted before it existed"
    );
    sync.shutdown();
}

#[test]
fn bare_trust_from_scratch_buffer_asks_with_single_untrusted_root_not_cwd() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs(
        tmp.path().join("config"),
        tmp.path().join("data"),
        tmp.path().join("state"),
    );
    let project = tmp.path().join("untrusted-proj");
    std::fs::create_dir_all(&project).unwrap();
    let cwd = std::env::current_dir().unwrap();

    // Active buffer has no file path (like the `:LspInfo` scratch split).
    let mut ed = editor();
    ed.open_text("# Language Servers\n", None);
    assert!(ed.active_buffer().path().is_none());

    let trusted = Arc::new(RwLock::new(TrustedRoots::default()));
    let gate = Arc::new(ServerGate {
        roots: Arc::clone(&trusted),
        plugin_data: paths.plugin_data_root(),
    });
    let shared_gate = Arc::clone(&gate);
    let handle = SyncHandle::spawn(Box::new(move || {
        (Vec::new(), shared_gate as Arc<dyn WorkspaceTrust>)
    }))
    .unwrap();
    let mut sync = LspSync::for_tests(handle);
    sync.trusted = trusted;
    sync.gate = gate;
    sync.trusted_file = paths.trusted_roots_file();
    sync.paths = paths;

    sync.prompts.push("rust_analyzer".into(), project.clone());
    sync.prompts.push("taplo".into(), project.clone());

    let TrustOutcome::Confirm(dialog) = sync.trust_path(&ed, None) else {
        panic!("bare :Trust must show the path in a confirmation dialog");
    };
    assert!(
        dialog.body[0].contains(&project.display().to_string()),
        "{:?}",
        dialog.body
    );
    assert_eq!(dialog.selected, NOT_NOW_CHOICE);
    assert!(
        !sync.gate.is_trusted(&project),
        "must not trust before confirmation"
    );

    let msg = sync.answer_trust(TRUST_CHOICE).unwrap();
    assert!(msg.contains("Trusted"), "{msg}");
    assert!(msg.contains(&project.display().to_string()), "{msg}");
    assert!(sync.gate.is_trusted(&project));
    assert!(
        !sync.gate.is_trusted(&cwd),
        "must not trust unrelated current working directory"
    );
    sync.shutdown();
}

#[test]
fn bare_trust_from_scratch_buffer_refuses_multiple_untrusted_roots() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs(
        tmp.path().join("config"),
        tmp.path().join("data"),
        tmp.path().join("state"),
    );
    let root_a = tmp.path().join("proj-a");
    let root_b = tmp.path().join("proj-b");
    std::fs::create_dir_all(&root_a).unwrap();
    std::fs::create_dir_all(&root_b).unwrap();
    let cwd = std::env::current_dir().unwrap();

    let mut ed = editor();
    ed.open_text("# Language Servers\n", None);

    let trusted = Arc::new(RwLock::new(TrustedRoots::default()));
    let gate = Arc::new(ServerGate {
        roots: Arc::clone(&trusted),
        plugin_data: paths.plugin_data_root(),
    });
    let shared_gate = Arc::clone(&gate);
    let handle = SyncHandle::spawn(Box::new(move || {
        (Vec::new(), shared_gate as Arc<dyn WorkspaceTrust>)
    }))
    .unwrap();
    let mut sync = LspSync::for_tests(handle);
    sync.trusted = trusted;
    sync.gate = gate;
    sync.trusted_file = paths.trusted_roots_file();
    sync.paths = paths;

    sync.prompts.push("rust_analyzer".into(), root_a.clone());
    sync.prompts.push("gopls".into(), root_b.clone());

    let TrustOutcome::Message(msg) = sync.trust_path(&ed, None) else {
        panic!("multiple untrusted roots must return an error message");
    };
    assert!(msg.contains(":Trust <path>"), "{msg}");
    assert!(!sync.gate.is_trusted(&root_a));
    assert!(!sync.gate.is_trusted(&root_b));
    assert!(!sync.gate.is_trusted(&cwd));

    // Explicit `:Trust <path>` trusts the named folder directly without prompting.
    let TrustOutcome::Message(explicit) = sync.trust_path(&ed, Some(&root_a.to_string_lossy()))
    else {
        panic!("explicit :Trust <path> should trust directly");
    };
    assert!(explicit.contains("Trusted"), "{explicit}");
    assert!(sync.gate.is_trusted(&root_a));
    assert!(!sync.gate.is_trusted(&root_b));

    // Bare `:Trust` on an already-trusted folder reports it without opening a dialog.
    let mut ed_a = editor();
    ed_a.open_text("fn a() {}\n", Some(root_a.join("a.rs")));
    let TrustOutcome::Message(already) = sync.trust_path(&ed_a, None) else {
        panic!("already-trusted root must not open a confirmation dialog");
    };
    assert!(already.contains("Already trusted"), "{already}");
    sync.shutdown();
}
