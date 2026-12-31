use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use ruvi_core::coords::ByteIdx;
use ruvi_core::editor::{EditorState, MemoryClipboard};
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_modal::{Action, InsertPos, KeyCode, KeyModifiers, KeyPress, ModalEngine, Mode};
use ruvi_protocols::lsp::ServerCommand;
use ruvi_protocols::lsp::manager::ServerDefinition;
use ruvi_protocols::lsp::sync::{Setup, SyncHandle, Waker};
use ruvi_tui::ui::CellGrid;

use super::*;
use crate::app::services::lsp_tick;
use crate::config::RuviConfig;
use crate::lsp::format::FORMAT_TIMEOUT_MESSAGE;
use crate::lsp::sync::LspSync;
use crate::plugin::PluginHost;

const FAKE_FORMAT_SERVER: &str = r#"
import json, sys, time
delay_ms = int(sys.argv[1])
def read():
    n = 0
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        if line in (b"\r\n", b"\n"):
            break
        if line.lower().startswith(b"content-length:"):
            n = int(line.split(b":")[1])
    return json.loads(sys.stdin.buffer.read(n))
def send(m):
    b = json.dumps(m).encode()
    sys.stdout.buffer.write(b"Content-Length: %d\r\n\r\n" % len(b) + b)
    sys.stdout.buffer.flush()
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    if m.get("method") == "initialize":
        caps = {
            "positionEncoding": "utf-8",
            "textDocumentSync": {"openClose": True, "change": 2},
            "documentFormattingProvider": True,
        }
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": caps}})
    elif m.get("method") == "textDocument/formatting":
        time.sleep(delay_ms / 1000.0)
        send({"jsonrpc": "2.0", "id": m["id"], "result": [{
            "range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 12}},
            "newText": "fn main() {}"}]})
    elif m.get("method") == "shutdown":
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

pub(super) const UNFORMATTED: &str = "fn  main(){}\n";
pub(super) const FORMATTED: &str = "fn main() {}\n";

fn find_python() -> Option<PathBuf> {
    ["/usr/bin/python3", "/usr/local/bin/python3", "/bin/python3"]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.exists())
}

pub(super) fn spawn_fake_lsp(dir: &Path, delay_ms: u64) -> Option<(LspSync, mpsc::Receiver<()>)> {
    let python = find_python()?;
    let script = dir.join("fake_fmt_server.py");
    std::fs::write(&script, FAKE_FORMAT_SERVER).unwrap();
    let setup: Setup = Box::new(move || {
        let definition = ServerDefinition {
            name: "fake-fmt".into(),
            command: ServerCommand {
                program: python,
                args: vec![
                    "-I".into(),
                    script.display().to_string(),
                    delay_ms.to_string(),
                ],
            },
            languages: vec!["rust".into()],
            root_markers: vec![],
            initialization_options: None,
            settings: None,
        };
        (vec![definition], Arc::new(|_: &Path| true))
    });
    let (wake_tx, wake_rx) = mpsc::sync_channel::<()>(32);
    let wake: Waker = Arc::new(move || {
        let _ = wake_tx.try_send(());
    });
    let handle = SyncHandle::spawn_with_waker(setup, wake).unwrap();
    let mut sync = LspSync::for_tests(handle);
    // Only the files of a trusted folder are formatted.
    sync.trust(dir);
    Some((sync, wake_rx))
}

pub(super) fn setup_editor_with_file(dir: &Path, name: &str, text: &str) -> (EditorState, PathBuf) {
    let path = dir.join(name);
    std::fs::write(&path, text).unwrap();
    let mut editor = EditorState::with_options(
        ruvi_core::editor::WindowOptions::default(),
        Box::new(MemoryClipboard::new()),
    );
    editor.open_file(&path).unwrap();
    (editor, path)
}

pub(super) fn type_ex_command(modal: &mut ModalEngine, editor: &mut EditorState, cmd: &str) {
    let _ = modal.execute_action(Action::EnterCommand, editor);
    for ch in cmd.chars() {
        let _ = modal.execute_action(Action::CommandInput(ch), editor);
    }
    assert_eq!(modal.mode(), Mode::Command);
}

