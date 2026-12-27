//! What ends a service when its plugin is removed, and what a plugin can't do
//! about it.

use std::fs;
use std::os::unix::net::UnixListener;

use ruvi_core::packages::manager::Outcome;

use super::needs::{Need, available};
use super::{PLUGIN, REV, Rig, URL};

#[test]
fn removing_stops_the_service_and_forgets_the_yes() {
    need_sockets!();
    let rig = Rig::new("listens");
    rig.allow();
    rig.state();
    assert_eq!(rig.remove(), Outcome::Removed);
    assert_eq!(rig.runs(), ["serve", "stop"]);
    assert!(!rig.is_installed());
    assert!(!rig.services.is_allowed(PLUGIN, URL));
    assert!(rig.data().is_dir(), "the plugin's data stays");
}

#[test]
fn a_stop_that_fails_keeps_everything() {
    need_sockets!();
    let rig = Rig::new("stuck");
    rig.allow();
    rig.state();
    let Outcome::Failed(error) = rig.remove() else {
        panic!("it must fail");
    };
    let message = error.to_string();
    assert!(message.contains("two agents are busy"), "{message}");
    assert!(rig.is_installed());
    assert!(rig.services.is_allowed(PLUGIN, URL));
}

#[test]
fn removing_runs_nothing_the_user_never_allowed() {
    need_sockets!();
    let rig = Rig::new("listens");
    let _by_hand = UnixListener::bind(rig.data().join("daemon.sock")).unwrap();
    assert_eq!(rig.remove(), Outcome::Removed);
    assert_eq!(rig.runs(), [""; 0]);
}

#[test]
fn a_service_that_does_not_run_is_not_stopped() {
    let rig = Rig::new("stuck");
    rig.allow();
    assert_eq!(rig.remove(), Outcome::Removed);
    assert_eq!(rig.runs(), [""; 0]);
}

/// The plugin can write the directory of the socket, so a socket that is gone
/// doesn't show that the service ended.
#[test]
fn a_plugin_cannot_hide_its_service_from_the_removal() {
    need_sockets!();
    let rig = Rig::new("listens");
    rig.allow();
    rig.state();
    fs::remove_file(rig.data().join("daemon.sock")).unwrap();
    assert_eq!(rig.remove(), Outcome::Removed);
    assert_eq!(rig.runs(), ["serve", "stop"]);
}

#[test]
fn a_plugin_cannot_block_its_removal_with_a_link() {
    let rig = Rig::new("listens");
    std::os::unix::fs::symlink("daemon.sock", rig.data().join("daemon.sock")).unwrap();
    assert_eq!(rig.remove(), Outcome::Removed);
}

/// A plugin whose service can't stop when it doesn't run stays removable.
#[test]
fn a_service_that_ended_does_not_block_the_removal() {
    let rig = Rig::new("dies");
    rig.allow();
    rig.start().unwrap_err();
    rig.install("stuck", URL, REV);
    assert_eq!(rig.remove(), Outcome::Removed);
}

#[test]
fn the_service_of_another_repository_is_not_left_behind_in_silence() {
    need_sockets!();
    let rig = Rig::new("listens");
    rig.allow();
    rig.state();
    rig.install("listens", "https://other.example", REV);
    let Outcome::Failed(error) = rig.remove() else {
        panic!("it must fail");
    };
    assert!(error.to_string().contains("another repository"), "{error}");
    assert_eq!(rig.runs(), ["serve"]);
    assert!(rig.is_installed());
}

#[test]
fn a_service_started_by_hand_is_stopped_after_a_yes() {
    need_sockets!();
    let rig = Rig::new("listens");
    rig.allow();
    let _by_hand = UnixListener::bind(rig.data().join("daemon.sock")).unwrap();
    assert_eq!(rig.remove(), Outcome::Removed);
    assert_eq!(rig.runs(), ["stop"]);
}
