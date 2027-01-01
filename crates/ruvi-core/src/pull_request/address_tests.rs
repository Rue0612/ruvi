//! Where a pull request goes, and the names it has there.

use super::*;

#[test]
fn a_destination_needs_a_remote_on_github() {
    let world = World::new();
    let project = world.dir.path().join("project");
    assert_eq!(Destination::find(&project), None);
    let remote = "git@github.com:Rue0612/ruvi.git";
    world.git("project", &["remote", "set-url", "origin", remote]);
    let found = Destination::find(&project).unwrap();
    assert_eq!(found.repository, "Rue0612/ruvi");
    assert_eq!(found.base, "main");
    assert!(found.holds(&project.canonicalize().unwrap().join("a.txt")));
    assert!(!found.holds(world.dir.path()));
    // The address that the user pushes to is the one with their login.
    let theirs = "ssh://git@ssh.github.com:443/Rue0612/ruvi.git";
    world.git(
        "project",
        &["remote", "set-url", "--push", "origin", theirs],
    );
    assert_eq!(Destination::find(&project).unwrap().address, theirs);

    for (address, name) in [
        ("https://github.com/a/b", Some("a/b")),
        ("https://github.com/a/b.git/", Some("a/b")),
        ("ssh://git@github.com/a/b.c.git", Some("a/b.c")),
        ("https://github.com.evil.com/a/b", None),
        ("https://user:pass@github.com/a/b", None),
        ("git@github.com:a/b/c", None),
        ("git@github.com:a/..", None),
        ("git@github.com:a/b?x=1", None),
        ("ext::sh -c evil", None),
        ("/srv/a/b", None),
    ] {
        assert_eq!(on_github(address), name, "{address}");
    }
}

#[test]
fn names_and_addresses_have_only_plain_characters() {
    assert_eq!(branch_for("Count the lines"), "ruvi/count-the-lines");
    assert!(is_own_branch("ruvi/count-the-lines-2"));
    for other in ["main", "ruvi/", "ruvi/a/b", "ruvi/*", "ruvi/a b", ""] {
        assert!(!is_own_branch(other), "{other}");
    }
    assert_eq!(branch_for("  --upload-pack=x ..~^:"), "ruvi/upload-pack-x");
    assert_eq!(branch_for("ação"), "ruvi/a-o");
    assert_eq!(branch_for("日本"), "ruvi/change");
    assert!(branch_for(&"ab ".repeat(90)).len() <= MAX_NAME_CHARS + BRANCH_PREFIX.len());
    let to = Destination {
        root: PathBuf::new(),
        address: String::new(),
        repository: "o/r".to_owned(),
        base: "main".to_owned(),
        gets_from: None,
        identity: None,
    };
    assert_eq!(
        to.page("ruvi/a", "A & b=ç", ""),
        "https://github.com/o/r/compare/main...ruvi/a?quick_pull=1&title=A%20%26%20b%3D%C3%A7"
    );
}

#[test]
fn a_description_over_githubs_limit_is_cut_at_a_line() {
    let most = crate::pull_request::code::MAX_BODY_CHARS;
    let fits = "é".repeat(most);
    assert_eq!(fitted(fits.clone()), fits);
    let cut = fitted("a line 🦀\r\n".repeat(most));
    assert!(cut.chars().count() <= most && cut.chars().count() > most - 50);
    assert!(cut.ends_with(&format!("🦀{CUT_HERE}")));
    assert_eq!(fitted("x".repeat(most + 1)).chars().count(), most);
}

#[test]
fn base_branch_prefers_origin_head_then_main_then_master_and_respects_insteadof() {
    let world = World::new();
    let project = world.dir.path().join("project");
    world.git(
        "project",
        &["remote", "set-url", "origin", "gh:Rue0612/ruvi.git"],
    );
    world.git(
        "project",
        &["config", "url.https://github.com/.insteadOf", "gh:"],
    );
    let found = Destination::find(&project).unwrap();
    assert_eq!(found.repository, "Rue0612/ruvi");
    assert_eq!(found.base, "main");

    // Fallback to `master` when neither `origin/HEAD` nor `origin/main` exists.
    world.git("project", &["update-ref", "-d", "refs/remotes/origin/main"]);
    world.git(
        "project",
        &["update-ref", "refs/remotes/origin/master", "HEAD"],
    );
    assert_eq!(Destination::find(&project).unwrap().base, "master");

    // Explicit `origin/HEAD` overrides `master`.
    world.git(
        "project",
        &["update-ref", "refs/remotes/origin/develop", "HEAD"],
    );
    world.git(
        "project",
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/develop",
        ],
    );
    assert_eq!(Destination::find(&project).unwrap().base, "develop");
}
