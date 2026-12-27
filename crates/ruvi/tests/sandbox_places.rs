//! End-to-end Linux tests of what the plugin host promises about folders: a
//! plugin changes only the project's own folder, its data directory and the
//! repository's data, on every start. Each runs with Landlock alone and, when
//! it is installed (always in CI), inside bubblewrap.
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

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use needs::Need;
use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::{
    LISTEN_LOCAL_FLAG, ProjectRoot, SANDBOX_EXEC_FLAG, SandboxLauncher, WRITE_FLAG,
};
use ruvi_protocols::plugin::CommandRunParams;
use ruvi_protocols::plugin_host::{
    HostEvent, HostOptions, Launch, PluginDef, PluginHost, RestartPolicy,
};
use sandbox_support::{World, landlock_abi, launchers, path};

const ANSWER_TIMEOUT: Duration = Duration::from_secs(20);
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const BACKOFF: Duration = Duration::from_millis(20);

/// Runs `do.sh` of its data directory for each command, and answers `done`
/// or `failed`.
const PLUGIN: &str = r#"
send() { printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1"; }
while true; do
  len=0
  while IFS= read -r line; do
    line=$(printf '%s' "$line" | tr -d '\r')
    [ -z "$line" ] && break
    case "$line" in Content-Length:*) len=${line#*: } ;; esac
  done
  [ "$len" -gt 0 ] || exit 0
  MSG=$(head -c "$len")
  id=$(printf '%s' "$MSG" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$MSG" in
    *'"method":"initialize"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":1}}" ;;
    *'"method":"command/run"'*)
      if sh "$1/do.sh" >/dev/null 2>&1; then said=done; else said=failed; fi
      [ -e "$1/stop" ] && exit 1
      send "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32000,\"message\":\"$said\"}}" ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

/// A plugin that the real plugin host starts, and starts again.
struct Plugin {
    host: PluginHost,
    data: PathBuf,
}

impl Plugin {
    fn new(launcher: SandboxLauncher, world: &World, root: &Path, granted: &[Capability]) -> Self {
        let source = world.data.with_file_name("source");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("run.sh"), PLUGIN).unwrap();
        let options = HostOptions {
            restart: RestartPolicy {
                backoff_initial: BACKOFF,
                backoff_max: BACKOFF,
                ..HostOptions::default().restart
            },
            ..HostOptions::default()
        };
        let mut host = PluginHost::new(options, Arc::new(|| {}));
        host.register(PluginDef {
            launch: Launch {
                name: "demo".to_owned(),
                command: vec!["sh".into(), "run.sh".into(), path(&world.data)],
                cwd: source,
                data_dir: world.data.clone(),
                root: Some(ProjectRoot::new(root)),
                granted: [&[Capability::Exec], granted].concat(),
                sandbox: Some(launcher),
                ..Launch::default()
            },
            activation_events: std::collections::BTreeSet::default(),
            missing: Vec::new(),
        });
        Self {
            host,
            data: world.data.clone(),
        }
    }

    /// Runs `script` in the plugin and returns what the user is told. With
    /// `stop`, the plugin ends after it.
    fn run(&mut self, script: &str, stop: bool) -> String {
        std::fs::write(self.data.join("do.sh"), script).unwrap();
        let _ = std::fs::remove_file(self.data.join("stop"));
        if stop {
            std::fs::write(self.data.join("stop"), "").unwrap();
        }
        std::thread::sleep(BACKOFF * 2);
        self.host.run_command(
            "demo",
            CommandRunParams {
                name: "Demo".to_owned(),
                args: String::new(),
                range: None,
            },
        );
        let deadline = Instant::now() + ANSWER_TIMEOUT;
        while Instant::now() < deadline {
            for event in self.host.poll() {
                if let HostEvent::CommandFinished { result, .. } = event {
                    return result.expect_err("the plugin always answers an error");
                }
            }
            std::thread::sleep(POLL_INTERVAL);
        }
        panic!("the plugin did not answer");
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        self.host.shutdown();
    }
}

fn can_run() -> bool {
    needs::available(&[Need::NestedSandbox]) && landlock_abi().is_some()
}

/// Runs inside the sandbox when the probe variable is set; no-op otherwise.
#[test]
fn probe() {
    sandbox_support::run_probe();
}

