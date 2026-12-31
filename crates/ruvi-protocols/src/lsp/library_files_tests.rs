//! Which server a file outside the projects gets, when `gd` opened it.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;
use tokio::sync::mpsc;

use super::manager_roots::AttachState;
use super::navigate::NavLocation;
use super::tests::connect;
use super::{LspManager, ServerCommand, ServerDefinition, ServerKey, WorkspaceTrust};

const SERVER: &str = "ra";

/// Trusts the project of the mock server, when `trusted`.
#[derive(Clone)]
struct Trust {
    trusted: bool,
    libraries: Option<bool>,
    off_limits: PathBuf,
}

impl WorkspaceTrust for Trust {
    fn is_trusted(&self, root: &Path) -> bool {
        self.trusted && root.starts_with("/work")
    }

    fn is_off_limits(&self, path: &Path) -> bool {
        path.starts_with(&self.off_limits)
    }

    fn reads_libraries(&self, _root: &Path) -> Option<bool> {
        self.libraries
    }
}

fn definition(name: &str) -> ServerDefinition {
    ServerDefinition {
        name: name.into(),
        command: ServerCommand {
            program: "ruvi-test-no-such-server".into(),
            args: Vec::new(),
        },
        languages: vec!["rust".into()],
        root_markers: Vec::new(),
        initialization_options: None,
        settings: None,
    }
}

/// What the file `opened` gets after the server of the project named `named`.
async fn attach(trust: Trust, name: &str, named: &Path, opened: &Path) -> AttachState {
    let (client, incoming, _server, _) = connect(json!({})).await;
    let (mut manager, _events) = LspManager::new(vec![definition(name)], Arc::new(trust));
    let key = ServerKey {
        name: client.name().to_owned(),
        root: client.root().to_path_buf(),
    };
    let client = manager.insert_client(key, client, incoming, None);
    let place = NavLocation {
        path: named.to_path_buf(),
        row: 0,
        col: 0,
        preview: String::new(),
    };
    manager.library_files().keep(&client, &[place]);
    let (start_tx, _started) = mpsc::unbounded_channel();
    let mut states = manager.start_attach(opened, "rust", &start_tx).await;
    assert_eq!(states.len(), 1);
    states.remove(0)
}

#[tokio::test]
async fn a_library_file_gets_the_server_that_named_it_only_after_a_yes() {
    let file = Path::new("/libs/serde/src/lib.rs");
    let trust = |libraries| Trust {
        trusted: true,
        libraries,
        off_limits: PathBuf::from("/nowhere"),
    };
    let server = connect(json!({})).await.0.name().to_owned();

    let asked = attach(trust(None), &server, file, file).await;
    assert!(matches!(asked, AttachState::AskLibraries(_)), "{asked:?}");
    let yes = attach(trust(Some(true)), &server, file, file).await;
    let AttachState::Attached(key, _) = yes else {
        panic!("{yes:?}");
    };
    assert!(key.root.starts_with("/work"));
    let no = attach(trust(Some(false)), &server, file, file).await;
    assert!(matches!(no, AttachState::NoLibraries), "{no:?}");
}

#[tokio::test]
async fn a_yes_covers_nothing_but_the_files_that_the_server_named() {
    let file = Path::new("/libs/serde/src/lib.rs");
    let trust = Trust {
        trusted: true,
        libraries: Some(true),
        off_limits: PathBuf::from("/libs/agents"),
    };
    let server = connect(json!({})).await.0.name().to_owned();

    let other = Path::new("/libs/serde/src/de.rs");
    let not_named = attach(trust.clone(), &server, file, other).await;
    assert!(
        matches!(not_named, AttachState::Untrusted(_)),
        "{not_named:?}"
    );
    let another_server = attach(trust.clone(), SERVER, file, file).await;
    assert!(
        matches!(another_server, AttachState::Untrusted(_)),
        "{another_server:?}"
    );
    let agents = Path::new("/libs/agents/one/lib.rs");
    let off_limits = attach(trust.clone(), &server, agents, agents).await;
    assert!(
        matches!(off_limits, AttachState::OffLimits(_)),
        "{off_limits:?}"
    );
    let untrusted = Trust {
        trusted: false,
        ..trust
    };
    let trust_taken_away = attach(untrusted, &server, file, file).await;
    assert!(
        matches!(trust_taken_away, AttachState::Untrusted(_)),
        "{trust_taken_away:?}"
    );
}
