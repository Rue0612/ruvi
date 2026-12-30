use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use ruvi_core::breakpoints::Breakpoint;
use ruvi_core::coords::ByteIdx;
use ruvi_core::tx::{ChangeSet, Edit, Transaction, TxOrigin};
use ruvi_modal::{Action, CommandId, KeyCode, KeyModifiers, KeyPress, KeyScope, KeySequence, Mode};
use ruvi_protocols::dap::types::{Scope, Source, StackFrame, Variable};
use ruvi_protocols::dap::worker::{FrameView, News, Order, Stop};
use ruvi_tui::ui::CellGrid;

use super::breakpoints::by_file;
use super::cargo::{Kind, Target};
use super::run::{Hooks, Phase};
use super::screen::{DebugScreen, PLUGIN_NAME, plugin_spec};
use super::view::metrics::{self, Counts};
use super::*;

const TERM: (u16, u16) = (100, 28);

struct TickRig {
    editor: EditorState,
    modal: ModalEngine,
    config: RuviConfig,
    grid: CellGrid,
    services: RuntimeServices,
    orders: Receiver<Order>,
    _dir: tempfile::TempDir,
}

impl TickRig {
    fn new(code: &str, stop_line: u32, locals: Vec<Variable>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("main.rs");
        std::fs::write(&file, code).unwrap();
        let mut editor = EditorState::new();
        editor.open_file(&file).unwrap();

        let mut modal = ModalEngine::new();
        ruvi_modal::keymap_spec::register_defaults(
            modal.registry_mut(),
            KEYS,
            &ruvi_modal::keymap_spec::BindEnv {
                popup: &|_| None,
                is_command: None,
            },
        );

        let mut plugins = PluginHost::new();
        plugins.register(plugin_spec(Hooks {
            paths: None,
            wake: Arc::new(|| {}),
        }));
        plugins.load(PLUGIN_NAME);

        let (tx, orders) = mpsc::channel();
        {
            let screen = plugins.get_mut::<DebugScreen>().unwrap();
            let root = file.parent().unwrap().to_owned();
            screen.run.last = Some((root, Target::for_test("demo", Kind::Program)));
            screen.run.phase = Phase::Mock(tx);
            screen.run.set_shown(Some(true));
            let stop = Stop {
                reason: "breakpoint".to_owned(),
                description: None,
                frames: vec![StackFrame {
                    id: 7,
                    name: "demo::work".to_owned(),
                    source: Some(Source {
                        name: None,
                        path: Some(file.clone()),
                    }),
                    line: stop_line,
                    column: 1,
                }],
                view: FrameView {
                    index: 0,
                    scopes: vec![Scope {
                        name: "Local".to_owned(),
                        variables_reference: 1,
                        expensive: false,
                    }],
                    locals,
                },
            };
            screen.run.hear(News::Stopped(Box::new(stop)));
        }

        let mut rig = Self {
            editor,
            modal,
            config: RuviConfig::default(),
            grid: CellGrid::new(TERM.0, TERM.1),
            services: RuntimeServices::bare(plugins),
            orders,
            _dir: dir,
        };
        // Two ticks settle initial view and layout area height.
        rig.tick_and_layout(TERM);
        rig.tick_and_layout(TERM);
        rig.drain_orders();
        rig
    }

    fn tick(&mut self) -> bool {
        tick(
            &mut self.editor,
            &mut self.modal,
            &self.config,
            &mut self.grid,
            &mut self.services,
        )
    }

    fn tick_and_layout(&mut self, (cols, rows): (u16, u16)) -> bool {
        let changed = self.tick();
        self.editor.sync_visible_viewports(cols, rows, |_, _| 0);
        changed
    }

    fn drain_orders(&self) -> Vec<Order> {
        let mut out = Vec::new();
        while let Ok(order) = self.orders.try_recv() {
            out.push(order);
        }
        out
    }

    fn screen(&mut self) -> &mut DebugScreen {
        self.services.plugins.get_mut().unwrap()
    }
}

fn local(name: &str, value: &str) -> Variable {
    Variable {
        name: name.to_owned(),
        value: value.to_owned(),
        kind: None,
        variables_reference: 0,
    }
}

fn large_function_code(body_lines: usize) -> String {
    let mut code = String::from("fn work(alpha: i32, beta: i32) -> i32 {\n");
    code.push_str("    let mut total = alpha + beta;\n");
    for i in 0..body_lines {
        use std::fmt::Write as _;
        let _ = writeln!(code, "    total += {i};");
    }
    code.push_str("    total\n}\n");
    code
}

