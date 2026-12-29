//! Which editor events a plugin starts on, and which it is sent.

use super::*;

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
    // The plugin handles messages in order, so once this command ends it has
    // answered every event sent before it.
    host.run_command("a", cmd("Hello"));
    let mut seen = Vec::new();
    assert!(wait_for(&mut host, &mut seen, finished("a")));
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
