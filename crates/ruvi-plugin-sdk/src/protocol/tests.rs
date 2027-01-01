use serde_json::json;

use super::*;

#[test]
fn capability_names_round_trip_and_unknown_formats_as_error() {
    for c in Capability::ALL {
        assert_eq!(c.name().parse::<Capability>(), Ok(c));
        assert_eq!(c.to_string(), c.name());
        assert_ne!(c.describe(), "");
        assert_eq!(serde_json::to_value(c).unwrap(), json!(c.name()));
    }
    let err = "root".parse::<Capability>().unwrap_err();
    assert_eq!(err, UnknownCapability("root".to_owned()));
    assert_eq!(err.to_string(), "unknown capability `root`");
    let as_std_error: &dyn std::error::Error = &err;
    assert_eq!(as_std_error.to_string(), "unknown capability `root`");
}

#[test]
fn a_removed_capability_says_what_to_do() {
    let err = serde_json::from_value::<Capability>(json!("git-write")).unwrap_err();
    for text in [
        err.to_string(),
        "git-write".parse::<Capability>().unwrap_err().to_string(),
    ] {
        assert!(text.contains("`git-write` no longer exists"), "{text}");
        assert!(text.contains("Take it out of the list"), "{text}");
        assert!(text.contains("`:help plugin-sandbox`"), "{text}");
    }
    let err = serde_json::from_value::<Capability>(json!("root")).unwrap_err();
    assert!(err.to_string().contains("expected one of `ui`"), "{err}");
}

#[test]
fn confirm_choice_and_ui_confirm_params_round_trip() {
    let choice_with_shortcut = ConfirmChoice {
        id: "once".to_owned(),
        label: "Allow once".to_owned(),
        shortcut: Some('y'),
    };
    let choice_without_shortcut = ConfirmChoice {
        id: "cancel".to_owned(),
        label: "Cancel".to_owned(),
        shortcut: None,
    };
    let wire_without = serde_json::to_value(&choice_without_shortcut).unwrap();
    assert_eq!(wire_without, json!({ "id": "cancel", "label": "Cancel" }));

    let params = UiConfirmParams {
        title: "Allow client?".to_owned(),
        message: "Agent wants to connect.".to_owned(),
        choices: vec![choice_with_shortcut, choice_without_shortcut],
        cancel_id: Some("cancel".to_owned()),
        default_id: Some("once".to_owned()),
        kind: ConfirmKind::Danger,
        approve_id: None,
        chat: Some(ChatBlockRef {
            tab: TabRef(3),
            block: 9,
        }),
    };
    let wire = serde_json::to_value(&params).unwrap();
    assert_eq!(wire["cancelId"], "cancel");
    assert_eq!(wire["kind"], "danger");
    assert_eq!(wire["defaultId"], "once");
    assert_eq!(wire["chat"], json!({ "tab": 3, "block": 9 }));
    let back: UiConfirmParams = serde_json::from_value(wire).unwrap();
    assert_eq!(back, params);

    let plain = serde_json::to_value(UiConfirmParams::default()).unwrap();
    assert_eq!(
        plain.get("kind"),
        None,
        "an older Ruvi reads the same message"
    );
}

