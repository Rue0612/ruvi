//! Tests of links around a service's project: of the file system, and of a
//! linked worktree to its repository.

use super::*;

const CLOSED: &str = "[[projects]]\npath = \"{base}/work/repo\"\nallow = []\n";

/// Makes `folder` a linked worktree of the repository in `common`.
fn link(world: &World, folder: &str, common: &str) {
    let common = world.at(common);
    make_repository(&common);
    let admin = common.join("worktrees/linked");
    std::fs::create_dir_all(&admin).unwrap();
    std::fs::create_dir_all(world.at(folder)).unwrap();
    std::fs::write(admin.join("HEAD"), "ref: refs/heads/linked\n").unwrap();
    std::fs::write(admin.join("commondir"), "../..\n").unwrap();
    let file = world.at(folder).join(".git");
    std::fs::write(admin.join("gitdir"), format!("{}\n", file.display())).unwrap();
    std::fs::write(&file, format!("gitdir: {}\n", admin.display())).unwrap();
}

#[test]
fn a_worktree_of_a_closed_repository_has_no_service() {
    let sub = CLOSED.replace("work/repo", "work/repo/sub");
    for (projects, refuses) in [("", None), (CLOSED, Some(".git")), (&sub, Some("sub"))] {
        let world = World::new(projects);
        for folder in ["work/linked", "data/plugin-data/demo/projects/k/work"] {
            link(&world, folder, "work/repo/.git");
            let resolved = world.resolve(folder);
            let Some(place) = refuses else {
                assert!(resolved.is_ok(), "{resolved:?}");
                continue;
            };
            let refused = resolved.unwrap_err().to_string();
            assert!(
                refused.contains(&format!("/work/repo/{place}")),
                "{refused}"
            );
        }
    }
}

/// Reading the project is reading its commits, which are in the repository.
#[test]
fn reading_a_worktree_reads_its_repository_and_changes_nothing() {
    if !available(&[Need::RootOwner]) {
        return;
    }
    let mut world = World::new("");
    let own = "data/plugin-data/demo/projects/k/work";
    let common = world.at("work/repo/.git");
    for requested in [vec![Capability::ProjectRead], Vec::new()] {
        world.requested = requested;
        let reads = !world.requested.is_empty();
        for folder in ["work/linked", own] {
            link(&world, folder, "work/repo/.git");
            world.with(folder, |request| {
                let access = ServiceAccess::resolve(request).unwrap();
                let policy = access.prepare(request).unwrap();
                assert_eq!(policy.read.contains(&common), reads, "{folder}");
                assert!(!policy.read.contains(&world.at("work/repo")));
                assert!(!policy.write.iter().any(|dir| dir.starts_with(&common)));
            });
        }
    }
}

/// What is no project is no repository of a project either.
#[test]
fn the_repository_of_a_worktree_is_checked_like_a_project() {
    let own = "data/plugin-data/demo/projects/k/work";
    for (folder, common, why) in [
        ("work/linked", "config/.git", "Ruvi's own folders"),
        ("work/linked", "home/.git", "home folder"),
        (
            "work/linked",
            "data/plugin-data/another/r/.git",
            "Ruvi's own folders",
        ),
        (own, "data/plugin-data/another/r/.git", "Ruvi's own folders"),
        (
            own,
            "data/plugin-data/demo/projects/other/r/.git",
            "Ruvi's own folders",
        ),
        (
            "work/linked",
            "data/plugin-data/demo/projects/k/r/.git",
            "Ruvi's own folders",
        ),
    ] {
        let world = World::new("");
        link(&world, folder, common);
        let refused = world.refusal(folder);
        assert!(refused.contains(why), "{common}: {refused}");
    }
    let world = World::new("");
    link(&world, own, "data/plugin-data/demo/projects/k/r/.git");
    assert!(world.resolve(own).is_ok());
}

/// The plugin changes what the worktree belongs to after it was checked.
#[test]
fn the_repository_that_was_checked_is_the_one_it_gets() {
    if !available(&[Need::RootOwner]) {
        return;
    }
    let world = World::new(&CLOSED.replace("work/repo", "work/closed"));
    let own = "data/plugin-data/demo/projects/k/work";
    std::fs::create_dir_all(world.at(own)).unwrap();
    for first in [None, Some("work/repo/.git")] {
        let _ = std::fs::remove_file(world.at(own).join(".git"));
        if let Some(common) = first {
            link(&world, own, common);
        }
        world.with(own, |request| {
            let mut access = ServiceAccess::resolve(request).unwrap();
            link(&world, own, "work/closed/.git");
            // Git already sees the new one, and the user's rules for it could
            // be others.
            assert_eq!(access.prepare(request).is_err(), first.is_some());
            // The policy doesn't rely on that.
            access.ignore_file = None;
            let policy = access.prepare(request).unwrap();
            let closed = world.at("work/closed");
            let mut paths = policy.write.iter().chain(&policy.read);
            assert!(!paths.any(|path| path.starts_with(&closed)), "{first:?}");
            let open = world.at("work/repo/.git");
            assert_eq!(policy.read.contains(&open), first.is_some());
        });
    }
}

/// Closing a folder still counts when a link took its place.
#[test]
fn a_closed_folder_that_became_a_link_is_still_closed() {
    let world = World::new(&CLOSED.replace("work/repo", "work/repo/sub"));
    std::fs::remove_dir(world.at("work/repo/sub")).unwrap();
    symlink(world.at("work/other"), world.at("work/repo/sub")).unwrap();
    let refused = world.refusal("work/repo");
    assert!(refused.contains("/work/repo/sub"), "{refused}");
}

