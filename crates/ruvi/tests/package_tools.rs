//! Package commands run `git` and `cargo` on their own: the folder Ruvi was
//! started in, and the repository of the `git` command that opened it as an
//! editor, must not change what they do.
#![cfg(unix)]

#[path = "../../test-support/needs.rs"]
mod needs;

use needs::Need;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

const RUVI_BIN: &str = env!("CARGO_BIN_EXE_ruvi");
const PLUGIN: &str = "demo";

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A repository with one commit, tagged `tag`.
fn repo(dir: &Path, tag: &str) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "--quiet", "--initial-branch=main"]);
    fs::write(dir.join("tag"), tag).unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "--quiet", "-m", tag]);
    git(dir, &["tag", tag]);
}

struct World {
    tmp: TempDir,
}

impl World {
    /// A home whose config wants [`PLUGIN`] from a local repository at `v1.0.0`.
    fn new() -> Self {
        let world = Self {
            tmp: tempfile::tempdir().unwrap(),
        };
        repo(&world.path("plugin"), "v1.0.0");
        world.write(
            "config/ruvi/config.toml",
            &format!(
                "[plugin.{PLUGIN}]\nurl = \"{}\"\nversion = \">=1\"\n",
                world.path("plugin").display()
            ),
        );
        world
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.tmp.path().join(rel)
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.path(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn ruvi(&self, cwd: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new(RUVI_BIN);
        cmd.args(args)
            .current_dir(cwd)
            .env("HOME", self.tmp.path())
            .env("XDG_CONFIG_HOME", self.path("config"))
            .env("XDG_DATA_HOME", self.path("data"))
            .env("XDG_STATE_HOME", self.path("state"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null");
        cmd
    }

    /// The `tag` file of the installed plugin's source.
    fn installed_tag(&self, out: &Output) -> String {
        let source = self.path(&format!("data/ruvi/plugins/{PLUGIN}/source/tag"));
        fs::read_to_string(source).unwrap_or_else(|e| panic!("{e}: {out:?}"))
    }
}

#[test]
fn the_open_folders_git_config_does_not_change_where_plugins_come_from() {
    let world = World::new();
    repo(&world.path("other"), "v9.0.0");
    let project = world.path("project");
    repo(&project, "v0.1.0");
    let key = format!("url.{}.insteadOf", world.path("other").display());
    let url = world.path("plugin").display().to_string();
    git(&project, &["config", &key, &url]);

    let out = world
        .ruvi(&project, &["--install-plugin", PLUGIN])
        .output()
        .unwrap();
    assert_eq!(world.installed_tag(&out), "v1.0.0", "{out:?}");
}

/// `git commit` in a linked worktree starts its editor with `GIT_DIR` set.
#[test]
fn installing_from_a_git_commit_editor_leaves_that_repository_alone() {
    let world = World::new();
    let project = world.path("project");
    repo(&project, "v0.1.0");
    let head = git(&project, &["rev-parse", "HEAD"]);

    let out = world
        .ruvi(&project, &["--install-plugin", PLUGIN])
        .env("GIT_DIR", project.join(".git"))
        .env("GIT_INDEX_FILE", project.join(".git/index"))
        .output()
        .unwrap();
    assert_eq!(world.installed_tag(&out), "v1.0.0", "{out:?}");
    assert_eq!(git(&project, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&project, &["symbolic-ref", "--short", "HEAD"]), "main");
    assert_eq!(git(&project, &["status", "--porcelain"]), "");
}

/// rustup's `cargo` obeys the `rust-toolchain.toml` of the folder it starts in.
#[test]
fn cargo_does_not_start_in_the_open_folder() {
    if !needs::available(&[Need::RunFromTemp]) {
        return;
    }
    let world = World::new();
    world.write(
        "config/ruvi/servers.toml",
        "[[server]]\nname = \"demo\"\nversion = \"1.0.0\"\nlanguages = [\"demo\"]\n\
         command = [\"demo\"]\n[server.cargo]\ncrate = \"demo\"\nversion = \"1.0.0\"\n",
    );
    let log = world.path("cargo-cwd");
    world.write("bin/cargo", "#!/bin/sh\npwd > \"$CARGO_CWD_LOG\"\n");
    fs::set_permissions(world.path("bin/cargo"), fs::Permissions::from_mode(0o755)).unwrap();
    let project = world.path("project");
    fs::create_dir_all(&project).unwrap();

    let out = world
        .ruvi(&project, &["--install-server", "demo"])
        .env("PATH", world.path("bin"))
        .env("CARGO_CWD_LOG", &log)
        .output()
        .unwrap();
    let cwd = fs::read_to_string(&log).unwrap_or_else(|e| panic!("{e}: {out:?}"));
    let data = world.path("data").canonicalize().unwrap();
    assert!(Path::new(cwd.trim()).starts_with(data), "{cwd}");
}
