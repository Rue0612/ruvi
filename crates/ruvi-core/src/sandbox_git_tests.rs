//! Tests of the `git-write` allow list: what it opens in the project's git
//! directory, how it finds the repository of a linked worktree, and which
//! `.git` layouts it refuses.

use std::ffi::OsString;

use super::*;
use crate::plugin_api::Capability;
use crate::sandbox::bwrap::{BWRAP_BIND_TRY, BWRAP_RO_BIND_TRY};
use crate::sandbox::{
    GIT_CONFIG_FILE, GIT_HOOKS_DIR, OwnFiles, PluginSandbox, ProjectRoot, Refused,
};

/// A temporary directory holding a project, a plugin data directory and,
/// for linked worktrees, places outside both.
struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let fixture = Self { dir };
        std::fs::create_dir_all(fixture.data()).expect("mkdir data");
        fixture
    }

    /// Canonical path of `name` inside the fixture.
    fn path(&self, name: &str) -> PathBuf {
        std::fs::canonicalize(self.dir.path())
            .expect("canonical tempdir")
            .join(name)
    }

    fn data(&self) -> PathBuf {
        self.path("data")
    }

    fn policy(&self, root: &Path, granted: &[Capability]) -> SandboxPolicy {
        self.try_policy(root, granted).expect("a policy")
    }

    fn try_policy(&self, root: &Path, granted: &[Capability]) -> Result<SandboxPolicy, Refused> {
        let data = self.data();
        PluginSandbox {
            source: Path::new("/src"),
            data_dir: &data,
            root: Some(&ProjectRoot::new(root)),
            granted,
            own_files: &OwnFiles::default(),
            program: Path::new("/nonexistent/prog"),
            path_var: None,
            home: None,
        }
        .policy()
    }
}

/// Makes `git_dir` look like a git directory, with hooks and a config.
fn fake_git_dir(git_dir: &Path) {
    for dir in [GIT_OBJECTS_DIR, "refs", "logs", GIT_HOOKS_DIR] {
        std::fs::create_dir_all(git_dir.join(dir)).expect("mkdir");
    }
    std::fs::write(git_dir.join(GIT_HEAD_FILE), b"ref: refs/heads/main\n").expect("HEAD");
    std::fs::write(git_dir.join(GIT_CONFIG_FILE), b"[core]\n").expect("config");
}

/// Registers the linked worktree `checkout` in `common` under `name`, and
/// writes its `.git` file, like `git worktree add` does.
fn link_worktree(common: &Path, name: &str, checkout: &Path) {
    let admin = common.join(GIT_WORKTREES_DIR).join(name);
    std::fs::create_dir_all(&admin).expect("mkdir admin");
    std::fs::create_dir_all(checkout).expect("mkdir checkout");
    std::fs::write(admin.join(COMMONDIR_FILE), b"../..\n").expect("commondir");
    let dot_git = checkout.join(GIT_DIR);
    std::fs::write(admin.join(GITDIR_FILE), format!("{}\n", dot_git.display())).expect("gitdir");
    std::fs::write(&dot_git, format!("{GITDIR_PREFIX} {}\n", admin.display())).expect(".git");
}

fn bind_of(args: &[OsString], path: &Path) -> Option<(String, usize)> {
    args.windows(3)
        .position(|w| (w[0] == BWRAP_RO_BIND_TRY || w[0] == BWRAP_BIND_TRY) && w[1] == path)
        .map(|i| (args[i].to_string_lossy().into_owned(), i))
}

