use super::jobs::{Job, Op, summarize};
use super::*;
use crate::plugin::PluginHost;
use ruvi_core::editor::EditorState;
use ruvi_core::packages::PackageError;
use ruvi_core::packages::manager::{Manager, Outcome, Report};
use ruvi_core::packages::status::State;
use ruvi_modal::KeyCode;
use ruvi_modal::{KeyModifiers, KeymapRegistry};
use ruvi_protocols::lsp::progress::ProgressEvent;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const CATALOG: &str = r#"
    [[server]]
    name = "alpha"
    command = ["ruvi-test-no-such-alpha"]
    version = "1.0.0"
    [server.cargo]
    crate = "alpha"
    version = "1.0.0"

    [[server]]
    name = "omega"
    command = ["ruvi-test-no-such-omega"]
    version = "1.0.0"
"#;

/// Neither is installed: they are listed because `config.toml` asks for them.
pub(super) fn both_wanted() -> Wanted {
    Wanted {
        servers: vec!["alpha".to_owned(), "omega".to_owned()],
        ..Wanted::default()
    }
}

pub(super) struct Rig {
    _tmp: tempfile::TempDir,
    pub(super) dirs: Dirs,
    pub(super) screen: Packages,
    wakes: Arc<AtomicUsize>,
    changed: Arc<Mutex<Vec<Kind>>>,
    pub(super) progress: Arc<Mutex<Vec<ProgressEvent>>>,
}

fn dirs(root: &Path) -> Dirs {
    Dirs {
        grammars: root.join("grammars"),
        servers: root.join("servers"),
        plugins: root.join("plugins"),
        lock_file: root.join("packages.lock"),
        guard: root.join("guard"),
    }
}

