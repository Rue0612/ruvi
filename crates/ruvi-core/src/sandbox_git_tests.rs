//! Tests of how Ruvi finds a project's Git repository, and of which `.git`
//! layouts it refuses.

use super::*;
use crate::plugin_api::Capability;
use crate::sandbox::{OwnFiles, PluginSandbox, Refused, SandboxPolicy, check_grant};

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

/// Why: only the first level of a writable folder can't be moved while
/// something in it is kept read-only. Deeper, the folder above the repository
/// could be renamed, and another one made in its place.
#[test]
fn a_repository_deep_inside_its_worktree_refuses_the_grant() {
    let fx = Fixture::new();
    let root = fx.path("feature");
    let common = root.join("deep/bare");
    fake_git_dir(&common);
    link_worktree(&common, "feature", &root);
    let refused = fx.try_policy(&root, &[Capability::ProjectWrite]);
    let refused = refused.unwrap_err();
    assert!(matches!(&refused, Refused::GitData), "{refused}");
    let project = ProjectRoot::new(&root);
    let own_files = OwnFiles::default();
    let check = |capability| check_grant(capability, &project, &fx.data(), &own_files);
    assert!(check(Capability::ProjectWrite).is_err());

    assert!(check(Capability::ProjectRead).is_ok());
    let policy = fx.policy(&root, &[Capability::ProjectRead]);
    assert!(policy.read.contains(&root) && !policy.write.contains(&root));
}

