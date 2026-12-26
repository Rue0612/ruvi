//! Which files a language server may see, whatever way they were opened.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;
use tempfile::TempDir;

use super::manager::{StartOutcome, find_root};
use super::tests::connect;
use super::{LspManager, ServerCommand, ServerDefinition, ServerKey, WorkspaceTrust};

const SERVER: &str = "ra";

/// Trusts `trusted` exactly and keeps servers away from `off_limits`.
struct Trust {
    trusted: Vec<PathBuf>,
    off_limits: PathBuf,
}

impl WorkspaceTrust for Trust {
    fn is_trusted(&self, root: &Path) -> bool {
        self.trusted.iter().any(|trusted| trusted == root)
    }

    fn is_off_limits(&self, path: &Path) -> bool {
        path.starts_with(&self.off_limits)
    }
}

fn definition() -> ServerDefinition {
    ServerDefinition {
        name: SERVER.into(),
        command: ServerCommand {
            program: "ruvi-test-no-such-server".into(),
            args: Vec::new(),
        },
        languages: vec!["rust".into()],
        root_markers: vec!["Cargo.toml".into()],
        initialization_options: None,
        settings: None,
    }
}

/// A Cargo project with its own `.git`, a file or a directory.
fn repository(dir: &Path, linked: bool) -> PathBuf {
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[workspace]\n").unwrap();
    if linked {
        fs::write(dir.join(".git"), "gitdir: elsewhere\n").unwrap();
    } else {
        fs::create_dir(dir.join(".git")).unwrap();
    }
    let file = dir.join("src/main.rs");
    fs::write(&file, "").unwrap();
    file
}

fn temp_root() -> (TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    (tmp, root)
}

/// A manager with a server already running in `root`, as if the user had
/// opened a file of the project first.
async fn running_in(root: &Path, trust: Trust) -> LspManager {
    let (client, incoming, _server, _) = connect(json!({})).await;
    let (mut manager, _events) = LspManager::new(vec![definition()], Arc::new(trust));
    let key = ServerKey {
        name: SERVER.into(),
        root: root.to_path_buf(),
    };
    manager.insert_client(key, client, incoming, None);
    manager
}

#[test]
fn a_root_never_leaves_the_repository_of_the_file() {
    let (_tmp, project) = temp_root();
    repository(&project, false);
    let markers = vec!["Cargo.toml".to_owned()];

    let worktree = project.join(".worktrees/agent");
    let file = repository(&worktree, true);
    assert_eq!(find_root(&file, &markers), worktree);

    // Without a marker of its own it is still another repository.
    fs::remove_file(worktree.join("Cargo.toml")).unwrap();
    assert_eq!(find_root(&file, &markers), worktree);
}

#[tokio::test]
async fn off_limits_files_get_no_server_even_when_trusted_or_already_running() {
    let (_tmp, project) = temp_root();
    repository(&project, false);
    let worktree = project.join("agents/one");
    let file = repository(&worktree, true);
    let trust = || Trust {
        trusted: vec![project.clone(), worktree.clone()],
        off_limits: worktree.clone(),
    };

    let (mut fresh, _events) = LspManager::new(vec![definition()], Arc::new(trust()));
    let mut running = running_in(&project, trust()).await;
    for manager in [&mut fresh, &mut running] {
        let outcomes = manager.attach_for_test(&file, "rust").await;
        assert!(
            matches!(&outcomes[..], [StartOutcome::OffLimits(key)] if key.root == worktree),
            "{outcomes:?}"
        );
    }

    // An agent can delete the worktree's `.git`, which changes the root.
    fs::remove_file(worktree.join(".git")).unwrap();
    let outcomes = running.attach_for_test(&file, "rust").await;
    assert!(
        matches!(&outcomes[..], [StartOutcome::OffLimits(_)]),
        "{outcomes:?}"
    );
}

#[tokio::test]
async fn another_repository_inside_the_project_is_asked_about() {
    let (_tmp, project) = temp_root();
    repository(&project, false);
    let worktree = project.join(".worktrees/feature");
    let file = repository(&worktree, true);
    let mut manager = running_in(
        &project,
        Trust {
            trusted: vec![project.clone()],
            off_limits: PathBuf::from("/nowhere"),
        },
    )
    .await;

    let outcomes = manager.attach_for_test(&file, "rust").await;
    assert!(
        matches!(&outcomes[..], [StartOutcome::Untrusted(key)] if key.root == worktree),
        "{outcomes:?}"
    );
    let outcomes = manager
        .attach_for_test(&project.join("src/main.rs"), "rust")
        .await;
    assert!(
        matches!(&outcomes[..], [StartOutcome::Attached(..)]),
        "the project keeps its server: {outcomes:?}"
    );
}
