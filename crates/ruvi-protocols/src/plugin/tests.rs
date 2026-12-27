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
        Some(Access::Needs(&[Capability::PackagesWrite]))
    );
    assert_eq!(
        plugin_method_access(methods::SERVICE_START),
        Some(Access::Needs(&[Capability::Service]))
    );
    assert_eq!(
        plugin_method_access(methods::EDITOR_EDIT),
        Some(Access::Needs(&[Capability::EditorWrite]))
    );
    assert_eq!(
        plugin_method_access(methods::EDITOR_OPEN),
        Some(Access::Needs(&[Capability::Ui, Capability::ProjectRead]))
    );
    assert_eq!(
        plugin_method_access(methods::EDITOR_DIAGNOSTICS),
        Some(Access::Needs(&[Capability::EditorRead]))
    );
    for review in [methods::REVIEW_PROPOSE, methods::REVIEW_UPDATE] {
        let both = Access::Needs(&[Capability::Review, Capability::ProjectRead]);
        assert_eq!(plugin_method_access(review), Some(both));
    }
    assert_eq!(
        plugin_method_access(methods::REVIEW_FOCUS),
        Some(Access::Needs(&[Capability::Review]))
    );
    assert_eq!(
        plugin_method_access(methods::UI_CONFIRM),
        Some(Access::Needs(&[Capability::Ui]))
    );
    assert_eq!(
        plugin_method_access(methods::TAB_OPEN),
        Some(Access::Needs(&[Capability::Ui]))
    );
    for flow in [
        methods::UI_FLOW_OPEN,
        methods::UI_FLOW_UPDATE,
        methods::UI_FLOW_FOCUS,
        methods::UI_FLOW_CLOSE,
    ] {
        assert_eq!(
            plugin_method_access(flow),
            Some(Access::Needs(&[Capability::Ui])),
            "{flow}"
        );
    }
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
    assert_eq!(p.config, json!({}));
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

#[test]
fn editor_open_diagnostics_selection_and_tab_round_trip() {
    let open: EditorOpenParams = serde_json::from_value(json!({ "path": "src/main.rs" })).unwrap();
    assert_eq!(open.target, OpenTarget::Current);
    assert!(open.focus);
    assert_eq!(open.line, None);

    let open_tab: EditorOpenParams = serde_json::from_value(json!({
        "path": "src/lib.rs", "line": 10, "col": 4, "target": "tab", "focus": false
    }))
    .unwrap();
    assert_eq!(open_tab.target, OpenTarget::Tab);
    assert!(!open_tab.focus);

    let diag = EditorDiagnosticsResult {
        diagnostics: vec![PluginDiagnostic {
            buffer: BufferRef(2),
            path: Some("/work/a.rs".into()),
            line: 1,
            col: 2,
            end_line: 1,
            end_col: 6,
            severity: DiagnosticSeverity::Warning,
            source: Some("clippy".into()),
            code: Some("W01".into()),
            message: "unused".into(),
        }],
    };
    let back: EditorDiagnosticsResult =
        serde_json::from_value(serde_json::to_value(&diag).unwrap()).unwrap();
    assert_eq!(back, diag);

    let ev = EditorEventParams {
        buffer: Some(BufferRef(1)),
        selection: Some(PluginSelection {
            mode: "visual".into(),
            start: Position { line: 0, col: 1 },
            end: Position { line: 0, col: 4 },
        }),
        ..EditorEventParams::named("SelectionChanged")
    };
    let ev_back: EditorEventParams =
        serde_json::from_value(serde_json::to_value(&ev).unwrap()).unwrap();
    assert_eq!(ev_back, ev);

    let tab: TabOpenParams = serde_json::from_value(json!({ "root": "/work/wt" })).unwrap();
    assert!(tab.focus);
    assert_eq!(tab.title, None);
}

#[test]
fn confirm_default_id_round_trip() {
    let confirm_with_default: UiConfirmParams = serde_json::from_value(json!({
        "title": "Pick format",
        "message": "Choose output format.",
        "choices": [
            { "id": "json", "label": "JSON" },
            { "id": "cancel", "label": "Cancel" }
        ],
        "cancelId": "cancel",
        "defaultId": "json"
    }))
    .unwrap();
    assert_eq!(confirm_with_default.default_id.as_deref(), Some("json"));
    let wire = serde_json::to_value(&confirm_with_default).unwrap();
    assert_eq!(wire["defaultId"], "json");
}

