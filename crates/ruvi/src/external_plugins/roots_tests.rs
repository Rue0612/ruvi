//! A plugin reaches the folders Ruvi resolved when it got them, wherever
//! their names lead later.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use ruvi_core::coords::ByteIdx;
use ruvi_core::editor::EditorState;
use ruvi_core::review::HunkDecision;
use ruvi_core::sandbox::ProjectRoot;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{
    EditorOpenParams, OpenTarget, PERMISSION_DENIED, ReviewProposeParams, STALE_VERSION,
    TabOpenParams,
};
use serde_json::json;
use tempfile::{TempDir, tempdir};

use super::*;
use crate::external_plugins::roots::Root;

const PLUGIN: &str = "demo";
const TEXT: &str = "text\n";

/// A project, a plugin's data directory with a folder `work`, and a folder
/// that is in neither, each folder with a file `a.rs`.
struct Rig {
    dir: TempDir,
    ui: PluginUi,
    editor: EditorState,
    /// Resolved when the rig starts, as Ruvi does.
    scope: CallScope,
}

impl Rig {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        for folder in ["project", "data/work", "other"] {
            let folder = dir.path().join(folder);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("a.rs"), TEXT).unwrap();
        }
        let scope = CallScope {
            project_root: Root::from(&ProjectRoot::new(&dir.path().join("project"))),
            data_dir: Root::resolve(&dir.path().join("data")),
            reads_project: true,
        };
        Self {
            dir,
            scope,
            ui: PluginUi::default(),
            editor: EditorState::new(),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn open_tab(&mut self, plugin: &str, root: &Path) {
        self.try_tab(plugin, root).unwrap();
    }

    fn try_tab(&mut self, plugin: &str, root: &Path) -> Result<(), ResponseError> {
        let scope = tabs::TabOpenScope {
            plugin,
            project_root: &self.scope.project_root,
            plugin_data_dir: &self.scope.data_dir,
            can_access_worktrees: false,
        };
        let params: TabOpenParams = serde_json::from_value(json!({ "root": root })).unwrap();
        tabs::open(&mut self.editor, &mut self.ui.tabs, scope, &params).map(drop)
    }

    /// Puts a link to `other` in place of `folder`.
    fn replace(&self, folder: &str) {
        fs::rename(self.path(folder), self.path("moved")).unwrap();
        symlink(self.path("other"), self.path(folder)).unwrap();
    }

    fn open(&mut self, path: &Path) -> Result<(), ResponseError> {
        let params = EditorOpenParams {
            path: path.to_str().unwrap().to_owned(),
            line: None,
            col: None,
            target: OpenTarget::Tab,
            focus: false,
        };
        let roots = self.ui.allowed_roots(PLUGIN, &self.scope);
        let project = self.scope.project_root.real();
        open::handle_editor_open(&mut self.editor, &params, Some(project), &roots).map(drop)
    }

    fn propose(&mut self, change: &serde_json::Value) -> Result<(), ResponseError> {
        let params: ReviewProposeParams =
            serde_json::from_value(json!({ "changes": [change] })).unwrap();
        let roots = self.ui.allowed_roots(PLUGIN, &self.scope);
        let reviews = &mut self.ui.reviews;
        reviews
            .propose(PLUGIN, &params, &mut self.editor, &roots)
            .map(drop)
    }

    /// Opening, changing and deleting `path` are all refused.
    #[track_caller]
    fn refuses(&mut self, path: &Path) {
        let edits = json!([{ "start": { "line": 0, "col": 0 },
            "end": { "line": 0, "col": 0 }, "text": "NEW\n" }]);
        let answers = [
            ("open", self.open(path)),
            (
                "change",
                self.propose(&json!({ "path": path, "edits": edits })),
            ),
            (
                "delete",
                self.propose(&json!({ "path": path, "delete": true })),
            ),
        ];
        let allowed: Vec<_> = answers
            .iter()
            .filter(|(_, answer)| answer.as_ref().err().map(|e| e.code) != Some(PERMISSION_DENIED))
            .collect();
        assert!(allowed.is_empty(), "{allowed:?}");
    }
}

#[test]
fn a_tab_keeps_the_folder_it_was_opened_on() {
    let mut rig = Rig::new();
    let work = rig.path("data/work");
    rig.open_tab(PLUGIN, &work);
    rig.open(&work.join("a.rs")).unwrap();
    rig.replace("data/work");
    rig.refuses(&work.join("a.rs"));
}

