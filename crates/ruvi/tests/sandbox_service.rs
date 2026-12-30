//! End-to-end Linux tests of the sandbox of a plugin's service (decision
//! 0069): a hostile service, resolved from a `config.toml` like the real one,
//! tries what it must not reach. Each try runs under Landlock alone and, when
//! it is installed (always in CI), inside bubblewrap, as a real service does.
#![cfg(target_os = "linux")]

#[expect(
    clippy::allow_attributes,
    reason = "some sandbox test binaries use every helper so #[expect(dead_code)] is unfulfilled there"
)]
#[allow(
    dead_code,
    reason = "each sandbox test binary uses part of the helpers"
)]
mod sandbox_support;

#[path = "../../test-support/needs.rs"]
mod needs;

use std::fs::File;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

use needs::Need;
use ruvi_core::packages::plugins::PluginSpec;
use ruvi_core::packages::service_access::{ServiceAccess, ServiceRequest};
use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::{
    OwnFiles, ProjectRoot, ReportLine, SandboxLauncher, SandboxPolicy, SandboxReport, sign_of_life,
};
use sandbox_support::{
    ALLOWED, OTHER_ERROR, PROBE_ENV, PROBE_TEST, blocked, landlock_abi, launchers, layered, path,
};

const REQUESTED: [Capability; 3] = [
    Capability::ProjectRead,
    Capability::Exec,
    Capability::ListenLocal,
];

const TABLE: &str = r#"
url = "https://example.com/demo"
version = "1.0"
allow = ["ui"]

[service]
allow = ["project-read", "exec", "listen-local", "terminal-look"]
"#;

/// Runs inside the sandbox when the probe variable is set; no-op otherwise.
#[test]
fn probe() {
    sandbox_support::run_probe();
}

fn can_run() -> bool {
    needs::available(&[Need::NestedSandbox, Need::UnixSocket]) && landlock_abi().is_some()
}

/// A user's home with two projects, a key and Ruvi's folders, and the service
/// of `demo` in the project `mine`.
struct Service {
    _dir: tempfile::TempDir,
    home: PathBuf,
    access: ServiceAccess,
    policy: SandboxPolicy,
}

impl Service {
    fn new() -> Self {
        // Without it no service starts.
        static RUVI_LIVES: LazyLock<File> =
            LazyLock::new(|| sign_of_life(Path::new(env!("CARGO_BIN_EXE_ruvi"))).unwrap());
        LazyLock::force(&RUVI_LIVES);
        // Ruvi is open in a folder inside the repository.
        Self::open("code/mine/sub", &REQUESTED)
    }

    /// The service of the project around `folder`, which asks for `requested`.
    /// `code/linked` is a linked worktree of `code/mine`.
    fn open(folder: &str, requested: &[Capability]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        for file in [
            ".ssh/id_ed25519",
            ".bashrc",
            ".cargo/credentials.toml",
            ".config/ruvi/config.toml",
            ".config/alacritty/alacritty.toml",
            ".local/share/fonts/font.ttf",
            "code/other/secret.txt",
            "code/mine/main.rs",
            "code/mine/sub/lib.rs",
            "ruvi/plugins/demo/source/ruvi-plugin.toml",
            "ruvi/plugin-services/allowed.toml",
            "ruvi/plugin-services/demo/another-project.toml",
            "ruvi/plugin-services/another/1.0.0/daemon",
            "ruvi/plugin-data/another/state",
            "ruvi/plugin-data/demo/window-state",
            "ruvi/plugin-data/demo/projects/0000/chat",
        ] {
            let file = home.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, "secret").unwrap();
        }
        let project = home.join("code/mine");
        for args in [
            &["init", "-q"][..],
            &["add", "main.rs"],
            &["commit", "-q", "-m", "init"],
            &["worktree", "add", "-q", "../linked"],
        ] {
            host_git(&project, args);
        }
        let mut spec: PluginSpec = toml::from_str(TABLE).unwrap();
        "demo".clone_into(&mut spec.name);
        let me = std::env::current_exe().unwrap();
        let path_var = std::env::var_os("PATH");
        let request = ServiceRequest {
            spec: &spec,
            opened: &ProjectRoot::new(&home.join(folder)),
            program: &me,
            requested,
            sites: &[],
            sidecars: &[],
            plugins_dir: &home.join("ruvi/plugins"),
            data_dir: &home.join("ruvi/plugin-data/demo"),
            private: &[&home.join(".config/ruvi/config.toml")],
            own_files: &OwnFiles::default(),
            path_var: path_var.as_deref(),
            home: Some(&home),
            config_home: None,
        };
        let access = ServiceAccess::resolve(&request).unwrap();
        let policy = access.prepare(&request).unwrap();
        Self {
            _dir: dir,
            home,
            access,
            policy,
        }
    }

    /// Runs one probe as the service. A launcher without bubblewrap never
    /// starts a real one; here it shows what Landlock does by itself.
    fn verdict(&self, launcher: &SandboxLauncher, action: &str) -> i32 {
        let me = std::env::current_exe().unwrap();
        let line = launcher
            .service_command_line(&self.policy, &me)
            .unwrap_or_else(|| launcher.command_line(&self.policy, &me));
        let (executable, args) = line.split_first().unwrap();
        let out = Command::new(executable)
            .args(args)
            .args([PROBE_TEST, "--exact", "--nocapture"])
            .env(PROBE_ENV, action)
            .envs(self.access.vars())
            .output()
            .unwrap();
        let told = String::from_utf8_lossy(&out.stderr);
        let report = SandboxReport::parse_line(told.lines().next().unwrap_or(""));
        assert!(matches!(report, Some(ReportLine::Report(_))), "{told}");
        let code = out.status.code().expect("exit code");
        assert_ne!(code, OTHER_ERROR, "{action} broke: {told}");
        code
    }

    fn probe(&self, launcher: &SandboxLauncher, kind: &str, target: &Path) -> i32 {
        self.verdict(launcher, &format!("{kind}:{}", path(target)))
    }

    fn assert_blocked(&self, launcher: &SandboxLauncher, kind: &str, targets: &[&str]) {
        for target in targets {
            let code = self.probe(launcher, kind, &self.home.join(target));
            let layered = launcher.bubblewrap.is_some();
            assert!(blocked(code), "{kind} {target}, bwrap {layered}: {code}");
        }
    }

    fn assert_allowed(&self, launcher: &SandboxLauncher, kind: &str, targets: &[PathBuf]) {
        for target in targets {
            let code = self.probe(launcher, kind, target);
            assert_eq!(code, ALLOWED, "{kind} {}", target.display());
        }
    }
}