/// `git-write` makes only the data directories of `.git` writable: the git
/// directory itself (where `commondir`, `config` and `hooks/` live) stays
/// read-only, with Landlock alone and inside bubblewrap.
#[test]
fn git_write_opens_only_the_data_directories() {
    let fx = Fixture::new();
    let root = fx.path("project");
    let git = root.join(GIT_DIR);
    fake_git_dir(&git);

    let alone = fx.policy(&root, &[Capability::GitWrite]);
    assert!(alone.read.contains(&git));
    assert!(!alone.write.contains(&git), "{:?}", alone.write);
    assert!(!alone.write.contains(&root));
    for dir in GIT_WRITABLE_DIRS {
        assert!(alone.write.contains(&git.join(dir)), "{dir}");
    }
    assert!(alone.protected.contains(&git));
    assert_eq!(alone.protected_only_with_bubblewrap(), Vec::<&Path>::new());

    let with_project = fx.policy(&root, &[Capability::ProjectWrite, Capability::GitWrite]);
    assert!(with_project.write.contains(&root));
    assert_eq!(
        with_project.protected_only_with_bubblewrap(),
        [git.as_path()]
    );
    let args = with_project.bubblewrap_args(Path::new("/opt/ruvi"));
    let (root_flag, root_at) = bind_of(&args, &root).expect("project bind");
    let (git_flag, git_at) = bind_of(&args, &git).expect(".git bind");
    let objects = git.join(GIT_OBJECTS_DIR);
    let (objects_flag, objects_at) = bind_of(&args, &objects).expect("objects bind");
    assert_eq!(root_flag, BWRAP_BIND_TRY);
    assert_eq!(git_flag, BWRAP_RO_BIND_TRY);
    assert_eq!(objects_flag, BWRAP_BIND_TRY);
    assert!(root_at < git_at && git_at < objects_at, "parents first");
    assert!(bind_of(&args, &git.join(GIT_HOOKS_DIR)).is_none());
}

/// The admin directories of the user's own linked worktrees stay read-only
/// inside the writable `worktrees/`; those of worktrees checked out in the
/// plugin's data directory, present or already deleted, stay writable.
#[test]
fn git_write_keeps_the_users_worktrees_read_only() {
    let fx = Fixture::new();
    let root = fx.path("project");
    let git = root.join(GIT_DIR);
    fake_git_dir(&git);
    link_worktree(&git, "mine", &fx.path("elsewhere/mine"));
    link_worktree(&git, "agent", &fx.data().join("agent"));
    link_worktree(&git, "gone", &fx.data().join("gone"));
    std::fs::remove_dir_all(fx.data().join("gone")).expect("delete checkout");

    let policy = fx.policy(&root, &[Capability::GitWrite]);
    let worktrees = git.join(GIT_WORKTREES_DIR);
    assert!(policy.protected.contains(&worktrees.join("mine")));
    assert!(!policy.protected.contains(&worktrees.join("agent")));
    assert!(!policy.protected.contains(&worktrees.join("gone")));
    assert_eq!(
        policy.protected_only_with_bubblewrap(),
        [worktrees.join("mine").as_path()]
    );
    let args = policy.bubblewrap_args(Path::new("/opt/ruvi"));
    let (flag, rw_at) = bind_of(&args, &worktrees).expect("worktrees bind");
    assert_eq!(flag, BWRAP_BIND_TRY);
    let (flag, ro_at) = bind_of(&args, &worktrees.join("mine")).expect("mine bind");
    assert_eq!(flag, BWRAP_RO_BIND_TRY);
    assert!(rw_at < ro_at);
}

/// In a project that is itself a linked worktree, `git-write` follows its
/// `.git` file to the main repository, keeps that file and the worktree's
/// own admin directory read-only, and opens the repository's data dirs.
#[test]
fn git_write_follows_a_linked_worktree_to_its_repository() {
    let fx = Fixture::new();
    let main_git = fx.path("main").join(GIT_DIR);
    fake_git_dir(&main_git);
    let root = fx.path("feature");
    link_worktree(&main_git, "feature", &root);
    assert_eq!(
        GitDirs::find(&ProjectRoot::new(&root)),
        Some(GitDirs {
            common: main_git.clone()
        })
    );

    let policy = fx.policy(&root, &[Capability::ProjectWrite, Capability::GitWrite]);
    assert!(policy.protected.contains(&root.join(GIT_DIR)));
    assert!(policy.read.contains(&main_git));
    assert!(policy.write.contains(&main_git.join(GIT_OBJECTS_DIR)));
    assert!(policy.protected.contains(&main_git));
    let own_admin = main_git.join(GIT_WORKTREES_DIR).join("feature");
    assert!(policy.protected.contains(&own_admin));

    // A relative `gitdir:` line (`worktree.useRelativePaths`) works too.
    std::fs::write(
        root.join(GIT_DIR),
        format!("{GITDIR_PREFIX} ../main/.git/worktrees/feature\n"),
    )
    .expect("relative .git");
    assert!(GitDirs::find(&ProjectRoot::new(&root)).is_some());
}