#[test]
fn confirm_review_and_flow_round_trip() {
    let confirm: UiConfirmParams = serde_json::from_value(json!({
        "title": "Allow client?",
        "message": "Claude Code wants to connect.",
        "choices": [
            { "id": "once", "label": "Allow once", "shortcut": "y" },
            { "id": "always", "label": "Always", "shortcut": "a" },
            { "id": "no", "label": "Deny", "shortcut": "n" }
        ],
        "cancelId": "no"
    }))
    .unwrap();
    assert_eq!(confirm.choices.len(), 3);
    assert_eq!(confirm.cancel_id.as_deref(), Some("no"));
    assert_eq!(confirm.default_id, None);

    let review: ReviewProposeParams = serde_json::from_value(json!({
        "title": "Fix bug",
        "layout": "inline",
        "changes": [{
            "path": "src/lib.rs",
            "edits": [{
                "start": { "line": 0, "col": 0 },
                "end": { "line": 0, "col": 1 },
                "text": "x"
            }]
        }]
    }))
    .unwrap();
    assert_eq!(review.layout, ReviewLayout::Inline);
    let resolved = ReviewResolvedParams {
        review: ReviewId(7),
        decision: ReviewDecision::Partial,
        applied: vec![ReviewAppliedFile {
            path: Some("src/lib.rs".into()),
            buffer: Some(BufferRef(1)),
            version: Some(3),
            deleted: false,
            accepted_hunks: 1,
            rejected_hunks: 1,
            rejection_reasons: vec![RejectionReason {
                base_line: 4,
                base_lines: 2,
                reason: "keeps the old error".into(),
            }],
        }],
    };
    let wire = serde_json::to_value(&resolved).unwrap();
    assert_eq!(
        wire["applied"][0]["rejectionReasons"],
        json!([{ "baseLine": 4, "baseLines": 2, "reason": "keeps the old error" }])
    );
    let resolved_back: ReviewResolvedParams = serde_json::from_value(wire).unwrap();
    assert_eq!(resolved_back, resolved);
    // A plugin built before the field reads a resolved review without it.
    let old: ReviewResolvedParams = serde_json::from_value(json!({
        "review": 7, "decision": "rejected",
        "applied": [{ "acceptedHunks": 0, "rejectedHunks": 1 }]
    }))
    .unwrap();
    assert_eq!(old.applied[0].rejection_reasons, []);

    let flow: UiFlowOpenParams = serde_json::from_value(json!({
        "title": "Walkthrough",
        "mode": "map",
        "nodes": [{
            "id": "n1",
            "title": "Entry",
            "body": "Validates input.",
            "kind": "risk",
            "target": { "kind": "buffer", "path": "src/lib.rs", "line": 5, "endLine": 12 },
            "actions": [{ "id": "reply", "label": "Ask", "key": "r", "input": true, "placeholder": "Question..." }]
        }, {
            "id": "n2",
            "title": "Review hunk",
            "target": { "kind": "review", "review": 7, "file": "src/lib.rs", "hunk": 0, "layout": "side_by_side" }
        }],
        "edges": [{ "from": "n1", "to": "n2", "label": "next" }],
        "groups": [{ "label": "Tests", "countLabel": "Red→Green" }]
    }))
    .unwrap();
    assert_eq!(flow.mode, FlowViewMode::Map);
    assert_eq!(flow.groups[0].count_label, "Red→Green");
    assert_eq!(flow.nodes[0].kind, FlowNodeKind::Risk);
    assert!(matches!(
        flow.nodes[0].target,
        FlowTarget::Buffer {
            line: Some(5),
            end_line: Some(12),
            ..
        }
    ));
    let flow_back: UiFlowOpenParams =
        serde_json::from_value(serde_json::to_value(&flow).unwrap()).unwrap();
    assert_eq!(flow_back, flow);
}

#[test]
fn layered_flow_map_fields_round_trip_and_handle_nullable_filter() {
    let layered: UiFlowOpenParams = serde_json::from_value(json!({
        "title": "Sandbox",
        "mode": "map",
        "filters": [
            { "id": "tier-0", "label": "Tier 0", "style": "ok" },
            { "id": "tier-2", "label": "Tier 2", "style": "risk" }
        ],
        "activeFilter": "tier-0",
        "nodes": [{
            "id": "policy",
            "title": "Policy",
            "group": "Zone B",
            "tags": ["tier-0", "tier-2"]
        }],
        "edges": [{
            "from": "policy",
            "to": "policy",
            "tags": ["tier-0"],
            "style": "ok"
        }]
    }))
    .unwrap();
    assert_eq!(layered.filters.len(), 2);
    assert_eq!(layered.active_filter.as_deref(), Some("tier-0"));
    assert_eq!(layered.nodes[0].group.as_deref(), Some("Zone B"));
    assert_eq!(layered.edges[0].style, FlowStyle::Ok);
    let update_clear: UiFlowUpdateParams = serde_json::from_value(json!({
        "flow": 1,
        "activeFilter": null
    }))
    .unwrap();
    assert_eq!(update_clear.active_filter, FlowFilterUpdate::Clear);
    let update_omit: UiFlowUpdateParams = serde_json::from_value(json!({ "flow": 1 })).unwrap();
    assert_eq!(update_omit.active_filter, FlowFilterUpdate::Keep);
}

