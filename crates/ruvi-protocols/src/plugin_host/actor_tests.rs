use super::*;

// Why: two messages at once would leave only the last on the screen.
#[test]
fn missing_permissions_and_blocked_sites_are_one_message() {
    let both = missing_message("a", &[Capability::Ui], Some("sites text")).unwrap();
    assert!(both.contains("\"ui\""), "{both}");
    assert!(both.ends_with("\nsites text"), "{both}");
    assert_eq!(
        missing_message("a", &[], Some("sites text")).as_deref(),
        Some("sites text")
    );
    assert_eq!(missing_message("a", &[], None), None);
}

#[test]
fn take_missing_reports_caps_once_and_blocked_sites_on_each_change() {
    let (tx, _rx) = std::sync::mpsc::channel();
    let (inbox, _actor_rx) = async_mpsc::unbounded_channel();
    let live = LiveSites::new(BTreeSet::new(), Some("blocked-1".to_owned()));
    let mut actor = Actor {
        def: PluginDef {
            launch: super::super::launch::Launch {
                name: "demo".to_owned(),
                sites: Some(live.clone()),
                ..super::super::launch::Launch::default()
            },
            activation_events: BTreeSet::new(),
            missing: vec![Capability::Ui],
        },
        granted: Arc::default(),
        options: HostOptions::default(),
        health: Health::new(HostOptions::default().restart),
        live: None,
        generation: 0,
        told_missing_caps: false,
        last_blocked_sites: None,
        told_sandbox: false,
        denials: DenialLimiter::default(),
        inbox,
        out: Out::for_test(tx),
    };
    let first = actor.take_missing().unwrap();
    assert!(first.contains("\"ui\""), "{first}");
    assert!(first.ends_with("\nblocked-1"), "{first}");
    // Unchanged blocked text is not repeated.
    assert_eq!(actor.take_missing(), None);
    // Clearing and re-revoking reports the updated blocked text without repeating caps.
    live.set(BTreeSet::new(), None);
    assert_eq!(actor.take_missing(), None);
    live.set(BTreeSet::new(), Some("blocked-2".to_owned()));
    assert_eq!(actor.take_missing().as_deref(), Some("blocked-2"));
    assert_eq!(actor.take_missing(), None);
}