/// The policy holds until the plugin runs: when a folder isn't the one Ruvi
/// checked, nothing runs, also when bubblewrap mounted the other one.
#[test]
fn nothing_runs_when_a_folder_changed_after_the_check() {
    if !can_run() {
        return;
    }
    let write = [Capability::ProjectWrite];
    for launcher in launchers() {
        for (granted, changed) in [
            (&write[..], ""),
            (&[Capability::ProjectRead], ""),
            (&write, ".git"),
            (&write, "new/.git"),
            (&write, "gone/.git"),
        ] {
            let mut world = World::new();
            if changed.starts_with("new") {
                // No `.git` yet when Ruvi looks.
                world.project = world.project.join("new");
                std::fs::create_dir(&world.project).unwrap();
            } else {
                std::fs::create_dir(world.project.join(".git")).unwrap();
            }
            let mark = world.data.join("ran");
            let action = format!("write:{}", path(&mark));
            let mut command = world.command(&launcher, granted, &action);
            let place = match changed {
                "" => world.project.clone(),
                _ => world.project.join(".git"),
            };
            if place.exists() {
                std::fs::rename(&place, world.outside.join("old")).unwrap();
            }
            if !changed.starts_with("gone") {
                std::fs::create_dir(&place).unwrap();
            }
            let output = command.output().unwrap();
            let told = String::from_utf8_lossy(&output.stderr);
            assert!(told.contains("no longer the same"), "{changed}: {told}");
            assert!(!mark.exists(), "{changed}");
        }
    }
}

/// The trampoline opens nothing for writing that Ruvi didn't check.
#[test]
fn an_unchecked_writable_path_is_refused() {
    if !can_run() {
        return;
    }
    let world = World::new();
    for flag in [WRITE_FLAG, LISTEN_LOCAL_FLAG] {
        let output = Command::new(env!("CARGO_BIN_EXE_ruvi"))
            .args([SANDBOX_EXEC_FLAG, flag, &path(&world.project)])
            .args(["--", "/bin/true"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{flag}");
        let told = String::from_utf8_lossy(&output.stderr);
        assert!(told.contains("no longer the same"), "{flag}: {told}");
    }
}

/// A plugin that starts again gets the folder the user opened, or doesn't
/// start.
#[test]
fn a_restart_gets_the_same_project_or_nothing() {
    if !can_run() {
        return;
    }
    for launcher in launchers() {
        for granted in [Capability::ProjectWrite, Capability::ProjectRead] {
            let world = World::new();
            let secret = world.outside.join("secret");
            std::fs::write(&secret, "secret").unwrap();
            let root = world.data.join("work/fix");
            std::fs::create_dir_all(&root).unwrap();
            let mut plugin = Plugin::new(launcher.clone(), &world, &root, &[granted]);

            let write = format!("echo x > '{}'", path(&root.join("mine")));
            assert!(plugin.run(&write, true).contains("Demo"));
            assert!(root.join("mine").exists(), "the first start works");
            let answer = plugin.run(&write, false);
            assert!(answer.contains("done"), "so does a restart: {answer}");

            plugin.run("exit 0", true);
            std::fs::rename(&root, world.data.join("old")).unwrap();
            symlink(&world.outside, &root).unwrap();
            let reach = format!(
                "cat '{}/secret' && echo x > '{}/new'",
                path(&root),
                path(&root)
            );
            let answer = plugin.run(&reach, false);
            assert!(!world.outside.join("new").exists(), "{answer}");
            assert!(answer.contains("could not start"), "{answer}");
        }
    }
}

/// A project the user opens through a link of their own works as before.
#[test]
fn a_project_behind_the_users_link_still_works() {
    if !can_run() {
        return;
    }
    for launcher in launchers() {
        let world = World::new();
        let root = world.outside.join("shortcut");
        symlink(&world.project, &root).unwrap();
        let mut plugin = Plugin::new(launcher, &world, &root, &[Capability::ProjectWrite]);
        let write = format!("echo x > '{}'", path(&root.join("mine")));
        for _start in 0..2 {
            let _ = std::fs::remove_file(root.join("mine"));
            plugin.run(&write, true);
            assert!(world.project.join("mine").exists());
        }
    }
}

/// `git-write` opens the repository's own folders and nothing else.
#[test]
fn git_write_opens_only_the_repositorys_own_folders() {
    if !can_run() {
        return;
    }
    for launcher in launchers() {
        let world = World::new();
        let git = world.project.join(".git");
        std::fs::create_dir_all(git.join("objects")).unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        symlink(&world.outside, git.join("refs")).unwrap();
        let granted = [Capability::GitWrite];
        let mut plugin = Plugin::new(launcher, &world, &world.project, &granted);
        let new = world.outside.join("new");
        let answer = plugin.run(&format!("echo x > '{}'", path(&new)), false);
        assert!(!new.exists(), "{answer}");
        assert!(answer.contains("could not start"), "{answer}");
    }
}
