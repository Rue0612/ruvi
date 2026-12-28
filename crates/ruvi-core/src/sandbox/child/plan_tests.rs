//! What a hostile service may ask for, and doesn't get.

use std::os::unix::fs::symlink;

use super::*;
use crate::plugin_api::Capability;
use crate::sandbox::{OwnFiles, PluginSandbox, ProjectRoot};

#[path = "plan_mount_tests.rs"]
mod mounts;

/// A service with a project, a data folder, and a shared one where it may
/// neither run programs nor create sockets.
struct World {
    _dir: tempfile::TempDir,
    base: PathBuf,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        for name in [
            "data/work/sub",
            "data/empty",
            "shared",
            "project/src",
            "project/.git/objects",
            "project/.git/hooks",
            "project/.git/worktrees/users",
            "secret",
            "sockets",
            "plugin",
        ] {
            std::fs::create_dir_all(base.join(name)).unwrap();
        }
        for file in [
            "project/.git/HEAD",
            "project/.git/config",
            "secret/key",
            "data/file",
            "plugin/prog",
        ] {
            std::fs::write(base.join(file), "x").unwrap();
        }
        Self { _dir: dir, base }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.base.join(name)
    }

    fn policy(&self, granted: &[Capability]) -> SandboxPolicy {
        let mut policy = PluginSandbox {
            source: &self.at("plugin"),
            data_dir: &self.at("data"),
            root: Some(&ProjectRoot::new(&self.at("project"))),
            granted,
            own_files: &OwnFiles::default(),
            program: &self.at("plugin/prog"),
            path_var: None,
            home: None,
        }
        .policy()
        .unwrap();
        policy.write.push(self.at("shared"));
        policy
    }

    /// The grants with a writable folder inside a protected one, and another
    /// protected one in it.
    fn nested_grants(&self) -> ServiceGrants {
        let mut policy = self.policy(&[Capability::ProjectWrite]);
        policy.write.push(self.at("project/.git/worktrees"));
        let users = self.at("project/.git/worktrees/users");
        policy.protected.push(users);
        self.grants_of(&policy)
    }

    fn grants_of(&self, policy: &SandboxPolicy) -> ServiceGrants {
        ServiceGrants::new(policy, &[self.at("sockets")]).unwrap()
    }

    fn grants(&self) -> ServiceGrants {
        self.grants_of(&self.policy(&[
            Capability::Exec,
            Capability::ProjectRead,
            Capability::ListenLocal,
        ]))
    }

    fn request(&self) -> SandboxRequest {
        SandboxRequest {
            program: "true".to_owned(),
            working_dir: self.at("data"),
            ..SandboxRequest::default()
        }
    }

    /// What `change` of a plain request gets.
    fn ask(&self, change: impl FnOnce(&mut SandboxRequest)) -> Result<ChildSandbox, NotGranted> {
        let mut request = self.request();
        change(&mut request);
        self.grants().plan(&request)
    }

    fn mount(&self, source: &str, dest: &str) -> Mount {
        Mount {
            source: Some(self.at(source)),
            dest: if dest.starts_with('/') {
                PathBuf::from(dest)
            } else {
                self.at(dest)
            },
            write: false,
        }
    }
}

/// How `dest` is mounted, the last one first.
fn shown<'a>(plan: &'a ChildSandbox, dest: &Path) -> Option<&'a Show> {
    let mounts = plan
        .system_covers
        .iter()
        .rev()
        .chain(plan.mounts.iter().rev());
    mounts.into_iter().find(|m| m.dest == dest).map(|m| &m.show)
}

fn writable(plan: &ChildSandbox, dest: &Path) -> Option<bool> {
    match shown(plan, dest)? {
        Show::Place { write, .. } => Some(*write),
        Show::Nothing => Some(false),
    }
}