fn host_git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=ruvi", "-c", "user.email=ruvi@localhost"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .status()
        .expect("git is installed");
    assert!(status.success(), "git {args:?}");
}

#[test]
fn it_reads_only_its_project_and_its_own_files() {
    if !can_run() {
        return;
    }
    let service = Service::new();
    for launcher in &launchers() {
        service.assert_blocked(
            launcher,
            "read",
            &[
                ".ssh/id_ed25519",
                ".bashrc",
                ".cargo/credentials.toml",
                ".config/ruvi/config.toml",
                "code/other/secret.txt",
                "ruvi/plugins/demo/source/ruvi-plugin.toml",
                "ruvi/plugin-services/allowed.toml",
                "ruvi/plugin-services/demo/another-project.toml",
                "ruvi/plugin-services/another/1.0.0/daemon",
                "ruvi/plugin-data/another/state",
                "ruvi/plugin-data/demo/window-state",
                "ruvi/plugin-data/demo/projects/0000/chat",
            ],
        );
        let project = service.home.join("code/mine");
        service.assert_allowed(
            launcher,
            "read",
            &[
                project.join("main.rs"),
                project.join(".git/config"),
                service.access.config_file.clone(),
            ],
        );
    }
}

#[test]
fn it_changes_only_its_two_folders() {
    if !can_run() {
        return;
    }
    let service = Service::new();
    let config = path(&service.access.config_file);
    for launcher in &launchers() {
        service.assert_blocked(
            launcher,
            "write",
            &[
                ".bashrc",
                ".ssh/authorized_keys",
                ".config/ruvi/config.toml",
                "code/other/secret.txt",
                "code/mine/main.rs",
                "code/mine/new.rs",
                "code/mine/.git/config",
                "code/mine/.git/HEAD",
                "code/mine/.git/refs/heads/agent",
                "code/mine/.git/objects/planted",
                "code/mine/.git/commondir",
                "code/mine/.git/hooks/pre-commit",
                "ruvi/plugin-services/allowed.toml",
                &config,
                "ruvi/plugin-data/another/state",
                "ruvi/plugin-data/demo/window-state",
                "ruvi/plugin-data/demo/projects/0000/chat",
            ],
        );
        service.assert_blocked(launcher, "mkdir", &["ruvi/plugin-data/demo/projects/1111"]);
        let folders = &service.access.folders;
        service.assert_allowed(
            launcher,
            "write",
            &[
                folders.own().join("state"),
                folders.shared().join("limits"),
                folders.tmp().join("scratch"),
            ],
        );
    }
}

/// A linked worktree's commits are in its repository, which stays as it is.
#[test]
fn in_a_linked_worktree_it_reads_the_repository_and_changes_nothing() {
    if !can_run() {
        return;
    }
    let service = Service::open("code/linked", &[Capability::ProjectRead]);
    let at = |name: &str| service.home.join(name);
    for launcher in &launchers() {
        let read = ["code/linked/main.rs", "code/mine/.git/HEAD"];
        service.assert_allowed(launcher, "read", &read.map(at));
        service.assert_blocked(launcher, "read", &["code/mine/main.rs"]);
        service.assert_blocked(
            launcher,
            "write",
            &[
                "code/linked/main.rs",
                "code/mine/.git/config",
                "code/mine/.git/objects/planted",
                "code/mine/.git/worktrees/linked/commondir",
            ],
        );
    }
}

