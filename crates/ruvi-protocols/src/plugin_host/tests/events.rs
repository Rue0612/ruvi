//! Which editor events a plugin starts on, and which it is sent.

use super::*;
use crate::plugin_host::supervisor::Cmd;

/// The event the plugins here start on. The fixture doesn't subscribe to it.
const EVENT: &str = "BufReadPost";

/// Starts a plugin with `granted` on [`EVENT`], sends it a second one while
/// it runs, and returns how many of the two it was sent.
fn events_sent(granted: &[Capability]) -> usize {
    let (mut host, _) = host();
    let mut d = def("a", "echo", granted);
    d.activation_events.insert(EVENT.to_owned());
    host.register(d);
    assert!(host.wants_event(EVENT));
    let event = json!({ "event": EVENT, "path": "/project/notes.md" });
    host.emit(EVENT, event.clone());
    let deadline = Instant::now() + Duration::from_secs(10);
    while state(&host, "a") != PluginState::Running && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        state(&host, "a"),
        PluginState::Running,
        "the event starts it"
    );
    host.emit(EVENT, event);
    count_events_sent(&mut host)
}

/// How many events the running plugin was sent since the last poll. Stops the
/// host.
fn count_events_sent(host: &mut PluginHost) -> usize {
    // The plugin handles messages in order, so once this command ends it has
    // answered every event sent before it.
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(host, &mut seen, finished("a")));
    host.shutdown();
    let sent = json!({ "message": "event seen" });
    seen.iter()
        .filter(|e| matches!(e, HostEvent::Call(c) if c.params == sent))
        .count()
}

#[test]
fn an_activation_event_is_sent_with_editor_read() {
    assert_eq!(events_sent(&[Capability::Ui, Capability::EditorRead]), 2);
}

#[test]
fn an_activation_event_only_starts_a_plugin_without_editor_read() {
    assert_eq!(events_sent(&[Capability::Ui]), 0);
}

/// Runs a plugin with `granted`, replaces what it subscribed to at the start
/// (`BufWritePost`) with [`EVENT`], and returns how many times it was sent
/// `event` after that.
fn sent_after_subscribing(granted: &[Capability], event: &str) -> usize {
    let (mut host, _) = host();
    host.register(def("a", "echo", granted));
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
    host.set_subscription("a", BTreeSet::from([EVENT.to_owned()]));
    let deadline = Instant::now() + Duration::from_secs(10);
    while !host.wants_event(EVENT) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(host.wants_event(EVENT));
    // Past `emit`, which would drop an event that no plugin wants: what
    // counts here is what the running plugin is sent.
    host.send(Cmd::Event {
        event: event.to_owned(),
        params: json!({ "event": event }),
    });
    count_events_sent(&mut host)
}

#[test]
fn a_running_plugin_is_sent_the_events_it_subscribes_to() {
    let granted = [Capability::Ui, Capability::EditorRead];
    assert_eq!(sent_after_subscribing(&granted, EVENT), 1);
}

#[test]
fn a_running_plugin_is_not_sent_the_events_it_left_out() {
    let granted = [Capability::Ui, Capability::EditorRead];
    assert_eq!(sent_after_subscribing(&granted, "BufWritePost"), 0);
}

#[test]
fn a_later_subscription_needs_editor_read_too() {
    assert_eq!(sent_after_subscribing(&[Capability::Ui], EVENT), 0);
}
