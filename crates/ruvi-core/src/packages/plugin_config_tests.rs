//! Overrides whose path goes through a link (decision 0065).

use std::fs;
use std::os::unix::fs::symlink;

use super::*;
use crate::sandbox::Limits;

fn entry(path: &Path, allow: &[Capability]) -> PluginProjectOverride {
    PluginProjectOverride {
        path: path.to_str().unwrap().to_owned(),
        allow: Some(allow.to_vec()),
        env: Some(vec!["TOKEN".to_owned()]),
        config: toml::Table::from_iter([("key".to_owned(), true.into())]),
        ..PluginProjectOverride::default()
    }
}

/// Why: a link must not carry the permissions of one project to another.
#[test]
fn an_override_through_a_link_only_takes_permissions_away() {
    use Capability::{Exec, ProjectRead, ProjectWrite, Ui};
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (project, link) = (base.join("project"), base.join("link"));
    fs::create_dir_all(project.join("part")).unwrap();
    symlink(&project, &link).unwrap();
    let spec = |projects| PluginSpec {
        name: "demo".to_owned(),
        allow: vec![Ui, ProjectRead],
        projects,
        ..PluginSpec::default()
    };
    let root = ProjectRoot::new(&project.join("part"));

    let wide = spec(vec![entry(&link, &[Ui, ProjectWrite, Exec])]);
    let resolved = wide.resolved_for_project(&root);
    assert_eq!(resolved.allow, [Ui]);
    assert!(resolved.env.is_empty() && resolved.config.is_empty());
    let said = wide.limit_message(&root).unwrap();
    assert!(said.contains(link.to_str().unwrap()), "{said}");

    // It adds nothing to a shorter override either.
    let both = spec(vec![
        entry(&project, &[Ui]),
        entry(&link.join("part"), &[Ui, ProjectRead]),
    ]);
    assert_eq!(both.resolved_for_project(&root).allow, [Ui]);

    // No link hides what another one takes away.
    let hidden = spec(vec![
        entry(&link, &[Ui]),
        entry(&link.join("part"), &[Ui, ProjectRead]),
    ]);
    assert_eq!(hidden.resolved_for_project(&root).allow, [Ui]);

    // Not even a longer override with a real path adds to it.
    let longer = spec(vec![
        entry(&link, &[Ui]),
        entry(&project.join("part"), &[Ui, ProjectWrite]),
    ]);
    assert_eq!(longer.resolved_for_project(&root).allow, [Ui]);
}

/// Why: some systems keep the home folder behind a link.
#[test]
fn a_link_to_the_home_folder_is_not_one_of_a_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    fs::create_dir_all(base.join("var/me/code")).unwrap();
    symlink(base.join("var"), base.join("home")).unwrap();
    let home = base.join("home/me");
    let code = home.join("code");
    for raw in ["~/code", code.to_str().unwrap()] {
        let folder = override_folder(raw, Some(&home));
        assert_eq!(folder.real(), base.join("var/me/code"));
        assert!(folder.links().is_empty(), "{raw}");
    }
    symlink("code", home.join("mine")).unwrap();
    assert_eq!(override_folder("~/mine", Some(&home)).links().len(), 1);
}

/// Why: the limits of a folder hold for all that is opened from it.
#[test]
fn a_link_in_a_folder_keeps_the_limits_of_that_folder() {
    use Capability::{Exec, ProjectRead, Ui};
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    fs::create_dir_all(base.join("work/narrow")).unwrap();
    fs::create_dir_all(base.join("work/other/app")).unwrap();
    symlink(base.join("work/other/app"), base.join("work/narrow/app")).unwrap();
    symlink(base.join("work/other/app"), base.join("work/mine")).unwrap();
    let mut spec = PluginSpec {
        name: "demo".to_owned(),
        allow: vec![Ui, Exec],
        env: vec!["TOKEN".to_owned(), "SECRET".to_owned()],
        projects: vec![entry(&base.join("work/narrow"), &[Ui, ProjectRead])],
        ..PluginSpec::default()
    };
    let through = ProjectRoot::new(&base.join("work/narrow/app"));
    let resolved = spec.resolved_for_project(&through);
    assert_eq!(resolved.allow, [Ui]);
    assert_eq!(resolved.env, ["TOKEN"]);
    assert!(spec.limit_message(&through).unwrap().contains("led here"));

    // The user's own link, in a folder whose entry holds the project too.
    let mine = ProjectRoot::new(&base.join("work/mine"));
    spec.projects.push(entry(&base.join("work"), &[Ui]));
    spec.projects
        .push(entry(&base.join("work/other"), &[Ui, Exec]));
    assert_eq!(spec.resolved_for_project(&mine).allow, [Ui, Exec]);
    assert_eq!(spec.limit_message(&mine), None);
}

