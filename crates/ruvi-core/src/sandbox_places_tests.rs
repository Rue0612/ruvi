//! Tests of how a policy finds the real folders behind its paths.

use std::os::unix::fs::symlink;

use super::*;
use crate::plugin_api::Capability;
use crate::sandbox::{PluginSandbox, SandboxPolicy, script_interpreters};

struct World {
    _dir: tempfile::TempDir,
    base: PathBuf,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        for name in ["data", "project", "other"] {
            std::fs::create_dir(base.join(name)).unwrap();
        }
        Self { _dir: dir, base }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.base.join(name)
    }

    fn policy(&self, root: &ProjectRoot, granted: Capability) -> Result<SandboxPolicy, Refused> {
        PluginSandbox {
            source: Path::new("/src"),
            data_dir: &self.at("data"),
            root: Some(root),
            granted: &[granted],
            own_files: &OwnFiles::default(),
            program: Path::new("/nonexistent/prog"),
            path_var: None,
            home: None,
        }
        .policy()
    }
}

#[test]
fn every_writable_and_protected_path_has_its_place() {
    let world = World::new();
    let git = world.at("project/.git");
    std::fs::create_dir_all(git.join("objects")).unwrap();
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let root = ProjectRoot::new(&world.at("project"));
    for granted in [Capability::ProjectWrite, Capability::GitWrite] {
        let policy = world.policy(&root, granted).unwrap();
        for path in policy.write.iter().chain(&policy.protected) {
            let known = policy.places.contains_key(path) || path == Path::new("/dev/null");
            assert!(known, "{}", path.display());
        }
    }
    let reads = world.policy(&root, Capability::ProjectRead).unwrap();
    assert!(reads.places.contains_key(&world.at("project")));
}

#[test]
fn a_project_is_the_folder_it_was_when_opened() {
    let world = World::new();
    let shortcut = world.at("shortcut");
    symlink(world.at("project"), &shortcut).unwrap();
    for path in [world.at("project"), shortcut] {
        let root = ProjectRoot::new(&path);
        for granted in [Capability::ProjectRead, Capability::ProjectWrite] {
            assert!(world.policy(&root, granted).is_ok());
            std::fs::rename(world.at("project"), world.at("moved")).unwrap();
            symlink(world.at("other"), world.at("project")).unwrap();
            let refused = world.policy(&root, granted).unwrap_err();
            assert!(matches!(refused, Refused::Link(_)), "{refused}");
            assert!(root.check().is_err());
            std::fs::remove_file(world.at("project")).unwrap();
            std::fs::rename(world.at("moved"), world.at("project")).unwrap();
        }
    }
}

/// Also a link in the middle of the path, and a file where a folder must be.
#[test]
fn a_place_is_opened_without_links() {
    let world = World::new();
    std::fs::create_dir(world.at("other/in")).unwrap();
    std::fs::write(world.at("file"), "").unwrap();
    symlink(world.at("other"), world.at("link")).unwrap();
    symlink("nowhere", world.at("dangling")).unwrap();
    for (name, folder, fine) in [
        ("other/in", true, true),
        ("missing/in", true, true),
        ("file", false, true),
        ("file", true, false),
        ("link", true, false),
        ("link", false, false),
        ("link/in", true, false),
        ("dangling", false, false),
    ] {
        let opened = Place::open(&world.at(name), folder);
        assert_eq!(opened.is_ok(), fine, "{name}: {opened:?}");
    }
}

#[test]
fn a_place_knows_its_file_after_the_command_line() {
    let world = World::new();
    let place = Place::open(&world.at("project"), true).unwrap();
    let nothing = Place::open(&world.at("missing"), true).unwrap();
    for sent in [&place, &nothing] {
        assert_eq!(Place::parse(&sent.to_arg()).as_ref(), Some(sent));
    }
    let project = File::open(world.at("project")).unwrap();
    let other = File::open(world.at("other")).unwrap();
    assert!(place.is(&project).unwrap());
    assert!(!place.is(&other).unwrap());
    assert!(!nothing.is(&project).unwrap());
    for bad in ["", "1", "1:", ":", "x:1", "1:2:3"] {
        assert_eq!(Place::parse(bad), None, "{bad}");
    }
}