#[test]
fn format_on_save_is_non_blocking_and_completes_on_refactor_notice() {
    let dir = tempfile::tempdir().unwrap();
    let Some((lsp, wake_rx)) = spawn_fake_lsp(dir.path(), 100) else {
        return;
    };
    let (mut editor, path) = setup_editor_with_file(dir.path(), "a.rs", UNFORMATTED);
    // Open several extra buffers to confirm sync is not polled in a loop.
    for i in 0..4 {
        let extra = dir.path().join(format!("extra_{i}.rs"));
        std::fs::write(&extra, "fn helper() {}\n").unwrap();
        editor.open_text("fn helper() {}\n", Some(extra));
    }
    let first = editor.buffer_ids().next().unwrap();
    editor.go_to_buffer(first);

    let mut modal = ModalEngine::new();
    let mut config = RuviConfig::default();
    config.format.timeout_ms = 2_000;
    let mut grid = CellGrid::new(80, 24);
    let mut services = RuntimeServices::bare(PluginHost::new());
    services.lsp = Some(lsp);

    // Attach document to the fake server.
    lsp_tick(&mut editor, &mut modal, &config, &mut services);
    type_ex_command(&mut modal, &mut editor, "w");

    let start = Instant::now();
    let remaining = try_defer(
        Action::SubmitCommand,
        &mut editor,
        &mut modal,
        &config,
        &mut services,
    );
    let elapsed = start.elapsed();

    assert_eq!(remaining, Deferral::Parked, "write should be deferred");
    assert!(
        elapsed < Duration::from_millis(50),
        "starting format-on-save blocked for {elapsed:?}"
    );
    assert_eq!(modal.mode(), Mode::Normal, "Command mode exits immediately");
    assert_eq!(modal.command_history(), &["w".to_owned()]);
    assert!(services.pending_save.is_some());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        UNFORMATTED,
        "file must not be written before formatter finishes"
    );

    // Wait for the background server to wake the loop via SyncNotice::Refactor.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut needs_redraw = false;
    while services.pending_save.is_some() {
        assert!(Instant::now() < deadline, "formatter did not reply in time");
        let _ = wake_rx.recv_timeout(Duration::from_millis(200));
        lsp_tick(&mut editor, &mut modal, &config, &mut services);
        let code = tick(
            &mut editor,
            &mut modal,
            &config,
            &mut grid,
            None,
            &mut services,
            &mut needs_redraw,
        )
        .unwrap();
        assert_eq!(code, None);
    }

    assert!(needs_redraw);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), FORMATTED);
    assert!(!editor.active_buffer().is_dirty());
    assert!(
        modal
            .status_message()
            .is_some_and(|m| m.ends_with("written")),
        "expected written status, got {:?}",
        modal.status_message()
    );
    services.lsp.take().unwrap().shutdown();
}

#[test]
fn format_on_save_timeout_cancels_refactor_and_writes_as_is() {
    let dir = tempfile::tempdir().unwrap();
    let Some((lsp, _wake_rx)) = spawn_fake_lsp(dir.path(), 5_000) else {
        return;
    };
    let (mut editor, path) = setup_editor_with_file(dir.path(), "slow.rs", UNFORMATTED);
    let mut modal = ModalEngine::new();
    let mut config = RuviConfig::default();
    config.format.timeout_ms = 50;
    let mut grid = CellGrid::new(80, 24);
    let mut services = RuntimeServices::bare(PluginHost::new());
    services.lsp = Some(lsp);

    lsp_tick(&mut editor, &mut modal, &config, &mut services);

    let start = Instant::now();
    let remaining = try_defer(
        Action::Write(None),
        &mut editor,
        &mut modal,
        &config,
        &mut services,
    );
    assert_eq!(remaining, Deferral::Parked);
    assert!(start.elapsed() < Duration::from_millis(30));

    let refactor_id = services.pending_save.as_ref().unwrap().refactor_id;
    assert!(
        services
            .lsp
            .as_ref()
            .unwrap()
            .is_refactor_pending(refactor_id)
    );

    let sleep_for = wait(&services, Instant::now()).unwrap();
    // Late on purpose: the server's own limit must not be the one that tells.
    std::thread::sleep(sleep_for + Duration::from_millis(150));

    let mut needs_redraw = false;
    lsp_tick(&mut editor, &mut modal, &config, &mut services);
    let code = tick(
        &mut editor,
        &mut modal,
        &config,
        &mut grid,
        None,
        &mut services,
        &mut needs_redraw,
    )
    .unwrap();

    assert_eq!(code, None);
    assert!(needs_redraw);
    assert!(services.pending_save.is_none());
    assert!(
        !services
            .lsp
            .as_ref()
            .unwrap()
            .is_refactor_pending(refactor_id),
        "timed-out refactor must be cancelled"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), UNFORMATTED);
    let messages: Vec<_> = modal.message_history().collect();
    assert!(
        messages.contains(&FORMAT_TIMEOUT_MESSAGE),
        "timeout message missing from :messages: {messages:?}"
    );
    services.lsp.take().unwrap().shutdown();
}

#[test]
fn format_on_save_wq_propagates_exit_code_after_completion() {
    let dir = tempfile::tempdir().unwrap();
    let Some((lsp, wake_rx)) = spawn_fake_lsp(dir.path(), 50) else {
        return;
    };
    let (mut editor, path) = setup_editor_with_file(dir.path(), "quit.rs", UNFORMATTED);
    let mut modal = ModalEngine::new();
    let mut config = RuviConfig::default();
    config.format.timeout_ms = 2_000;
    let mut grid = CellGrid::new(80, 24);
    let mut services = RuntimeServices::bare(PluginHost::new());
    services.lsp = Some(lsp);

    lsp_tick(&mut editor, &mut modal, &config, &mut services);
    type_ex_command(&mut modal, &mut editor, "wq");
    assert_eq!(
        try_defer(
            Action::SubmitCommand,
            &mut editor,
            &mut modal,
            &config,
            &mut services,
        ),
        Deferral::Parked
    );

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut needs_redraw = false;
    let mut exit_code = None;
    while services.pending_save.is_some() {
        assert!(Instant::now() < deadline, "formatter did not reply in time");
        let _ = wake_rx.recv_timeout(Duration::from_millis(200));
        lsp_tick(&mut editor, &mut modal, &config, &mut services);
        exit_code = tick(
            &mut editor,
            &mut modal,
            &config,
            &mut grid,
            None,
            &mut services,
            &mut needs_redraw,
        )
        .unwrap();
    }

    assert_eq!(exit_code, Some(0));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), FORMATTED);
}

