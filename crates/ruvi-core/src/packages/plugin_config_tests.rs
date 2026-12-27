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
    let said = wide.linked_override_message(&root).unwrap();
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
    assert_eq!(longer.linked_override_message(&root), None);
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
        assert!(!folder.through_link(), "{raw}");
    }
    symlink(&code, home.join("mine")).unwrap();
    assert!(override_folder("~/mine", Some(&home)).through_link());
}
