//! Tests of how `config.toml` turns into the access of a plugin's service.

use std::os::unix::fs::{PermissionsExt as _, symlink};

use super::*;

#[path = "service_worktree_tests.rs"]
mod worktrees;

const CONFIG: &str = r#"
url = "https://example.com/demo"
version = "1.0"
allow = ["ui", "exec"]
sites = ["api.example.com", "unasked.example.com"]
env = ["DEMO_KEY"]

[service]
allow = ["project-read", "git-write"]

[config]
color = "red"
size = 1
"#;

struct World {
    _dir: tempfile::TempDir,
    base: PathBuf,
    spec: PluginSpec,
    requested: Vec<Capability>,
}

impl World {
    /// `projects` is added to [`CONFIG`]; `{base}` in it is the world's folder.
    fn new(projects: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        for name in [
            "home",
            "data/plugins/demo/source",
            "data/plugin-data/demo",
            "data/plugin-services/demo/1.0.0",
            "work/repo/sub",
            "work/repo/src",
            "work/other",
        ] {
            std::fs::create_dir_all(base.join(name)).unwrap();
        }
        let git = base.join("work/repo/.git");
        std::fs::create_dir_all(git.join("objects")).unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let text = format!("{CONFIG}{projects}").replace("{base}", base.to_str().unwrap());
        let mut spec: PluginSpec = toml::from_str(&text).unwrap();
        "demo".clone_into(&mut spec.name);
        Self {
            _dir: dir,
            base,
            spec,
            requested: vec![Capability::ProjectRead, Capability::GitWrite],
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.base.join(name)
    }

    fn with<T>(&self, opened: &str, then: impl FnOnce(&ServiceRequest) -> T) -> T {
        let own_files = OwnFiles::default();
        then(&ServiceRequest {
            spec: &self.spec,
            opened: &ProjectRoot::new(&self.at(opened)),
            program: &self.at("data/plugin-services/demo/1.0.0/daemon"),
            requested: &self.requested,
            sites: &["api.example.com", "blocked.example.com"].map(|s| s.parse().unwrap()),
            plugins_dir: &self.at("data/plugins"),
            data_dir: &self.at("data/plugin-data/demo"),
            private: &[&self.at("config/ruvi/config.toml"), &self.at("state")],
            own_files: &own_files,
            path_var: None,
            home: Some(&self.at("home")),
        })
    }

    fn resolve(&self, opened: &str) -> Result<ServiceAccess, ServiceRefused> {
        self.with(opened, ServiceAccess::resolve)
    }

    fn refusal(&self, opened: &str) -> String {
        self.resolve(opened).expect_err("refused").to_string()
    }
}

#[test]
fn it_gets_its_own_list_and_not_the_plugins() {
    let mut world = World::new("");
    let access = world.resolve("work/repo").unwrap();
    assert_eq!(
        access.granted,
        [Capability::ProjectRead, Capability::GitWrite]
    );
    assert_eq!(access.env, ["DEMO_KEY"]);
    let sites: Vec<_> = access.sites.iter().map(ToString::to_string).collect();
    assert_eq!(sites, ["api.example.com"]);

    // Allowed and not asked for gives nothing.
    world.requested.pop();
    let access = world.resolve("work/repo").unwrap();
    assert_eq!(access.granted, [Capability::ProjectRead]);

    // The plugin's own `exec` isn't the service's.
    world.requested.push(Capability::Exec);
    let refused = world.refusal("work/repo");
    assert!(refused.contains("needs `exec`"), "{refused}");
    let line = "`allow = [\"project-read\", \"git-write\", \"exec\"]` in [plugin.demo.service]";
    assert!(refused.contains(line), "{refused}");
}

#[test]
fn every_folder_of_a_repository_has_the_same_service() {
    let world = World::new("");
    let root = world.resolve("work/repo").unwrap();
    let inside = world.resolve("work/repo/sub").unwrap();
    assert_eq!(root.folders, inside.folders);
    assert_eq!(inside.project.path(), world.at("work/repo"));
    assert_ne!(root.folders, world.resolve("work/other").unwrap().folders);
}

#[test]
fn without_its_section_a_service_never_starts() {
    let mut world = World::new("");
    world.spec.service = None;
    let refused = world.refusal("work/repo");
    let line = "`allow = [\"project-read\", \"git-write\"]` in [plugin.demo.service]";
    assert!(refused.contains(line), "{refused}");

    // An entry for one project can't add it.
    let mut world = World::new(
        "[[projects]]\npath = \"{base}/work/repo\"\nservice = { allow = [\"project-read\", \"git-write\"] }\n",
    );
    assert!(world.resolve("work/repo").is_ok());
    world.spec.service = None;
    let refused = world.refusal("work/repo");
    assert!(refused.contains(line), "{refused}");
}

/// Closing a folder to the plugin closes it to its service.
#[test]
fn an_entry_with_allow_and_no_service_turns_it_off_there() {
    let world = World::new("[[projects]]\npath = \"{base}/work/repo\"\nallow = [\"ui\"]\n");
    assert!(world.resolve("work/other").is_ok());
    let refused = world.refusal("work/repo");
    let entry = format!(
        "`service = {{ allow = [\"project-read\", \"git-write\"] }}` in \
         [[plugin.demo.projects]] with path = \"{}\"",
        world.at("work/repo").display()
    );
    assert!(refused.contains(&entry), "{refused}");

    let less = World::new(
        "[[projects]]\npath = \"{base}/work/repo\"\nservice = { allow = [\"project-read\"] }\n",
    )
    .refusal("work/repo");
    assert!(less.contains("needs `git-write`"), "{less}");
    assert!(less.contains("[[plugin.demo.projects]]"), "{less}");
}

#[test]
fn a_service_is_given_only_what_a_service_can_have() {
    let with = |projects: &str| World::new(projects).spec.validate();
    let entry = "[[projects]]\npath = \"/x\"\nservice = { allow = [\"exec\"] }\n";
    assert!(with(entry).is_ok());
    let refused = with(&entry.replace("exec", "ui")).unwrap_err().to_string();
    assert!(refused.contains("projects.service.allow"), "{refused}");

    let mut world = World::new("");
    world
        .spec
        .service
        .as_mut()
        .unwrap()
        .allow
        .push(Capability::Review);
    let refused = world.refusal("work/repo");
    assert!(refused.contains("service.allow"), "{refused}");
    assert!(refused.contains("`review`"), "{refused}");
}

/// The service works on the whole repository, so a folder inside that is given
/// less would be opened by it, whichever folder the window has.
#[test]
fn a_folder_that_is_given_less_than_its_repository_starts_none() {
    for (limit, word) in [
        ("service = { allow = [\"project-read\"] }", "`git-write`"),
        ("allow = []", "`service`"),
        ("sites = []", "`api.example.com`"),
        ("env = []", "`DEMO_KEY`"),
    ] {
        let table = format!("[[projects]]\npath = \"{{base}}/work/repo/sub\"\n{limit}\n");
        let world = World::new(&table);
        for opened in ["work/repo", "work/repo/sub", "work/repo/src"] {
            let refused = world.refusal(opened);
            for part in [word, "/work/repo/sub,", "/work/repo "] {
                assert!(refused.contains(part), "{limit}: no {part} in: {refused}");
            }
        }
    }
}

#[test]
fn some_folders_are_no_project_for_a_service() {
    let world = World::new("");
    for (opened, why) in [
        ("home", "home folder"),
        ("", "home folder"),
        ("data", "Ruvi's own folders"),
        ("data/plugin-data", "Ruvi's own folders"),
        ("data/plugin-data/demo", "Ruvi's own folders"),
    ] {
        let refused = world.refusal(opened);
        assert!(refused.contains(why), "{opened}: {refused}");
    }
    // Without a home folder it could hold it unseen.
    for home in [None, Some(""), Some("home"), Some("/no/such/home")] {
        world.with("work/repo", |request| {
            let request = ServiceRequest {
                home: home.map(Path::new),
                ..*request
            };
            let refused = ServiceAccess::resolve(&request).unwrap_err();
            assert!(matches!(refused, ServiceRefused::NoHome), "{refused}");
        });
    }
    // Folders of sockets. The home folder of the tests is in `/tmp`.
    world.with("work/repo", |request| {
        for shared in ["/tmp", "/run", "/var"] {
            let opened = ProjectRoot::new(Path::new(shared));
            let request = ServiceRequest {
                opened: &opened,
                home: Some(Path::new("/usr")),
                ..*request
            };
            let refused = ServiceAccess::resolve(&request).unwrap_err();
            assert!(matches!(refused, ServiceRefused::Shared(_)), "{refused}");
        }
    });
}

fn make_repository(git: &Path) {
    std::fs::create_dir_all(git.join("objects")).unwrap();
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
}

#[test]
fn what_ruvi_keeps_from_services_is_in_no_project() {
    let world = World::new("");
    // Dotfiles with Ruvi's `config.toml`, and a folder inside them.
    make_repository(&world.at("config/.git"));
    for opened in [
        "config",
        "config/editor",
        "config/ruvi",
        "state",
        "state/logs",
        "data/plugins/another/source",
        "data/plugin-services",
        "data/plugin-services/another",
        "data/plugin-sidecars/demo",
        "data/servers/some-server",
        "data/plugin-data/another/projects/k/work",
        "data/plugin-data/demo/window",
        "data/plugin-data/demo/projects",
        "data/plugin-data/demo/projects/k",
    ] {
        std::fs::create_dir_all(world.at(opened)).unwrap();
        let refused = world.refusal(opened);
        assert!(
            refused.contains("Ruvi's own folders"),
            "{opened}: {refused}"
        );
    }
}

/// The dotfiles can have a link where `config.toml` is.
#[test]
fn a_link_to_ruvis_config_is_kept_from_services_too() {
    let world = World::new("");
    std::fs::create_dir_all(world.at("config/ruvi")).unwrap();
    std::fs::write(world.at("real.toml"), "").unwrap();
    symlink(world.at("real.toml"), world.at("config/ruvi/config.toml")).unwrap();
    let refused = world.refusal("config");
    assert!(refused.contains("Ruvi's own folders"), "{refused}");
}

/// A worktree that a service made can be opened, and nothing around it.
#[test]
fn a_worktree_of_the_plugin_is_a_project_and_its_parents_are_not() {
    let world = World::new("");
    let work = "data/plugin-data/demo/projects/k/work";
    std::fs::create_dir_all(world.at(work)).unwrap();
    let access = world.resolve(work).unwrap();
    assert_eq!(access.project.path(), world.at(work));

    // The plugin makes a repository of the folder with all its projects.
    make_repository(&world.at("data/plugin-data/demo/projects/.git"));
    let refused = world.refusal(work);
    assert!(refused.contains("Ruvi's own folders"), "{refused}");
}

#[test]
fn a_link_in_a_plugins_folder_leads_to_no_project() {
    let world = World::new("");
    let own = "data/plugin-data/demo/projects/k/work";
    for (at, target) in ["work/other", "data/plugin-data/another/x", own]
        .into_iter()
        .enumerate()
    {
        std::fs::create_dir_all(world.at(target)).unwrap();
        let link = format!("data/plugin-data/demo/link{at}");
        symlink(world.at(target), world.at(&link)).unwrap();
        let refused = world.refusal(&link);
        assert!(refused.contains("a link in a plugin's folder"), "{refused}");
    }
}

/// The project was opened once. A link put in its place later chooses nothing.
#[test]
fn a_link_in_the_place_of_the_open_folder_is_not_followed() {
    let world = World::new("");
    let made = "data/plugin-data/demo/projects/k/work";
    std::fs::create_dir_all(world.at(made)).unwrap();
    for (opened, target) in [(made, "home"), ("work/repo/sub", "work/other")] {
        world.with(opened, |request| {
            let before = ServiceAccess::resolve(request).unwrap();
            std::fs::remove_dir(world.at(opened)).unwrap();
            symlink(world.at(target), world.at(opened)).unwrap();
            let refused = ServiceAccess::resolve(request).unwrap_err();
            assert!(refused.to_string().contains("is a link"), "{refused}");
            // One resolved just before reaches only what it was resolved for.
            match before.prepare(request) {
                Ok(policy) => assert!(!policy.read.contains(&world.at(target))),
                Err(refused) => assert!(refused.to_string().contains("is a link"), "{refused}"),
            }
        });
    }
}

/// An entry whose path goes through a link takes away and never gives.
#[test]
fn an_entry_through_a_link_only_takes_from_the_service() {
    for (entry, starts) in [
        ("service = { allow = [\"project-read\"] }", false),
        ("allow = [\"ui\"]", false),
        (
            "service = { allow = [\"project-read\", \"git-write\", \"exec\"] }",
            true,
        ),
    ] {
        let projects = format!("[[projects]]\npath = \"{{base}}/link\"\n{entry}\n");
        let mut world = World::new(&projects);
        symlink(world.at("work/repo"), world.at("link")).unwrap();
        assert_eq!(world.resolve("work/repo").is_ok(), starts, "{entry}");
        assert!(world.resolve("work/other").is_ok(), "{entry}");
        world.requested.push(Capability::Exec);
        assert!(world.resolve("work/repo").is_err(), "{entry}");
    }
}

/// The file holds what counts in this project and nothing of the others.
#[test]
fn the_config_file_has_only_the_table_of_this_project() {
    let world = World::new(
        "[[projects]]\npath = \"{base}/work/repo\"\nconfig = { size = 2 }\n\
         [[projects]]\npath = \"{base}/work/other\"\nconfig = { size = 3 }\n",
    );
    let access = world.resolve("work/repo").unwrap();
    assert!(!access.config.contains("projects"), "{}", access.config);
    let file: toml::Table = toml::from_str(&access.config).unwrap();
    assert_eq!(file.keys().collect::<Vec<_>>(), ["plugin"]);
    let tables = file["plugin"].as_table().unwrap();
    assert_eq!(tables.keys().collect::<Vec<_>>(), ["demo"]);
    let demo = tables["demo"].as_table().unwrap();
    assert!(!demo.contains_key("name"), "the key of the table says it");
    let given = demo["service"]["allow"].as_array().unwrap();
    assert_eq!(given.len(), 2);
    assert_eq!(demo["config"]["color"].as_str(), Some("red"));
    assert_eq!(demo["config"]["size"].as_integer(), Some(2));
    let services = world.at("data/plugin-services/demo");
    let key = access.folders.key();
    assert_eq!(access.config_file, services.join(format!("{key}.toml")));
}

#[test]
fn resolving_makes_nothing_and_preparing_makes_all() {
    let world = World::new("");
    world.with("work/repo", |request| {
        let access = ServiceAccess::resolve(request).unwrap();
        assert!(!access.folders.own().exists());
        assert!(!access.config_file.exists());

        let policy = access.prepare(request).unwrap();
        let read = std::fs::read_to_string(&access.config_file).unwrap();
        assert_eq!(read, access.config);
        let mode = access.config_file.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(policy.read.contains(&access.config_file));
        assert!(!policy.write.contains(&access.config_file));
        let git = world.at("work/repo/.git");
        assert!(!git.join("worktrees").exists());
        assert!(policy.write.contains(&git.join("objects")));
        let config_dir = world.at("data/plugin-services/demo");
        assert!(!policy.read.contains(&config_dir));
        // Again, for the next start.
        access.prepare(request).unwrap();
        assert_eq!(std::fs::read_dir(&config_dir).unwrap().count(), 2);
    });
}

#[test]
fn drivers_and_their_programs_are_the_plugins_own() {
    let world = World::new("");
    for name in ["plugin-sidecars", "plugin-programs"] {
        for plugin in ["demo", "another"] {
            std::fs::create_dir_all(world.at("data").join(name).join(plugin)).unwrap();
        }
    }
    let policy = world.with("work/repo", |request| {
        let access = ServiceAccess::resolve(request).unwrap();
        access.prepare(request).unwrap()
    });
    for name in ["plugin-sidecars", "plugin-programs"] {
        let dir = world.at("data").join(name);
        assert!(policy.execute.contains(&dir.join("demo")));
        assert!(!policy.read.contains(&dir), "{name}");
        assert!(!policy.read.contains(&dir.join("another")), "{name}");
    }
}

#[test]
fn it_is_told_where_its_folders_are() {
    let world = World::new("");
    let access = world.resolve("work/repo").unwrap();
    let vars: std::collections::BTreeMap<_, _> = access.vars().into_iter().collect();
    assert_eq!(vars["RUVI_SERVICE_DATA"], access.folders.own());
    assert_eq!(vars["RUVI_SERVICE_SHARED"], access.folders.shared());
    assert_eq!(vars["RUVI_SERVICE_CONFIG"], access.config_file);
    assert_eq!(vars["RUVI_SERVICE_PROJECT"], world.at("work/repo"));
    assert_eq!(vars["TMPDIR"], access.folders.tmp());
}

#[test]
fn a_name_that_is_a_path_is_refused() {
    let mut world = World::new("");
    "../demo".clone_into(&mut world.spec.name);
    assert!(world.resolve("work/repo").is_err());
}

/// Ruvi's own repository, with the `ruvi` that runs built inside it: the
/// service changes only Git's data there, which doesn't hold the program.
#[test]
fn the_repository_of_the_running_ruvi_has_a_service() {
    let mut world = World::new("");
    let release = world.at("work/repo/target/release");
    std::fs::create_dir_all(&release).unwrap();
    std::fs::write(release.join("ruvi"), "").unwrap();
    let mut own_files = OwnFiles::default();
    own_files.add_file(&release.join("ruvi"), "the ruvi program itself");
    world.requested = vec![
        Capability::ProjectRead,
        Capability::Exec,
        Capability::GitWrite,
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
        assert!(policy.write.contains(&world.at("work/repo/.git/objects")));
        assert!(!policy.write.iter().any(|dir| release.starts_with(dir)));
        assert_eq!(policy.execute.contains(&release), path_var.is_some());
    }

    // `project-write` could replace the program, so the service doesn't start.
    world.requested.push(Capability::ProjectWrite);
    allow(&mut world);
    let refused = prepare(&world, None).unwrap_err().to_string();
    assert!(refused.contains("the ruvi program itself"), "{refused}");
}