#[test]
fn user_edit_while_formatting_preserves_latest_text() {
    let dir = tempfile::tempdir().unwrap();
    let Some((lsp, wake_rx)) = spawn_fake_lsp(dir.path(), 100) else {
        return;
    };
    let (mut editor, path) = setup_editor_with_file(dir.path(), "edit.rs", UNFORMATTED);
    let mut modal = ModalEngine::new();
    let mut config = RuviConfig::default();
    config.format.timeout_ms = 2_000;
    let mut grid = CellGrid::new(80, 24);
    let mut services = RuntimeServices::bare(PluginHost::new());
    services.lsp = Some(lsp);

    lsp_tick(&mut editor, &mut modal, &config, &mut services);
    assert_eq!(
        try_defer(
            Action::Write(None),
            &mut editor,
            &mut modal,
            &config,
            &mut services,
        ),
        Deferral::Parked
    );

    // Edit buffer before the formatter responds.
    let active = editor.active_buffer_id();
    let buf = editor.buffer_mut(active).unwrap();
    let changes = ChangeSet::from_edits(
        vec![Edit::new(ByteIdx(0), ByteIdx(0), "// user\n")],
        buf.rope(),
    )
    .unwrap();
    buf.commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut needs_redraw = false;
    while services.pending_save.is_some() {
        assert!(Instant::now() < deadline, "formatter did not reply in time");
        let _ = wake_rx.recv_timeout(Duration::from_millis(200));
        lsp_tick(&mut editor, &mut modal, &config, &mut services);
        let _ = tick(
            &mut editor,
            &mut modal,
            &config,
            &mut grid,
            None,
            &mut services,
            &mut needs_redraw,
        )
        .unwrap();
    }

    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        format!("// user\n{UNFORMATTED}")
    );
    services.lsp.take().unwrap().shutdown();
}

#[test]
fn conflicting_action_flushes_pending_save_to_original_buffer() {
    let dir = tempfile::tempdir().unwrap();
    let Some((lsp, _wake_rx)) = spawn_fake_lsp(dir.path(), 5_000) else {
        return;
    };
    let (mut editor, path_a) = setup_editor_with_file(dir.path(), "a.rs", UNFORMATTED);
    let path_b = dir.path().join("b.rs");
    std::fs::write(&path_b, "fn b() {}\n").unwrap();
    let bid_a = editor.active_buffer_id();
    let _ = editor.pin(bid_a);
    let _bid_b = editor.open_file(&path_b).unwrap();
    editor.go_to_buffer(bid_a);

    // Mutate buffer A so we can tell it was written.
    let buf_a = editor.buffer_mut(bid_a).unwrap();
    let changes = ChangeSet::from_edits(
        vec![Edit::new(ByteIdx(0), ByteIdx(0), "// a\n")],
        buf_a.rope(),
    )
    .unwrap();
    buf_a
        .commit(Transaction::new(changes, None, None, None, TxOrigin::User))
        .unwrap();

    let mut modal = ModalEngine::new();
    let mut config = RuviConfig::default();
    config.format.timeout_ms = 5_000;
    let mut grid = CellGrid::new(80, 24);
    let mut services = RuntimeServices::bare(PluginHost::new());
    services.lsp = Some(lsp);

    lsp_tick(&mut editor, &mut modal, &config, &mut services);
    assert_eq!(
        try_defer(
            Action::Write(None),
            &mut editor,
            &mut modal,
            &config,
            &mut services,
        ),
        Deferral::Parked
    );

    assert!(conflicts(&Action::NextTab(None)));
    assert!(conflicts(&Action::Quit));
    assert!(conflicts(&Action::ConfirmKey(KeyPress::new(
        KeyCode::Char('y'),
        KeyModifiers::default(),
    ))));
    assert!(!conflicts(&Action::EnterInsert(InsertPos::Before)));

    let code = flush(
        &mut editor,
        &mut modal,
        &config,
        &mut grid,
        None,
        &mut services,
    )
    .unwrap();
    assert_eq!(code, Step::Next);
    assert!(services.pending_save.is_none());
    assert_eq!(
        std::fs::read_to_string(&path_a).unwrap(),
        format!("// a\n{UNFORMATTED}")
    );
    assert_eq!(std::fs::read_to_string(&path_b).unwrap(), "fn b() {}\n");
    services.lsp.take().unwrap().shutdown();
}