/// Decision 0042: a card may say its map, its place there and the map it
/// opens, and an edge can be removed by its ends.
#[test]
fn a_card_says_where_it_is_and_what_it_opens() {
    let card = json!({
        "label": "TEAM", "border": "rounded", "style": "ok",
        "map": "project", "place": { "column": -1, "row": 2 }, "opens": "team-1"
    });
    let parsed: FlowCard = serde_json::from_value(card.clone()).unwrap();
    assert_eq!(parsed.place, Some(FlowPlace { column: -1, row: 2 }));
    assert_eq!(serde_json::to_value(&parsed).unwrap(), card);
    let ends = json!({ "flow": 1, "removeEdges": [{ "from": "a", "to": "b" }] });
    let update: UiFlowUpdateParams = serde_json::from_value(ends).unwrap();
    assert_eq!(update.remove_edges[0].to, "b");
}

/// Decision 0022: streams need `editor-write`, or only `ui` when the target
/// is the plugin's own transcript (checked by the host); `editor/edit` stays
/// `editor-write` only, and the docked input needs `ui`.
#[test]
fn streams_are_scoped_and_inputs_need_ui() {
    for stream in [
        methods::EDITOR_STREAM_OPEN,
        methods::EDITOR_STREAM_WRITE,
        methods::EDITOR_STREAM_CLOSE,
    ] {
        assert_eq!(
            plugin_method_access(stream),
            Some(Access::Scoped {
                all: &[Capability::EditorWrite],
                owned: &[Capability::Ui],
            }),
            "{stream}"
        );
    }
    for input in [methods::UI_INPUT_OPEN, methods::UI_INPUT_CLOSE] {
        assert!(PLUGIN_METHODS.contains(&input), "{input}");
        assert_eq!(
            plugin_method_access(input),
            Some(Access::Needs(&[Capability::Ui])),
            "{input}"
        );
    }
}

/// The documented wire shapes of `tab/open` with a transcript and of the
/// `ui/input/*` calls and notifications.
#[test]
fn transcript_tab_and_docked_input_round_trip() {
    let open: TabOpenParams =
        serde_json::from_value(json!({ "root": "/p", "transcript": true })).unwrap();
    assert!(open.transcript && open.focus);
    let plain: TabOpenParams = serde_json::from_value(json!({ "root": "/p" })).unwrap();
    assert!(!plain.transcript);
    assert_eq!(
        serde_json::to_value(&plain).unwrap(),
        json!({ "root": "/p", "focus": true })
    );
    let result = TabOpenResult {
        tab: TabRef(2),
        buffer: Some(BufferRef(7)),
    };
    assert_eq!(
        serde_json::to_value(result).unwrap(),
        json!({ "tab": 2, "buffer": 7 })
    );

    let input: UiInputOpenParams =
        serde_json::from_value(json!({ "tab": 2, "prompt": "> ", "placeholder": "Ask" })).unwrap();
    assert_eq!(input.tab, TabRef(2));
    assert_eq!(input.prompt.as_deref(), Some("> "));
    let bare: UiInputOpenParams = serde_json::from_value(json!({ "tab": 2 })).unwrap();
    assert_eq!(serde_json::to_value(&bare).unwrap(), json!({ "tab": 2 }));
    let opened = UiInputOpenResult { input: InputRef(1) };
    assert_eq!(serde_json::to_value(opened).unwrap(), json!({ "input": 1 }));
    let submit = UiInputSubmitParams {
        images: Vec::new(),
        marked: Vec::new(),
        input: InputRef(1),
        text: "a\nb".to_owned(),
    };
    let wire = serde_json::to_value(&submit).unwrap();
    assert_eq!(wire, json!({ "input": 1, "text": "a\nb" }));
    assert_eq!(
        serde_json::from_value::<UiInputSubmitParams>(wire).unwrap(),
        submit
    );
    let closed: UiInputRefParams = serde_json::from_value(json!({ "input": 1 })).unwrap();
    assert_eq!(closed.input, InputRef(1));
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