/// Why: a plugin starts in its own folder, where `.` would be that folder.
#[test]
fn a_projects_path_is_never_relative() {
    let here = std::env::current_dir().unwrap();
    assert_eq!(ProjectRoot::new(Path::new(".")).path(), here);
    assert_eq!(ProjectRoot::new(Path::new("a")).path(), here.join("a"));
    assert_eq!(
        ProjectRoot::new(Path::new("..")).path(),
        here.parent().unwrap()
    );
}

fn check(own: &OwnFiles, place: &Path) -> Result<(), Refused> {
    own.check(place, &follow(place).real)
}

/// A file can be made after Ruvi started, behind a folder that is a link.
#[test]
fn own_files_are_kept_before_they_exist() {
    let world = World::new();
    symlink(world.at("other"), world.at("link")).unwrap();
    let mut own = OwnFiles::default();
    own.add_folder(&world.at("link/programs"), "programs");
    std::fs::create_dir_all(world.at("other/programs/demo")).unwrap();
    std::fs::create_dir_all(world.at("other/fine")).unwrap();
    for held in ["link", "other", "other/programs", "other/programs/demo"] {
        assert!(check(&own, &world.at(held)).is_err(), "{held}");
    }
    for fine in ["other/fine", "project"] {
        assert!(check(&own, &world.at(fine)).is_ok(), "{fine}");
    }
}

/// Every link on the way to one of Ruvi's files can be replaced.
#[test]
fn own_files_are_kept_with_the_links_that_lead_there() {
    let world = World::new();
    std::fs::write(world.at("other/real.toml"), "").unwrap();
    symlink(world.at("other/real.toml"), world.at("project/mid.toml")).unwrap();
    symlink(world.at("project/mid.toml"), world.at("data/config.toml")).unwrap();
    let mut own = OwnFiles::default();
    own.add_file(&world.at("data/config.toml"), "config.toml");
    for held in ["data", "project", "other"] {
        assert!(check(&own, &world.at(held)).is_err(), "{held}");
    }
}

#[test]
fn a_way_is_followed_like_the_system_does() {
    let world = World::new();
    std::fs::create_dir(world.at("other/in")).unwrap();
    symlink("../other", world.at("project/up")).unwrap();
    symlink(world.at("project/up/in"), world.at("far")).unwrap();
    symlink("loop", world.at("loop")).unwrap();
    for name in [
        "project",
        "project/up",
        "far",
        "far/../in",
        "project/./up/in",
    ] {
        let path = world.at(name);
        let way = follow(&path);
        assert_eq!(way.real, path.canonicalize().unwrap(), "{name}");
    }
    let links = follow(&world.at("far")).links;
    assert_eq!(links, [world.at("far"), world.at("project/up")]);
    assert_eq!(follow(&world.at("far/new")).real, world.at("other/in/new"));
    let round = follow(&world.at("loop")).real;
    assert!(Place::open(&round, false).is_err());
}

/// The shell knows the links that the system forgets.
#[test]
fn the_shells_directory_tells_how_the_user_came() {
    let world = World::new();
    std::fs::create_dir(world.at("project/sub")).unwrap();
    symlink(world.at("project"), world.at("data/away")).unwrap();
    // A project is found from a folder in it, or named with `..`.
    symlink(world.at("project/sub"), world.at("data/part")).unwrap();
    symlink(world.at("other"), world.at("data/else")).unwrap();
    symlink(world.at("project"), world.at("mine")).unwrap();
    std::fs::create_dir(world.at("data/real")).unwrap();
    let root = ProjectRoot::new(&world.at("project"));
    let by_plugin = |shell: &str, named| {
        let root = root.clone().opened_from(&world.at(shell), named);
        root.checked_against(&[world.at("data")]).chosen_by_plugin()
    };
    for link in ["data/away", "data/part", "data/else"] {
        assert!(by_plugin(link, true), "{link}");
    }
    // The real path can come from a program that the user ran there.
    assert!(by_plugin("data/away", false));
    assert!(by_plugin("data/part", false));
    assert!(!by_plugin("data/else", false));
    // The system follows more names than Ruvi does.
    let up = "../".repeat(300);
    let far = format!("/{up}{}", world.at("project").to_str().unwrap());
    symlink(far, world.at("data/far")).unwrap();
    symlink("far/../project", world.at("data/back")).unwrap();
    for link in ["data/far", "data/back"] {
        assert!(by_plugin(link, true) && by_plugin(link, false), "{link}");
    }
    for fine in ["project", "mine", "data/real", "other"] {
        assert!(!by_plugin(fine, true), "{fine}");
    }
}