/// The sockets of the session (D-Bus, the ssh agent) and the network.
#[test]
fn it_reaches_no_socket_and_no_network() {
    if !can_run() {
        return;
    }
    let service = Service::new();
    let bus = service.home.join("bus");
    let _bus = UnixListener::bind(&bus).unwrap();
    let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = tcp.local_addr().unwrap().port();
    let Some(launcher) = layered() else { return };
    service.assert_blocked(&launcher, "connect_unix", &["bus"]);
    let code = service.verdict(&launcher, &format!("connect_tcp:127.0.0.1:{port}"));
    assert!(blocked(code), "TCP: {code}");
    let code = service.verdict(&launcher, "unshare_user:");
    assert!(blocked(code), "a sandbox of its own: {code}");
}

#[test]
fn it_listens_only_in_its_own_folder() {
    if !can_run() {
        return;
    }
    let service = Service::new();
    let folders = &service.access.folders;
    for launcher in &launchers() {
        let own = folders.own().join("s.sock");
        let _ = std::fs::remove_file(&own);
        service.assert_allowed(launcher, "bind_unix", &[own]);
        let shared = path(&folders.shared().join("s.sock"));
        service.assert_blocked(launcher, "bind_unix", &[&shared, "code/mine/s.sock"]);
    }
}

/// Agents build and test in the service's own folder. What another service
/// can write never runs.
#[test]
fn it_runs_what_it_builds_in_its_own_folder_only() {
    if !can_run() || !needs::available(&[Need::RunFromTemp]) {
        return;
    }
    let service = Service::new();
    let folders = &service.access.folders;
    let program = |dir: &Path| {
        let to = dir.join("built");
        std::fs::copy("/bin/true", &to).unwrap();
        to
    };
    let own = program(folders.own());
    let shared = path(&program(folders.shared()));
    let project = path(&program(&service.home.join("code/mine")));
    for launcher in &launchers() {
        service.assert_allowed(launcher, "run", std::slice::from_ref(&own));
        service.assert_blocked(launcher, "run", &[&shared, &project]);
    }
}

/// Why: a sandbox doesn't take away what is open already, and the terminal
/// can leave a file open in all that it starts.
#[test]
fn it_does_not_run_with_a_file_that_somebody_left_open() {
    if !can_run() {
        return;
    }
    let service = Service::new();
    let me = std::env::current_exe().unwrap();
    for launcher in &launchers() {
        let line = launcher
            .service_command_line(&service.policy, &me)
            .unwrap_or_else(|| launcher.command_line(&service.policy, &me));
        let out = Command::new("/bin/sh")
            .args(["-c", "exec 7<\"$0\"; exec \"$@\""])
            .arg(service.home.join(".ssh/id_ed25519"))
            .args(line)
            .args([PROBE_TEST, "--exact", "--nocapture"])
            .env(PROBE_ENV, "read:/proc/self/fd/7")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && said.contains("file 7"), "{said}");
    }
}

/// Why: bubblewrap ends with Ruvi only some moments after its start. When Ruvi
/// is killed before, the service would run with nobody to end it.
#[test]
fn it_does_not_run_once_ruvi_is_gone() {
    if !can_run() {
        return;
    }
    // This process holds the lock of the file that they share.
    let own = tempfile::tempdir().unwrap();
    let ruvi = own.path().join("ruvi");
    std::fs::copy(env!("CARGO_BIN_EXE_ruvi"), &ruvi).unwrap();
    let service = Service::new();
    let lives = sign_of_life(&ruvi).unwrap();
    for launcher in launchers() {
        let launcher = SandboxLauncher {
            trampoline: ruvi.clone(),
            ..launcher
        };
        assert_eq!(service.verdict(&launcher, "noop:"), ALLOWED);
    }
    drop(lives);
    // Another sandbox that looks at the same moment is no sign of Ruvi.
    let looks = File::open(&ruvi).unwrap();
    looks.lock_shared().unwrap();
    let me = std::env::current_exe().unwrap();
    for launcher in launchers() {
        let launcher = SandboxLauncher {
            trampoline: ruvi.clone(),
            ..launcher
        };
        let line = launcher.command_line(&service.policy, &me);
        let out = Command::new(&line[0]).args(&line[1..]).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && said.contains("is gone"), "{said}");
    }
}

#[test]
fn it_reads_the_look_of_the_terminal_only_when_allowed() {
    if !can_run() {
        return;
    }
    let look = [
        ".config/alacritty/alacritty.toml",
        ".local/share/fonts/font.ttf",
    ];
    let without = Service::new();
    let with = Service::open("code/mine", &[Capability::TerminalLook]);
    let files = look.map(|file| with.home.join(file));
    for launcher in &launchers() {
        without.assert_blocked(launcher, "read", &look);
        with.assert_allowed(launcher, "read", &files);
        with.assert_blocked(launcher, "write", &look);
        with.assert_blocked(launcher, "read", &[".bashrc", ".ssh/id_ed25519"]);
    }
}
