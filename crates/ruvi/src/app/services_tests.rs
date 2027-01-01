use super::*;
use ruvi_protocols::lsp::progress::{ProgressEvent, ProgressKind};

impl RuntimeServices {
    /// Services with nothing started: no files, LSP or external plugins.
    pub(crate) fn bare(plugins: PluginHost) -> Self {
        Self {
            xdg_paths: None,
            persistence: None,
            recovery: app::recovery::Recovery::new(None, mpsc::sync_channel(1).0),
            persistent_state: PersistentState::default(),
            history: crate::app::history::History::default(),
            watcher: None,
            git_signs: ruvi_core::git_signs::GitSignsWorker::new(std::sync::Arc::new(|| {})),
            plugins,
            externals: None,
            plugin_events: Vec::new(),
            key_hints: None,
            theme: crate::app::theme_choice::Themes::new(UiTheme::default()),
            known_buffers: BTreeMap::new(),
            ec_applied: BTreeSet::new(),
            last_used: crate::app::recent::LastUsed::default(),
            missing_language: app::missing_language::MissingLanguage::default(),
            lsp: None,
            pending_save: None,
            pull_texts: Vec::new(),
            auto_save: app::auto_save::AutoSave::default(),
            programs: app::programs::ProgramState::default(),
            progress: lsp::progress::ProgressOverlay::new(
                Duration::from_millis(crate::config::LspProgressConfig::default().linger_ms),
                Instant::now(),
            ),
            tree_float: None,
            dialog: app::dialog::DialogState::default(),
            copier: app::copy::Copier::default(),
            questions: app::questions::Questions::new(
                RuviConfig::default().question_delay(),
                Instant::now(),
            ),
            late_plugins: app::late_plugins::PluginLoader::new(
                PathBuf::new(),
                &mpsc::sync_channel(1).0,
            ),
            config_reload: app::reload::ConfigReload::new(ruvi_modal::KeymapRegistry::new()),
            event_tx: mpsc::sync_channel(1).0,
        }
    }
}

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

/// A rename leaves changes in files that were not open: the next frame gives
/// them tabs, and the user stays where they were.
#[test]
fn files_changed_in_the_background_get_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("b.rs");
    std::fs::write(&file, "old").unwrap();
    let mut editor = EditorState::new();
    let mut modal = ModalEngine::new();
    let here = editor.open_text("a", Some(PathBuf::from("a.rs")));
    let id = editor.open_file_hidden(&file).unwrap();
    let rope = editor.buffer(id).unwrap().rope();
    let (start, end) = (ruvi_core::coords::ByteIdx(0), ruvi_core::coords::ByteIdx(3));
    let edit = ruvi_core::tx::Edit::new(start, end, "new");
    let changes = ruvi_core::tx::ChangeSet::single(edit, rope).unwrap();
    let origin = ruvi_core::tx::TxOrigin::External;
    let tx = ruvi_core::tx::Transaction::new(changes, None, None, None, origin);
    editor.commit_buffer(id, tx).unwrap();
    let mut services = RuntimeServices::bare(PluginHost::new());
    assert!(externals_tick(&mut editor, &mut modal, &mut services));
    assert_eq!(editor.tab_count(), 2);
    assert_eq!(editor.active_buffer_id(), here);
    assert!(!externals_tick(&mut editor, &mut modal, &mut services));
}
