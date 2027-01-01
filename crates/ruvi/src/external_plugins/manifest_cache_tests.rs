//! Tests for shared per-root manifest caching, background scanning,
//! short-circuiting, coalescing, stale-state cancellation, invalidation,
//! eviction, and main-thread latency on a 50,000-file synthetic repository.

use std::fs;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use ruvi_core::disk_base::DiskBase;
use ruvi_core::editor::EditorState;
use ruvi_core::flow::FlowMark;
use ruvi_core::review::{HunkDecision, ReviewFile, ReviewSession};
use ruvi_protocols::plugin::UiFlowOpenParams;
use serde_json::json;
use tempfile::tempdir;

use super::super::review_actions::{FINISH, ReviewCommand};
use super::super::review_runs::{
    MANIFEST_NAME, needs_build_files_for_running, needs_build_files_for_waiting, running_files,
};
use super::*;

const BEFORE: &str = "fn old() {}\n";
const AFTER: &str = "fn new() {}\n";

fn recv_scan(rx: &Receiver<AppEvent>) -> ManifestScanResult {
    match rx.recv_timeout(Duration::from_secs(10)) {
        Ok(AppEvent::ReviewManifestsScanned(result)) => *result,
        other => panic!("expected ReviewManifestsScanned, got {other:?}"),
    }
}

fn open_review_with_file(
    ui: &mut PluginUi,
    editor: &mut EditorState,
    root: &Path,
    rel: &str,
    accepted: bool,
) -> u64 {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&path, BEFORE).unwrap();
    let on_disk = ruvi_core::io::load_file(&path).unwrap();
    let mut file = ReviewFile::from_texts(path, None, None, BEFORE, AFTER);
    file.disk = Some(DiskBase::of(&on_disk));
    if accepted {
        file.hunks
            .iter_mut()
            .for_each(|h| h.decision = HunkDecision::Accepted);
    }
    let id = ui.reviews.store.insert(ReviewSession {
        plugin: "agent".to_owned(),
        title: "Review".to_owned(),
        root: root.to_path_buf(),
        files: vec![file],
        ..ReviewSession::default()
    });
    ui.reviews.open_view(editor, id);
    id
}

fn open_map_for_review(ui: &mut PluginUi, editor: &mut EditorState, review: u64, rel: &str) -> u64 {
    let params: UiFlowOpenParams = serde_json::from_value(json!({
        "mode": "map",
        "nodes": [
            {
                "id": "step",
                "title": "Step",
                "body": "",
                "target": { "kind": "review", "review": review, "file": rel }
            }
        ]
    }))
    .unwrap();
    let flow = ui.flows.handle_open("agent", params).unwrap().0.flow.0;
    let _ = ui.sync_maps(editor);
    flow
}

fn node_mark(ui: &PluginUi, editor: &EditorState, flow: u64, node: &str) -> Option<FlowMark> {
    let session = ui.flows.sessions().iter().find(|s| s.id == flow)?;
    let tab = ui.maps.tabs.iter().find(|t| t.flow == flow)?;
    let sizes = super::super::map_tab::sizes(editor);
    let map = tab.view.layout(session, sizes);
    Some(map.find(node)?.mark.as_ref()?.mark)
}

/// Short-circuiting: reviews with zero accepted hunks or only `when_by_path`
/// matches never request a `BuildFiles` scan on map sync or finish.
#[test]
fn short_circuits_when_no_file_needs_manifest_lookup() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (tx, rx) = mpsc::sync_channel(8);
    let mut ui = PluginUi::default();
    ui.set_manifest_event_tx(tx);
    let mut editor = EditorState::new();

    // 1. Only `build.rs` (resolved by `when_by_path`): neither map sync nor
    // finish should start a background scan.
    let id = open_review_with_file(&mut ui, &mut editor, &root, "build.rs", false);
    let flow = open_map_for_review(&mut ui, &mut editor, id, "build.rs");
    assert_eq!(
        node_mark(&ui, &editor, flow, "step"),
        Some(FlowMark::CanRun)
    );
    assert_eq!(ui.manifests.scan_requests(), 0);

    // Zero accepted hunks on finish: asks about pending hunk without scanning.
    let cmd = ui.review_command(FINISH, "", &mut editor);
    assert!(matches!(cmd, ReviewCommand::ConfirmFinish { files, .. } if files.is_empty()));
    assert_eq!(ui.manifests.scan_requests(), 0);

    // Accept `build.rs`: still resolved by `when_by_path`, zero scans.
    let session = ui.reviews.store.get_mut(id).unwrap();
    session.files[0].hunks[0].decision = HunkDecision::Accepted;
    assert!(!needs_build_files_for_running(session, &root));
    assert!(!needs_build_files_for_waiting(session));
    let cmd = ui.review_command(FINISH, "", &mut editor);
    assert!(
        matches!(cmd, ReviewCommand::ConfirmFinish { files, .. } if files.len() == 1 && files[0].path == "build.rs")
    );
    assert_eq!(ui.manifests.scan_requests(), 0);
    assert!(rx.try_recv().is_err());

    // Direct `running_files` also skips walking when nothing needs manifests.
    let session = ui.reviews.store.get_mut(id).unwrap();
    assert_eq!(running_files(session, &root).len(), 1);
}