/// `$PATH` can name folders of the project, but no link in there opens
/// another folder.
#[test]
fn program_folders_are_not_chosen_by_links_in_the_project() {
    let world = World::new();
    std::fs::create_dir(world.at("project/bin")).unwrap();
    std::fs::create_dir_all(world.at("home/me/bin")).unwrap();
    symlink(world.at("other"), world.at("project/away")).unwrap();
    symlink(world.at("project/away"), world.at("chain")).unwrap();
    symlink(world.at("other"), world.at("mine")).unwrap();
    let root = ProjectRoot::new(&world.at("project"));
    let opened = |name: &str| {
        let path = world.at(name);
        let policy = PluginSandbox {
            source: Path::new("/src"),
            data_dir: &world.at("data"),
            root: Some(&root),
            granted: &[Capability::Exec],
            own_files: &OwnFiles::default(),
            program: Path::new("/nonexistent/prog"),
            path_var: Some(path.as_os_str()),
            home: Some(&world.at("home/me")),
        }
        .policy()
        .unwrap();
        assert_eq!(policy.read.contains(&path), policy.execute.contains(&path));
        assert!(!policy.read.contains(&path) || policy.places.contains_key(&path));
        policy.read.contains(&path)
    };
    assert!(opened("project/bin"));
    assert!(opened("mine"));
    assert!(!opened("project/away"));
    assert!(!opened("chain"));
    assert!(opened("home/me/bin"));
    assert!(!opened("home/me"));
    assert!(!opened("home"));
}

/// Why: Ruvi reads these before its first screen.
#[test]
fn only_a_short_plain_file_is_read() {
    let world = World::new();
    let read = |name: &str| crate::sandbox::untrusted::read_untrusted(&world.at(name));
    std::fs::write(world.at("plain"), "gitdir: x").unwrap();
    std::fs::write(world.at("long"), "x".repeat(1 << 20)).unwrap();
    symlink("plain", world.at("link")).unwrap();
    symlink("/dev/zero", world.at("endless")).unwrap();
    let pipe = std::process::Command::new("mkfifo")
        .arg(world.at("pipe"))
        .status();
    assert!(pipe.unwrap().success());
    assert_eq!(read("plain").as_deref(), Some("gitdir: x"));
    for name in ["long", "link", "endless", "pipe", "project", "missing"] {
        assert_eq!(read(name), None, "{name}");
    }
    // Every plugin waits while the first line of a program is read.
    symlink("pipe", world.at("program")).unwrap();
    let found = script_interpreters(&world.at("program"), None);
    assert_eq!(found, [] as [PathBuf; 0]);
}

/// Why: Ruvi looks at these paths before its first screen.
#[test]
fn a_link_to_itself_ends_soon() {
    let world = World::new();
    symlink(vec!["loop"; 800].join("/"), world.at("loop")).unwrap();
    let way = follow(&world.at("loop"));
    assert!(way.links.len() <= 41);
    assert!(!way.ends);
    assert!(way.real.components().count() < 10_000);
    assert!(Place::open(&way.real, true).is_err());
}

/// Why: one exception must not open the folder around it.
#[test]
fn a_changeable_folder_that_holds_ruvis_is_no_exception() {
    let world = World::new();
    std::fs::create_dir_all(world.at("data/plugins/demo")).unwrap();
    std::fs::create_dir_all(world.at("data/plugin-data/demo")).unwrap();
    let mut own = OwnFiles::default();
    own.add_folder(&world.at("data"), "data");
    own.add_changeable(&world.at("data/plugin-data"));
    own.add_changeable(&world.at(""));
    let check = |name: &str| own.check(&world.at(name), &world.at(name)).is_ok();
    assert!(check("data/plugin-data/demo"));
    assert!(!check("data/plugins/demo"));
}

#[test]
fn one_look_tells_whether_a_link_leads_nowhere() {
    use super::super::way::lead_plugin;

    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    std::fs::create_dir(base.join("there")).unwrap();
    for (link, target) in [("ok", "there"), ("gone", "missing/x"), ("twice", "gone")] {
        std::os::unix::fs::symlink(target, base.join(link)).unwrap();
    }
    for (path, nowhere) in [
        ("there/new", false),
        ("new", false),
        ("ok/new", false),
        ("ok", false),
        ("gone", true),
        ("gone/new", true),
        ("twice", true),
    ] {
        let led = lead_plugin(&base.join(path), &|_| true).unwrap();
        assert_eq!(led.nowhere, nowhere, "{path}");
    }
}
