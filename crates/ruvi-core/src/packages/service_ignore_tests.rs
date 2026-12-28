//! Tests of the user's Git ignore rules that a service gets.

use super::*;
use crate::packages::service_ignore::{ANSWER_LIMIT, SYSTEM_CONFIG, without_git};

const DEFAULT: &str = "home/.config/git/ignore";
const SETTINGS: &str = "home/.gitconfig";

impl World {
    fn write(&self, name: &str, text: &str) {
        let file = self.at(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    /// Makes `home/.gitconfig` name `file`, in the way Git reads it.
    fn choose(&self, file: &str) {
        self.write(SETTINGS, &format!("[core]\n\texcludesFile = {file}\n"));
    }

    /// The rules that the service of `work/repo` gets.
    fn rules(&self) -> Result<String, String> {
        self.rules_of("work/repo")
    }

    fn rules_of(&self, opened: &str) -> Result<String, String> {
        self.with(opened, |request| {
            let access = ServiceAccess::resolve(request).unwrap();
            let policy = access.prepare(request).map_err(|err| err.to_string())?;
            let file = access.ignore_file.as_ref().unwrap();
            assert!(policy.read.contains(file) && !policy.write.contains(file));
            assert!(access.vars().contains(&(IGNORE_VAR, file.clone())));
            for private in [DEFAULT, SETTINGS, "home/.gitignore"] {
                assert!(!policy.read.contains(&self.at(private)), "{private}");
            }
            Ok(std::fs::read_to_string(file).unwrap())
        })
    }
}

#[test]
fn the_rules_are_the_ones_git_uses() {
    if !available(&[Need::RootOwner]) {
        return;
    }
    let world = World::new("");
    assert_eq!(world.rules().unwrap(), "", "there are none");
    world.write(DEFAULT, "default\n");
    assert_eq!(world.rules().unwrap(), "default\n");

    world.write("home/.gitignore", ".env\n");
    world.choose("~/.gitignore");
    assert_eq!(world.rules().unwrap(), ".env\n");

    // A part of the config that counts in this folder only.
    let repo = world.at("work/repo");
    let part = format!(
        "[includeIf \"gitdir:{}/\"]\n\tpath = work\n",
        repo.display()
    );
    world.write(
        SETTINGS,
        &format!("[core]\n\texcludesFile = ~/.gitignore\n{part}"),
    );
    world.write("home/work", "[core]\n\texcludesFile = ~/work-ignore\n");
    world.write("home/work-ignore", "work\n");
    assert_eq!(world.rules().unwrap(), "work\n");

    // As for Git, a file that isn't there has no rules.
    world.choose("~/nowhere");
    assert_eq!(world.rules().unwrap(), "");
    // And an empty name turns the default off.
    world.choose("");
    assert_eq!(world.rules().unwrap(), "");
}

/// Why: a repository from somebody else could name a private file of the
/// user, and Ruvi would copy it into the sandbox.
#[test]
fn the_project_does_not_choose_the_file() {
    if !available(&[Need::RootOwner]) {
        return;
    }
    let world = World::new("");
    world.write("home/key", "secret");
    let key = world.at("home/key");
    let config = format!(
        "[core]\n\trepositoryformatversion = 0\n\texcludesFile = {}\n",
        key.display()
    );
    world.write("work/repo/.git/config", &config);
    std::fs::create_dir_all(world.at("work/repo/.git/refs")).unwrap();
    assert_eq!(world.rules().unwrap(), "");
    world.write("home/.gitignore", ".env\n");
    world.choose("~/.gitignore");
    assert_eq!(world.rules().unwrap(), ".env\n");

    // Git would look for this one in the project.
    world.choose("rules");
    symlink(&key, world.at("work/repo/rules")).unwrap();
    let refused = world.rules().unwrap_err();
    assert!(refused.contains("only a full path"), "{refused}");
}

/// Why: a plugin that changes the project, or its own data, could put a link
/// to a private file where the user keeps the rules.
#[test]
fn a_link_of_a_plugin_leads_nowhere() {
    if !available(&[Need::RootOwner]) {
        return;
    }
    let world = World::new("");
    world.write("home/key", "secret");
    for folder in ["work/repo", "data/plugin-data/demo"] {
        let rules = world.at(folder).join("rules");
        world.choose(rules.to_str().unwrap());
        symlink(world.at("home/key"), &rules).unwrap();
        let refused = world.rules().unwrap_err();
        assert!(
            refused.contains("a link that a plugin can change"),
            "{refused}"
        );
    }

    // One of the user's own is fine, as with dotfiles.
    world.write("work/other/rules", "mine\n");
    symlink(world.at("work/other/rules"), world.at("home/rules")).unwrap();
    world.choose("~/rules");
    assert_eq!(world.rules().unwrap(), "mine\n");
}

/// Why: without the rules, a service would copy private files and say nothing.
#[test]
fn rules_that_cannot_be_read_stop_the_start() {
    if !available(&[Need::RootOwner]) {
        return;
    }
    let world = World::new("");
    world.write("home/large", &"x".repeat(1024 * 1024 + 1));
    for (file, says) in [("~/large", "larger than 1024 KiB"), ("~/", "not a file")] {
        world.choose(file);
        let refused = world.rules().unwrap_err();
        assert!(refused.contains(says), "{refused}");
    }
    world.write(SETTINGS, "[core\n");
    let refused = world.rules().unwrap_err();
    assert!(refused.contains("cannot ask Git"), "{refused}");
}

/// Why: Git reads the project's config too, before Ruvi leaves its values
/// out. One that includes a file which never ends held the start, and the
/// starts after it, for ever.
#[test]
fn a_project_that_holds_git_does_not_hold_the_start() {
    if !available(&[Need::RootOwner]) {
        return;
    }
    let world = World::new("");
    // It is Git's own answer, which nobody else writes.
    let endless = "[include]\n\tpath = /proc/self/fd/1\n";
    world.write("work/repo/.git/config", endless);
    let (done, refused) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        // The test may be over.
        let _ = done.send(world.rules().unwrap_err());
    });
    let refused = refused.recv_timeout(ANSWER_LIMIT * 2);
    let refused = refused.expect("it is held");
    assert!(refused.contains("didn't answer"), "{refused}");
}