/// Opening a review map warms the shared cache in the background, updates
/// `FlowMark::CanRun` on completion, and subsequent `FINISH` reuses the cache
/// with zero redundant scans.
#[test]
fn map_scan_updates_marks_async_and_finish_reuses_shared_cache() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("crate_a")).unwrap();
    fs::write(
        root.join("crate_a").join(MANIFEST_NAME),
        "[package]\nname = \"a\"\nbuild = \"../tools/gen.rs\"\n",
    )
    .unwrap();

    let (tx, rx) = mpsc::sync_channel(8);
    let mut ui = PluginUi::default();
    ui.set_manifest_event_tx(tx);
    let mut editor = EditorState::new();

    let id = open_review_with_file(&mut ui, &mut editor, &root, "tools/gen.rs", false);
    let flow = open_map_for_review(&mut ui, &mut editor, id, "tools/gen.rs");

    // First tick renders immediately without cross-folder manifest mark, and
    // enqueues exactly one background scan.
    assert_eq!(node_mark(&ui, &editor, flow, "step"), None);
    assert_eq!(ui.manifests.scan_requests(), 1);
    assert!(ui.manifests.is_in_flight(&root));

    // A second sync while in flight coalesces into the same job.
    let _ = ui.sync_maps(&mut editor);
    assert_eq!(ui.manifests.scan_requests(), 1);

    // Background worker finishes and delivers `AppEvent::ReviewManifestsScanned`.
    let scan = recv_scan(&rx);
    let (redraw, cmd) = ui.on_manifests_scanned(scan, &mut editor);
    assert!(redraw);
    assert!(cmd.is_none());
    assert!(ui.manifests.contains(&root));

    // Next map sync hits the warm cache and updates `FlowMark::CanRun`.
    assert!(ui.sync_maps(&mut editor));
    assert_eq!(
        node_mark(&ui, &editor, flow, "step"),
        Some(FlowMark::CanRun)
    );
    assert_eq!(ui.manifests.scan_requests(), 1);

    // Accept the file and run `FINISH`: reuses shared cache immediately with
    // zero additional scans!
    ui.reviews.store.get_mut(id).unwrap().files[0].hunks[0].decision = HunkDecision::Accepted;
    let cmd = ui.review_command(FINISH, "", &mut editor);
    assert!(
        matches!(&cmd, ReviewCommand::ConfirmFinish { files, .. }
            if files.len() == 1 && files[0].path == "tools/gen.rs"),
        "{cmd:?}"
    );
    assert_eq!(ui.manifests.scan_requests(), 1);
}

/// Finishing on a cold cache pauses with a non-blocking status message,
/// coalesces repeated `<leader>hf` presses, and completes when the background
/// scan arrives.
#[test]
fn async_finish_waits_coalesces_and_completes_on_scan_event() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("crate_a")).unwrap();
    fs::write(
        root.join("crate_a").join(MANIFEST_NAME),
        "[package]\nname = \"a\"\nbuild = \"../tools/gen.rs\"\n",
    )
    .unwrap();

    let (tx, rx) = mpsc::sync_channel(8);
    let mut ui = PluginUi::default();
    ui.set_manifest_event_tx(tx);
    let mut editor = EditorState::new();

    let _id = open_review_with_file(&mut ui, &mut editor, &root, "tools/gen.rs", true);

    // Cold cache: returns non-blocking status message and does NOT apply early.
    let first = ui.review_command(FINISH, "", &mut editor);
    assert_eq!(
        first,
        ReviewCommand::Done(Some(CHECKING_MANIFESTS.to_owned()))
    );
    assert_eq!(ui.reviews.store.sessions().len(), 1);
    assert_eq!(ui.manifests.scan_requests(), 1);

    // Rapid second `<leader>hf` coalesces into the same in-flight scan.
    let second = ui.review_command(FINISH, "", &mut editor);
    assert_eq!(
        second,
        ReviewCommand::Done(Some(CHECKING_MANIFESTS.to_owned()))
    );
    assert_eq!(ui.manifests.scan_requests(), 1);

    // Scan arrives -> completes with `ConfirmFinish` naming `tools/gen.rs`.
    let scan = recv_scan(&rx);
    let (redraw, cmd) = ui.on_manifests_scanned(scan, &mut editor);
    assert!(redraw);
    assert!(
        matches!(
            &cmd,
            Some(ReviewCommand::ConfirmFinish {
                files,
                by_itself: true,
                ..
            }) if files.len() == 1 && files[0].path == "tools/gen.rs"
        ),
        "{cmd:?}"
    );
}

