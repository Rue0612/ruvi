//! Contract test ensuring every JSON-RPC example in
//! `docs/harness-review-guide.md` deserializes cleanly into the typed Plugin
//! API v1 wire structs so documentation and protocol cannot drift.

use ruvi_protocols::plugin::{
    ReviewFocusParams, ReviewProposeParams, ReviewProposeResult, ReviewResolvedParams,
    UiFlowActionParams, UiFlowClosedParams, UiFlowOpenParams, UiFlowOpenResult, UiFlowUpdateParams,
    methods,
};
use serde_json::Value;

const GUIDE_MARKDOWN: &str = include_str!("../../../docs/harness-review-guide.md");

/// Extracts every fenced `json` code block from a Markdown document.
fn extract_json_blocks(markdown: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut in_json = false;
    let mut current = String::new();
    for line in markdown.lines() {
        let trimmed = line.trim();
        if !in_json && trimmed == "```json" {
            in_json = true;
            current.clear();
        } else if in_json && trimmed == "```" {
            in_json = false;
            blocks.push(std::mem::take(&mut current));
        } else if in_json {
            current.push_str(line);
            current.push('\n');
        }
    }
    assert!(
        !in_json,
        "unclosed ```json code block in harness-review-guide.md"
    );
    blocks
}

/// Validates a JSON-RPC request or notification payload against its typed
/// parameter struct.
fn assert_method_params(method: &str, params: Value) {
    match method {
        methods::REVIEW_PROPOSE => {
            let parsed: ReviewProposeParams = serde_json::from_value(params)
                .expect("review/propose example must match ReviewProposeParams");
            assert_ne!(parsed.changes.len(), 0);
        }
        methods::REVIEW_FOCUS => {
            let _: ReviewFocusParams = serde_json::from_value(params)
                .expect("review/focus example must match ReviewFocusParams");
        }
        methods::REVIEW_RESOLVED => {
            let parsed: ReviewResolvedParams = serde_json::from_value(params)
                .expect("review/resolved example must match ReviewResolvedParams");
            assert_ne!(parsed.applied.len(), 0);
        }
        methods::UI_FLOW_OPEN => {
            let parsed: UiFlowOpenParams = serde_json::from_value(params)
                .expect("ui/flow/open example must match UiFlowOpenParams");
            assert_ne!(parsed.nodes.len(), 0);
        }
        methods::UI_FLOW_ACTION => {
            let _: UiFlowActionParams = serde_json::from_value(params)
                .expect("ui/flow/action example must match UiFlowActionParams");
        }
        methods::UI_FLOW_UPDATE => {
            let parsed: UiFlowUpdateParams = serde_json::from_value(params)
                .expect("ui/flow/update example must match UiFlowUpdateParams");
            assert_ne!(parsed.upsert_nodes.len(), 0);
        }
        methods::UI_FLOW_CLOSED => {
            let _: UiFlowClosedParams = serde_json::from_value(params)
                .expect("ui/flow/closed example must match UiFlowClosedParams");
        }
        other => panic!("unexpected method `{other}` in docs/harness-review-guide.md"),
    }
}

#[test]
fn harness_review_guide_json_examples_match_plugin_protocol() {
    let blocks = extract_json_blocks(GUIDE_MARKDOWN);
    assert!(
        blocks.len() >= 10,
        "expected full JSON-RPC walkthrough in harness-review-guide.md, found {} blocks",
        blocks.len()
    );

    let mut validated_methods = 0usize;
    let mut validated_results = 0usize;

    for (index, block) in blocks.iter().enumerate() {
        let msg: Value = serde_json::from_str(block)
            .unwrap_or_else(|err| panic!("block #{index} is invalid JSON: {err}\n{block}"));
        assert_eq!(msg["jsonrpc"], "2.0", "block #{index} must be JSON-RPC 2.0");

        if let Some(method) = msg.get("method").and_then(Value::as_str) {
            let params = msg
                .get("params")
                .cloned()
                .unwrap_or_else(|| panic!("block #{index} (`{method}`) missing params"));
            assert_method_params(method, params);
            validated_methods += 1;
        } else if let Some(result) = msg.get("result").cloned() {
            if result.get("review").is_some() {
                let _: ReviewProposeResult = serde_json::from_value(result)
                    .expect("review/propose result example must match ReviewProposeResult");
            } else if result.get("flow").is_some() {
                let _: UiFlowOpenResult = serde_json::from_value(result)
                    .expect("ui/flow/open result example must match UiFlowOpenResult");
            } else {
                panic!("unexpected result block #{index}: {result}");
            }
            validated_results += 1;
        } else {
            panic!("block #{index} has neither method nor result: {block}");
        }
    }

    assert!(validated_methods >= 8);
    assert!(validated_results >= 2);
}