#[test]
fn span_and_style_round_trip_all_variants() {
    let all_styles = [
        (Style::Normal, "normal"),
        (Style::Title, "title"),
        (Style::Muted, "muted"),
        (Style::Accent, "accent"),
        (Style::Key, "key"),
        (Style::Ok, "ok"),
        (Style::Warn, "warn"),
        (Style::Error, "error"),
        (Style::Info, "info"),
        (Style::Brand, "brand"),
        (Style::BrandDark, "brand-dark"),
        (Style::Background, "background"),
    ];
    for (style, wire_name) in all_styles {
        assert_eq!(serde_json::to_value(style).unwrap(), json!(wire_name));
        assert_eq!(
            serde_json::from_value::<Style>(json!(wire_name)).unwrap(),
            style
        );
    }

    let span = Span {
        text: "▀".to_owned(),
        style: Style::Brand,
        bg: Some(Style::BrandDark),
    };
    let wire = serde_json::to_value(&span).unwrap();
    assert_eq!(
        wire,
        json!({ "text": "▀", "style": "brand", "bg": "brand-dark" })
    );
    assert_eq!(serde_json::from_value::<Span>(wire).unwrap(), span);

    let plain = Span {
        text: "ruvi".to_owned(),
        style: Style::Normal,
        bg: None,
    };
    let plain_wire = serde_json::to_value(&plain).unwrap();
    assert_eq!(plain_wire, json!({ "text": "ruvi", "style": "normal" }));
    assert_eq!(serde_json::from_value::<Span>(plain_wire).unwrap(), plain);
}

#[test]
fn level_round_trips_all_variants() {
    for (level, wire_name) in [
        (Level::Debug, "debug"),
        (Level::Info, "info"),
        (Level::Warn, "warn"),
        (Level::Error, "error"),
    ] {
        assert_eq!(serde_json::to_value(level).unwrap(), json!(wire_name));
        assert_eq!(
            serde_json::from_value::<Level>(json!(wire_name)).unwrap(),
            level
        );
    }
}

#[test]
fn tab_open_params_round_trip() {
    let full = TabOpenParams {
        root: "/work/project".to_owned(),
        title: Some("Home".to_owned()),
        focus: true,
        transcript: false,
        chat: false,
        home: true,
        at_start: true,
    };
    let wire = serde_json::to_value(&full).unwrap();
    assert_eq!(
        wire,
        json!({
            "root": "/work/project",
            "title": "Home",
            "focus": true,
            "home": true,
            "atStart": true,
        })
    );
    let back: TabOpenParams = serde_json::from_value(wire).unwrap();
    assert_eq!(back, full);
}

#[test]
fn home_show_params_round_trip() {
    let empty: HomeShowParams = serde_json::from_value(json!({})).unwrap();
    assert_eq!(empty, HomeShowParams::default());

    let populated = HomeShowParams {
        commands: vec![HomeCommand {
            name: "help".to_owned(),
            desc: "Open the help".to_owned(),
        }],
        cols: Some(100),
        rows: Some(30),
    };
    let wire = serde_json::to_value(&populated).unwrap();
    assert_eq!(
        wire,
        json!({
            "commands": [{ "name": "help", "desc": "Open the help" }],
            "cols": 100,
            "rows": 30,
        })
    );
    let back: HomeShowParams = serde_json::from_value(wire).unwrap();
    assert_eq!(back, populated);
}

#[test]
fn json_rpc_error_codes_match_spec() {
    assert_eq!(PARSE_ERROR, -32700);
    assert_eq!(INVALID_REQUEST, -32600);
    assert_eq!(METHOD_NOT_FOUND, -32601);
    assert_eq!(INVALID_PARAMS, -32602);
    assert_eq!(INTERNAL_ERROR, -32603);
    assert_eq!(PERMISSION_DENIED, -32010);
    assert_eq!(STALE_VERSION, -32011);
    assert_eq!(PROTOCOL_VERSION, 1);
}

#[test]
fn service_start_answers_match_the_documented_shape() {
    for (state, wire_name) in [
        (ServiceState::Started, "started"),
        (ServiceState::Running, "running"),
    ] {
        let result = ServiceStartResult {
            state,
            update_pending: true,
        };
        let wire = serde_json::to_value(result).unwrap();
        assert_eq!(wire, json!({ "state": wire_name, "updatePending": true }));
        let back: ServiceStartResult = serde_json::from_value(wire).unwrap();
        assert_eq!(back, result);
    }
}

