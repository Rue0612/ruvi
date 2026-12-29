//! Where a hostile service may mount something, and what is seen there.

use super::super::super::TRAMPOLINE;
use super::*;
use crate::needs::{Need, available};

#[test]
fn nothing_the_service_controls_covers_what_the_trampoline_loads() {
    if !available(&[Need::RootOwner]) {
        return;
    }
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
    // Other tests of this process load grammars from temporary folders.
    let mut libraries = loaded_libraries().unwrap();
    libraries.retain(|file| is_system(file));
    assert_ne!(libraries, [] as [PathBuf; 0]);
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
    if !available(&[Need::RootOwner]) {
        return;
    }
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

/// Covers come after the trampoline, so none may go through what the service
/// controls.
#[test]
fn a_cover_is_never_inside_another_nor_behind_a_link_nor_writable() {
    if !available(&[Need::RootOwner]) {
        return;
    }
    let world = World::new();
    let ask = |mounts: Vec<Mount>| world.ask(|r| r.mounts = mounts);
    let outer = world.mount("data/work", "/usr/share");
    let inner = world.mount("data/file", "/usr/share/doc");
    assert!(ask(vec![outer.clone()]).is_ok());
    assert!(ask(vec![inner.clone()]).is_ok());
    assert!(ask(vec![outer.clone(), inner.clone()]).is_err());
    assert!(ask(vec![inner, outer.clone()]).is_err());
    let writable = Mount {
        write: true,
        ..outer
    };
    assert!(ask(vec![writable]).is_err());
    let links = std::fs::read_dir("/usr/bin").unwrap().flatten();
    let mut links = links.filter(|entry| entry.path().is_symlink() && entry.path().exists());
    let link = links.next().expect("a link in /usr/bin").path();
    let link = world.mount("data/file", &link.display().to_string());
    assert!(ask(vec![link]).is_err());
}

/// The service would move the folder after it is mounted and before what is
/// protected in it is.
#[test]
fn a_folder_with_a_protected_one_is_not_mounted_where_it_can_be_moved() {
    let world = World::new();
    let grants = world.grants_of(&world.policy(&[Capability::ProjectWrite]));
    let plan = |shown: Option<&str>, dest: &str| {
        let mut request = world.request();
        if let Some(shown) = shown {
            request.mounts.push(world.mount(shown, "/w"));
        }
        request.mounts.push(Mount {
            write: true,
            ..world.mount("project", dest)
        });
        grants.plan(&request)
    };
    assert!(plan(None, "/w/x").is_ok());
    assert!(plan(Some("plugin"), "/w/x").is_ok());
    assert!(plan(Some("data/work"), "/w/x").is_err());
    assert!(plan(Some("data/work"), "/w/sub/x").is_err());
    assert!(plan(Some("data"), "/w/work/x").is_err());
    // This one is inside a protected folder, which stays where it is.
    let mut request = world.request();
    request.write = vec![world.at("project"), world.at("project/.git/worktrees")];
    assert!(world.nested_grants().plan(&request).is_ok());
}

/// A rule on a folder holds for everything mounted in it.
#[test]
fn a_right_over_a_folder_is_needed_for_what_is_mounted_in_it() {
    if !available(&[Need::RootOwner]) {
        return;
    }
    let world = World::new();
    let plan = |list: List, folder: &str, mounts: &[(&str, &str, bool)]| {
        world.ask(|r| {
            list(r).push(folder.into());
            for (source, dest, write) in mounts {
                r.mounts.push(Mount {
                    write: *write,
                    ..world.mount(source, dest)
                });
            }
        })
    };
    let tools = ("plugin", "/tools", false);
    let run: List = |r| &mut r.execute;
    assert!(plan(run, "/tools", &[tools, ("plugin", "/tools/x", false)]).is_ok());
    assert!(plan(run, "/tools", &[tools, ("project", "/shown", false)]).is_ok());
    assert!(plan(run, "/tools", &[tools, ("project", "/tools/x", false)]).is_err());
    assert!(plan(run, "/usr", &[("plugin/prog", "/usr/bin/env", false)]).is_ok());
    assert!(plan(run, "/usr", &[("data/file", "/usr/bin/env", false)]).is_err());
    // A link in `data/work` may lead into `/tools`.
    let work = ("data/work", "/work", false);
    let behind = ("project", "/work/link/x", false);
    assert!(plan(run, "/tools", &[tools, work, behind]).is_err());

    let sockets: List = |r| &mut r.sockets;
    let data = ("data/work", "/data", true);
    let shared = ("shared", "/data/x", true);
    assert!(plan(sockets, "/data", &[data, ("data/empty", "/data/x", true)]).is_ok());
    assert!(plan(sockets, "/data", &[data, ("project", "/data/x", false)]).is_ok());
    assert!(plan(sockets, "/data", &[data, shared]).is_err());

    // Also for what is shown where it is.
    let inside = world.at("plugin/inside");
    std::fs::create_dir(&inside).unwrap();
    let mut policy = world.policy(&[]);
    policy.read.push(world.at("project"));
    let grants = world.grants_of(&policy);
    let mut request = world.request();
    request.execute.push(world.at("plugin"));
    request.mounts.push(world.mount("project", "plugin/inside"));
    assert!(grants.plan(&request).is_err());
}

/// While the mounts at places that can't change are made, no link is on the way
/// of any. The others follow, wherever they lead.
#[test]
fn mounts_that_a_link_could_lead_away_come_last() {
    let world = World::new();
    let grants = world.grants_of(&world.policy(&[Capability::ProjectWrite]));
    let mut request = world.request();
    for (source, dest, write) in [
        ("data/work", "/a", false),
        ("data", "/a/link", false),
        ("plugin", "/w/deep", false),
        ("project", "/w/deep/er/x", true),
    ] {
        request.mounts.push(Mount {
            write,
            ..world.mount(source, dest)
        });
    }
    let plan = grants.plan(&request).unwrap();
    let dests: Vec<_> = plan.mounts.iter().map(|m| m.dest.to_str()).collect();
    let last = "/w/deep/er/x/.git";
    let expected = ["/a", "/w/deep", "/w/deep/er/x", last, "/a/link"];
    assert_eq!(dests, expected.map(Some));
    let rules = plan.policy.child.unwrap();
    assert_eq!(rules.read_only, [Path::new(last)]);
}

/// The service can't change the project, but a link in it leads away as well.
#[test]
fn a_link_that_the_service_did_not_make_leads_away_too() {
    let world = World::new();
    symlink("/tools", world.at("project/link")).unwrap();
    symlink("/tools", world.at("plugin/link")).unwrap();
    let ask = |place: &str| {
        world.ask(|r| {
            r.execute.push("/tools".into());
            r.mounts.push(world.mount("plugin", "/tools"));
            r.mounts.push(world.mount("project", "/shown"));
            r.mounts.push(world.mount("project/src", place));
        })
    };
    assert!(ask("/shown/src/x").is_ok());
    assert!(ask("/shown/link/x").is_err());
    assert!(ask("/shown/link").is_err());

    // Nor may a folder with a protected one be behind it.
    let grants = world.grants_of(&world.policy(&[Capability::ProjectWrite]));
    for (dest, fine) in [("/w/x", true), ("/w/link/x", false)] {
        let mut request = world.request();
        request.mounts.push(world.mount("plugin", "/w"));
        request.mounts.push(Mount {
            write: true,
            ..world.mount("project", dest)
        });
        assert_eq!(grants.plan(&request).is_ok(), fine, "{dest}");
    }
}
