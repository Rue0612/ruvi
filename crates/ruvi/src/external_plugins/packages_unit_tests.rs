//! Unit tests for `PackageBridge` parameter validation and confirmation dialog.

use ruvi_core::overlays::{DialogInput, DialogOutcome};
use ruvi_tui::ui::{CellGrid, UiTheme, dialog_window, render_dialog};
use serde_json::json;

use super::*;

fn params(op: &str, kind: &str, names: &[&str]) -> Value {
    json!({ "op": op, "kind": kind, "names": names })
}

#[test]
fn names_are_checked_before_anything_runs() {
    assert!(parse_run_params(&params("install", "server", &["taplo", "rust_analyzer"])).is_ok());
    for bad in [
        "",
        ".",
        "..",
        "...",
        "a.b",
        "-flag",
        "../x",
        "a b",
        "a/b",
        "né",
        &"x".repeat(MAX_NAME_LEN + 1),
    ] {
        let err = parse_run_params(&params("install", "server", &[bad])).unwrap_err();
        assert_eq!(err.code, error_codes::INVALID_PARAMS, "{bad:?}");
        assert!(
            err.message.contains("not a package name"),
            "{bad:?}: {}",
            err.message
        );
        let (_, rule) = err.message.split_once("not a package name").unwrap();
        assert!(!rule.contains("`.`"), "{bad:?}: {}", err.message);
    }
    assert!(parse_run_params(&params("install", "server", &[])).is_err());
    let many = vec!["a"; MAX_NAMES_PER_RUN + 1];
    assert!(parse_run_params(&params("install", "server", &many)).is_err());
    assert!(parse_run_params(&json!({ "op": "explode" })).is_err());
}

#[test]
fn removing_anything_and_any_plugin_change_needs_a_yes() {
    let needs = |op, kind| {
        let value = params(op, kind, &["x"]);
        needs_confirmation(&parse_run_params(&value).unwrap())
    };
    for kind in ["grammar", "server", "plugin"] {
        assert!(needs("remove", kind), "remove {kind}");
    }
    for op in ["install", "update", "remove", "rollback"] {
        assert!(needs(op, "plugin"), "{op} plugin");
    }
    for op in ["install", "update", "rollback"] {
        assert!(!needs(op, "grammar"), "{op} grammar");
        assert!(!needs(op, "server"), "{op} server");
    }
}

#[test]
fn the_dialog_names_the_plugin_the_change_and_every_package_and_defaults_to_deny() {
    let p = parse_run_params(&params("rollback", "plugin", &["a", "b"])).unwrap();
    let mut dialog = confirm_dialog("store", &p);
    assert_eq!(dialog.asker.as_deref(), Some("Plugin store"));
    assert_eq!(dialog.title, "Allow package change?");
    assert_eq!(dialog.body[0], "Plugin store wants to roll back plugin:");
    assert_eq!(dialog.body[1], "a, b");
    assert_eq!(dialog.selected, DENY_CHOICE);
    assert_eq!(dialog.cancel, DENY_CHOICE);
    assert_eq!(dialog.choices[DENY_CHOICE].shortcut, Some('n'));
    assert!(dialog.choices[ALLOW_CHOICE].approve);

    let window = dialog_window(&dialog, 80, 24).unwrap();
    dialog.shown(window);
    assert_eq!(
        dialog.input(DialogInput::Confirm),
        DialogOutcome::Chosen(DENY_CHOICE)
    );
}

#[test]
fn a_plugin_name_with_control_characters_cannot_forge_the_dialog() {
    let p = parse_run_params(&params("remove", "server", &["a"])).unwrap();
    let dialog = confirm_dialog("x\n\u{202E}Plugin ok wants nothing", &p);
    let asker = dialog.asker.as_deref().unwrap();
    assert!(asker.starts_with("Plugin x"), "{asker}");
    assert!(!asker.contains('\n'), "{asker}");
    assert_eq!(dialog.title, "Allow package change?");
    assert!(dialog.body.iter().all(|line| !line.contains('\n')));
    assert!(!asker.contains('\u{202E}'));
}

#[test]
fn no_key_says_yes_to_a_removal() {
    let p = parse_run_params(&params("remove", "plugin", &["demo"])).unwrap();
    let mut dialog = confirm_dialog("store", &p);
    dialog.bind_approve('y');
    assert_eq!(dialog.choices[ALLOW_CHOICE].shortcut, None);
}

#[test]
fn sixty_four_packages_wrap_and_scroll_on_80_columns_without_clipping() {
    let names: Vec<String> = (0..MAX_NAMES_PER_RUN)
        .map(|i| format!("pkg-{i:02}-long-package-name"))
        .collect();
    let name_refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let p = parse_run_params(&params("update", "plugin", &name_refs)).unwrap();
    let mut dialog = confirm_dialog("store", &p);
    dialog.bind_approve('y');

    let mut drawn = String::new();
    for _ in 0..200 {
        let mut grid = CellGrid::new(80, 20);
        render_dialog(&dialog, &mut grid, &UiTheme::default());
        if let Some(window) = dialog_window(&dialog, 80, 20) {
            dialog.shown(window);
        }
        let frame: String = (0..grid.height())
            .map(|r| grid.row_raw_text(r))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(frame.contains("Deny") && frame.contains("Allow"), "{frame}");
        drawn.push_str(&frame);
        if dialog.input(DialogInput::Shortcut('y')) == DialogOutcome::Chosen(ALLOW_CHOICE) {
            for name in &names {
                assert!(drawn.contains(name), "missing {name} in rendered frames");
            }
            return;
        }
        dialog.input(DialogInput::Next);
    }
    panic!("64-package confirmation dialog never became answerable after scrolling");
}
