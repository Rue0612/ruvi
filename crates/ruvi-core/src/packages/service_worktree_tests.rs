//! Tests of a service in a linked worktree, whose Git data is elsewhere.

use super::*;

const CLOSED: &str = "[[projects]]\npath = \"{base}/work/repo\"\nallow = []\n";

/// Makes `folder` a linked worktree of the repository in `common`.
fn link(world: &World, folder: &str, common: &str) {
    let common = world.at(common);
    make_repository(&common);
    let admin = common.join("worktrees/linked");
    std::fs::create_dir_all(&admin).unwrap();
    std::fs::create_dir_all(world.at(folder)).unwrap();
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
    let world = World::new(&CLOSED.replace("work/repo", "work/closed"));
    let own = "data/plugin-data/demo/projects/k/work";
    std::fs::create_dir_all(world.at(own)).unwrap();
    for first in [None, Some("work/repo/.git")] {
        let _ = std::fs::remove_file(world.at(own).join(".git"));
        if let Some(common) = first {
            link(&world, own, common);
        }
        world.with(own, |request| {
            let access = ServiceAccess::resolve(request).unwrap();
            link(&world, own, "work/closed/.git");
            let policy = access.prepare(request).unwrap();
            let closed = world.at("work/closed");
            let mut paths = policy.write.iter().chain(&policy.read);
            assert!(!paths.any(|path| path.starts_with(&closed)), "{first:?}");
            let open = world.at("work/repo/.git/objects");
            assert_eq!(policy.write.contains(&open), first.is_some());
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