/// Editing or closing a review while a background finish scan is in flight
/// drops the stale pending finish without opening a dialog or applying hunks.
#[test]
fn stale_review_edit_or_close_cancels_pending_finish() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();

    // Case 1: review revision advances while scan is in flight.
    let (tx, rx) = mpsc::sync_channel(8);
    let mut ui = PluginUi::default();
    ui.set_manifest_event_tx(tx);
    let mut editor = EditorState::new();

    let id = open_review_with_file(&mut ui, &mut editor, &root, "src/lib.rs", true);
    assert_eq!(
        ui.review_command(FINISH, "", &mut editor),
        ReviewCommand::Done(Some(CHECKING_MANIFESTS.to_owned()))
    );
    let scan = recv_scan(&rx);
    // Simulate edit / plugin update before the event is processed.
    ui.reviews.store.get_mut(id).unwrap().revision += 1;
    let (redraw, cmd) = ui.on_manifests_scanned(scan, &mut editor);
    assert!(redraw);
    assert!(cmd.is_none(), "stale finish must be dropped");
    assert_eq!(ui.reviews.store.sessions().len(), 1);
    assert_eq!(
        fs::read_to_string(root.join("src/lib.rs")).unwrap(),
        BEFORE,
        "stale hunks must not be applied"
    );

    // Case 2: review is closed while scan is in flight -> evicted and dropped.
    let (tx2, rx2) = mpsc::sync_channel(8);
    let mut ui2 = PluginUi::default();
    ui2.set_manifest_event_tx(tx2);
    let mut editor2 = EditorState::new();
    let id2 = open_review_with_file(&mut ui2, &mut editor2, &root, "src/lib.rs", true);
    assert_eq!(
        ui2.review_command(FINISH, "", &mut editor2),
        ReviewCommand::Done(Some(CHECKING_MANIFESTS.to_owned()))
    );
    let scan2 = recv_scan(&rx2);
    ui2.cancel_review(id2, &mut editor2);
    assert_eq!(ui2.manifests.entry_count(), 0);
    let (redraw2, cmd2) = ui2.on_manifests_scanned(scan2, &mut editor2);
    assert!(!redraw2);
    assert!(cmd2.is_none());
}

/// Finishing a review that writes a `Cargo.toml` invalidates the cached entry
/// for that root, and closing all reviews for a root evicts it.
#[test]
fn manifest_write_invalidates_cache_and_closing_reviews_evicts_root() {
    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (tx, rx) = mpsc::sync_channel(8);
    let mut ui = PluginUi::default();
    ui.set_manifest_event_tx(tx);
    let mut editor = EditorState::new();

    // Keep a second review open on the same root so the root isn't evicted
    // when the first review finishes.
    let keep_id = open_review_with_file(&mut ui, &mut editor, &root, "src/keep.rs", false);
    let _ = ui.manifests.get_or_request(&root);
    let scan = recv_scan(&rx);
    let (redraw, _) = ui.on_manifests_scanned(scan, &mut editor);
    assert!(redraw);
    assert!(ui.manifests.contains(&root));

    // Finish a review that writes `Cargo.toml`: must invalidate `root`.
    let manifest_review = open_review_with_file(&mut ui, &mut editor, &root, MANIFEST_NAME, true);
    assert_eq!(ui.finish_review(manifest_review, &mut editor), None);
    assert!(
        !ui.manifests.contains(&root),
        "writing Cargo.toml must invalidate cached BuildFiles"
    );

    // Re-warm cache, then close the last review on `root`: must evict entry.
    let _ = ui.manifests.get_or_request(&root);
    let scan2 = recv_scan(&rx);
    let _ = ui.on_manifests_scanned(scan2, &mut editor);
    assert!(ui.manifests.contains(&root));
    ui.cancel_review(keep_id, &mut editor);
    assert_eq!(
        ui.manifests.entry_count(),
        0,
        "evicts cached root when no open review references it"
    );
}

