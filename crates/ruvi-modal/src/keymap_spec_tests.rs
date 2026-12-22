//! Tests of the default key table and of binding keys.

use super::*;
use crate::scopes::{KeyPress, KeyResolution};
use ruvi_core::editor::BufferId;

fn no_popups(_: &str) -> Option<FloatId> {
    None
}

fn env() -> BindEnv<'static> {
    BindEnv {
        popup: &no_popups,
        is_command: None,
    }
}

fn registry() -> KeymapRegistry {
    let mut r = KeymapRegistry::new();
    register_defaults(&mut r, BUILTIN_DEFAULTS, &env());
    register_groups(&mut r, BUILTIN_GROUPS);
    r
}

fn normal(r: &KeymapRegistry, keys: &str) -> Option<Action> {
    let seq = KeySequence::parse_with(keys, r.leaders()).unwrap();
    r.resolve_exact(&[KeyScope::Global(Mode::Normal)], seq.as_slice())
}

#[test]
fn every_builtin_default_is_valid_and_names_are_unique() {
    let r = registry();
    assert_eq!(normal(&r, "<leader>z"), Some(Action::FoldToggle(1)));
    let names = action_names();
    for (i, (n, _)) in names.iter().enumerate() {
        assert!(names[i + 1..].iter().all(|(m, _)| m != n), "duplicate {n}");
    }
    for d in BUILTIN_DEFAULTS {
        assert!(
            action_from_name(d.action).is_some(),
            "{} is not a built-in action",
            d.action
        );
    }
}

#[test]
fn names_round_trip() {
    for (name, action) in action_names() {
        assert_eq!(name_of_action(&action).as_deref(), Some(name));
    }
}

#[test]
fn rebind_replaces_the_default_and_keeps_its_description() {
    let mut r = registry();
    bind(
        &mut r,
        "normal",
        "<leader>x",
        Binding::To {
            action: "fold.toggle",
            desc: None,
        },
        &env(),
    )
    .unwrap();
    assert_eq!(normal(&r, "<leader>x"), Some(Action::FoldToggle(1)));
    let entry = r
        .all_entries()
        .into_iter()
        .find(|(_, e)| e.sequence.to_notation() == "<Space>x")
        .unwrap();
    assert_eq!(entry.1.description, "Toggle [Z]fold");
}

#[test]
fn unmap_removes_a_default_and_disables_a_builtin_key() {
    let mut r = registry();
    bind(&mut r, "normal", "<C-z>", Binding::Unmap, &env()).unwrap();
    assert_eq!(normal(&r, "<C-z>"), None);
    bind(&mut r, "normal", "x", Binding::Unmap, &env()).unwrap();
    assert_eq!(normal(&r, "x"), Some(Action::NoOp));
    assert!(
        r.all_entries()
            .iter()
            .all(|(_, e)| e.action != Action::NoOp),
        "disabled keys stay out of listings"
    );
}

#[test]
fn filetype_unmap_hides_a_global_key_only_there() {
    let mut r = registry();
    bind(
        &mut r,
        "filetype.rust.normal",
        "<leader>z",
        Binding::Unmap,
        &env(),
    )
    .unwrap();
    let ctx = |ft: &str| {
        crate::scopes::ScopeContext::new(BufferId(1))
            .with_filetype(ft)
            .scopes_in_order(Mode::Normal)
    };
    let seq = KeySequence::parse("<leader>z").unwrap();
    assert_eq!(
        r.resolve(&ctx("rust"), seq.as_slice()),
        KeyResolution::Exact(Action::NoOp)
    );
    assert_eq!(
        r.resolve(&ctx("lua"), seq.as_slice()),
        KeyResolution::Exact(Action::FoldToggle(1))
    );
}

#[test]
fn ex_commands_and_unknown_names() {
    let mut r = registry();
    bind(
        &mut r,
        "normal",
        "<leader>w",
        Binding::To {
            action: ":write",
            desc: Some("Save"),
        },
        &env(),
    )
    .unwrap();
    assert!(matches!(normal(&r, "<leader>w"), Some(Action::Write(None))));
    let known = |id: &str| id == "picker.files";
    let strict = BindEnv {
        popup: &no_popups,
        is_command: Some(&known),
    };
    assert!(resolve_action("picker.files", &strict).is_ok());
    assert!(resolve_action("picker.nope", &strict).is_err());
    assert!(context_scopes("nowhere", &env()).is_err());
    assert!(context_scopes("filetype.rust", &env()).is_err());
    assert!(
        bind(&mut r, "normal", "<bad", Binding::Unmap, &env()).is_err(),
        "bad notation is an error, not a panic"
    );
}

#[test]
fn leader_changes_the_expansion_of_defaults() {
    let mut r = KeymapRegistry::with_leaders(crate::scopes::Leaders {
        leader: KeyPress::char(','),
        localleader: KeyPress::char('\\'),
    });
    register_defaults(&mut r, BUILTIN_DEFAULTS, &env());
    assert_eq!(normal(&r, ",z"), Some(Action::FoldToggle(1)));
    assert_eq!(normal(&r, "<Space>z"), None);
}
