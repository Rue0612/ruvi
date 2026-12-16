use std::cell::RefCell;
use std::rc::Rc;

use ruvi_core::editor::YankOperator;
use ruvi_core::registers::{RegisterEntry, RegisterKind};
use ruvi_modal::{KeyCode, KeyModifiers};

use super::*;

type Log = Rc<RefCell<Vec<String>>>;

struct Probe {
    log: Log,
    focus: bool,
}

impl Plugin for Probe {
    fn name(&self) -> &'static str {
        "probe"
    }
    fn on_event(&mut self, event: &PluginEvent, cx: &mut PluginContext<'_>) {
        self.log.borrow_mut().push(format!("{:?}", event.kind()));
        if let PluginEvent::BufWritePost { path, .. } = event {
            cx.request(HostRequest::Message(format!("saved {}", path.display())));
        }
    }
    fn handle_command(&mut self, cmd: &CommandId, cx: &mut PluginContext<'_>) -> bool {
        self.log.borrow_mut().push(cmd.as_str().to_owned());
        match cmd.as_str() {
            "probe.open" => {
                self.focus = true;
                true
            }
            "probe.yank" => {
                cx.request(HostRequest::Yank("x".into()));
                true
            }
            _ => false,
        }
    }
    fn has_focus(&self) -> bool {
        self.focus
    }
    fn handle_key(&mut self, key: KeyPress, _cx: &mut PluginContext<'_>) {
        if key == KeyPress::new(KeyCode::Esc, KeyModifiers::NONE) {
            self.focus = false;
        }
        self.log.borrow_mut().push(format!("key {key:?}"));
    }
}

fn spec(log: &Log, load_on: LoadOn, events: &'static [EventKind]) -> PluginSpec {
    let log = Rc::clone(log);
    PluginSpec {
        name: "probe",
        load_on,
        events,
        command_prefix: Some("probe"),
        factory: Box::new(move || {
            log.borrow_mut().push("loaded".into());
            Box::new(Probe { log, focus: false })
        }),
    }
}

fn fixtures() -> (EditorState, KeymapRegistry) {
    (EditorState::new(), KeymapRegistry::new())
}

#[test]
fn lazy_plugin_loads_on_first_subscribed_event_only() {
    let log = Log::default();
    let (editor, registry) = fixtures();
    let mut host = PluginHost::new();
    host.register(spec(&log, LoadOn::Lazy, &[EventKind::BufWritePost]));
    assert!(!host.is_loaded("probe"));
    assert!(host.wants(EventKind::BufWritePost));
    assert!(!host.wants(EventKind::CursorHold));

    // Unsubscribed events neither load nor reach it.
    let reqs = host.emit(&PluginEvent::InsertEnter, &editor, &registry, (80, 24));
    assert_eq!(reqs, [] as [_; 0]);
    assert!(!host.is_loaded("probe"));

    let saved = PluginEvent::BufWritePost {
        buffer: BufferId(1),
        path: PathBuf::from("/a.rs"),
    };
    let reqs = host.emit(&saved, &editor, &registry, (80, 24));
    assert_eq!(reqs, [HostRequest::Message("saved /a.rs".into())]);
    assert_eq!(*log.borrow(), ["loaded", "BufWritePost"]);
}

#[test]
fn startup_plugin_loads_at_once_and_yank_events_carry_text() {
    let log = Log::default();
    let (editor, registry) = fixtures();
    let mut host = PluginHost::new();
    host.register(spec(&log, LoadOn::Startup, &[EventKind::TextYankPost]));
    assert!(host.is_loaded("probe"));
    let yank = PluginEvent::TextYankPost(YankEvent {
        operator: YankOperator::Yank,
        register: None,
        entry: RegisterEntry {
            text: "hi".into(),
            kind: RegisterKind::Charwise,
            block_width: None,
        },
    });
    host.emit(&yank, &editor, &registry, (80, 24));
    assert_eq!(*log.borrow(), ["loaded", "TextYankPost"]);
}

#[test]
fn commands_route_by_prefix_and_focus_captures_keys() {
    let log = Log::default();
    let (editor, registry) = fixtures();
    let mut host = PluginHost::new();
    host.register(spec(&log, LoadOn::Lazy, &[]));

    let other = CommandId::new("probex.open");
    assert!(
        host.dispatch_command(&other, &editor, &registry, (80, 24))
            .is_none()
    );
    assert!(!host.is_loaded("probe"));

    let yank = CommandId::new("probe.yank");
    let reqs = host.dispatch_command(&yank, &editor, &registry, (80, 24));
    assert_eq!(reqs, Some(vec![HostRequest::Yank("x".into())]));

    assert!(!host.has_focus());
    let key = KeyPress::char('j');
    assert!(host.handle_key(key, &editor, &registry, (80, 24)).is_none());
    host.dispatch_command(&CommandId::new("probe.open"), &editor, &registry, (80, 24));
    assert!(host.has_focus());
    assert_eq!(
        host.handle_key(key, &editor, &registry, (80, 24)),
        Some(vec![])
    );
    host.handle_key(
        KeyPress::new(KeyCode::Esc, KeyModifiers::NONE),
        &editor,
        &registry,
        (80, 24),
    );
    assert!(!host.has_focus());
    assert!(host.get::<Probe>().is_some());
    assert!(host.get_mut::<Probe>().is_some());
    assert!(host.load("probe"));
    assert!(!host.load("missing"));
    assert_eq!(log.borrow()[0], "loaded");
}