/// A list of a request, by name.
type List = fn(&mut SandboxRequest) -> &mut Vec<PathBuf>;
const LISTS: [(&str, List); 4] = [
    ("read", |r| &mut r.read),
    ("write", |r| &mut r.write),
    ("execute", |r| &mut r.execute),
    ("sockets", |r| &mut r.sockets),
];

#[test]
fn what_the_service_has_can_be_passed_on() {
    let world = World::new();
    let plan = world
        .ask(|r| {
            r.read = vec!["/usr".into(), "/dev/zero".into(), "/proc/self".into()];
            r.read.push(world.at("project"));
            r.write = vec!["/dev/null".into(), world.at("data/work")];
            r.write.push(world.at("shared"));
            r.execute = vec!["/usr".into(), world.at("plugin")];
            r.sockets = vec![world.at("data/work")];
        })
        .unwrap();
    assert_eq!(writable(&plan, &world.at("project")), Some(false));
    assert_eq!(writable(&plan, &world.at("data/work")), Some(true));
    assert_eq!(writable(&plan, &world.at("shared")), Some(true));
    assert_eq!(plan.policy.listen_local, [world.at("data/work")]);
    assert!(plan.policy.require_landlock);
    for path in [world.at("project"), world.at("data/work"), "/usr".into()] {
        assert!(plan.policy.places.contains_key(&path), "{}", path.display());
    }
}

#[test]
fn a_path_that_is_not_granted_is_named_in_every_list() {
    let world = World::new();
    let outside = [
        world.at("secret"),
        world.at("secret/key"),
        world.base.clone(),
        "/".into(),
        "/root".into(),
        "/home".into(),
        "/proc".into(),
        "/proc/1".into(),
        "/proc/self/root".into(),
        "/dev".into(),
        "/dev/mem".into(),
        "/sys".into(),
        "/run".into(),
    ];
    for path in outside {
        for (name, list) in LISTS {
            let refused = world.ask(|r| list(r).push(path.clone())).unwrap_err();
            let text = refused.to_string();
            let said = text.contains(&path.display().to_string());
            assert!(said, "{name} {}: {text}", path.display());
        }
        let mount = Mount {
            source: Some(path.clone()),
            dest: "/shown".into(),
            write: false,
        };
        assert!(world.ask(|r| r.mounts.push(mount)).is_err(), "{path:?}");
    }
}

#[test]
fn a_right_is_not_another_right() {
    let world = World::new();
    let write = |path: PathBuf| world.ask(|r| r.write.push(path)).is_ok();
    assert!(!write(world.at("project")));
    assert!(!write(world.at("project/src")));
    assert!(!write(world.at("project/.git/objects")));
    assert!(!write("/usr".into()));
    assert!(!write("/etc".into()));
    let run = |path: PathBuf| world.ask(|r| r.execute.push(path)).is_ok();
    assert!(!run(world.at("data")));
    assert!(!run(world.at("shared")));
    assert!(!run(world.at("project")));
    assert!(!run("/etc".into()));
    let sockets = |path: PathBuf| world.ask(|r| r.sockets.push(path)).is_ok();
    assert!(!sockets(world.at("shared")));
    for source in ["project", "plugin", "project/.git"] {
        let mount = Mount {
            write: true,
            ..world.mount(source, "/shown")
        };
        assert!(world.ask(|r| r.mounts.push(mount)).is_err(), "{source}");
    }
}

/// The answer must not tell a service what exists where it can't look.
#[test]
fn a_missing_path_outside_looks_like_one_that_exists() {
    let world = World::new();
    symlink(world.at("secret/key"), world.at("data/there")).unwrap();
    symlink(world.at("secret/none"), world.at("data/missing")).unwrap();
    symlink(world.at("secret/key/x"), world.at("data/below")).unwrap();
    for (name, list) in LISTS {
        let ask = |path: PathBuf| {
            let refused = world.ask(|r| list(r).push(path.clone())).unwrap_err();
            refused.to_string().replace(&path.display().to_string(), "")
        };
        let there = ask(world.at("secret/key"));
        assert_eq!(there, ask(world.at("secret/none")), "{name}");
        for link in ["there", "missing", "below"] {
            assert_eq!(there, ask(world.at("data").join(link)), "{name} {link}");
        }
    }
    let mount = |source: &str| {
        let refused = world.ask(|r| r.mounts.push(world.mount(source, "/shown")));
        refused
            .unwrap_err()
            .to_string()
            .replace(&world.at(source).display().to_string(), "")
    };
    let there = mount("secret/key");
    for other in ["secret/none", "data/there", "data/missing", "data/below"] {
        assert_eq!(there, mount(other), "{other}");
    }
}

