//! Where a hostile service may mount something, and what is seen there.

use super::super::super::TRAMPOLINE;
use super::*;

#[test]
fn nothing_the_service_controls_covers_what_the_trampoline_loads() {
    let world = World::new();
    let covers = |dest: &str| {
        world
            .ask(|r| r.mounts.push(world.mount("data/work", dest)))
            .is_ok()
    };
    for dest in [
        "/",
        "/usr",
        "/usr/lib",
        "/lib",
        "/lib64",
        "/bin",
        "/sbin",
        "/etc",
        "/etc/ld.so.preload",
        "/etc/ld.so.cache",
        "/nix",
        "/nix/store",
        "/proc",
        "/proc/self",
        "/dev",
        "/dev/null",
        TRAMPOLINE_DIR,
        TRAMPOLINE,
    ] {
        assert!(!covers(dest), "{dest}");
    }
    // This test program itself isn't in a folder of the system.
    let libraries = loaded_files().into_iter().filter(|file| is_system(file));
    for loaded in libraries {
        assert!(!covers(&loaded.display().to_string()), "{loaded:?}");
        let parent = loaded.parent().unwrap().display().to_string();
        assert!(!covers(&parent), "{parent}");
    }
    assert!(covers("/shown"));
    assert!(covers("/run/tool/x"));
}

#[test]
fn a_program_of_the_system_can_be_covered_and_a_folder_hidden() {
    let world = World::new();
    let plan = world
        .ask(|r| {
            r.mounts.push(world.mount("plugin/prog", "/usr/bin/env"));
            r.mounts.push(Mount {
                source: None,
                dest: "/usr/lib".into(),
                write: false,
            });
        })
        .unwrap();
    assert!(plan.mounts.is_empty());
    assert_eq!(plan.system_covers.len(), 2);
    let missing = world.mount("plugin/prog", "/usr/bin/no-such-program");
    assert!(world.ask(|r| r.mounts.push(missing)).is_err());
}

#[test]
fn a_path_at_a_mount_means_what_is_mounted_there() {
    let world = World::new();
    let link = world.mount("data/file", "project/src");
    let ask = |list: List, path: &str| {
        world.ask(|r| {
            r.mounts.push(link.clone());
            r.mounts.push(world.mount("project", "/shown"));
            r.mounts.push(world.mount("plugin", "/tools"));
            let path = if path.starts_with('/') {
                PathBuf::from(path)
            } else {
                world.at(path)
            };
            list(r).push(path);
        })
    };
    assert!(ask(|r| &mut r.read, "/shown").is_ok());
    assert!(ask(|r| &mut r.read, "/shown/src").is_ok());
    assert!(ask(|r| &mut r.write, "/shown").is_err());
    assert!(ask(|r| &mut r.execute, "/shown").is_err());
    assert!(ask(|r| &mut r.execute, "/tools").is_ok());
    // `data/file` is writable, but this mount of it isn't.
    let plan = ask(|r| &mut r.write, "project/src").unwrap();
    assert_eq!(writable(&plan, &world.at("project/src")), Some(false));
    // Nothing is mounted twice.
    assert_eq!(
        plan.mounts
            .iter()
            .filter(|m| m.dest == world.at("project/src"))
            .count(),
        1
    );
}

#[test]
fn an_empty_folder_hides_what_is_in_it() {
    let world = World::new();
    let plan = world
        .ask(|r| {
            r.write.push(world.at("data/work"));
            r.read.push(world.at("data/work/sub"));
            r.mounts.push(Mount {
                source: None,
                dest: world.at("data/work"),
                write: false,
            });
        })
        .unwrap();
    assert!(matches!(
        plan.mounts.last().map(|m| &m.show),
        Some(Show::Nothing)
    ));
    assert!(plan.policy.write.is_empty() && plan.policy.read.is_empty());
}

#[test]
fn a_dev_null_covers_a_file_read_only() {
    let world = World::new();
    let plan = world
        .ask(|r| {
            r.write.push(world.at("data/work"));
            r.mounts.push(Mount {
                source: Some("/dev/null".into()),
                dest: world.at("data/work/.envrc"),
                write: true,
            });
        })
        .unwrap();
    assert_eq!(writable(&plan, &world.at("data/work/.envrc")), Some(false));
}

#[test]
fn parents_are_mounted_before_what_is_in_them() {
    let world = World::new();
    let plan = world
        .ask(|r| {
            r.mounts.push(world.mount("data/file", "data/work/sub/x"));
            r.write.push(world.at("data/work"));
            r.read.push(world.at("data"));
        })
        .unwrap();
    let dests: Vec<_> = plan.mounts.iter().map(|m| m.dest.clone()).collect();
    let expected = ["data", "data/work", "data/work/sub/x"].map(|p| world.at(p));
    assert_eq!(dests, expected);
}