/// Decision 0118: a list of texts is for the files in the data directory.
#[test]
fn a_list_changes_only_the_plugins_own_files() {
    let mut rig = Rig::new();
    let project = rig.path("project/a.rs");
    rig.open_tab(PLUGIN, project.parent().unwrap());
    let (own, link) = (rig.path("data/work/a.rs"), rig.path("data/link.rs"));
    symlink(&project, &link).unwrap();
    let theirs = rig.editor.open_text(TEXT, Some(project.clone()));
    let mut ask = |method: &str, params: serde_json::Value| {
        let (editor, scope) = (&mut rig.editor, &rig.scope);
        rig.ui.serve_review(PLUGIN, method, params, editor, scope)
    };
    let edits = json!([{ "start": { "line": 1, "col": 0 },
        "end": { "line": 1, "col": 0 }, "text": "NEW\n" }]);
    let own = json!({ "path": own, "edits": edits });
    let refused = [
        json!({ "path": project, "edits": edits }),
        json!({ "path": "a.rs", "edits": edits }),
        json!({ "path": link, "edits": edits }),
        json!({ "buffer": theirs.0, "edits": edits }),
        json!({ "path": own["path"], "buffer": theirs.0, "edits": edits }),
    ];
    for change in &refused {
        let answer = ask(
            methods::REVIEW_PROPOSE,
            json!({ "list": "note", "changes": [change] }),
        );
        assert!(answer.is_err(), "{change}");
    }
    let opened = ask(
        methods::REVIEW_PROPOSE,
        json!({ "list": "note", "changes": [own] }),
    )
    .unwrap();
    for change in &refused {
        let params = json!({ "review": opened["review"], "changes": [own, change] });
        assert!(ask(methods::REVIEW_UPDATE, params).is_err(), "{change}");
    }
    let params = json!({ "review": opened["review"], "changes": [own] });
    ask(methods::REVIEW_UPDATE, params).unwrap();
}

/// A name in the data directory can be the user's own file: what they have
/// open isn't the plugin's, when the list opens and when it finishes.
#[test]
fn a_list_leaves_a_file_open_by_another_name_alone() {
    let mut rig = Rig::new();
    let (project, own) = (rig.path("project/a.rs"), rig.path("data/work/a.rs"));
    let linked = rig.path("data/linked.rs");
    fs::hard_link(&project, &linked).unwrap();
    rig.editor.open_file(&project).unwrap();
    let theirs = rig.editor.active_buffer_id();
    let list = |path: &Path| {
        json!({ "list": "note", "changes": [{ "path": path, "edits": [{
            "start": { "line": 1, "col": 0 }, "end": { "line": 1, "col": 0 },
            "text": "NEW\n" }] }] })
    };
    let mut ask = |method: &str, params: serde_json::Value| {
        let (editor, scope) = (&mut rig.editor, &rig.scope);
        rig.ui.serve_review(PLUGIN, method, params, editor, scope)
    };
    assert!(ask(methods::REVIEW_PROPOSE, list(&linked)).is_err());
    let opened = ask(methods::REVIEW_PROPOSE, list(&own)).unwrap();
    let mut update = list(&linked);
    update["review"] = opened["review"].clone();
    assert!(ask(methods::REVIEW_UPDATE, update).is_err());

    fs::remove_file(&own).unwrap();
    fs::hard_link(&project, &own).unwrap();
    let id = opened["review"].as_u64().unwrap();
    let session = rig.ui.reviews.store_mut().get_mut(id).unwrap();
    session.files[0].decide(0, HunkDecision::Accepted, None);
    let why = rig.ui.finish_review(id, &mut rig.editor).unwrap();
    assert!(why.contains("open as another file"), "{why}");
    assert_eq!(rig.editor.buffer(theirs).unwrap().rope(), TEXT);
    assert_eq!(fs::read_to_string(&project).unwrap(), TEXT);
}

#[test]
fn the_project_stays_the_folder_ruvi_opened() {
    let mut rig = Rig::new();
    rig.replace("project");
    let file = rig.path("project/a.rs");
    rig.refuses(&file);
}

#[test]
fn a_new_tab_is_never_on_what_replaced_a_folder() {
    let mut rig = Rig::new();
    rig.replace("data");
    let (data, project) = (rig.path("data"), rig.path("project"));
    let open = |rig: &mut Rig, root: &Path| rig.try_tab(PLUGIN, root).map_err(|err| err.code);
    assert_eq!(open(&mut rig, &data), Err(PERMISSION_DENIED));
    assert_eq!(open(&mut rig, &project), Ok(()));
}

