use ruvi_protocols::dap::types::{Scope, Source, StackFrame};
use ruvi_protocols::dap::worker::{FrameView, Stop};

use super::super::changes::Seen;
use super::*;

const ROOT: &str = "/project";

fn variable(name: &str, value: &str, reference: i64) -> Variable {
    Variable {
        name: name.to_owned(),
        value: value.to_owned(),
        kind: None,
        variables_reference: reference,
    }
}

fn frame(name: &str, path: Option<&str>, line: u32) -> StackFrame {
    StackFrame {
        id: 1,
        name: name.to_owned(),
        source: path.map(|path| Source {
            name: None,
            path: Some(path.into()),
        }),
        line,
        column: 1,
    }
}

fn stop() -> Stop {
    let scope = |name: &str, variables_reference| Scope {
        name: name.to_owned(),
        variables_reference,
        expensive: false,
    };
    Stop {
        reason: "breakpoint".to_owned(),
        description: None,
        frames: vec![
            frame("demo::add", Some("/project/src/main.rs"), 3),
            frame("demo::main", Some("/project/src/main.rs"), 9),
            frame("std::rt::lang_start", Some("/rust/rt.rs"), 7),
            frame("_start", None, 0),
        ],
        view: FrameView {
            index: 0,
            scopes: vec![scope("Local", 1), scope("Static", 2), scope("Registers", 3)],
            locals: vec![
                variable("a", "3", 0),
                variable("point", "{x:3}", 5),
                variable(RAW, "", 6),
                variable("", "{}", 0),
            ],
        },
    }
}

fn stopped() -> Stopped {
    Stopped::new(stop(), Seen::default())
}

fn texts(lines: &Lines) -> Vec<String> {
    let text = |(line, _): &(DebugLine, Entry)| {
        let left: String = line.pieces.iter().map(|(_, text)| text.as_str()).collect();
        format!("{left}|{}", line.right)
    };
    lines.lines.iter().map(text).collect()
}

#[test]
fn shows_the_variables_the_calls_and_the_breakpoints() {
    let conditional = Breakpoint {
        condition: Some("b == 3".to_owned()),
        ..Breakpoint::default()
    };
    let placed = PlacedBreakpoint {
        path: Path::new("/project/src/main.rs"),
        row: 2,
        breakpoint: &conditional,
    };
    let lines = Panel::default().lines(Some(&stopped()), &[placed], Path::new(ROOT));
    let expected = [
        " Variables|",
        "  ▾ Local|",
        "    a     = 3|",
        "  ▸ point = {x:3}|",
        "  ▸ Static|",
        "|",
        " Stack|",
        "  add|main.rs:3",
        "  main|main.rs:9",
        "  ▸ 2 outside the project|",
        "|",
        " Breakpoints|",
        "  ◆ main.rs:3|",
        "    if b == 3|",
    ];
    assert_eq!(texts(&lines), expected);
    assert_eq!(lines.wanted, Vec::<i64>::new());
    assert!(lines.lines[7].0.current);
}

#[test]
fn an_open_variable_asks_for_its_parts_once() {
    let mut stopped = stopped();
    let mut panel = Panel::default();
    let point = vec!["Local".to_owned(), "point".to_owned()];
    panel.toggle(point.clone());
    let lines = panel.lines(Some(&stopped), &[], Path::new(ROOT));
    assert_eq!(lines.wanted, [5]);
    stopped.keep_parts(5, vec![variable("x", "3", 0)]);
    let lines = panel.lines(Some(&stopped), &[], Path::new(ROOT));
    assert_eq!(lines.wanted, Vec::<i64>::new());
    let text = texts(&lines);
    assert_eq!(text[3..5], ["  ▾ point = {x:3}|", "      x = 3|"]);
    panel.toggle(point);
    let lines = panel.lines(Some(&stopped), &[], Path::new(ROOT));
    assert_eq!(texts(&lines)[4], "  ▸ Static|");
}

#[test]
fn the_calls_of_libraries_open() {
    let mut panel = Panel::default();
    panel.toggle_others();
    let text = texts(&panel.lines(Some(&stopped()), &[], Path::new(ROOT)));
    assert!(
        text.contains(&"  lang_start|rt.rs:7".to_owned()),
        "{text:?}"
    );
    assert!(text.contains(&"  _start|".to_owned()), "{text:?}");
}

#[test]
fn names_of_functions_are_short() {
    for (name, short) in [
        ("demo::math::add", "add"),
        ("main", "main"),
        ("demo::first::<alloc::vec::Vec<i32>>", "first"),
        ("demo::run::{closure#0}", "run::{closure#0}"),
        ("<demo::Point as core::fmt::Debug>::fmt", "fmt"),
        ("demo::call::<fn() -> i32, u8>", "call"),
    ] {
        assert_eq!(short_name(name), short);
    }
}

fn path(names: &[&str]) -> VariablePath {
    names.iter().map(|&name| name.to_owned()).collect()
}

/// The lines whose value changed.
fn changed(lines: &Lines) -> Vec<String> {
    let changed = lines.lines.iter().filter(|(line, _)| {
        let mut inks = line.pieces.iter().map(|(ink, _)| *ink);
        inks.any(|ink| ink == DebugInk::Changed)
    });
    let text = |(line, _): &(DebugLine, Entry)| line.pieces[1].1.trim().to_owned();
    changed.map(text).collect()
}

#[test]
fn what_changed_since_the_last_stop_stands_out() {
    let mut panel = Panel::default();
    let point = path(&["Local", "point"]);
    panel.toggle(point);
    let show = |stopped: &Stopped| changed(&panel.lines(Some(stopped), &[], Path::new(ROOT)));
    let mut first = stopped();
    first.keep_parts(5, vec![variable("x", "3", 0), variable("y", "1", 0)]);
    assert_eq!(show(&first), Vec::<String>::new());

    let mut later = stop();
    later.view.locals = vec![
        variable("a", "3", 0),
        variable("point", "{x:4}", 8),
        variable("sum", "7", 0),
    ];
    let mut second = Stopped::new(later, first.into_seen());
    second.keep_parts(8, vec![variable("x", "4", 0), variable("y", "1", 0)]);
    assert_eq!(show(&second), ["point", "x", "sum"]);

    // Another call and back: still what changed since the stop before.
    let view = second.stop.view.clone();
    let mut caller = view.clone();
    caller.index = 1;
    caller.locals.clear();
    second.show_call(caller);
    assert_eq!(show(&second), Vec::<String>::new());
    second.show_call(view);
    assert_eq!(show(&second), ["point", "x", "sum"]);
}

#[test]
fn a_watched_variable_is_read_where_it_is() {
    let mut stopped = stopped();
    let mut panel = Panel::default();
    let x = path(&["Local", "point", "x"]);
    panel.toggle_watch(x.clone());
    panel.toggle_watch(path(&["Local", "gone"]));
    let watch = |stopped: &Stopped| {
        let lines = panel.lines(Some(stopped), &[], Path::new(ROOT));
        (texts(&lines)[6..9].to_vec(), lines.wanted)
    };
    let (text, wanted) = watch(&stopped);
    let gone = "    gone    not in this call|";
    assert_eq!(text, [" Watch|", "    point.x \u{2026}|", gone]);
    assert_eq!(wanted, [5]);
    stopped.keep_parts(5, vec![variable("x", "3", 0)]);
    let (text, wanted) = watch(&stopped);
    assert_eq!(text, [" Watch|", "    point.x = 3|", gone]);
    assert_eq!(wanted, Vec::<i64>::new());
    panel.toggle_watch(x.clone());
    assert!(!panel.is_watched(&x));
}