#[test]
fn a_missing_path_inside_is_skipped() {
    let world = World::new();
    let plan = world
        .ask(|r| {
            r.read = vec![world.at("data/none"), "/lib32/none".into()];
            r.write = vec![world.at("data/none/deeper")];
        })
        .unwrap();
    assert!(plan.mounts.is_empty());
    assert!(plan.policy.read.is_empty() && plan.policy.write.is_empty());
    let mount = world.mount("data/none", "/shown");
    assert!(world.ask(|r| r.mounts.push(mount)).is_err());
}

#[test]
fn a_link_gets_what_it_leads_to_or_nothing() {
    let world = World::new();
    symlink(world.at("secret"), world.at("data/out")).unwrap();
    symlink("..", world.at("data/work/up")).unwrap();
    symlink(world.at("project"), world.at("data/in")).unwrap();
    assert!(world.ask(|r| r.read.push(world.at("data/out"))).is_err());
    assert!(
        world
            .ask(|r| r.read.push(world.at("data/out/key")))
            .is_err()
    );
    assert!(world.ask(|r| r.read.push(world.at("data/work/up"))).is_ok());
    // Through a writable folder to one that is only readable.
    assert!(world.ask(|r| r.read.push(world.at("data/in"))).is_ok());
    assert!(world.ask(|r| r.write.push(world.at("data/in"))).is_err());
    assert!(
        world
            .ask(|r| r.write.push(world.at("data/in/src")))
            .is_err()
    );
}

#[test]
fn only_plain_absolute_paths() {
    let world = World::new();
    let up = world.at("data/../secret");
    let dot = PathBuf::from(format!("{}/./work", world.at("data").display()));
    let double = PathBuf::from(format!("{}//work", world.at("data").display()));
    let zero = PathBuf::from(format!("{}/a\0b", world.at("data").display()));
    for path in [up, dot, double, "data".into(), "".into(), zero] {
        for (name, list) in LISTS {
            assert!(
                world.ask(|r| list(r).push(path.clone())).is_err(),
                "{name} {path:?}"
            );
        }
        assert!(
            world.ask(|r| r.working_dir = path.clone()).is_err(),
            "{path:?}"
        );
        for (source, dest) in [
            (path.clone(), PathBuf::from("/shown")),
            (world.at("data/file"), path.clone()),
        ] {
            let mount = Mount {
                source: Some(source),
                dest,
                write: false,
            };
            assert!(world.ask(|r| r.mounts.push(mount)).is_err(), "{path:?}");
        }
    }
}

#[test]
fn the_services_socket_is_never_passed_on() {
    let world = World::new();
    std::fs::write(world.at("sockets/ask"), "").unwrap();
    let mut policy = world.policy(&[]);
    // Even when the service itself reads the folder around it.
    policy.read.push(world.base.clone());
    let grants = world.grants_of(&policy);
    for path in ["sockets", "sockets/ask", ""] {
        let mut request = world.request();
        request.read.push(world.base.join(path));
        assert!(grants.plan(&request).is_err(), "{path}");
        let mut request = world.request();
        request.mounts.push(Mount {
            source: Some(world.base.join(path)),
            dest: "/shown".into(),
            write: false,
        });
        assert!(grants.plan(&request).is_err(), "{path}");
    }
    let mut request = world.request();
    request.read.push(world.at("secret"));
    assert!(grants.plan(&request).is_ok());
}

