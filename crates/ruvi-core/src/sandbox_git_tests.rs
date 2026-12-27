//! Tests of how Ruvi finds a project's Git repository, and of which `.git`
//! layouts it refuses.

use super::*;
use crate::plugin_api::Capability;
use crate::sandbox::{OwnFiles, PluginSandbox, Refused, SandboxPolicy};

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

/// Makes `git_dir` look like a git directory.
fn fake_git_dir(git_dir: &Path) {
    std::fs::create_dir_all(git_dir.join(GIT_OBJECTS_DIR)).expect("mkdir");
    std::fs::write(git_dir.join(GIT_HEAD_FILE), b"ref: refs/heads/main\n").expect("HEAD");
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

/// The repository of a linked worktree is the one whose record names the
/// project. `project-write` keeps the file that leads there, and opens
/// nothing of the repository.
#[test]
fn a_linked_worktree_leads_to_its_repository() {
    let fx = Fixture::new();
    let main_git = fx.path("main").join(GIT_DIR);
    fake_git_dir(&main_git);
    let root = fx.path("feature");
    link_worktree(&main_git, "feature", &root);
    let found = GitDirs::find(&ProjectRoot::new(&root)).expect("a repository");
    assert_eq!(found.common, main_git);
    assert_eq!(found.repository(), fx.path("main"));

    let policy = fx.policy(&root, &[Capability::ProjectWrite]);
    assert!(policy.protected.contains(&root.join(GIT_DIR)));
    let opened = |path: &PathBuf| path.starts_with(fx.path("main"));
    assert!(!policy.read.iter().chain(&policy.write).any(opened));

    // A relative `gitdir:` line (`worktree.useRelativePaths`) works too.
    std::fs::write(
        root.join(GIT_DIR),
        format!("{GITDIR_PREFIX} ../main/.git/worktrees/feature\n"),
    )
    .expect("relative .git");
    assert!(GitDirs::find(&ProjectRoot::new(&root)).is_some());
}

/// A linked worktree can hold its repository. Then `project-write` keeps that
/// too, at the path the plugin knows.
#[cfg(unix)]
#[test]
fn a_repository_inside_its_worktree_is_kept() {
    let fx = Fixture::new();
    let root = fx.path("feature");
    let common = root.join("bare");
    fake_git_dir(&common);
    link_worktree(&common, "feature", &root);
    let link = fx.path("link");
    std::os::unix::fs::symlink(&root, &link).expect("symlink");
    for opened in [root, link] {
        let policy = fx.policy(&opened, &[Capability::ProjectWrite]);
        assert!(policy.write.contains(&opened));
        assert!(policy.protected.contains(&opened.join(GIT_DIR)));
        assert!(policy.protected.contains(&opened.join("bare")));
    }
}

/// `.git` layouts that do not check out are no repository: a
/// `.git` file whose target does not point back, lies outside a
/// repository's `worktrees/` or is no git directory, a `.git` directory
/// with its own `commondir`, a symlink and a missing `.git`. With
/// `project-write` the `.git` entry itself stays read-only, and a link, which
/// can't be kept read-only, refuses the grant.
#[test]
fn a_git_dir_that_does_not_check_out_is_no_repository() {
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
        let write = [Capability::ProjectWrite];
        if root.join(GIT_DIR).is_symlink() {
            assert!(fx.try_policy(root, &write).is_err());
            continue;
        }
        let with_project = fx.policy(root, &write);
        assert!(with_project.protected.contains(&root.join(GIT_DIR)));
    }
}