#[test]
fn idle_ticks_do_zero_syscalls_panel_rebuilds_or_inline_scans() {
    let code = "fn work(a: i32, b: i32) -> i32 {\n    let sum = a + b;\n    sum\n}\n";
    let mut rig = TickRig::new(code, 3, vec![local("a", "3"), local("sum", "7")]);
    let id = rig.editor.active_buffer_id();
    rig.editor
        .set_breakpoint(id, 1, Some(Breakpoint::default()));
    rig.tick_and_layout(TERM);
    rig.drain_orders();

    metrics::reset();
    for _ in 0..100 {
        assert!(!rig.tick());
    }
    assert_eq!(metrics::snapshot(), Counts::default());
    assert!(rig.drain_orders().is_empty());
}

#[test]
fn by_file_deduplicates_real_path_per_unique_file() {
    let dir = tempfile::tempdir().unwrap();
    let f1 = dir.path().join("one.rs");
    let f2 = dir.path().join("two.rs");
    std::fs::write(&f1, "a\nb\nc\nd\ne\n").unwrap();
    std::fs::write(&f2, "a\nb\nc\nd\ne\n").unwrap();
    let mut editor = EditorState::new();
    let id1 = editor.open_file_hidden(&f1).unwrap();
    let id2 = editor.open_file_hidden(&f2).unwrap();
    for row in 0..5 {
        editor.set_breakpoint(id1, row, Some(Breakpoint::default()));
        editor.set_breakpoint(id2, row, Some(Breakpoint::default()));
    }

    metrics::reset();
    let sent = by_file(&editor.breakpoints());
    assert_eq!(sent.len(), 2);
    assert_eq!(metrics::snapshot().real_path, 2);
}

#[test]
fn hidden_panel_skips_panel_lines_construction() {
    let code = "fn work(a: i32) -> i32 {\n    let sum = a + 1;\n    sum\n}\n";
    let mut rig = TickRig::new(code, 3, vec![local("a", "3"), local("sum", "4")]);
    rig.screen().run.set_shown(Some(false));
    rig.tick_and_layout(TERM);

    metrics::reset();
    // Mutating output forces a view rebuild while hidden; panel.lines must stay skipped.
    rig.screen().run.output.line(OutputKind::Program, "hello");
    rig.tick();
    let counts = metrics::snapshot();
    assert_eq!(counts.panel_lines, 0);
    assert_eq!(counts.inline_values, 0);
    assert!(rig.editor.debug_view().unwrap().panel.is_none());
}

#[test]
fn breakpoint_mutations_trigger_set_breakpoints_on_next_tick() {
    let code = "fn work(a: i32) -> i32 {\n    let x = a;\n    let y = x + 1;\n    y\n}\n";
    let mut rig = TickRig::new(code, 4, vec![local("a", "1")]);
    let id = rig.editor.active_buffer_id();

    // Add breakpoint.
    rig.editor
        .set_breakpoint(id, 2, Some(Breakpoint::default()));
    rig.tick();
    let orders = rig.drain_orders();
    assert_eq!(orders.len(), 1);
    assert!(matches!(orders[0], Order::SetBreakpoints(_)));

    // Edit breakpoint condition.
    let cond = Breakpoint {
        condition: Some("a > 0".to_owned()),
        ..Breakpoint::default()
    };
    rig.editor.set_breakpoint(id, 2, Some(cond));
    rig.tick();
    assert_eq!(rig.drain_orders().len(), 1);

    // Line-shift breakpoint by inserting a line above it.
    let changes =
        ChangeSet::from_sorted_edits(vec![Edit::new(ByteIdx(0), ByteIdx(0), "// top\n")]).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    rig.editor.commit_buffer(id, tx).unwrap();
    rig.tick();
    let orders = rig.drain_orders();
    assert_eq!(orders.len(), 1);
    let Order::SetBreakpoints(fb) = &orders[0] else {
        panic!("expected SetBreakpoints");
    };
    assert_eq!(fb.breakpoints[0].line, 4);

    // Remove breakpoint.
    rig.editor.set_breakpoint(id, 3, None);
    rig.tick();
    let orders = rig.drain_orders();
    assert_eq!(orders.len(), 1);
    let Order::SetBreakpoints(fb) = &orders[0] else {
        panic!("expected SetBreakpoints");
    };
    assert_eq!(fb.breakpoints.len(), 0);
}