#[test]
fn initialize_names_the_service_socket_only_when_services_run() {
    let mut wire = json!({
        "protocolVersion": 1,
        "ruviVersion": "0.1.0",
        "name": "store",
        "granted": ["ui"],
        "dataDir": "/data/store",
        "config": {},
    });
    let mut params: InitializeParams = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(params.service_socket, None);
    assert_eq!(serde_json::to_value(&params).unwrap(), wire);

    params.service_socket = Some("/run/store.sock".into());
    wire["serviceSocket"] = json!("/run/store.sock");
    assert_eq!(serde_json::to_value(&params).unwrap(), wire);
    assert_eq!(
        serde_json::from_value::<InitializeParams>(wire).unwrap(),
        params
    );
}

/// A plugin written in any language reads and writes these exact names.
#[test]
fn a_list_of_pull_requests_has_these_names() {
    let list = json!({
        "pulls": [{
            "number": 426,
            "title": "Show inlay hints inside lines",
            "body": "Text",
            "bodyCut": true,
            "author": "Rue0612",
            "bot": false,
            "base": "main",
            "commit": "0123",
            "draft": false,
            "updatedAt": 1_767_000_000_u64,
        }],
        "signedIn": false,
        "more": true,
    });
    let read: PullRequestListResult = serde_json::from_value(list.clone()).unwrap();
    assert_eq!(read.pulls[0].updated_at, 1_767_000_000);
    assert!(read.more && !read.signed_in);
    assert_eq!(serde_json::to_value(&read).unwrap(), list);
    let ask = PullRequestListParams {
        repository: "o/r".to_owned(),
    };
    assert_eq!(
        serde_json::to_value(&ask).unwrap(),
        json!({ "repository": "o/r" })
    );
}

#[test]
fn opening_a_pull_request_has_these_names() {
    let open = json!({
        "repository": "o/r", "base": "main", "branch": "ruvi/x", "commit": "abc",
        "title": "T", "body": "B"
    });
    let read: PullRequestOpenParams = serde_json::from_value(open.clone()).unwrap();
    assert_eq!(serde_json::to_value(&read).unwrap(), open);
    for (state, name) in [
        (PullRequestState::Open, "open"),
        (PullRequestState::Closed, "closed"),
        (PullRequestState::Merged, "merged"),
        (PullRequestState::None, "none"),
    ] {
        let answer = json!({ "state": name });
        let read: PullRequestStateResult = serde_json::from_value(answer.clone()).unwrap();
        assert_eq!((read.state, read.number), (state, None));
        assert_eq!(serde_json::to_value(read).unwrap(), answer);
    }
    let told = ReviewPullRequestParams {
        review: ReviewId(3),
        repository: "o/r".to_owned(),
        branch: "ruvi/x".to_owned(),
        number: 7,
        url: "https://github.com/o/r/pull/7".to_owned(),
    };
    let names = json!({
        "review": 3, "repository": "o/r", "branch": "ruvi/x", "number": 7,
        "url": "https://github.com/o/r/pull/7"
    });
    assert_eq!(serde_json::to_value(told).unwrap(), names);
}

#[test]
fn a_comment_on_a_pull_request_has_these_names() {
    let comment = json!({ "repository": "o/r", "number": 7, "body": "B" });
    let read: PullRequestCommentParams = serde_json::from_value(comment.clone()).unwrap();
    assert_eq!(serde_json::to_value(read).unwrap(), comment);
    let answer = json!({ "comment": 5_000_000_000_u64 });
    let read: PullRequestCommentResult = serde_json::from_value(answer.clone()).unwrap();
    assert_eq!(serde_json::to_value(read).unwrap(), answer);
}

/// Only what tells one from the others is needed.
#[test]
fn what_a_pull_request_leaves_out_has_a_default() {
    let pull = json!({ "number": 1, "title": "T", "author": "a", "base": "main", "commit": "0" });
    let read: PullRequestListResult = serde_json::from_value(json!({ "pulls": [pull] })).unwrap();
    let pull = &read.pulls[0];
    assert!(!pull.bot && !pull.draft && !pull.body_cut && pull.body.is_empty());
    assert_eq!(pull.updated_at, 0);
}