impl World {
    /// Makes `.env` a rule for `folder` alone, in the way Git reads it.
    fn choose_for(&self, folder: &str) {
        let part = format!("[includeIf \"gitdir:{folder}/\"]\n\tpath = work\n");
        self.write(SETTINGS, &part);
        self.write("home/work", "[core]\n\texcludesFile = ~/work-ignore\n");
        self.write("home/work-ignore", ".env\n");
    }
}

/// Makes data in a folder the repository of `work/repo`.
type Join = fn(&World);

/// Why: Git goes on without a repository that it refuses, and then without
/// the parts of the user's config for that folder. It only warns.
#[test]
fn a_repository_that_git_refuses_does_not_hide_rules() {
    const GOOD: &str = "[core]\n\trepositoryformatversion = 0\n";
    const UNKNOWN: &str =
        "[core]\n\trepositoryformatversion = 1\n[extensions]\n\tnobodyKnows = 1\n";
    if !available(&[Need::RootOwner]) {
        return;
    }
    // Where the data is, and what makes it the project's. Ruvi knows only the
    // first one.
    let nothing = |_: &World| {};
    let file = |world: &World| world.write("work/repo/.git", "gitdir: data\n");
    let link = |world: &World| symlink("data", world.at("work/repo/.git")).unwrap();
    let shared = |world: &World| world.write("work/repo/.git/commondir", ".\n");
    let kinds: [(&str, Join); 4] = [
        (".git", nothing),
        ("data", file),
        ("data", link),
        (".git", shared),
    ];
    for (number, (data, join)) in kinds.into_iter().enumerate() {
        let world = World::new("");
        world.choose_for(world.at("work").to_str().unwrap());
        std::fs::remove_dir_all(world.at("work/repo/.git")).unwrap();
        let data = format!("work/repo/{data}");
        make_repository(&world.at(&data));
        join(&world);
        world.write(&format!("{data}/config"), GOOD);
        assert_eq!(world.rules().as_deref(), Ok(".env\n"), "{number}");
        world.write(&format!("{data}/config"), UNKNOWN);
        let refused = world.rules().expect_err(&number.to_string());
        assert!(refused.contains("cannot ask Git"), "{refused}");
    }
}

/// Why: Git would find the repository around it, with other rules.
#[test]
fn a_broken_repository_is_not_the_one_around_it() {
    if !available(&[Need::RootOwner]) {
        return;
    }
    let world = World::new("");
    make_repository(&world.at("work/.git"));
    std::fs::remove_dir_all(world.at("work/repo/.git/refs")).unwrap();
    let refused = world.rules().unwrap_err();
    assert!(refused.contains("another repository"), "{refused}");
}

/// Why: the user's config names the folder as the user does, which can be
/// through a link of theirs.
#[test]
fn rules_for_a_folder_behind_a_link_count() {
    if !available(&[Need::RootOwner]) {
        return;
    }
    let world = World::new("");
    symlink(world.at("work"), world.at("home/w")).unwrap();
    world.choose_for("~/w");
    assert_eq!(world.rules_of("home/w/repo").as_deref(), Ok(".env\n"));
    assert_eq!(world.rules_of("home/w/repo/sub").as_deref(), Ok(".env\n"));
}

/// Why: a Git that Ruvi doesn't find, such as one only in the user's folders,
/// is no reason to think that the user ignores nothing.
#[test]
fn without_git_a_config_of_the_user_stops_the_start() {
    let world = World::new("");
    let start = || without_git(&world.at("home"), &world.at("home/.config"));
    if !Path::new(SYSTEM_CONFIG).exists() {
        start().unwrap();
    }
    for config in [SETTINGS, "home/.config/git/config"] {
        world.write(config, "");
        let refused = start().unwrap_err().to_string();
        assert!(refused.contains("no Git that belongs to root"), "{refused}");
        std::fs::remove_file(world.at(config)).unwrap();
    }
}

#[test]
fn only_a_service_that_reads_the_project_gets_them() {
    // To write is to read too.
    let mut world = World::new("");
    world.requested = vec![Capability::ProjectWrite];
    let service = world.spec.service.as_mut().unwrap();
    service.allow.push(Capability::ProjectWrite);
    assert!(world.resolve("work/repo").unwrap().ignore_file.is_some());
    world.requested = vec![Capability::ListenLocal];
    let access = world.resolve("work/repo").unwrap();
    assert_eq!(access.ignore_file, None);
    assert!(access.vars().iter().all(|(name, _)| *name != IGNORE_VAR));
}