/// Why: a plugin would borrow what the user gave to another project.
#[test]
fn a_plugins_link_brings_nothing_of_the_projects_entry() {
    use Capability::{Exec, Ui};
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (data, project) = (base.join("data"), base.join("project"));
    fs::create_dir(&data).unwrap();
    fs::create_dir(&project).unwrap();
    symlink(&project, data.join("away")).unwrap();
    let spec = PluginSpec {
        name: "demo".to_owned(),
        allow: vec![Ui],
        projects: vec![entry(&project, &[Ui, Exec])],
        ..PluginSpec::default()
    };
    let open = |path: &Path| ProjectRoot::new(path).checked_against(std::slice::from_ref(&data));
    let own = spec.resolved_for_project(&open(&project));
    assert_eq!((own.allow.len(), own.env.len()), (2, 1));
    let borrowed = spec.resolved_for_project(&open(&data.join("away")));
    assert_eq!(borrowed.allow, [Ui]);
    assert!(borrowed.env.is_empty() && borrowed.config.is_empty());
}

/// Why: the limits of an entry count for the folder it names in
/// `config.toml`, wherever that leads.
#[test]
fn an_entry_counts_by_its_written_path_too() {
    use Capability::{Exec, Ui};
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let (narrow, wide) = (base.join("narrow"), base.join("wide"));
    fs::create_dir_all(narrow.join("app")).unwrap();
    fs::create_dir_all(wide.join("app")).unwrap();
    let spec = PluginSpec {
        name: "demo".to_owned(),
        allow: vec![Ui, Exec],
        projects: vec![entry(&narrow, &[Ui]), entry(&wide.join("app"), &[Ui, Exec])],
        ..PluginSpec::default()
    };
    let opened = ProjectRoot::new(&narrow.join("app"));
    fs::rename(&narrow, base.join("old")).unwrap();
    symlink(&wide, &narrow).unwrap();
    // Saving `config.toml` looks at the entries again.
    assert_eq!(spec.resolved_for_project(&opened).allow, [Ui]);
    let reopened = ProjectRoot::new(&narrow.join("app"));
    assert_eq!(spec.resolved_for_project(&reopened).allow, [Ui]);
    let own = ProjectRoot::new(&wide.join("app"));
    assert_eq!(spec.resolved_for_project(&own).allow, [Ui]);
}

/// Why: the system follows links that Ruvi doesn't, so the project could be
/// any other.
#[test]
fn a_way_that_is_too_long_gives_nothing() {
    use Capability::Ui;
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let project = base.join("project");
    fs::create_dir(&project).unwrap();
    let far = format!("/{}{}", "../".repeat(300), project.to_str().unwrap());
    symlink(far, base.join("far")).unwrap();
    symlink("far/../project", base.join("back")).unwrap();
    let spec = PluginSpec {
        name: "demo".to_owned(),
        allow: vec![Ui],
        env: vec!["TOKEN".to_owned()],
        sites: vec!["api.example.com".parse().unwrap()],
        ..PluginSpec::default()
    };
    let shell = |link| ProjectRoot::new(&project).opened_from(&base.join(link), false);
    for link in ["far", "back"] {
        for root in [ProjectRoot::new(&base.join(link)), shell(link)] {
            let resolved = spec.resolved_for_project(&root);
            assert_eq!(resolved, ResolvedPluginSpec::default(), "{link}");
            assert!(spec.sites_limited(&root, &spec.sites));
            assert!(spec.limit_message(&root).unwrap().contains("too many"));
        }
    }
    let own = spec.resolved_for_project(&ProjectRoot::new(&project));
    assert_eq!(own.env, ["TOKEN"]);
}

/// Why: a table that is read wrong would leave a plugin with other limits than
/// the user wrote.
#[test]
fn limits_come_from_the_plugins_own_tables() {
    let read = |text: &str| -> PluginSpec { toml::from_str(text).unwrap() };
    let base = "name = \"demo\"\nurl = \"/demo\"\nversion = \"1\"\n";
    let spec = read(base);
    assert_eq!(spec.limits(), Limits::PLUGIN);
    assert_eq!(spec.service.unwrap_or_default().limits(), Limits::SERVICE);

    let spec = read(&format!(
        "{base}memory_mb = 512\n[service]\ncpu_cores = 4\nmemory_mb = 2048\n"
    ));
    assert_eq!(spec.limits().memory_mb.get(), 512);
    assert_eq!(spec.limits().cpu_cores, Limits::PLUGIN.cpu_cores);
    let service = spec.service.unwrap().limits();
    assert_eq!(
        (service.memory_mb.get(), service.cpu_cores.get()),
        (2048, 4)
    );

    let none = toml::from_str::<PluginSpec>(&format!("{base}memory_mb = 0\n"));
    assert!(none.is_err(), "nothing runs with no memory");
    let project = format!("{base}[[projects]]\npath = \"/p\"\nservice = {{ memory_mb = 9 }}\n");
    let refused = read(&project).validate().unwrap_err().to_string();
    assert!(refused.contains("[plugin.demo.service]"), "{refused}");
}
