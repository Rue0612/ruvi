use super::*;

fn progress_end(token: &str) -> ProgressEvent {
    ProgressEvent {
        server: "rust-analyzer".into(),
        token: token.into(),
        kind: ProgressKind::End { message: None },
    }
}

fn one_range(start: usize, end: usize) -> Vec<Range<usize>> {
    std::iter::once(start..end).collect()
}

#[test]
fn scroll_within_overscan_is_free_and_past_overscan_debounces() {
    let mut hints = ViewRequests::default();
    let t0 = Instant::now();
    let id = BufferId(1);
    let v1 = BufferVersion(1);

    // Initial request covers 0..20 padded by OVERSCAN_LINES (50) -> 0..70.
    let initial = hints.plan_ranges(id, v1, 1000, one_range(0, 20), t0);
    assert_eq!(initial, one_range(0, 70));
    assert_eq!(hints.next_wait(false, t0), None);

    // Scrolling to 30..50 stays inside 0..70 -> no request and no timer.
    assert_eq!(
        hints.plan_ranges(
            id,
            v1,
            1000,
            one_range(30, 50),
            t0 + Duration::from_millis(10)
        ),
        Vec::<Range<usize>>::new()
    );
    assert_eq!(hints.next_wait(false, t0 + Duration::from_millis(10)), None);

    // Scrolling past 70 (to 80..100) starts the debounce timer without sending yet.
    let t_scroll = t0 + Duration::from_millis(20);
    assert_eq!(
        hints.plan_ranges(id, v1, 1000, one_range(80, 100), t_scroll),
        Vec::<Range<usize>>::new()
    );
    assert_eq!(hints.next_wait(false, t_scroll), Some(SCROLL_DEBOUNCE));
    assert_eq!(hints.next_wait(true, t_scroll), None);

    // Before debounce elapses, still nothing sent.
    assert_eq!(
        hints.plan_ranges(
            id,
            v1,
            1000,
            one_range(80, 100),
            t_scroll + Duration::from_millis(50)
        ),
        Vec::<Range<usize>>::new()
    );

    // After debounce elapses, sends padded range for the newly uncovered slice.
    let t_ready = t_scroll + SCROLL_DEBOUNCE;
    let after = hints.plan_ranges(id, v1, 1000, one_range(80, 100), t_ready);
    assert_eq!(after, one_range(30, 150));
    assert_eq!(hints.next_wait(false, t_ready), None);
}

#[test]
fn nearby_splits_union_and_disjoint_splits_request_separately() {
    let mut hints = ViewRequests::default();
    let t0 = Instant::now();
    let v1 = BufferVersion(1);

    // Two nearby splits (0..20 -> 0..70 and 60..80 -> 10..130) union into 0..130.
    let nearby = hints.plan_ranges(BufferId(1), v1, 1000, vec![0..20, 60..80], t0);
    assert_eq!(nearby, one_range(0, 130));

    // Two distant splits (0..20 -> 0..70 and 500..520 -> 450..570) stay disjoint.
    let disjoint = hints.plan_ranges(BufferId(2), v1, 1000, vec![0..20, 500..520], t0);
    assert_eq!(disjoint, vec![0..70, 450..570]);
}

#[test]
fn progress_end_burst_coalesces_and_preserves_hidden_buffer_cache() {
    let mut hints = ViewRequests::default();
    let t0 = Instant::now();
    let v1 = BufferVersion(1);
    let visible_id = BufferId(1);
    let hidden_id = BufferId(2);

    assert_eq!(
        hints.plan_ranges(visible_id, v1, 500, one_range(0, 20), t0),
        one_range(0, 70)
    );
    assert_eq!(
        hints.plan_ranges(hidden_id, v1, 500, one_range(0, 20), t0),
        one_range(0, 70)
    );

    let mut visible = BTreeMap::new();
    visible.insert(visible_id, one_range(0, 20));

    // First ProgressKind::End invalidates only the visible buffer.
    hints.on_progress(&progress_end("tok-1"));
    hints.apply_progress_cooldown(&visible, t0);
    assert!(!hints.asked.contains_key(&visible_id));
    assert!(hints.asked.contains_key(&hidden_id));

    // Re-populate visible buffer cache.
    assert_eq!(
        hints.plan_ranges(visible_id, v1, 500, one_range(0, 20), t0),
        one_range(0, 70)
    );

    // Burst of 5 ProgressKind::End events inside the cooldown window triggers 0 refreshes.
    for ms in [10u64, 20, 50, 100, 200] {
        let t = t0 + Duration::from_millis(ms);
        hints.on_progress(&progress_end(&format!("tok-{ms}")));
        hints.apply_progress_cooldown(&visible, t);
        assert!(
            hints.asked.contains_key(&visible_id),
            "must not invalidate during cooldown at +{ms}ms"
        );
    }
    assert!(
        hints
            .next_wait(false, t0 + Duration::from_millis(200))
            .is_some()
    );

    // Once cooldown expires, one coalesced refresh invalidates only visible_id.
    hints.apply_progress_cooldown(&visible, t0 + PROGRESS_COOLDOWN);
    assert!(!hints.asked.contains_key(&visible_id));
    assert!(hints.asked.contains_key(&hidden_id));
    assert_eq!(hints.next_wait(false, t0 + PROGRESS_COOLDOWN), None);
}
