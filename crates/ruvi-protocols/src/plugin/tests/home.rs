//! Home view messages on the wire.

use serde_json::json;

use super::*;

#[test]
fn a_home_view_uses_brand_styles_and_span_backgrounds() {
    let v: View = serde_json::from_value(json!({
        "kind": "home",
        "lines": [[{ "text": "▀", "style": "brand", "bg": "brand-dark" }, { "text": "ruvi" }]]
    }))
    .unwrap();
    assert_eq!(v.kind, ViewKind::Home);
    assert_eq!(v.lines[0][0].style, Style::Brand);
    assert_eq!(v.lines[0][0].bg, Some(Style::BrandDark));
    assert_eq!(v.lines[0][1].bg, None, "no bg: the view's background");
    let plain = serde_json::to_value(&v.lines[0][1]).unwrap();
    assert_eq!(
        plain,
        json!({ "text": "ruvi", "style": "normal" }),
        "bg is omitted"
    );
    assert_eq!(methods::HOME_SHOW, "home/show");
}

#[test]
fn home_show_params_default_viewport_for_older_payloads_and_round_trip() {
    let empty: HomeShowParams = serde_json::from_value(json!({})).unwrap();
    assert_eq!(empty, HomeShowParams::default());
    assert_eq!((empty.cols, empty.rows), (None, None));
    assert_eq!(
        serde_json::to_value(&empty).unwrap(),
        json!({ "commands": [] })
    );

    let legacy: HomeShowParams = serde_json::from_value(json!({
        "commands": [{ "name": "help", "desc": "Open the help" }]
    }))
    .unwrap();
    assert_eq!(legacy.commands.len(), 1);
    assert_eq!((legacy.cols, legacy.rows), (None, None));

    let with_viewport = HomeShowParams {
        commands: legacy.commands,
        cols: Some(80),
        rows: Some(22),
    };
    let wire = serde_json::to_value(&with_viewport).unwrap();
    assert_eq!(wire["cols"], 80);
    assert_eq!(wire["rows"], 22);
    let back: HomeShowParams = serde_json::from_value(wire).unwrap();
    assert_eq!(back, with_viewport);
}

#[test]
fn home_show_params_read_an_empty_object_and_write_commands() {
    // Older Ruvi sent `{}`; a home plugin then sees no commands (decision 0024).
    let empty: HomeShowParams = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(empty.commands, []);
    let params = HomeShowParams {
        commands: vec![HomeCommand {
            name: "help".to_owned(),
            desc: "Open the help".to_owned(),
        }],
        ..HomeShowParams::default()
    };
    assert_eq!(
        serde_json::to_value(&params).unwrap(),
        serde_json::json!({ "commands": [{ "name": "help", "desc": "Open the help" }] })
    );
}