/// Synthetic 50,000-file repository benchmark: verifies that main-thread wall
/// time for `map_answers::sync` and `ask_or_finish` stays well under the 8 ms
/// frame budget (`SYNTAX_FRAME_BUDGET`), while background scanning still
/// discovers cross-folder `package.build` scripts accurately.
#[test]
fn synthetic_50k_repo_main_thread_stays_under_8ms_frame_budget() {
    const DIRS: usize = 100;
    const FILES_PER_DIR: usize = 500;
    const FRAME_BUDGET: Duration = Duration::from_millis(8);

    let dir = tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for d in 0..DIRS {
        let sub = root.join(format!("pkg_{d:03}"));
        fs::create_dir(&sub).unwrap();
        if d % 10 == 0 {
            let manifest = if d == 0 {
                "[package]\nname = \"p0\"\nbuild = \"../tools/gen.rs\"\n".to_owned()
            } else {
                format!("[package]\nname = \"p{d}\"\n")
            };
            fs::write(sub.join(MANIFEST_NAME), manifest).unwrap();
        }
        for f in 0..FILES_PER_DIR {
            fs::File::create(sub.join(format!("f_{f:03}.rs"))).unwrap();
        }
    }

    // Baseline: synchronous `BuildFiles::of_project` takes tens/hundreds of ms.
    let sync_start = Instant::now();
    let sync_result = BuildFiles::of_project(&root);
    let sync_elapsed = sync_start.elapsed();
    assert!(sync_result.is_whole_for_test());

    let (tx, rx) = mpsc::sync_channel(8);
    let mut ui = PluginUi::default();
    ui.set_manifest_event_tx(tx);
    let mut editor = EditorState::new();

    let id = open_review_with_file(&mut ui, &mut editor, &root, "tools/gen.rs", false);
    let params: UiFlowOpenParams = serde_json::from_value(json!({
        "mode": "map",
        "nodes": [{
            "id": "step",
            "title": "Step",
            "body": "",
            "target": { "kind": "review", "review": id, "file": "tools/gen.rs" }
        }]
    }))
    .unwrap();
    let flow = ui.flows.handle_open("agent", params).unwrap().0.flow.0;

    // Measure main-thread `sync_maps` (which calls `map_answers::sync`) on cold cache.
    let map_start = Instant::now();
    let _ = ui.sync_maps(&mut editor);
    let map_elapsed = map_start.elapsed();
    assert!(
        map_elapsed < FRAME_BUDGET,
        "map_answers::sync took {map_elapsed:?} (budget {FRAME_BUDGET:?}; sync baseline {sync_elapsed:?})"
    );

    // Measure main-thread `ask_or_finish` on cold/in-flight cache.
    ui.reviews.store.get_mut(id).unwrap().files[0].hunks[0].decision = HunkDecision::Accepted;
    let finish_cold_start = Instant::now();
    let cold_cmd = ui.review_command(FINISH, "", &mut editor);
    let finish_cold_elapsed = finish_cold_start.elapsed();
    assert_eq!(
        cold_cmd,
        ReviewCommand::Done(Some(CHECKING_MANIFESTS.to_owned()))
    );
    assert!(
        finish_cold_elapsed < FRAME_BUDGET,
        "cold ask_or_finish took {finish_cold_elapsed:?} (budget {FRAME_BUDGET:?}; sync baseline {sync_elapsed:?})"
    );

    // Complete background scan and verify warm-cache `ask_or_finish` + accuracy.
    let scan = recv_scan(&rx);
    let warm_apply_start = Instant::now();
    let (redraw, resumed) = ui.on_manifests_scanned(scan, &mut editor);
    let warm_apply_elapsed = warm_apply_start.elapsed();
    assert!(redraw);
    assert!(
        matches!(
            &resumed,
            Some(ReviewCommand::ConfirmFinish { files, .. })
                if files.len() == 1 && files[0].path == "tools/gen.rs"
        ),
        "{resumed:?}"
    );
    assert!(
        warm_apply_elapsed < FRAME_BUDGET,
        "warm on_manifests_scanned took {warm_apply_elapsed:?} (budget {FRAME_BUDGET:?})"
    );

    // Verify warm-cache map mark refresh is also well under budget.
    ui.reviews.store.get_mut(id).unwrap().files[0].hunks[0].decision = HunkDecision::Pending;
    let map_warm_start = Instant::now();
    let _ = ui.sync_maps(&mut editor);
    let map_warm_elapsed = map_warm_start.elapsed();
    assert_eq!(
        node_mark(&ui, &editor, flow, "step"),
        Some(FlowMark::CanRun)
    );
    assert!(
        map_warm_elapsed < FRAME_BUDGET,
        "warm map_answers::sync took {map_warm_elapsed:?} (budget {FRAME_BUDGET:?})"
    );
    eprintln!(
        "50k-file benchmark: sync BuildFiles::of_project={sync_elapsed:?}, \
         map_sync(cold)={map_elapsed:?}, ask_or_finish(cold)={finish_cold_elapsed:?}, \
         on_manifests_scanned(warm)={warm_apply_elapsed:?}, map_sync(warm)={map_warm_elapsed:?}"
    );
}