#[test]
fn the_tab_of_one_plugin_opens_nothing_to_another() {
    let mut rig = Rig::new();
    let other = rig.path("other");
    rig.scope.data_dir = Root::resolve(&other);
    rig.open_tab("neighbour", &other);
    rig.scope.data_dir = Root::resolve(&rig.path("data"));
    rig.refuses(&other.join("a.rs"));
}

/// The user's own link to the project keeps working, by both names.
#[test]
fn a_project_opened_through_a_link_is_reached_by_both_names() {
    let mut rig = Rig::new();
    symlink(rig.path("project"), rig.path("link")).unwrap();
    rig.scope.project_root = Root::from(&ProjectRoot::new(&rig.path("link")));
    for file in ["link/a.rs", "project/a.rs"] {
        let file = rig.path(file);
        rig.open(&file).unwrap();
        rig.propose(&json!({ "path": file, "delete": true }))
            .unwrap();
    }
    // Pointed somewhere else, it is no longer the project.
    fs::remove_file(rig.path("link")).unwrap();
    symlink(rig.path("other"), rig.path("link")).unwrap();
    rig.refuses(&rig.path("link/a.rs"));
}

/// Without a project or a data directory there is no folder, not every one.
#[test]
fn no_folder_holds_nothing() {
    assert!(!Root::default().holds(Path::new("/etc/hosts")));
    assert!(!Root::default().holds(Path::new("")));
}

/// A plugin can't find out which files exist outside its folders.
#[test]
fn a_missing_file_outside_is_refused_like_any_other() {
    let mut rig = Rig::new();
    let (there, missing) = (rig.path("other/a.rs"), rig.path("other/none.rs"));
    let answer = |err: ResponseError| (err.code, err.message.replace("none.rs", "a.rs"));
    let there = rig.open(&there).map_err(answer).unwrap_err();
    assert_eq!(rig.open(&missing).map_err(answer).unwrap_err(), there);
}

/// Nor by going through a folder outside and back.
#[test]
fn a_way_through_a_folder_outside_says_nothing_about_it() {
    let mut rig = Rig::new();
    fs::write(rig.path("project/here.rs"), "").unwrap();
    let there = rig.path("other/../project/here.rs");
    let missing = rig.path("nowhere/../project/here.rs");
    let answer = |err: ResponseError| (err.code, err.message.replace("nowhere", "other"));
    let there = rig.open(&there).map_err(answer).unwrap_err();
    assert_eq!(rig.open(&missing).map_err(answer).unwrap_err(), there);
}

#[cfg(target_os = "linux")]
#[test]
fn a_way_through_a_process_is_refused_whether_it_exists_or_not() {
    let mut rig = Rig::new();
    let (there, missing) = (rig.path("other"), rig.path("nowhere"));
    let file = rig.path("project/a.rs");
    let up = "../".repeat(there.components().count() - 1);
    for folder in [there, missing] {
        let way = format!(
            "/proc/thread-self/root{}/{up}{}",
            folder.display(),
            file.display()
        );
        let answer = rig.open(Path::new(&way)).unwrap_err();
        assert_eq!(answer.code, PERMISSION_DENIED);
    }
}

/// Neither whether something is outside, nor where a link outside leads, by
/// any way of asking.
#[test]
fn no_request_tells_what_is_outside() {
    let long = format!("{}other", "x/../".repeat(200));
    for (link, there, missing) in [
        ("project/l", "other", "nowhere"),
        ("project/l", "other/a.rs", "other/none.rs"),
        (
            "project/l",
            "other/../project/a.rs",
            "nowhere/../project/a.rs",
        ),
    ] {
        let mut answers = Vec::new();
        for target in [there, missing] {
            let mut rig = Rig::new();
            symlink(rig.path("other"), rig.path("users")).unwrap();
            symlink(rig.path(target), rig.path(link)).unwrap();
            let base = rig.dir.path().display().to_string();
            for path in [
                rig.path(link),
                rig.path(target),
                rig.path(link).join("a.rs"),
            ] {
                let delete = rig.propose(&json!({ "path": path, "delete": true }));
                let change = rig.propose(&json!({ "path": path, "edits": [] }));
                let told = [rig.open(&path), rig.try_tab(PLUGIN, &path), delete, change];
                for answer in told {
                    let answer = answer.unwrap_err();
                    assert_eq!(answer.code, PERMISSION_DENIED, "{path:?}: {answer:?}");
                    let text = answer.message.replace(&base, "").replace(target, "TARGET");
                    answers.push(text);
                }
            }
        }
        let (first, second) = answers.split_at(answers.len() / 2);
        assert_eq!(first, second);
    }
    // More names or links than Ruvi follows.
    for target in [
        long.replace("other", "../other"),
        long.replace("other", "../nowhere"),
    ] {
        let mut rig = Rig::new();
        fs::create_dir(rig.path("project/x")).unwrap();
        symlink(&target, rig.path("project/l")).unwrap();
        rig.refuses(&rig.path("project/l"));
        let tab = rig.try_tab(PLUGIN, &rig.path("project/l")).unwrap_err();
        assert_eq!(tab.code, PERMISSION_DENIED);
    }
}

