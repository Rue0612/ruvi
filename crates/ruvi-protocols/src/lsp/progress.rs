//! Work done progress (`$/progress`) reported by a server, such as
//! rust-analyzer's "Indexing" or "cargo clippy".
//!
//! [`parse`] turns one notification into a [`ProgressEvent`] the editor can
//! show; it keeps only what the progress window needs (title, message,
//! percentage) and drops reports that are not work done progress (partial
//! results reuse `$/progress` with other payloads).

use lsp_types::{
    ProgressParams, ProgressToken, WorkDoneProgressBegin, WorkDoneProgressEnd,
    WorkDoneProgressReport,
};
use serde::Deserialize;
use serde_json::Value;

/// The highest percentage the protocol allows.
const MAX_PERCENTAGE: u32 = 100;

/// One step of a server's work done progress.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProgressEvent {
    /// Server name (`rust_analyzer`, ...).
    pub server: String,
    /// The progress token, as text; unique per server while the work runs.
    pub token: String,
    /// What happened.
    pub kind: ProgressKind,
}

/// The three phases of a work done progress.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgressKind {
    /// The work started.
    Begin {
        /// Short name of the work (`cargo clippy`, `Indexing`).
        title: String,
        /// Detail (`3/12: ruvi-core`).
        message: Option<String>,
        /// `0..=100`, when the server knows it.
        percentage: Option<u32>,
    },
    /// The work moved on. `None` keeps the previous value.
    Report {
        /// New detail.
        message: Option<String>,
        /// New percentage.
        percentage: Option<u32>,
    },
    /// The work finished.
    End {
        /// Final detail.
        message: Option<String>,
    },
}

/// The `value` of a work done progress; each type checks its own `kind`.
#[derive(Deserialize)]
#[serde(untagged)]
enum WorkDoneProgress {
    Begin(WorkDoneProgressBegin),
    Report(WorkDoneProgressReport),
    End(WorkDoneProgressEnd),
}

/// The [`ProgressEvent`] in the params of a `$/progress` notification from
/// `server`; `None` when they are not work done progress.
#[must_use]
pub fn parse(server: &str, params: Option<Value>) -> Option<ProgressEvent> {
    let params: ProgressParams = serde_json::from_value(params?).ok()?;
    let token = match params.token {
        ProgressToken::Int(n) => n.to_string(),
        ProgressToken::String(s) => s,
    };
    let progress: WorkDoneProgress = serde_json::from_value(params.value).ok()?;
    let kind = match progress {
        WorkDoneProgress::Begin(begin) => ProgressKind::Begin {
            title: begin.title,
            message: begin.message,
            percentage: begin.percentage.map(clamp),
        },
        WorkDoneProgress::Report(report) => ProgressKind::Report {
            message: report.message,
            percentage: report.percentage.map(clamp),
        },
        WorkDoneProgress::End(end) => ProgressKind::End {
            message: end.message,
        },
    };
    Some(ProgressEvent {
        server: server.to_owned(),
        token,
        kind,
    })
}

fn clamp(percentage: u32) -> u32 {
    percentage.min(MAX_PERCENTAGE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn begin_report_and_end_are_read_with_any_token_kind() {
        let begin = parse(
            "rust_analyzer",
            Some(json!({"token": "rustAnalyzer/cargo check", "value": {
                "kind": "begin", "title": "cargo clippy", "message": "0/12", "percentage": 0
            }})),
        );
        assert_eq!(
            begin,
            Some(ProgressEvent {
                server: "rust_analyzer".into(),
                token: "rustAnalyzer/cargo check".into(),
                kind: ProgressKind::Begin {
                    title: "cargo clippy".into(),
                    message: Some("0/12".into()),
                    percentage: Some(0),
                },
            })
        );
        let report = parse(
            "lua_ls",
            Some(json!({"token": 7, "value": {"kind": "report", "percentage": 250}})),
        )
        .unwrap();
        assert_eq!(report.token, "7");
        // An out-of-range percentage from a buggy server is capped at 100.
        assert_eq!(
            report.kind,
            ProgressKind::Report {
                message: None,
                percentage: Some(100)
            }
        );
        let end = parse("x", Some(json!({"token": "t", "value": {"kind": "end"}}))).unwrap();
        assert_eq!(end.kind, ProgressKind::End { message: None });
    }

    #[test]
    fn other_payloads_are_ignored() {
        // Partial results also travel as `$/progress`, with arbitrary values.
        assert_eq!(
            parse("x", Some(json!({"token": "t", "value": [1, 2]}))),
            None
        );
        assert_eq!(parse("x", Some(json!({"value": {"kind": "end"}}))), None);
        assert_eq!(parse("x", None), None);
    }
}