#[test]
fn editing_paused_buffer_recomputes_inline_values_on_next_tick() {
    let code = "fn work(a: i32) -> i32 {\n    let sum = a + 1;\n    sum\n}\n";
    let mut rig = TickRig::new(code, 3, vec![local("a", "3"), local("sum", "4")]);
    let stop_before = rig.editor.debug_view().unwrap().stop.clone().unwrap();
    assert_eq!(stop_before.values[&0][0].1, "a = 3");
    assert_eq!(stop_before.values[&1][0].1, "sum = 4");

    metrics::reset();
    // Insert a blank line at the top; `fn work(a: i32)` moves from row 0 to row 1.
    let id = rig.editor.active_buffer_id();
    let changes =
        ChangeSet::from_sorted_edits(vec![Edit::new(ByteIdx(0), ByteIdx(0), "\n")]).unwrap();
    let tx = Transaction::new(changes, None, None, None, TxOrigin::User);
    rig.editor.commit_buffer(id, tx).unwrap();
    assert!(rig.tick());
    assert_eq!(metrics::snapshot().inline_values, 1);
    assert_eq!(metrics::snapshot().buffer_of_file, 0);
    let stop_after = rig.editor.debug_view().unwrap().stop.clone().unwrap();
    assert!(!stop_after.values.contains_key(&0));
    assert_eq!(stop_after.values[&1][0].1, "a = 3");
}

#[test]
fn changing_keymaps_updates_debug_hints_on_next_tick() {
    let code = "fn work(a: i32) -> i32 {\n    a\n}\n";
    let mut rig = TickRig::new(code, 2, vec![local("a", "3")]);
    assert!(rig.editor.debug_view().unwrap().hints.contains("F5 go on"));

    let scope = KeyScope::Global(Mode::Normal);
    rig.modal.registry_mut().unbind(
        &scope,
        &KeySequence(vec![KeyPress::new(KeyCode::F(5), KeyModifiers::NONE)]),
    );
    rig.modal.registry_mut().bind(
        scope,
        KeySequence(vec![KeyPress::new(KeyCode::F(9), KeyModifiers::NONE)]),
        Action::Custom(CommandId::new(CONTINUE)),
        "Debug: continue",
    );
    assert!(rig.tick());
    let hints = &rig.editor.debug_view().unwrap().hints;
    assert!(hints.contains("F9 go on"), "{hints}");
}

#[test]
fn resizing_panel_height_updates_panel_top_and_selected_clamping() {
    let code = "fn work(a: i32) -> i32 {\n    a\n}\n";
    let locals: Vec<Variable> = (0..25)
        .map(|i| local(&format!("var_{i}"), &i.to_string()))
        .collect();
    let mut rig = TickRig::new(code, 2, locals);
    rig.screen().focus_panel();
    rig.screen().selected = 22;
    rig.tick_and_layout((100, 30));
    let top_tall = rig.editor.debug_view().unwrap().panel_top;

    // Shrink terminal height so the panel has far fewer rows.
    rig.editor.sync_visible_viewports(100, 12, |_, _| 0);
    assert!(rig.tick());
    let view_short = rig.editor.debug_view().unwrap();
    assert!(view_short.panel_top > top_tall);
    assert_eq!(view_short.selected, Some(22));
}

#[test]
fn benchmark_10000_idle_ticks_with_20_breakpoints_and_2000_line_function() {
    const TICKS: usize = 10_000;
    const BASELINE_SAMPLE: usize = 100;
    let code = large_function_code(2_000);
    let locals = vec![
        local("alpha", "10"),
        local("beta", "20"),
        local("total", "1999030"),
    ];
    let mut rig = TickRig::new(&code, 2_003, locals);
    let id = rig.editor.active_buffer_id();
    for i in 0..20 {
        rig.editor
            .set_breakpoint(id, (i + 1) * 50, Some(Breakpoint::default()));
    }
    rig.tick_and_layout(TERM);
    rig.drain_orders();

    // Measure post-fix cached idle ticks.
    metrics::reset();
    let start_cached = Instant::now();
    for _ in 0..TICKS {
        let changed = rig.tick();
        assert!(!changed);
    }
    let cached_elapsed = start_cached.elapsed();
    assert_eq!(metrics::snapshot(), Counts::default());

    // Measure uncached baseline work (100 iterations scaled to TICKS to keep unit test fast
    // while still accurately reflecting per-tick cost of uncached breakpoint sync + view rebuild).
    let start_baseline = Instant::now();
    for _ in 0..BASELINE_SAMPLE {
        {
            let screen = rig.screen();
            screen.run.synced_breakpoints = None;
            screen.run.stop_cache = super::view::StopCache::default();
            screen.last_view_key = None;
        }
        rig.tick();
    }
    let baseline_scaled =
        start_baseline.elapsed() * u32::try_from(TICKS / BASELINE_SAMPLE).unwrap();
    let speedup = baseline_scaled.as_secs_f64() / cached_elapsed.as_secs_f64().max(1e-9);
    eprintln!(
        "10,000 idle ticks: cached={cached_elapsed:?}, baseline_est={baseline_scaled:?}, speedup={speedup:.1}x"
    );
    assert!(
        speedup >= 10.0,
        "expected >= 10x speedup, got {speedup:.1}x (cached={cached_elapsed:?}, baseline={baseline_scaled:?})"
    );
}