pub(super) fn install_alpha(dirs: &Dirs) {
    let pkg = dirs.servers.join("alpha");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(pkg.join("alpha"), "").unwrap();
    std::fs::write(
        pkg.join("server.toml"),
        "name = \"alpha\"\nversion = \"1.0.0\"\nbin = \"alpha\"\n\
         [cargo]\ncrate = \"alpha\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
}

impl Rig {
    pub(super) fn new(wanted: Wanted) -> Self {
        Self::with_catalogs(wanted, CATALOG)
    }

    pub(super) fn with_catalogs(wanted: Wanted, servers_toml: &'static str) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        ruvi_core::persistence::create_private_dir(&home).unwrap();
        let dirs = dirs(&home);
        let wakes = Arc::new(AtomicUsize::new(0));
        let changed = Arc::new(Mutex::new(Vec::new()));
        let progress = Arc::new(Mutex::new(Vec::new()));
        let hooks = Hooks {
            wake: {
                let wakes = Arc::clone(&wakes);
                Arc::new(move || {
                    wakes.fetch_add(1, Ordering::SeqCst);
                })
            },
            on_changed: {
                let changed = Arc::clone(&changed);
                Arc::new(move |kind| changed.lock().unwrap().push(kind))
            },
            on_progress: {
                let progress = Arc::clone(&progress);
                Arc::new(move |ev| progress.lock().unwrap().push(ev))
            },
        };
        let catalogs: Catalogs = Box::new(move || {
            (
                Catalog::default(),
                ServerCatalog::from_toml(servers_toml).unwrap(),
            )
        });
        let services = Services::new(XdgPaths::from_dirs(home.clone(), home.clone(), home));
        let screen = Packages::new(dirs.clone(), services, wanted, catalogs, hooks);
        Self {
            _tmp: tmp,
            dirs,
            screen,
            wakes,
            changed,
            progress,
        }
    }

    /// Waits until no worker thread is left. One shows its result before it
    /// tells the hooks, and lets go of `env` after that.
    pub(super) fn wait_idle(&self) {
        let start = Instant::now();
        loop {
            let idle = {
                let s = lock(&self.screen.shared);
                s.busy.is_none() && s.loaded && Arc::strong_count(&self.screen.env) == 1
            };
            if idle {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "timed out");
            thread::sleep(Duration::from_millis(5));
        }
    }

    pub(super) fn open(&mut self) {
        self.screen.open();
        self.wait_idle();
    }

    pub(super) fn press(&mut self, ch: char) {
        self.screen.handle_key_inner(KeyPress::char(ch));
    }

    fn names(&self) -> Vec<String> {
        self.screen.entries().into_iter().map(|e| e.name).collect()
    }

    pub(super) fn state_of(&self, name: &str) -> State {
        self.screen
            .entries()
            .into_iter()
            .find(|e| e.name == name)
            .unwrap()
            .state
    }

    pub(super) fn text(&self) -> String {
        let mut grid = CellGrid::new(110, 30);
        self.screen.render_into_grid(&mut grid, &UiTheme::default());
        (0..30)
            .map(|r| grid.row_text(r))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[test]
fn nothing_is_loaded_or_read_until_packages_is_opened() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = XdgPaths::from_dirs(
        tmp.path().join("config"),
        tmp.path().join("data"),
        tmp.path().join("state"),
    );
    let hooks = Hooks {
        wake: Arc::new(|| {}),
        on_changed: Arc::new(|_| {}),
        on_progress: Arc::new(|_| {}),
    };
    let mut host = PluginHost::new();
    host.register(plugin_spec(paths, Wanted::default(), true, hooks));
    assert!(!host.is_loaded(PLUGIN_NAME));
    assert!(!host.has_focus());
    assert!(std::fs::read_dir(tmp.path()).unwrap().next().is_none());

    let reqs = host.dispatch_command(
        &CommandId::new(OPEN_COMMAND),
        &EditorState::new(),
        &KeymapRegistry::new(),
        (100, 30),
    );
    assert_eq!(reqs, Some(vec![]));
    assert!(host.has_focus());
    let screen = host.get_mut::<Packages>().unwrap();
    assert!(screen.is_open());
    screen.close();
    assert!(!host.has_focus());
}

#[test]
fn lists_what_is_installed_or_asked_for_with_its_state() {
    let mut rig = Rig::new(both_wanted());
    install_alpha(&rig.dirs);
    rig.open();
    assert_eq!(rig.names(), ["alpha", "omega"]);
    assert_eq!(rig.state_of("alpha"), State::Installed);
    assert_eq!(rig.state_of("omega"), State::Unsupported);
    let text = rig.text();
    for want in [
        "Packages",
        "✓ alpha",
        "no build here",
        "1 installed, 0 updates",
    ] {
        assert!(text.contains(want), "{want}: {text}");
    }
}

#[test]
fn what_is_neither_installed_nor_asked_for_is_not_listed() {
    let mut rig = Rig::new(Wanted::default());
    rig.open();
    let text = rig.text();
    assert!(!text.contains("Alpha") && !text.contains("Omega"), "{text}");
    assert!(text.contains("--install-server"), "{text}");
}

#[test]
fn remove_then_rollback_run_in_the_background() {
    let mut rig = Rig::new(both_wanted());
    install_alpha(&rig.dirs);
    rig.open();

    rig.press('X');
    rig.press('y');
    rig.wait_idle();
    assert_eq!(rig.state_of("alpha"), State::Available);
    let notice = rig.screen.notice().unwrap();
    assert!(notice.starts_with("Removed server alpha"), "{notice}");
    assert!(rig.screen.entries()[0].previous);
    assert_eq!(*rig.changed.lock().unwrap(), [Kind::Server]);
    assert!(rig.wakes.load(Ordering::SeqCst) > 0);

    rig.press('r');
    rig.wait_idle();
    assert_eq!(rig.state_of("alpha"), State::Installed);
    let notice = rig.screen.notice().unwrap();
    assert!(notice.starts_with("Rolled back server alpha"), "{notice}");
}

#[test]
fn removing_a_package_from_ensure_installed_says_it_comes_back() {
    let wanted = Wanted {
        servers: vec!["alpha".to_owned()],
        ..Wanted::default()
    };
    let mut rig = Rig::new(wanted);
    install_alpha(&rig.dirs);
    rig.open();
    rig.press('X');
    rig.press('y');
    rig.wait_idle();
    let notice = rig.screen.notice().unwrap();
    assert!(notice.contains("ensure_installed"), "{notice}");
}

#[test]
fn a_failed_change_shows_a_clear_error_on_its_row() {
    let mut rig = Rig::new(both_wanted());
    rig.open();
    let report = Report {
        changes: vec![ruvi_core::packages::manager::Change {
            kind: Kind::Server,
            name: "alpha".to_owned(),
            outcome: Outcome::Failed(PackageError::Install {
                name: "alpha".to_owned(),
                message: "cargo is not installed".to_owned(),
            }),
        }],
    };
    let job = Job {
        op: Op::Install,
        targets: vec![(Kind::Server, "alpha".to_owned())],
    };
    let (notice, failures, changed) = summarize(&job, &Ok(report), &Wanted::default());
    assert!(notice.error);
    assert!(
        notice.text.contains("cargo is not installed"),
        "{}",
        notice.text
    );
    assert_eq!(changed, [] as [_; 0]);
    {
        let mut s = lock(&rig.screen.shared);
        for (key, error) in failures {
            s.failures.insert(key, error.unwrap());
        }
    }
    crate::features::readable_tests::assert_reads("a failed package", |grid, theme| {
        rig.screen.render_into_grid(grid, theme);
    });
    let text = rig.text();
    assert!(text.contains("failed"), "{text}");
    assert!(text.contains("cargo is not installed"), "{text}");
}

#[test]
fn a_job_that_cannot_start_reports_the_error() {
    let (notice, failures, changed) = summarize(
        &Job {
            op: Op::Update,
            targets: vec![(Kind::Grammar, "rust".to_owned())],
        },
        &Err(PackageError::Lock("denied".to_owned())),
        &Wanted::default(),
    );
    assert!(
        notice.error && notice.text.starts_with("Failed:"),
        "{}",
        notice.text
    );
    assert!(failures.is_empty() && changed.is_empty());
}

#[test]
fn jobs_wait_for_another_ruvi_instead_of_blocking() {
    let mut rig = Rig::new(both_wanted());
    install_alpha(&rig.dirs);
    rig.open();
    let (grammars, servers) = (
        Catalog::default(),
        ServerCatalog::from_toml(CATALOG).unwrap(),
    );
    let dirs = rig.dirs.clone();
    let held = Manager::open(&dirs, &grammars, &servers, true).unwrap();
    rig.press('X');
    rig.press('y');
    rig.wait_idle();
    let notice = rig.screen.notice().unwrap();
    assert!(notice.contains("Another Ruvi"), "{notice}");
    assert_eq!(rig.state_of("alpha"), State::Installed);
    drop(held);
    rig.press('X');
    rig.press('y');
    rig.wait_idle();
    assert_eq!(rig.state_of("alpha"), State::Available);
}

#[test]
fn a_second_job_is_refused_while_one_runs() {
    let mut rig = Rig::new(both_wanted());
    install_alpha(&rig.dirs);
    rig.open();
    lock(&rig.screen.shared).busy = Some("installing x...".to_owned());
    assert!(rig.text().contains("Working: installing x..."));
    rig.press('X');
    let notice = rig.screen.notice().unwrap();
    assert!(notice.starts_with("Busy"), "{notice}");
    assert_eq!(rig.state_of("alpha"), State::Installed);
}

#[test]
fn keys_that_do_not_apply_explain_why() {
    let mut rig = Rig::new(both_wanted());
    install_alpha(&rig.dirs);
    rig.open();
    let cases = [
        ('i', "already installed"),
        ('u', "already up to date"),
        ('r', "no previous version"),
        ('U', "Everything is up to date"),
    ];
    for (key, expected) in cases {
        rig.press(key);
        let notice = rig.screen.notice().unwrap();
        assert!(notice.contains(expected), "{key}: {notice}");
    }
    rig.press('j');
    assert_eq!(rig.screen.selected(), 1);
    for (key, expected) in [
        ('i', "no build of omega"),
        ('u', "not installed"),
        ('X', "nothing to remove"),
    ] {
        rig.press(key);
        let notice = rig.screen.notice().unwrap();
        assert!(notice.contains(expected), "{key}: {notice}");
    }
    assert!(!rig.screen.is_busy());
}

#[test]
fn moves_closes_and_survives_tiny_terminals() {
    let mut rig = Rig::new(both_wanted());
    rig.open();
    rig.press('G');
    assert_eq!(rig.screen.selected(), 1);
    rig.press('k');
    rig.press('k');
    assert_eq!(rig.screen.selected(), 0);
    rig.screen
        .handle_key_inner(KeyPress::new(KeyCode::Down, KeyModifiers::NONE));
    assert_eq!(rig.screen.selected(), 1);
    for (w, h) in [(1, 1), (8, 4), (20, 8), (19, 30)] {
        let mut grid = CellGrid::new(w, h);
        rig.screen.render_into_grid(&mut grid, &UiTheme::default());
    }
    rig.press('q');
    assert!(!rig.screen.is_open());
    let mut grid = CellGrid::new(110, 30);
    rig.screen.render_into_grid(&mut grid, &UiTheme::default());
    assert!((0..30).all(|r| grid.row_text(r).trim().is_empty()));
}

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

#[test]
fn plugins_install_update_remove_and_roll_back_like_other_packages() {
    let repo_dir = tempfile::tempdir().unwrap();
    let repo = repo_dir.path();
    run_git(repo, &["init", "--quiet"]);
    std::fs::write(repo.join("README"), "one").unwrap();
    run_git(repo, &["add", "."]);
    run_git(repo, &["commit", "--quiet", "-m", "one"]);
    run_git(repo, &["tag", "v1.0.0"]);

    let wanted = Wanted {
        plugins: vec![ruvi_core::packages::plugins::PluginSpec {
            name: "toy".to_owned(),
            url: repo.display().to_string(),
            version: Some("1".to_owned()),
            rev: None,
            ..Default::default()
        }],
        ..Wanted::default()
    };
    let mut rig = Rig::new(wanted);
    rig.open();
    assert_eq!(rig.names(), ["alpha", "omega", "toy"]);
    assert_eq!(rig.state_of("toy"), State::Available);
    let text = rig.text();
    assert!(text.contains("Plugins"), "{text}");

    rig.press('G');
    rig.press('i');
    rig.wait_idle();
    assert_eq!(rig.state_of("toy"), State::Installed);
    let notice = rig.screen.notice().unwrap();
    assert!(
        notice.contains("toy") && notice.contains("1.0.0"),
        "{notice}"
    );
    assert_eq!(*rig.changed.lock().unwrap(), [Kind::Plugin]);

    // A newer release inside the requirement is picked up by `u`.
    std::fs::write(repo.join("README"), "two").unwrap();
    run_git(repo, &["commit", "--quiet", "-am", "two"]);
    run_git(repo, &["tag", "v1.1.0"]);
    rig.press('u');
    rig.wait_idle();
    let toy = rig.screen.entries().pop().unwrap();
    assert_eq!(toy.installed.as_deref(), Some("1.1.0"));
    assert!(toy.previous);

    rig.press('r');
    rig.wait_idle();
    let toy = rig.screen.entries().pop().unwrap();
    assert_eq!(toy.installed.as_deref(), Some("1.0.0"));

    rig.press('X');
    rig.press('y');
    rig.wait_idle();
    assert_eq!(rig.state_of("toy"), State::Available);
    let notice = rig.screen.notice().unwrap();
    assert!(notice.contains("[plugin.<name>]"), "{notice}");
}
