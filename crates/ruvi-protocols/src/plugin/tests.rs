use serde_json::json;

use super::*;

#[test]
fn every_plugin_method_has_an_access_rule() {
    for m in PLUGIN_METHODS {
        assert!(plugin_method_access(m).is_some(), "{m}");
    }
    assert_eq!(plugin_method_access("editor/eval"), None);
    assert_eq!(
        plugin_method_access(methods::INITIALIZE),
        None,
        "host-side only"
    );
}

#[test]
fn only_log_is_open() {
    let open: Vec<_> = PLUGIN_METHODS
        .iter()
        .filter(|m| plugin_method_access(m) == Some(Access::Open))
        .collect();
    assert_eq!(open, [&methods::LOG]);
    assert_eq!(
        plugin_method_access(methods::PACKAGES_RUN),
        Some(Access::Needs(Capability::PackagesWrite))
    );
    assert_eq!(
        plugin_method_access(methods::EDITOR_EDIT),
        Some(Access::Needs(Capability::EditorWrite))
    );
}

#[test]
fn capabilities_are_kebab_case_on_the_wire() {
    for c in Capability::ALL {
        assert_eq!(serde_json::to_value(c).unwrap(), json!(c.name()));
    }
}

#[test]
fn initialize_matches_the_documented_shape() {
    let p: InitializeParams = serde_json::from_value(json!({
        "protocolVersion": 1,
        "ruviVersion": "0.1.0",
        "name": "store",
        "granted": ["ui", "packages-read"],
        "dataDir": "/home/u/.local/share/ruvi/plugin-data/store"
    }))
    .unwrap();
    assert_eq!(p.granted, [Capability::Ui, Capability::PackagesRead]);
    assert_eq!(p.root, None);
    let r: InitializeResult = serde_json::from_value(json!({ "protocolVersion": 1 })).unwrap();
    assert_eq!(r.subscribe, [] as [&str; 0]);
}

#[test]
fn a_view_is_declarative_and_uses_named_styles() {
    let v: View = serde_json::from_value(json!({
        "kind": "panel-right",
        "title": "Store",
        "list": true,
        "lines": [[{ "text": "rust", "style": "accent" }, { "text": " installed", "style": "ok" }]],
        "keys": [{ "key": "i", "action": "install", "desc": "install" }]
    }))
    .unwrap();
    assert_eq!(v.kind, ViewKind::PanelRight);
    assert_eq!(v.lines[0][1].style, Style::Ok);
    assert_eq!(v.width, None, "size falls back to Ruvi's config");
    let u: UiUpdateParams = serde_json::from_value(json!({ "view": 3, "lines": [] })).unwrap();
    assert_eq!(u.view, ViewId(3));
    assert!(serde_json::from_value::<Span>(json!({ "text": "x", "style": "#ff0000" })).is_err());
}

#[test]
fn edits_round_trip() {
    let p = EditorEditParams {
        buffer: BufferRef(1),
        version: 7,
        edits: vec![TextEdit {
            start: Position { line: 0, col: 0 },
            end: Position { line: 0, col: 3 },
            text: "let".into(),
        }],
    };
    let back: EditorEditParams = serde_json::from_value(serde_json::to_value(&p).unwrap()).unwrap();
    assert_eq!(back, p);
}

#[test]
fn package_ops_use_plain_words() {
    let p: PackagesRunParams = serde_json::from_value(json!({
        "op": "install", "kind": "server", "names": ["taplo"]
    }))
    .unwrap();
    assert_eq!((p.op, p.kind), (PackageOp::Install, PackageKind::Server));
}
