use std::path::Path;

use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};
use ruvi_protocols::lsp::manager::ServerDefinition;
use ruvi_protocols::lsp::sync::SyncHandle;

use super::*;
use crate::features::file_tree;

/// Answers a rename by naming the new file in line 1 of `main.rs` and
/// in the renamed file itself, by its old path. `slow` never answers.
const SERVER: &str = r#"
import json, sys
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
spot = {"start": {"line": 0, "character": 4}, "end": {"line": 0, "character": 7}}
while True:
    m = read()
    if m is None or m.get("method") == "exit":
        break
    if m.get("method") == "initialize":
        send({"jsonrpc": "2.0", "id": m["id"], "result": {"capabilities": {
            "textDocumentSync": 1, "workspace": {"fileOperations": {"willRename": {
                "filters": [{"pattern": {"glob": "**"}}]}}}}}})
    elif m.get("method") == "workspace/willRenameFiles":
        f = m["params"]["files"][0]
        old, name = f["oldUri"], f["newUri"].rsplit("/", 1)[1].split(".")[0]
        inside = old if old.endswith(".rs") else old + "/in.rs"
        if name == "refused":
            send({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32603, "message": "no"}})
        elif name != "slow":
            send({"jsonrpc": "2.0", "id": m["id"], "result": {"changes": {
                old.rsplit("/", 1)[0] + "/main.rs": [{"range": spot, "newText": name}],
                inside: [{"range": spot, "newText": name}]}}})
    elif "id" in m:
        send({"jsonrpc": "2.0", "id": m["id"], "result": None})
"#;

struct Rig {
    dir: tempfile::TempDir,
    editor: EditorState,
    modal: ModalEngine,
    services: RuntimeServices,
}

