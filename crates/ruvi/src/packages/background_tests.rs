//! Which events the background sync sends for a report (decision 0019).

use ruvi_core::packages::PackageError;
use ruvi_core::packages::manager::{Change, Kind, Outcome, Report};

use super::{SyncEvents, events_for};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Event {
    Grammars,
    Servers,
    Plugins(Vec<String>),
    Message(String),
}

/// The events of these tests, built from the variants of [`Event`].
type TestEvents = SyncEvents<Event, fn(Vec<String>) -> Event, fn(String) -> Event>;

fn events() -> TestEvents {
    SyncEvents {
        grammars: Event::Grammars,
        servers: Event::Servers,
        plugins: Event::Plugins,
        message: Event::Message,
    }
}

fn change(kind: Kind, name: &str, outcome: Outcome) -> Change {
    Change {
        kind,
        name: name.to_owned(),
        outcome,
    }
}

/// The first start installs the shipped `ruvi-home`: the event loop must
/// hear about it to load the plugin and show the home in the same run.
#[test]
fn installed_plugins_are_named_in_one_event() {
    let report = Report {
        changes: vec![
            change(
                Kind::Plugin,
                "ruvi-home",
                Outcome::Installed("v0.1.0".into()),
            ),
            change(Kind::Plugin, "kept", Outcome::UpToDate("v1".into())),
            change(
                Kind::Plugin,
                "moved",
                Outcome::Updated {
                    from: "v1".into(),
                    to: "v2".into(),
                },
            ),
        ],
    };
    assert_eq!(
        events_for(&report, &events()),
        [Event::Plugins(vec!["ruvi-home".into(), "moved".into()])]
    );
}

/// Nothing changed: no event wakes the editor.
#[test]
fn an_unchanged_sync_sends_nothing() {
    let report = Report {
        changes: vec![change(
            Kind::Plugin,
            "ruvi-home",
            Outcome::UpToDate("v0.1.0".into()),
        )],
    };
    assert_eq!(events_for(&report, &events()), []);
}

/// Offline on the first start: the plugin fails, and the user gets one
/// message that says which plugin and that Ruvi retries, instead of a home
/// that silently never shows.
#[test]
fn a_failed_plugin_gets_a_message() {
    let report = Report {
        changes: vec![
            change(Kind::Grammar, "rust", Outcome::Installed("abc".into())),
            change(
                Kind::Plugin,
                "ruvi-home",
                Outcome::Failed(PackageError::Lock("offline".into())),
            ),
            change(
                Kind::Server,
                "jsonls",
                Outcome::Missing("install jsonls".into()),
            ),
        ],
    };
    let sent = events_for(&report, &events());
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert_eq!(sent[0], Event::Grammars);
    let Event::Message(message) = &sent[1] else {
        panic!("expected a message, got {sent:?}");
    };
    assert!(message.contains("ruvi-home"), "{message}");
    assert!(message.contains("next start"), "{message}");
}

/// Without a failed plugin, the message is still the server Ruvi cannot
/// install, as before.
#[test]
fn a_missing_server_still_gets_its_message() {
    let report = Report {
        changes: vec![
            change(
                Kind::Server,
                "rust_analyzer",
                Outcome::Installed("1".into()),
            ),
            change(
                Kind::Server,
                "jsonls",
                Outcome::Missing("install jsonls".into()),
            ),
        ],
    };
    assert_eq!(
        events_for(&report, &events()),
        [Event::Servers, Event::Message("install jsonls".into())]
    );
}