#[test]
fn a_way_up_inside_the_project_works() {
    let mut rig = Rig::new();
    fs::create_dir(rig.path("project/src")).unwrap();
    rig.open(&rig.path("project/src/../a.rs")).unwrap();
    symlink("../a.rs", rig.path("project/src/up.rs")).unwrap();
    rig.open(&rig.path("project/src/up.rs")).unwrap();
}

/// The user's links with `..` in them work where the plugin has the folder.
#[test]
fn a_relative_link_of_the_user_to_the_project_works() {
    let mut rig = Rig::new();
    fs::create_dir(rig.path("home")).unwrap();
    symlink("../project", rig.path("home/link")).unwrap();
    symlink("../other/a.rs", rig.path("home/open.rs")).unwrap();
    let named = rig.path("home/link");
    rig.scope.project_root = Root::from(&ProjectRoot::new(&named));

    rig.open_tab(PLUGIN, &named);
    rig.open(&named.join("a.rs")).unwrap();
    // A file outside that the user has open, by the name they gave.
    rig.refuses(&rig.path("home/open.rs"));
    rig.editor.open_file(&rig.path("home/open.rs")).unwrap();
    rig.open(&rig.path("home/open.rs")).unwrap();
}

/// Nor through the link of a file that the user has open.
#[test]
fn the_link_of_an_open_file_tells_nothing() {
    let answers = ["other", "nowhere", "users"].map(|name| {
        let mut rig = Rig::new();
        symlink("/", rig.path("users")).unwrap();
        let link = rig.path("project/l.rs");
        symlink("a.rs", &link).unwrap();
        let id = rig.editor.open_file(&link).unwrap().0;
        fs::remove_file(&link).unwrap();
        let fake = rig.path("project/fake");
        fs::create_dir(&fake).unwrap();
        fs::write(fake.join("HEAD"), "").unwrap();
        fs::write(fake.join("commondir"), "").unwrap();
        symlink(rig.path(name).join("../project/a.rs"), &link).unwrap();
        // Where the open file was, a way to what looks like Git's.
        fs::remove_file(rig.path("project/a.rs")).unwrap();
        let way = rig.path(name).join("../project/fake");
        symlink(way, rig.path("project/a.rs")).unwrap();

        let change = json!({ "buffer": id, "version": 99, "edits": [] });
        let review = rig.propose(&change).unwrap_err();
        let opened = rig.open(&link).map_err(|err| err.code);
        (review.code, review.message, opened)
    });
    assert_eq!(answers[0].0, answers[1].0);
    assert_eq!(answers[0], answers[1]);
    assert_eq!(answers[0], answers[2]);
}

/// A folder renamed outside Ruvi, with a link left at its old name.
#[test]
fn unsaved_changes_under_an_old_name_keep_a_file() {
    let mut rig = Rig::new();
    fs::create_dir(rig.path("project/src")).unwrap();
    fs::write(rig.path("project/src/b.rs"), TEXT).unwrap();
    let id = rig.editor.open_file(&rig.path("project/src/b.rs")).unwrap();
    rig.editor.go_to_buffer(id);
    fs::rename(rig.path("project/src"), rig.path("project/lib")).unwrap();
    symlink("lib", rig.path("project/src")).unwrap();
    let delete = json!({ "path": rig.path("project/lib/b.rs"), "delete": true });
    let rope = rig.editor.active_buffer().rope();
    let mine = ChangeSet::single(Edit::new(ByteIdx(0), ByteIdx(0), "mine"), rope).unwrap();
    let mine = Transaction::new(mine, None, None, None, TxOrigin::User);
    rig.editor.commit_active(mine).unwrap();
    let answer = rig.propose(&delete).unwrap_err();
    assert_eq!(answer.code, STALE_VERSION);
}