impl Rig {
    /// A project with its tree open, `main.rs` on the screen, and a server
    /// that runs when `with_server`. `None` without Python.
    fn new(with_server: bool) -> Option<Self> {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("server.py"), SERVER).unwrap();
        for file in ["main.rs", "old.rs", "src/in.rs"] {
            std::fs::write(root.join(file), "mod old;\n").unwrap();
        }
        let mut tree = FileTree::new(root.clone(), ruvi_core::editor::FloatId(1), false);
        tree.open(None);
        let mut plugins = PluginHost::new();
        plugins.register(crate::plugin::PluginSpec {
            name: file_tree::PLUGIN_NAME,
            load_on: crate::plugin::LoadOn::Lazy,
            events: &[],
            command_prefix: None,
            factory: Box::new(move || Box::new(tree)),
        });
        assert!(plugins.load(file_tree::PLUGIN_NAME));
        let mut editor = EditorState::new();
        editor.open_file(&root.join("main.rs")).unwrap();
        let mut rig = Self {
            dir,
            editor,
            modal: ModalEngine::new(),
            services: RuntimeServices::bare(plugins),
        };
        if with_server {
            rig.start_server(&root)?;
        }
        Some(rig)
    }

    fn start_server(&mut self, root: &Path) -> Option<()> {
        let python = ["/usr/bin/python3", "/usr/local/bin/python3"];
        let python = python.map(PathBuf::from).into_iter().find(|p| p.exists())?;
        let definition = ServerDefinition {
            name: "rs".into(),
            command: ruvi_protocols::lsp::ServerCommand {
                program: python,
                args: vec!["-I".into(), root.join("server.py").display().to_string()],
            },
            languages: vec!["rust".into()],
            root_markers: Vec::new(),
            initialization_options: None,
            settings: None,
        };
        let setup = Box::new(move || {
            let trust = Arc::new(|_: &Path| true) as Arc<_>;
            (vec![definition], trust)
        });
        let mut lsp = lsp::sync::LspSync::for_tests(SyncHandle::spawn(setup).unwrap());
        assert!(lsp.trust(root).starts_with("Trusted"));
        self.services.lsp = Some(lsp);
        self.until(|rig| {
            let status = rig.services.lsp.as_ref().unwrap().status();
            !status.running.is_empty()
        });
        Some(())
    }

    fn until(&mut self, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(Instant::now() < end, "it takes too long");
            let config = RuviConfig::default();
            app::services::lsp_tick(
                &mut self.editor,
                &mut self.modal,
                &config,
                &mut self.services,
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn rename(&mut self, old: &str, new: &str) {
        let rename = PathRename {
            old: self.path(old),
            new: self.path(new),
        };
        let config = RuviConfig::default();
        ask(
            &rename,
            &mut self.editor,
            &mut self.modal,
            &config,
            &mut self.services,
        );
    }

    /// The text of the file in the editor, when a buffer has it.
    fn text(&self, name: &str) -> Option<String> {
        let id = self.editor.buffer_of_file(&self.path(name))?;
        Some(self.editor.buffer(id)?.rope().to_string())
    }

    fn message(&self) -> &str {
        self.modal.status_message().unwrap_or_default()
    }
}

#[test]
fn a_rename_changes_the_code_that_names_the_file_and_says_so() {
    let Some(mut rig) = Rig::new(true) else {
        return;
    };
    rig.rename("old.rs", "new.rs");
    assert!(rig.path("old.rs").exists(), "the server answers first");
    rig.until(|rig| rig.path("new.rs").exists());

    assert!(!rig.path("old.rs").exists());
    assert_eq!(rig.text("main.rs").unwrap(), "mod new;\n");
    assert_eq!(rig.text("new.rs").unwrap(), "mod new;\n");
    assert_eq!(rig.text("old.rs"), None);
    assert_eq!(
        rig.message(),
        "Renamed to new.rs: 2 changes in 2 files (1 not saved, :wa writes them)"
    );
    // Only the user saves.
    let on_disk = std::fs::read_to_string(rig.path("main.rs")).unwrap();
    assert_eq!(on_disk, "mod old;\n");
}

#[test]
fn a_renamed_folder_takes_its_open_files_along() {
    let Some(mut rig) = Rig::new(true) else {
        return;
    };
    rig.editor.open_file(&rig.path("src/in.rs")).unwrap();
    rig.rename("src", "lib");
    rig.until(|rig| rig.path("lib").exists());
    assert_eq!(rig.text("lib/in.rs").unwrap(), "mod lib;\n");
    assert_eq!(rig.text("src/in.rs"), None);
}

#[test]
fn a_server_that_fails_keeps_no_file_from_its_new_name() {
    let Some(mut rig) = Rig::new(true) else {
        return;
    };
    rig.rename("old.rs", "refused.rs");
    rig.until(|rig| rig.path("refused.rs").exists());
    assert_eq!(rig.text("main.rs").unwrap(), "mod old;\n");
    let start = "Renamed to refused.rs, but the code that names it is as before: rs";
    assert!(rig.message().starts_with(start), "{}", rig.message());
}

#[test]
fn one_rename_waits_at_a_time() {
    let Some(mut rig) = Rig::new(true) else {
        return;
    };
    rig.rename("old.rs", "slow.rs");
    rig.rename("src", "lib");
    assert_eq!(rig.message(), "Still renaming old.rs");
    assert!(rig.path("src").exists());
}

#[test]
fn without_a_server_the_file_is_renamed_right_away_and_nothing_is_replaced() {
    let mut rig = Rig::new(false).unwrap();
    rig.rename("old.rs", "main.rs");
    assert!(rig.message().starts_with("Target already exists"));
    assert!(rig.path("old.rs").exists());

    let tree = rig.services.plugins.get_mut::<FileTree>().unwrap();
    while tree.selected_path().unwrap().file_name().unwrap() != "old.rs" {
        let _ = tree.handle_command(&ruvi_modal::CommandId::new("file_tree.down"));
    }
    let _ = tree.handle_command(&ruvi_modal::CommandId::new("file_tree.rename"));
    let _ = tree.handle_prompt_key(KeyPress::ctrl('u'));
    for ch in "new.rs".chars() {
        let _ = tree.handle_prompt_key(KeyPress::char(ch));
    }
    let outcome = tree.handle_prompt_key(KeyPress::new(KeyCode::Enter, KeyModifiers::default()));
    let (old, new) = (rig.path("old.rs"), rig.path("new.rs"));
    let expected = file_tree::FileTreeOutcome::Rename {
        old_path: old.clone(),
        new_path: new.clone(),
    };
    assert_eq!(outcome, expected);
    rig.rename("old.rs", "new.rs");
    assert!(new.exists() && !old.exists());
}