/// An entry whose path goes through a link takes away and never gives.
#[test]
fn an_entry_through_a_link_only_takes_from_the_service() {
    for (entry, starts) in [
        ("service = { allow = [\"project-read\"] }", false),
        ("allow = [\"ui\"]", false),
        (
            "service = { allow = [\"project-read\", \"listen-local\", \"exec\"] }",
            true,
        ),
    ] {
        let projects = format!("[[projects]]\npath = \"{{base}}/link\"\n{entry}\n");
        let mut world = World::new(&projects);
        symlink(world.at("work/repo"), world.at("link")).unwrap();
        match world.resolve("work/repo") {
            Ok(_) => assert!(starts, "{entry}"),
            Err(refused) => {
                assert!(!starts, "{refused}");
                assert!(refused.to_string().contains("/link\""), "{refused}");
            }
        }
        assert!(world.resolve("work/other").is_ok(), "{entry}");
        world.requested.push(Capability::Exec);
        assert!(world.resolve("work/repo").is_err(), "{entry}");
    }
}

/// Git runs what its `config` and `hooks` say, so a service never changes
/// them, wherever they are.
#[test]
fn a_project_that_is_or_hides_git_data_has_no_service() {
    if !available(&[Need::RootOwner]) {
        return;
    }
    let mut world = World::new("");
    let write = Capability::ProjectWrite;
    world.requested = vec![Capability::ProjectRead, write];
    let service = world.spec.service.as_mut().unwrap();
    service.allow.clone_from(&world.requested);
    for data in ["home/.git", "work/bare.git", "work/hidden/.bare"] {
        make_repository(&world.at(data));
        std::fs::create_dir_all(world.at(data).join("refs")).unwrap();
        std::fs::create_dir_all(world.at(data).join("hooks")).unwrap();
    }
    let hidden = world.at("work/hidden/.git");
    std::fs::write(hidden, "gitdir: ./.bare\n").unwrap();
    for opened in [
        "home/.git",
        "home/.git/hooks",
        "work/bare.git",
        "work/bare.git/hooks",
        "work/hidden",
        "work/hidden/.bare/hooks",
    ] {
        let refused = world.refusal(opened);
        assert!(refused.contains("Git's own data"), "{opened}: {refused}");
    }

    // A worktree next to its repository's data is an ordinary project.
    link(&world, "work/hidden/main", "work/hidden/.bare");
    assert!(world.resolve("work/hidden/main").is_ok());

    // One around that data keeps it read-only.
    link(&world, "work/around", "work/around/data");
    let policy = world.with("work/around", |request| {
        let access = ServiceAccess::resolve(request).unwrap();
        access.prepare(request).unwrap()
    });
    assert!(policy.protected.contains(&world.at("work/around/data")));

    // Without `project-write` the hidden data can't change.
    world.requested.pop();
    assert!(world.resolve("work/hidden").is_ok());
}

/// The data of a submodule is in the repository around it.
#[test]
fn a_worktree_of_a_closed_submodule_has_no_service() {
    let world = World::new(&CLOSED.replace("work/repo", "work/repo/sub"));
    link(&world, "work/linked", "work/repo/.git/modules/sub");
    let refused = world.refusal("work/linked");
    assert!(refused.contains("/work/repo/sub"), "{refused}");
}

#[test]
fn links_without_an_end_lead_to_no_project() {
    let world = World::new("");
    let mut last = world.at("work/repo");
    for number in 0..45 {
        let next = world.at(&format!("link{number}"));
        symlink(&last, &next).unwrap();
        last = next;
    }
    let refused = world.refusal("link44");
    assert!(refused.contains("links"), "{refused}");
    assert!(!refused.contains("write `allow"), "{refused}");
}

/// Ruvi's own repository, with the `ruvi` that runs built inside it: the
/// service changes nothing there.
#[test]
fn the_repository_of_the_running_ruvi_has_a_service() {
    if !available(&[Need::RootOwner]) {
        return;
    }
    let mut world = World::new("");
    let release = world.at("work/repo/target/release");
    std::fs::create_dir_all(&release).unwrap();
    std::fs::write(release.join("ruvi"), "").unwrap();
    let mut own_files = OwnFiles::default();
    own_files.add_file(&release.join("ruvi"), "the ruvi program itself");
    world.requested = vec![
        Capability::ProjectRead,
        Capability::Exec,
        Capability::ListenLocal,
    ];
    let prepare = |world: &World, path_var: Option<&OsStr>| {
        world.with("work/repo", |request| {
            let request = ServiceRequest {
                own_files: &own_files,
                path_var,
                ..*request
            };
            ServiceAccess::resolve(&request)?.prepare(&request)
        })
    };
    let allow = |world: &mut World| {
        let service = world.spec.service.as_mut().unwrap();
        service.allow.clone_from(&world.requested);
    };
    allow(&mut world);
    for path_var in [None, Some(release.as_os_str())] {
        let policy = prepare(&world, path_var).unwrap();
        assert!(policy.read.contains(&world.at("work/repo")));
        assert!(!policy.write.iter().any(|dir| release.starts_with(dir)));
        assert_eq!(policy.execute.contains(&release), path_var.is_some());
    }

    // `project-write` could replace the program, so the service doesn't start.
    world.requested.push(Capability::ProjectWrite);
    allow(&mut world);
    let refused = prepare(&world, None).unwrap_err().to_string();
    assert!(refused.contains("the ruvi program itself"), "{refused}");
}