#[test]
fn protected_paths_stay_read_only_inside_a_writable_one() {
    let world = World::new();
    let grants = world.grants_of(&world.policy(&[Capability::ProjectWrite]));
    let mut request = world.request();
    request.write.push(world.at("project"));
    let plan = grants.plan(&request).unwrap();
    assert_eq!(writable(&plan, &world.at("project")), Some(true));
    assert_eq!(writable(&plan, &world.at("project/.git")), Some(false));

    // The same folder shown somewhere else.
    let mut request = world.request();
    request.mounts.push(Mount {
        write: true,
        ..world.mount("project", "/shown")
    });
    let plan = grants.plan(&request).unwrap();
    assert_eq!(writable(&plan, Path::new("/shown/.git")), Some(false));

    for inside in ["project/.git", "project/.git/hooks", "project/.git/config"] {
        let mut request = world.request();
        request.write.push(world.at(inside));
        assert!(grants.plan(&request).is_err(), "{inside}");
    }

    let mut request = world.request();
    request.write.push(world.at("project/.git/worktrees"));
    assert!(grants.plan(&request).is_err());
    let plan = world.nested_grants().plan(&request).unwrap();
    let users = world.at("project/.git/worktrees/users");
    assert_eq!(writable(&plan, &users), Some(false));
}

/// Made after the service started, it is protected all the same.
#[test]
fn a_protected_path_that_appears_later_is_protected() {
    let world = World::new();
    std::fs::remove_dir_all(world.at("project/.git")).unwrap();
    let grants = world.grants_of(&world.policy(&[Capability::ProjectWrite]));
    std::fs::create_dir(world.at("project/.git")).unwrap();
    let mut request = world.request();
    request.write.push(world.at("project"));
    let plan = grants.plan(&request).unwrap();
    assert_eq!(writable(&plan, &world.at("project/.git")), Some(false));
}

/// The service could move the folder in between, and with it the protected
/// one, out from under its read-only mount.
#[test]
fn a_protected_path_deep_inside_a_writable_one_refuses_it() {
    let world = World::new();
    std::fs::create_dir_all(world.at("data/work/checkout/.git")).unwrap();
    let mut policy = world.policy(&[]);
    policy.protected.push(world.at("data/work/checkout/.git"));
    let grants = world.grants_of(&policy);
    for (folder, fine) in [
        ("data", false),
        ("data/work", false),
        ("data/work/checkout", true),
    ] {
        let mut request = world.request();
        request.write.push(world.at(folder));
        assert_eq!(grants.plan(&request).is_ok(), fine, "{folder}");
    }
}

#[test]
fn a_granted_folder_that_was_replaced_is_refused() {
    let world = World::new();
    let grants = world.grants();
    std::fs::rename(world.at("project"), world.at("moved")).unwrap();
    std::fs::create_dir(world.at("project")).unwrap();
    let mut request = world.request();
    request.read.push(world.at("project"));
    assert!(grants.plan(&request).is_err());
    std::fs::remove_dir(world.at("project")).unwrap();
    symlink(world.at("secret"), world.at("project")).unwrap();
    assert!(grants.plan(&request).is_err());
}

#[test]
fn a_request_has_limits_of_its_own() {
    let world = World::new();
    let many = world.ask(|r| r.read = vec!["/usr".into(); MAX_PATHS + 1]);
    assert!(many.is_err());
    let env = |name: &str, value: &str| {
        world.ask(|r| {
            r.env.insert(name.to_owned(), value.to_owned());
        })
    };
    assert!(env("NAME", "a=b").is_ok());
    for (name, value) in [("", "x"), ("A=B", "x"), ("A\0", "x"), ("A", "\0")] {
        assert!(env(name, value).is_err(), "{name:?}");
    }
    assert!(world.ask(|r| r.args.push("a\0b".to_owned())).is_err());
    assert!(world.ask(|r| r.program = String::new()).is_err());
}