/// Why: the user's Git goes where a `.git` file says, and runs programs that
/// the data there names. Only `.git` itself would be kept.
#[cfg(unix)]
#[test]
fn a_plugin_only_reads_a_project_that_holds_git_data_or_is_in_it() {
    let fx = Fixture::new();
    let project = |name: &str, target: &str| {
        let root = fx.path(name);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(GIT_DIR), format!("{GITDIR_PREFIX} {target}\n")).unwrap();
        root
    };
    let hub = project("hub", "./.bare");
    fake_git_dir(&hub.join(".bare"));
    // A plugin could make it.
    let gone = project("gone", "not/there");
    let link = |from: &Path, to: &Path| std::os::unix::fs::symlink(to, from).unwrap();
    // Git goes through a link that the plugin could replace.
    let common = fx.path("main").join(GIT_DIR);
    fake_git_dir(&common);
    let linked = fx.path("linked");
    link_worktree(&common, "linked", &linked);
    link(&linked.join("lk"), &fx.path("main"));
    project("linked", "lk/.git/worktrees/linked");
    let around = project("around", "lk/../.git/worktrees/x");
    link(&around.join("lk"), &fx.path("main/.git"));
    let bare = fx.path("bare.git");
    fake_git_dir(&bare);
    std::fs::create_dir_all(bare.join("refs")).unwrap();
    std::fs::create_dir_all(bare.join("worktrees/x")).unwrap();
    // A folder on the way that the plugin could replace with a link.
    let through = project("through", "sub/../../main/.git");
    std::fs::create_dir_all(through.join("sub")).unwrap();
    // Git's data can lead on, too.
    let shared = fx.path("shared");
    fake_git_dir(&shared.join(GIT_DIR));
    std::fs::write(shared.join(".git/commondir"), "../data").unwrap();
    let config = fx.path("config");
    fake_git_dir(&config.join(GIT_DIR));
    std::fs::write(config.join("cfg"), "").unwrap();
    link(&config.join(".git/config"), Path::new("../cfg"));
    // The same through links that are not in the project, or that go on.
    let outside = project("outside", "../out/cur/.git");
    std::fs::create_dir_all(fx.path("out")).unwrap();
    link(&fx.path("out/cur"), Path::new("../outside/cur"));
    link(&outside.join("cur"), Path::new("../main"));
    let folder = project("folder", "../out/main/.git");
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    link(&fx.path("out/main"), Path::new("../folder/sub/../../main"));
    let on = fx.path("on");
    fake_git_dir(&on.join(GIT_DIR));
    std::fs::create_dir_all(on.join("sub")).unwrap();
    std::fs::write(fx.path("cfg"), "").unwrap();
    link(&on.join(".git/config"), Path::new("../sub/../../cfg"));
    let endless = project("endless", "../out/loop");
    link(&fx.path("out/loop"), Path::new("loop"));
    // Another process has another folder there.
    let process = project("process", "/proc/self/cwd/data");
    // A worktree where its repository's data is.
    let hooks = fx.path("bare.git/Hooks/x");
    link_worktree(&bare, "hooks", &hooks);
    let admin = project("admin", "../adm");
    fake_git_dir(&fx.path("adm"));
    std::fs::write(fx.path("adm/commondir"), "../admin/x").unwrap();
    // Git reads these in its own way.
    let spaces = project("spaces", " ../main/.git");
    let lines = project("lines", "../main/.git\nx");
    let long = project("long", &format!("../main/.git{}", "\n".repeat(9000)));
    let bytes = project("bytes", "");
    std::fs::write(bytes.join(GIT_DIR), b"gitdir: \xff").unwrap();
    for root in [
        hub,
        gone,
        linked,
        around,
        bare.join("worktrees/x"),
        bare,
        through,
        shared,
        config,
        outside,
        folder,
        on,
        endless,
        process,
        hooks,
        admin,
        spaces,
        lines,
        long,
        bytes,
    ] {
        let refused = fx.try_policy(&root, &[Capability::ProjectWrite]);
        assert!(
            matches!(refused, Err(Refused::GitData)),
            "{}",
            root.display()
        );
        let policy = fx.policy(&root, &[Capability::ProjectRead]);
        assert!(policy.read.contains(&root) && !policy.write.contains(&root));
    }

    // Data somewhere else is not the plugin's to change: a submodule, and a
    // worktree in the folder of its bare repository.
    fake_git_dir(&common.join("modules/sub"));
    let submodule = project("main/sub", "../.git/modules/sub");
    let beside = fx.path("bare.git/wt");
    link_worktree(&fx.path("bare.git"), "wt", &beside);
    // Links between other folders, and to data that isn't there.
    let work = project("work", "../main/.git");
    link(&common.join("config"), &fx.path("cfg"));
    let nowhere = project("nowhere", "../not/there");
    for root in [submodule, beside, work, nowhere] {
        let policy = fx.policy(&root, &[Capability::ProjectWrite]);
        assert!(policy.write.contains(&root), "{}", root.display());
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
    std::fs::write(not_git.join(GIT_DIR), format!("{GITDIR_PREFIX} ../data\n")).expect("w");
    roots.push(not_git);

    let redirected = fx.path("redirected");
    fake_git_dir(&redirected.join(GIT_DIR));
    std::fs::write(
        redirected.join(GIT_DIR).join(COMMONDIR_FILE),
        b"../../data\n",
    )
    .expect("w");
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

/// Multi-line or NUL-containing pointer files (`.git`, `commondir`, `gitdir`)
/// are rejected by `GitDirs::find` and `GitDirs::find_linked_worktree`.
#[test]
fn multiline_and_nul_pointers_are_rejected() {
    let fx = Fixture::new();
    let main_git = fx.path("main").join(GIT_DIR);
    fake_git_dir(&main_git);

    let cases: &[(&str, &str, Vec<u8>)] = &[
        (
            "dotgit-multiline",
            GIT_DIR,
            format!(
                "{GITDIR_PREFIX} {}\nextra\n",
                main_git
                    .join(GIT_WORKTREES_DIR)
                    .join("dotgit-multiline")
                    .display()
            )
            .into_bytes(),
        ),
        (
            "dotgit-nul",
            GIT_DIR,
            format!(
                "{GITDIR_PREFIX} {}\0\n",
                main_git
                    .join(GIT_WORKTREES_DIR)
                    .join("dotgit-nul")
                    .display()
            )
            .into_bytes(),
        ),
        (
            "commondir-multiline",
            COMMONDIR_FILE,
            b"../..\nextra\n".to_vec(),
        ),
        ("commondir-nul", COMMONDIR_FILE, b"../..\0\n".to_vec()),
        (
            "backptr-multiline",
            GITDIR_FILE,
            format!(
                "{}\nextra\n",
                fx.path("backptr-multiline").join(GIT_DIR).display()
            )
            .into_bytes(),
        ),
        (
            "backptr-nul",
            GITDIR_FILE,
            format!("{}\0\n", fx.path("backptr-nul").join(GIT_DIR).display()).into_bytes(),
        ),
    ];

    for (name, target_file, content) in cases {
        let wt = fx.path(name);
        link_worktree(&main_git, name, &wt);
        let admin = main_git.join(GIT_WORKTREES_DIR).join(name);
        let path = if *target_file == GIT_DIR {
            wt.join(GIT_DIR)
        } else {
            admin.join(target_file)
        };
        std::fs::write(&path, content).expect("write malformed pointer");
        assert_eq!(GitDirs::find(&ProjectRoot::new(&wt)), None, "{name}");
        assert_eq!(GitDirs::find_linked_worktree(&wt), None, "{name}");
        if *target_file == GIT_DIR {
            let refused = fx.try_policy(&wt, &[Capability::ProjectWrite]);
            assert!(matches!(refused, Err(Refused::GitData)), "{name}");
        }
    }
}
