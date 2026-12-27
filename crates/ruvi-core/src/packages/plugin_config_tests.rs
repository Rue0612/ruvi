//! Overrides whose path goes through a link (decision 0065).

use std::fs;
use std::os::unix::fs::symlink;

use super::*;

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

    // A longer override with a real path decides alone.
    let longer = spec(vec![
        entry(&link, &[]),
        entry(&project.join("part"), &[ProjectWrite]),
    ]);
    assert_eq!(longer.resolved_for_project(&root).allow, [ProjectWrite]);
    assert_eq!(longer.limit_message(&root), None);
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

/// Why: what an entry forbids stays forbidden when a folder in it becomes a
/// link.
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

/// Why: a site added where it is already listed changes nothing.
#[test]
fn the_sites_table_is_one_where_the_site_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    symlink(&base, base.join("link")).unwrap();
    let sites: Vec<Site> = vec!["api.example.com".parse().unwrap()];
    let linked = |sites| PluginProjectOverride {
        path: base.join("link").to_str().unwrap().to_owned(),
        sites: Some(sites),
        ..PluginProjectOverride::default()
    };
    let table = |global: &[Site], project| {
        let spec = PluginSpec {
            name: "demo".to_owned(),
            sites: global.to_vec(),
            projects: vec![linked(project)],
            ..PluginSpec::default()
        };
        spec.sites_table(Some(&ProjectRoot::new(&base)), &sites)
    };
    assert_eq!(table(&[], sites.clone()), "[plugin.demo]");
    assert!(table(&sites, Vec::new()).starts_with("[[plugin.demo.projects]]"));
}