/// `.git` layouts that do not check out get nothing from `git-write`: a
/// `.git` file whose target does not point back, lies outside a
/// repository's `worktrees/` or is no git directory, a `.git` directory
/// with its own `commondir`, a symlink and a missing `.git`. With
/// `project-write` the `.git` entry itself stays read-only, and a link, which
/// can't be kept read-only, refuses the grant.
#[test]
fn git_write_refuses_a_git_dir_that_does_not_check_out() {
    let fx = Fixture::new();
    let main_git = fx.path("main").join(GIT_DIR);
    fake_git_dir(&main_git);
    let mut roots = Vec::new();

    let stray = fx.path("stray");
    link_worktree(&main_git, "stray", &stray);
    let admin = main_git.join(GIT_WORKTREES_DIR).join("stray");
    std::fs::write(admin.join(GITDIR_FILE), b"/somewhere/else/.git\n").expect("gitdir");
    roots.push(stray);

    let outside = fx.path("outside");
    let fake_admin = fx.path("not-worktrees/x");
    std::fs::create_dir_all(&fake_admin).expect("mkdir");
    std::fs::create_dir_all(&outside).expect("mkdir");
    std::fs::write(fake_admin.join(COMMONDIR_FILE), b"../../main/.git\n").expect("commondir");
    let dot_git = outside.join(GIT_DIR);
    std::fs::write(
        fake_admin.join(GITDIR_FILE),
        format!("{}\n", dot_git.display()),
    )
    .expect("w");
    std::fs::write(
        &dot_git,
        format!("{GITDIR_PREFIX} {}\n", fake_admin.display()),
    )
    .expect("w");
    roots.push(outside);

    let not_git = fx.path("not-git");
    std::fs::create_dir_all(&not_git).expect("mkdir");
    std::fs::write(not_git.join(GIT_DIR), format!("{GITDIR_PREFIX} /etc\n")).expect("w");
    roots.push(not_git);

    let redirected = fx.path("redirected");
    fake_git_dir(&redirected.join(GIT_DIR));
    std::fs::write(redirected.join(GIT_DIR).join(COMMONDIR_FILE), b"/tmp\n").expect("w");
    roots.push(redirected);

    #[cfg(unix)]
    {
        let linked = fx.path("linked");
        std::fs::create_dir_all(&linked).expect("mkdir");
        std::os::unix::fs::symlink(&main_git, linked.join(GIT_DIR)).expect("symlink");
        roots.push(linked);
    }

    // The `.git` file of another worktree, by content.
    let copied = fx.path("copied");
    link_worktree(&main_git, "users", &fx.path("users"));
    std::fs::create_dir_all(&copied).expect("mkdir");
    std::fs::copy(fx.path("users").join(GIT_DIR), copied.join(GIT_DIR)).expect("copy");
    roots.push(copied);

    let plain = fx.path("plain");
    std::fs::create_dir_all(&plain).expect("mkdir");
    roots.push(plain);

    for root in &roots {
        assert_eq!(
            GitDirs::find(&ProjectRoot::new(root)),
            None,
            "{}",
            root.display()
        );
        let alone = fx.policy(root, &[Capability::GitWrite]);
        let opened = alone
            .write
            .iter()
            .any(|w| w.starts_with(fx.path("")) && w != &fx.data());
        assert!(!opened, "{}: {:?}", root.display(), alone.write);
        let both = [Capability::ProjectWrite, Capability::GitWrite];
        if root.join(GIT_DIR).is_symlink() {
            assert!(fx.try_policy(root, &both).is_err());
            continue;
        }
        let with_project = fx.policy(root, &both);
        assert!(with_project.protected.contains(&root.join(GIT_DIR)));
    }
}

/// Ruvi creates `.git/worktrees` before a `git-write` plugin starts, since
/// the plugin cannot create it in the read-only `.git`; outside a
/// repository it creates nothing.
#[test]
fn prepare_git_write_creates_the_worktrees_dir() {
    let fx = Fixture::new();
    let root = fx.path("project");
    fake_git_dir(&root.join(GIT_DIR));
    prepare_git_write(&ProjectRoot::new(&root)).expect("prepare");
    assert!(root.join(GIT_DIR).join(GIT_WORKTREES_DIR).is_dir());

    let plain = fx.path("plain");
    std::fs::create_dir_all(&plain).expect("mkdir");
    prepare_git_write(&ProjectRoot::new(&plain)).expect("prepare outside a repository");
    assert!(!plain.join(GIT_DIR).exists());
}
