//! Unit tests for the pure-`std` MCP JSON-RPC 2.0 dispatcher.

use serde_json::json;

use super::*;

const VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

fn strict_config() -> McpConfig<'static> {
    McpConfig {
        server: ServerInfo {
            name: "test-server",
            version: "0.1.0",
        },
        default_version: "2025-06-18",
        supported_versions: VERSIONS,
        instructions: Some("Use tools carefully."),
        require_initialize: true,
    }
}

fn permissive_config() -> McpConfig<'static> {
    McpConfig {
        server: ServerInfo {
            name: "permissive-server",
            version: "0.1.0",
        },
        default_version: "2024-11-05",
        supported_versions: &["2024-11-05"],
        instructions: None,
        require_initialize: false,
    }
}

fn sample_tools() -> Value {
    json!({ "tools": [{ "name": "echo" }] })
}

#[test]
fn negotiate_version_matches_supported_or_falls_back() {
    assert_eq!(
        negotiate_version(Some("2025-06-18"), VERSIONS, "2025-06-18"),
        "2025-06-18"
    );
    assert_eq!(
        negotiate_version(Some("2024-11-05"), VERSIONS, "2025-06-18"),
        "2024-11-05"
    );
    assert_eq!(
        negotiate_version(Some("2099-01-01"), VERSIONS, "2025-06-18"),
        "2025-06-18"
    );
    assert_eq!(
        negotiate_version(None, VERSIONS, "2025-06-18"),
        "2025-06-18"
    );
}

#[test]
fn strict_mode_rejects_tools_before_initialize_but_allows_ping() {
    let mut dispatcher = McpDispatcher::new(strict_config());
    assert!(!dispatcher.is_initialized());

    let ping = dispatcher.dispatch(
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" }),
        sample_tools,
        |_| Ok(()),
    );
    assert_eq!(
        ping,
        DispatchAction::Reply(json!({ "jsonrpc": "2.0", "id": 1, "result": {} }))
    );

    let list = dispatcher.dispatch(
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        sample_tools,
        |_| Ok(()),
    );
    let DispatchAction::Reply(reply) = list else {
        panic!("expected Reply, got {list:?}");
    };
    assert_eq!(reply["error"]["code"], INVALID_REQUEST);

    let call = dispatcher.dispatch(
        &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "echo" } }),
        sample_tools,
        |_| Ok(()),
    );
    let DispatchAction::Reply(reply) = call else {
        panic!("expected Reply, got {call:?}");
    };
    assert_eq!(reply["error"]["code"], INVALID_REQUEST);
}

#[test]
fn failed_initialize_hook_keeps_dispatcher_uninitialized() {
    let mut dispatcher = McpDispatcher::new(strict_config());
    let denied = dispatcher.dispatch(
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize" }),
        sample_tools,
        |_| Err((INVALID_REQUEST, "denied".to_owned())),
    );
    let DispatchAction::Reply(reply) = denied else {
        panic!("expected Reply, got {denied:?}");
    };
    assert_eq!(reply["error"]["code"], INVALID_REQUEST);
    assert!(!dispatcher.is_initialized());

    let allowed = dispatcher.dispatch(
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "clientInfo": { "name": "agent", "version": "1.0" }
            }
        }),
        sample_tools,
        |init| {
            assert_eq!(init.client_info.name, "agent");
            assert_eq!(init.client_info.version, "1.0");
            Ok(())
        },
    );
    let DispatchAction::Reply(reply) = allowed else {
        panic!("expected Reply, got {allowed:?}");
    };
    assert!(dispatcher.is_initialized());
    assert_eq!(reply["result"]["protocolVersion"], "2024-11-05");
    assert_eq!(reply["result"]["instructions"], "Use tools carefully.");
    assert_eq!(reply["result"]["serverInfo"]["name"], "test-server");

    let call = dispatcher.dispatch(
        &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "echo" } }),
        sample_tools,
        |_| Ok(()),
    );
    assert_eq!(
        call,
        DispatchAction::ToolCall {
            id: json!(3),
            params: json!({ "name": "echo" }),
        }
    );
}

#[test]
fn permissive_mode_allows_tools_without_initialize_and_omits_instructions() {
    let mut dispatcher = McpDispatcher::new(permissive_config());
    let list = dispatcher.dispatch(
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
        sample_tools,
        |_| Ok(()),
    );
    let DispatchAction::Reply(reply) = list else {
        panic!("expected Reply, got {list:?}");
    };
    assert_eq!(reply["result"], sample_tools());

    let init = dispatcher.dispatch(
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "initialize" }),
        sample_tools,
        |_| Ok(()),
    );
    let DispatchAction::Reply(reply) = init else {
        panic!("expected Reply, got {init:?}");
    };
    assert_eq!(reply["result"]["protocolVersion"], "2024-11-05");
    assert!(reply["result"].get("instructions").is_none());
}

#[test]
fn notifications_missing_method_and_unknown_method() {
    let mut dispatcher = McpDispatcher::new(strict_config());

    assert_eq!(
        dispatcher.dispatch(
            &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            sample_tools,
            |_| Ok(()),
        ),
        DispatchAction::Silent
    );

    let missing = dispatcher.dispatch(&json!({ "jsonrpc": "2.0", "id": 4 }), sample_tools, |_| {
        Ok(())
    });
    let DispatchAction::Reply(reply) = missing else {
        panic!("expected Reply, got {missing:?}");
    };
    assert_eq!(reply["error"]["code"], INVALID_REQUEST);

    let unknown = dispatcher.dispatch(
        &json!({ "jsonrpc": "2.0", "id": 5, "method": "resources/list" }),
        sample_tools,
        |_| Ok(()),
    );
    let DispatchAction::Reply(reply) = unknown else {
        panic!("expected Reply, got {unknown:?}");
    };
    assert_eq!(reply["error"]["code"], METHOD_NOT_FOUND);
}
