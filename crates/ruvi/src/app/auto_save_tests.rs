use std::fs;

use ruvi_modal::ExCommand;

use super::*;

/// A file open in Ruvi, in the folder that Ruvi is in.
struct Scene {
    editor: EditorState,
    modal: ModalEngine,
    config: RuviConfig,
    services: RuntimeServices,
    path: PathBuf,
    here: PathBuf,
    _dir: tempfile::TempDir,
}

fn scene() -> Scene {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.txt");
    fs::write(&path, "one\n").unwrap();
    let mut editor = EditorState::new();
    editor.open_file(&path).unwrap();
    Scene {
        editor,
        modal: ModalEngine::new(),
        config: RuviConfig {
            auto_save: true,
            auto_save_delay: 0,
            ..RuviConfig::default()
        },
        services: RuntimeServices::bare(PluginHost::new()),
        here: dir.path().canonicalize().unwrap(),
        path,
        _dir: dir,
    }
}

impl Scene {
    fn keys(&mut self, keys: &str) {
        for key in keys.chars() {
            let code = match key {
                '\u{1b}' => ModalKeyCode::Esc,
                key => ModalKeyCode::Char(key),
            };
            let key = KeyPress::new(code, ModalKeyModifiers::default());
            let context = build_scope_context(&self.editor);
            for action in self.modal.handle_key(key, &context) {
                self.modal.execute_action(action, &mut self.editor).unwrap();
            }
        }
    }

    fn wait(&self) -> Option<Duration> {
        let now = Instant::now();
        wait(&self.editor, &self.modal, &self.config, &self.services, now)
    }

    fn tick(&mut self) -> bool {
        let (editor, modal) = (&mut self.editor, &mut self.modal);
        let here = || Ok(self.here.clone());
        tick_in(here, editor, modal, &self.config, &mut self.services)
    }

    fn on_disk(&self) -> String {
        fs::read_to_string(&self.path).unwrap()
    }

    fn message(&self) -> &str {
        self.modal.status_message().unwrap_or_default()
    }
}

#[test]
fn it_saves_after_the_pause_and_then_has_nothing_to_wait_for() {
    let mut scene = scene();
    assert_eq!(scene.wait(), None);
    scene.keys("x");
    scene.config.auto_save_delay = 60_000;
    assert!(scene.wait().is_some_and(|wait| !wait.is_zero()));
    assert!(!scene.tick());
    scene.config.auto_save_delay = 0;
    assert!(scene.tick());
    assert_eq!(scene.on_disk(), "ne\n");
    assert_eq!(scene.wait(), None);
    assert!(
        scene
            .services
            .plugin_events
            .iter()
            .any(|event| matches!(event, PluginEvent::BufWritePost { .. }))
    );
}

#[test]
fn it_is_off_by_default() {
    let mut scene = scene();
    scene.config.auto_save = RuviConfig::default().auto_save;
    scene.keys("x");
    assert_eq!(scene.wait(), None);
    assert!(!scene.tick());
    assert_eq!(scene.on_disk(), "one\n");
}

#[test]
fn it_waits_while_something_is_half_done() {
    for half_done in ["xi", "xv", "xd", "x:"] {
        let mut scene = scene();
        scene.keys(half_done);
        assert_eq!(scene.wait(), None, "{half_done}");
        assert!(!scene.tick(), "{half_done}");
        scene.keys("\u{1b}");
        assert!(scene.tick(), "{half_done}");
        assert_eq!(scene.on_disk(), "ne\n", "{half_done}");
    }
}

#[test]
fn it_never_answers_the_question_of_a_changed_file() {
    let mut scene = scene();
    scene.keys("x");
    fs::write(&scene.path, "theirs\n").unwrap();
    let write = Action::RunEx(ExCommand::Write(None));
    let _ = scene.modal.execute_action(write, &mut scene.editor);
    let (editor, modal) = (&mut scene.editor, &mut scene.modal);
    app::overwrite::ask(editor, modal, &mut scene.services);
    assert!(scene.services.dialog.is_open());
    assert_eq!(scene.wait(), None);
    assert!(!scene.tick());
    assert_eq!(scene.on_disk(), "theirs\n");
}

#[test]
fn a_file_left_to_the_user_is_tried_once_per_text_and_told_once() {
    let mut scene = scene();
    scene.keys("x");
    fs::write(&scene.path, "theirs\n").unwrap();
    assert!(scene.tick());
    assert!(scene.message().contains("it changed on disk"));
    assert!(!scene.services.dialog.is_open());
    assert_eq!(scene.wait(), None, "nothing wakes Ruvi again");

    scene.modal.set_status_message(None);
    scene.keys("x");
    assert!(scene.tick());
    assert_eq!(scene.message(), "");
    assert_eq!(scene.on_disk(), "theirs\n");
}

#[test]
fn files_outside_the_folder_and_those_of_git_are_left() {
    let mut scene = scene();
    scene.here.push("elsewhere");
    scene.keys("x");
    scene.tick();
    assert!(scene.message().contains("outside the current folder"));
    assert_eq!(scene.on_disk(), "one\n");

    let here = scene.path.parent().unwrap();
    let place = |name: &str| refused_place(&here.join(name), Some(here), None);
    assert_eq!(place("notes.txt"), None);
    assert!(place(".git/COMMIT_EDITMSG").is_some());
}

#[cfg(unix)]
#[test]
fn config_toml_is_left_also_under_another_name() {
    let scene = scene();
    let link = scene.path.with_file_name("config.toml");
    std::os::unix::fs::symlink(&scene.path, &link).unwrap();
    let real = scene.path.canonicalize().unwrap();
    let here = Some(scene.here.as_path());
    assert!(refused_place(&real, here, Some(&link)).is_some());
    assert_eq!(refused_place(&real, here, None), None);
}

#[test]
fn what_a_plugin_writes_is_left() {
    let mut scene = scene();
    let id = scene.editor.active_buffer_id();
    let rope = scene.editor.active_buffer().rope();
    let edit = ruvi_core::tx::Edit::new(
        ruvi_core::coords::ByteIdx(0),
        ruvi_core::coords::ByteIdx(0),
        "plugin ",
    );
    let changes = ruvi_core::tx::ChangeSet::single(edit, rope).unwrap();
    // As a stream does, which shares one undo step like typed text.
    let origin = ruvi_core::tx::TxOrigin::InsertGroup;
    let commit = crate::external_plugins::commit::commit;
    commit(&mut scene.editor, id, changes, origin, None).unwrap();
    assert!(scene.tick());
    assert!(scene.message().contains("not all its changes are yours"));
    assert_eq!(scene.on_disk(), "one\n");
}
