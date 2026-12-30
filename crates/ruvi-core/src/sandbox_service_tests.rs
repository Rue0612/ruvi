//! Tests of what the sandbox of a plugin's service gives and keeps away.

use std::os::unix::fs::{PermissionsExt as _, symlink};

use super::*;
use crate::sandbox::{HOME_LOOK_DIRS, SandboxLauncher, SandboxReport};

struct World {
    _dir: tempfile::TempDir,
    base: PathBuf,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let world = Self { _dir: dir, base };
        for name in [
            "home",
            "plugin-data/demo",
            "plugin-services/demo/1.0.0",
            "plugin-sidecars/demo",
            "project/.git/objects",
        ] {
            std::fs::create_dir_all(world.at(name)).unwrap();
        }
        std::fs::write(world.at("project/.git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(world.at("plugin-services/demo/key.toml"), "").unwrap();
        world
    }

    fn at(&self, name: &str) -> PathBuf {
        self.base.join(name)
    }

    fn folders(&self) -> ServiceFolders {
        ServiceFolders::new(
            &self.at("plugin-data/demo"),
            &ProjectRoot::new(&self.at("project")),
        )
    }

    fn policy_with(
        &self,
        granted: &[Capability],
        path_var: Option<&OsStr>,
    ) -> Result<SandboxPolicy, Refused> {
        let folders = self.folders();
        folders.create()?;
        ServiceSandbox {
            program: &self.at("plugin-services/demo/1.0.0/daemon"),
            installed: &[self.at("plugin-sidecars/demo")],
            files: &[&self.at("plugin-services/demo/key.toml")],
            folders: &folders,
            root: &ProjectRoot::new(&self.at("project")),
            git: GitDirs::find(&ProjectRoot::new(&self.at("project"))).as_ref(),
            granted,
            own_files: &OwnFiles::default(),
            path_var,
            home: Some(&self.at("home")),
        }
        .policy()
    }

    fn policy(&self, granted: &[Capability]) -> SandboxPolicy {
        self.policy_with(granted, None).expect("a policy")
    }
}

#[test]
fn a_service_gets_its_two_folders_and_not_the_ones_beside_them() {
    let world = World::new();
    let folders = world.folders();
    let policy = world.policy(&[]);
    assert_eq!(
        policy.write,
        [
            PathBuf::from("/dev/null"),
            folders.own().to_path_buf(),
            folders.shared().to_path_buf()
        ]
    );
    let data = world.at("plugin-data/demo");
    assert_eq!(folders.shared(), data.join("shared"));
    assert_eq!(
        folders.own().parent(),
        Some(data.join("projects").as_path())
    );
    for path in policy.read.iter().chain(&policy.execute) {
        assert!(!data.starts_with(path), "{}", path.display());
    }
    assert_eq!(policy.listen_local, Vec::<PathBuf>::new());
    assert!(policy.service);
}

#[test]
fn each_project_has_its_own_folder_whatever_link_leads_to_it() {
    let world = World::new();
    let data = world.at("plugin-data/demo");
    std::fs::create_dir(world.at("other")).unwrap();
    symlink(world.at("project"), world.at("link")).unwrap();
    let own = |name: &str| {
        let folders = ServiceFolders::new(&data, &ProjectRoot::new(&world.at(name)));
        folders.own().to_path_buf()
    };
    assert_eq!(own("project"), own("link"));
    assert_ne!(own("project"), own("other"));
    let key = own("project").file_name().unwrap().to_owned();
    assert_eq!(key.len(), 20);
}

#[test]
fn a_service_runs_only_what_was_installed_for_it() {
    let world = World::new();
    let policy = world.policy(&[]);
    for name in ["plugin-services/demo/1.0.0", "plugin-sidecars/demo"] {
        assert!(policy.read.contains(&world.at(name)), "{name}");
        assert!(policy.execute.contains(&world.at(name)), "{name}");
    }
    let config = world.at("plugin-services/demo/key.toml");
    assert!(policy.read.contains(&config));
    assert!(!policy.execute.contains(&PathBuf::from("/usr")));
    let ours = policy.execute.iter().filter(|p| p.starts_with(&world.base));
    // The two folders and the program itself.
    assert_eq!(ours.count(), 3, "{:?}", policy.execute);
}

#[test]
fn the_project_needs_its_grants_and_git_stays_read_only() {
    let world = World::new();
    let project = world.at("project");
    let git = project.join(".git");
    let none = world.policy(&[]);
    assert!(!none.read.iter().any(|p| p.starts_with(&project)));

    let read = world.policy(&[Capability::ProjectRead]);
    assert!(read.read.contains(&project));
    assert!(!read.write.iter().any(|p| p.starts_with(&project)));

    let write = world.policy(&[Capability::ProjectRead, Capability::ProjectWrite]);
    assert!(write.write.contains(&project));
    assert!(write.protected.contains(&git));
}

/// The plugin can write in its data directory, so what it puts there must
/// not lead Ruvi, or the service, somewhere else.
#[test]
fn a_link_planted_in_the_data_directory_is_refused() {
    for planted in ["projects", "shared", "own", "tmp"] {
        let world = World::new();
        let folders = world.folders();
        let target = world.at("home");
        let place = match planted {
            "own" => folders.own().to_path_buf(),
            "tmp" => folders.tmp(),
            name => world.at("plugin-data/demo").join(name),
        };
        std::fs::create_dir_all(place.parent().unwrap()).unwrap();
        symlink(&target, &place).unwrap();
        let refused = world.policy_with(&[], None).unwrap_err();
        assert!(matches!(refused, Refused::Link(_)), "{planted}: {refused}");
        let made = std::fs::read_dir(&target).unwrap().count();
        assert_eq!(made, 0, "{planted}: Ruvi made something behind the link");
    }
}

#[test]
fn a_folder_changed_after_it_was_made_is_refused() {
    let world = World::new();
    let folders = world.folders();
    folders.create().unwrap();
    std::fs::rename(folders.own(), world.at("moved")).unwrap();
    symlink(world.at("home"), folders.own()).unwrap();
    assert!(world.policy_with(&[], None).is_err());
}

#[test]
fn the_folders_belong_to_the_user_alone() {
    let world = World::new();
    let folders = world.folders();
    folders.create().unwrap();
    folders.create().expect("they can be there already");
    for path in [folders.own(), folders.shared(), &folders.tmp()] {
        let mode = path.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{}", path.display());
    }
}

#[test]
fn listening_is_for_its_own_folder() {
    let world = World::new();
    let policy = world.policy(&[Capability::ListenLocal]);
    assert_eq!(policy.listen_local, [world.folders().own()]);
}

#[test]
fn exec_adds_programs_but_never_the_home_folder() {
    let world = World::new();
    let tools = world.at("home/tools");
    std::fs::create_dir(&tools).unwrap();
    symlink(world.at("home"), world.at("shortcut")).unwrap();
    let dirs = [
        tools.clone(),
        world.at("home"),
        world.at("shortcut"),
        world.base.clone(),
        PathBuf::from("/"),
    ];
    let path_var = std::env::join_paths(&dirs).unwrap();
    let policy = world
        .policy_with(&[Capability::Exec], Some(&path_var))
        .unwrap();
    assert!(policy.execute.contains(&PathBuf::from("/usr")));
    assert!(policy.execute.contains(&tools));
    // What it builds runs, and nothing it can leave for another service.
    let folders = world.folders();
    assert!(policy.execute.contains(&folders.own().to_path_buf()));
    assert!(
        !policy
            .execute
            .iter()
            .any(|p| folders.shared().starts_with(p))
    );
    assert!(
        !policy
            .execute
            .iter()
            .any(|p| world.at("project").starts_with(p))
    );
    for dir in &dirs[1..] {
        assert!(!policy.read.contains(dir), "{}", dir.display());
        assert!(!policy.execute.contains(dir), "{}", dir.display());
    }
}

#[test]
fn a_service_needs_bubblewrap() {
    let world = World::new();
    let policy = world.policy(&[]);
    let mut launcher = SandboxLauncher {
        trampoline: PathBuf::from("/ruvi"),
        ..SandboxLauncher::default()
    };
    let program = Path::new("/daemon");
    assert!(launcher.service_command_line(&policy, program).is_none());
    launcher.bubblewrap = Some(PathBuf::from("/usr/bin/bwrap"));
    let line = launcher.service_command_line(&policy, program).unwrap();
    assert_eq!(line, launcher.command_line(&policy, program));
}

/// No key lets a service run without Landlock, so its message names none.
#[test]
fn a_service_needs_landlock() {
    let policy = World::new().policy(&[]);
    let parsed = SandboxPolicy::parse_args(
        policy
            .to_args()
            .into_iter()
            .chain([std::ffi::OsString::from("/daemon")]),
    )
    .unwrap()
    .policy;
    assert!(parsed.service);
    let report = |landlock_abi| SandboxReport { landlock_abi };
    let refused = report(0).check(&parsed, "demo").unwrap_err();
    assert!(refused.contains("Landlock"), "{refused}");
    assert!(!refused.contains("allow_unsandboxed"), "{refused}");
    assert!(report(1).check(&parsed, "demo").is_ok());
}

#[test]
fn the_project_of_a_service_is_the_repository_around_the_open_folder() {
    let world = World::new();
    let (project, home) = (world.at("project"), world.at("home"));
    let inside = project.join("a/b");
    std::fs::create_dir_all(&inside).unwrap();
    std::fs::create_dir_all(home.join("notes")).unwrap();
    symlink(&inside, home.join("link")).unwrap();
    let of = |path: &Path| {
        let project = service_project(&ProjectRoot::new(path), &home);
        project.0.real().to_path_buf()
    };
    assert_eq!(of(&inside), project);
    assert_eq!(of(&home.join("link")), project);
    assert_eq!(of(&world.at("plugin-data")), world.at("plugin-data"));

    let folders = ServiceFolders::of(
        &world.at("plugin-data/demo"),
        &ProjectRoot::new(&inside),
        &home,
    );
    assert_eq!(folders, world.folders());
    assert!(!folders.own().exists(), "asking must not make anything");

    // Dotfiles kept in a repository at the home folder.
    let make_repository = |git: PathBuf| {
        std::fs::create_dir_all(git.join("objects")).unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    };
    make_repository(home.join(".git"));
    assert_eq!(of(&home.join("notes")), home.join("notes"));

    // A `.git` that is no repository doesn't open the folder around it.
    let stray = world.at("stray/sub");
    std::fs::create_dir_all(&stray).unwrap();
    std::fs::write(world.at("stray/.git"), "").unwrap();
    assert_eq!(of(&stray), stray);
    std::fs::remove_file(world.at("stray/.git")).unwrap();
    make_repository(world.at("stray/.git"));
    assert_eq!(of(&stray), world.at("stray"));
}

#[test]
fn a_socket_is_in_ruvis_folder_and_fits_the_system() {
    let folders = World::new().folders();
    let dir = Path::new("/run/user/1000/ruvi");
    let sockets = folders.sockets(dir, "demo").unwrap();
    let of_project = dir.join(folders.key());
    assert_eq!(sockets.client, of_project.join("demo/client.sock"));
    // Neither folder holds the other's socket.
    assert_eq!(sockets.inside, of_project.join("demo.inside/ruvi.sock"));

    let rest = sockets.inside.as_os_str().len() - dir.as_os_str().len();
    let long = |len: usize| PathBuf::from(format!("/{}", "r".repeat(len - rest - 1)));
    assert!(folders.sockets(&long(107), "demo").is_ok());
    let refused = folders.sockets(&long(108), "demo").unwrap_err();
    assert!(refused.to_string().contains("XDG_RUNTIME_DIR"), "{refused}");
}

#[test]
fn a_smaller_sandbox_gets_no_more_than_this_policy() {
    use crate::sandbox::ServiceGrants;
    use ruvi_plugin_sdk::services::SandboxRequest;

    let world = World::new();
    let policy = world.policy(&[
        Capability::ProjectRead,
        Capability::ProjectWrite,
        Capability::Exec,
        Capability::ListenLocal,
    ]);
    let folders = world.folders();
    let data = world.at("plugin-data/demo");
    let other = data.join("projects/other");
    std::fs::create_dir(&other).unwrap();
    let grants = ServiceGrants::new(&policy, &[world.at("runtime")]).unwrap();
    let ask = |read: &[&Path], write: &[&Path], execute: &[&Path], listen: &[&Path]| {
        let list = |paths: &[&Path]| paths.iter().map(|path| path.to_path_buf()).collect();
        let request = SandboxRequest {
            program: "true".to_owned(),
            working_dir: PathBuf::from("/"),
            read: list(read),
            write: list(write),
            execute: list(execute),
            sockets: list(listen),
            ..SandboxRequest::default()
        };
        grants.plan(&request)
    };
    let (own, shared) = (folders.own(), folders.shared());
    let project = world.at("project");
    assert!(ask(&[own], &[own], &[own], &[own]).is_ok());
    assert!(ask(&[], &[shared, &project], &[], &[]).is_ok());

    for hidden in [&data, &other, &world.at("home"), &world.at("runtime")] {
        assert!(ask(&[hidden], &[], &[], &[]).is_err(), "{hidden:?}");
    }
    for fixed in [
        project.join(".git"),
        project.join(".git/objects"),
        world.at("plugin-services/demo/key.toml"),
        world.at("plugin-services/demo/1.0.0"),
        world.at("plugin-sidecars/demo"),
    ] {
        assert!(ask(&[&fixed], &[], &[], &[]).is_ok(), "{fixed:?}");
        assert!(ask(&[], &[&fixed], &[], &[]).is_err(), "{fixed:?}");
    }
    // Neither what all the plugin's services share, nor the project.
    for not_run in [shared, &project] {
        assert!(ask(&[], &[], &[not_run], &[]).is_err(), "{not_run:?}");
        assert!(ask(&[], &[], &[], &[not_run]).is_err(), "{not_run:?}");
    }
}

#[test]
fn the_look_of_the_terminal_is_a_few_folders_to_read() {
    let world = World::new();
    let look = HOME_LOOK_DIRS.map(|dir| world.at("home").join(dir));
    for dir in [".config/alacritty", ".local/share/fonts", ".config/other"] {
        std::fs::create_dir_all(world.at("home").join(dir)).unwrap();
    }
    let without = world.policy(&[Capability::Exec]);
    let with = world.policy(&[Capability::Exec, Capability::TerminalLook]);
    let added: Vec<_> = with
        .read
        .iter()
        .filter(|p| !without.read.contains(p))
        .collect();
    assert_eq!(added, look.iter().collect::<Vec<_>>());
    assert_eq!(with.execute, without.execute);
    assert_eq!(with.write, without.write);
}

#[test]
fn the_look_goes_through_the_users_links_and_not_through_a_plugins() {
    let world = World::new();
    let config = world.at("home/.config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir_all(world.at("dotfiles/alacritty")).unwrap();
    let dir = config.join("alacritty");
    let reads = |world: &World| {
        world
            .policy(&[Capability::TerminalLook])
            .read
            .contains(&dir)
    };

    symlink(world.at("dotfiles/alacritty"), &dir).unwrap();
    assert!(reads(&world));

    // A plugin could point its own link anywhere later.
    let hop = world.at("plugin-data/demo/hop");
    symlink(world.at("dotfiles/alacritty"), &hop).unwrap();
    std::fs::remove_file(&dir).unwrap();
    symlink(&hop, &dir).unwrap();
    assert!(!reads(&world));

    std::fs::remove_file(&dir).unwrap();
    symlink(world.at("home"), &dir).unwrap();
    assert!(!reads(&world), "the whole home folder");
}
