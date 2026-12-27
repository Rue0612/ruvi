//! Tests of the user's Git ignore rules that a service gets.

use super::*;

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
        self.with("work/repo", |request| {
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
    let world = World::new("");
    world.write("home/large", &"x".repeat(1024 * 1024 + 1));
    for (file, says) in [("~/large", "larger than 1 MiB"), ("~/", "not a file")] {
        world.choose(file);
        let refused = world.rules().unwrap_err();
        assert!(refused.contains(says), "{refused}");
    }
    world.write(SETTINGS, "[core\n");
    let refused = world.rules().unwrap_err();
    assert!(refused.contains("cannot ask Git"), "{refused}");
}

#[test]
fn only_a_service_that_reads_the_project_gets_them() {
    let mut world = World::new("");
    world.requested = vec![Capability::ListenLocal];
    let access = world.resolve("work/repo").unwrap();
    assert_eq!(access.ignore_file, None);
    assert!(access.vars().iter().all(|(name, _)| *name != IGNORE_VAR));
}
