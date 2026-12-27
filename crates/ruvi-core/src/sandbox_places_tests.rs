//! Tests of how a policy finds the real folders behind its paths.

use std::os::unix::fs::symlink;

use super::*;
use crate::plugin_api::Capability;
use crate::sandbox::{PluginSandbox, SandboxPolicy};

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
        assert!(own.check(&world.at(held)).is_err(), "{held}");
    }
    for fine in ["other/fine", "project"] {
        assert!(own.check(&world.at(fine)).is_ok(), "{fine}");
    }
}
