use super::*;
use ruvi_protocols::lsp::progress::{ProgressEvent, ProgressKind};

#[test]
fn package_progress_shows_when_lsp_is_disabled() {
    let mut editor = EditorState::new();
    let mut modal = ModalEngine::new();
    let config = RuviConfig {
        lsp: false,
        ..RuviConfig::default()
    };
    let mut services = RuntimeServices::bare(PluginHost::new());
    assert!(services.lsp.is_none());

    let begin = AppEvent::Progress(ProgressEvent {
        server: "packages".to_owned(),
        token: "sync".to_owned(),
        kind: ProgressKind::Begin {
            title: "sync".to_owned(),
            message: Some("installing grammar rust".to_owned()),
            percentage: None,
        },
    });
    assert!(background_event(
        begin,
        &mut editor,
        &mut modal,
        &config,
        &mut services
    ));
    let snap = services.progress.shown().expect("packages overlay visible");
    assert_eq!(snap.groups.len(), 1);
    assert_eq!(snap.groups[0].name, "packages");
    assert!(!snap.groups[0].done());

    let end = AppEvent::Progress(ProgressEvent {
        server: "packages".to_owned(),
        token: "sync".to_owned(),
        kind: ProgressKind::End { message: None },
    });
    assert!(background_event(
        end,
        &mut editor,
        &mut modal,
        &config,
        &mut services
    ));
    assert!(services.progress.shown().unwrap().groups[0].done());
    // `lsp_tick` runs progress updates even when `services.lsp` is `None`.
    let _ = lsp_tick(&mut editor, &mut modal, &config, &mut services);
}

#[test]
fn turning_the_progress_window_off_hides_packages_too() {
    let mut editor = EditorState::new();
    let mut modal = ModalEngine::new();
    let mut config = RuviConfig::default();
    config.lsp_progress.enabled = false;
    let mut services = RuntimeServices::bare(PluginHost::new());
    let begin = AppEvent::Progress(ProgressEvent {
        server: "packages".to_owned(),
        token: "sync".to_owned(),
        kind: ProgressKind::Begin {
            title: "sync".to_owned(),
            message: None,
            percentage: None,
        },
    });
    let redraw = background_event(begin, &mut editor, &mut modal, &config, &mut services);
    assert!(!redraw);
    assert_eq!(services.progress.shown(), None);
}
