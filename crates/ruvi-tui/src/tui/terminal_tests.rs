use super::*;

const fn window(cols: u16, rows: u16) -> termina::WindowSize {
    termina::WindowSize {
        cols,
        rows,
        pixel_width: None,
        pixel_height: None,
    }
}

#[test]
fn frame_serializer_emits_dec2026_reset_bg_and_colored_undercurl() {
    let mut grid = CellGrid::new(4, 1);
    grid.set_cell(
        0,
        0,
        "E",
        Color::Rgb(205, 214, 244),
        Color::Reset,
        Some(Color::Rgb(243, 139, 168)),
        CellModifiers::UNDERCURL,
    );
    grid.set_cursor(Some((0, 0)), CursorShape::Block);

    let mut serializer = FrameSerializer::new();
    let bytes = serializer.serialize(&grid);
    let text = String::from_utf8_lossy(bytes);

    assert!(text.starts_with("\x1b[?2026h"));
    assert!(text.ends_with("\x1b[?2026l"));
    assert!(text.contains("\x1b[4:3m"));
    assert!(text.contains("\x1b[58;2;243;139;168m"));
    assert!(text.contains("\x1b[38;2;205;214;244m"));
    assert!(text.contains("\x1b[2 q"));
    assert!(text.contains("\x1b[?25h"));
}

#[test]
fn frame_serializer_no_color_omits_color_sgr_and_preserves_modifiers() {
    let mut grid = CellGrid::new(4, 1);
    grid.set_cell(
        0,
        0,
        "A",
        Color::Rgb(205, 214, 244),
        Color::Rgb(49, 50, 68),
        Some(Color::Rgb(243, 139, 168)),
        CellModifiers::BOLD | CellModifiers::REVERSE,
    );
    grid.set_cell(
        0,
        1,
        "B",
        Color::Indexed(12),
        Color::Indexed(8),
        Some(Color::Indexed(9)),
        CellModifiers::UNDERLINE | CellModifiers::UNDERCURL,
    );
    grid.set_cursor(Some((0, 0)), CursorShape::Block);

    let mut serializer = FrameSerializer::with_no_color(true);
    assert!(serializer.no_color());
    let bytes = serializer.serialize(&grid);
    let text = String::from_utf8_lossy(bytes);

    assert!(!text.contains("\x1b[38;"), "must omit fg color: {text:?}");
    assert!(!text.contains("\x1b[48;"), "must omit bg color: {text:?}");
    assert!(
        !text.contains("\x1b[58;"),
        "must omit underline color: {text:?}"
    );
    assert!(text.contains("\x1b[1m"), "must keep BOLD: {text:?}");
    assert!(text.contains("\x1b[7m"), "must keep REVERSE: {text:?}");
    assert!(text.contains("\x1b[4m"), "must keep UNDERLINE: {text:?}");
    assert!(text.contains("\x1b[4:3m"), "must keep UNDERCURL: {text:?}");
    assert!(text.contains('A') && text.contains('B'));
}

/// A crossed-out title ends with it, and doesn't cross what follows.
#[test]
fn crossed_text_is_turned_on_and_off() {
    let mut grid = CellGrid::new(2, 1);
    let color = Color::Indexed(1);
    let crossed = CellModifiers::CROSSED;
    grid.set_cell(0, 0, "A", color, color, None, crossed);
    grid.set_cell(0, 1, "B", color, color, None, CellModifiers::NONE);
    let mut serializer = FrameSerializer::with_no_color(true);
    let text = String::from_utf8_lossy(serializer.serialize(&grid)).into_owned();
    assert!(text.contains("\x1b[9mA\x1b[0mB"), "{text:?}");
}

/// Without colors a selection has only its background, which is not drawn.
#[test]
fn marked_cells_are_reversed_only_without_colors() {
    let mut grid = CellGrid::new(2, 1);
    let (fg, bg) = (Color::Rgb(1, 2, 3), Color::Rgb(4, 5, 6));
    grid.set_cell(0, 0, "A", fg, bg, None, CellModifiers::MARKED);
    for no_color in [true, false] {
        let mut serializer = FrameSerializer::with_no_color(no_color);
        let text = String::from_utf8_lossy(serializer.serialize(&grid)).into_owned();
        assert_eq!(text.contains("\x1b[7m"), no_color, "{text:?}");
    }
}

#[test]
fn marked_subtle_and_combined_modifiers_map_only_under_no_color() {
    assert_eq!(std::mem::size_of::<CellModifiers>(), 2);

    let mut grid = CellGrid::new(4, 1);
    let (fg, bg) = (Color::Rgb(20, 30, 40), Color::Rgb(200, 180, 120));
    grid.set_cell(
        0,
        0,
        "C",
        fg,
        bg,
        None,
        CellModifiers::MARKED | CellModifiers::MARKED_SUBTLE,
    );
    grid.set_cell(
        0,
        1,
        " ",
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );
    grid.set_cell(0, 2, "O", fg, bg, None, CellModifiers::MARKED_SUBTLE);

    let mut no_color_ser = FrameSerializer::with_no_color(true);
    let no_color_out = String::from_utf8_lossy(no_color_ser.serialize(&grid)).into_owned();
    assert!(!no_color_out.contains("\x1b[38;"), "{no_color_out:?}");
    assert!(!no_color_out.contains("\x1b[48;"), "{no_color_out:?}");
    assert!(!no_color_out.contains("\x1b[58;"), "{no_color_out:?}");
    let pos_c = no_color_out.find('C').expect("current cell C");
    let pos_o = no_color_out.find('O').expect("other cell O");
    let before_c = &no_color_out[..pos_c];
    let between_co = &no_color_out[pos_c..pos_o];
    assert!(
        before_c.contains("\x1b[7m"),
        "current match needs REVERSE: {before_c:?}"
    );
    assert!(
        before_c.contains("\x1b[4m"),
        "current match needs UNDERLINE: {before_c:?}"
    );
    assert!(
        between_co.contains("\x1b[4m"),
        "other match needs UNDERLINE: {between_co:?}"
    );
    assert!(
        !between_co.contains("\x1b[7m"),
        "other match must not be REVERSE: {between_co:?}"
    );

    let mut color_ser = FrameSerializer::with_no_color(false);
    let color_out = String::from_utf8_lossy(color_ser.serialize(&grid)).into_owned();
    assert!(
        !color_out.contains("\x1b[7m"),
        "color mode must strip MARKED: {color_out:?}"
    );
    assert!(
        !color_out.contains("\x1b[4m"),
        "color mode must strip MARKED_SUBTLE: {color_out:?}"
    );
}

#[test]
fn frame_serializer_steady_state_identical_frame_emits_minimal_wrapper() {
    let mut grid = CellGrid::new(4, 1);
    grid.set_cell(
        0,
        0,
        "a",
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );
    grid.set_cursor(Some((0, 0)), CursorShape::Block);

    let mut serializer = FrameSerializer::new();
    let first_len = serializer.serialize(&grid).len();
    let second = serializer.serialize(&grid);
    assert!(second.len() < first_len);
    let second_str = String::from_utf8_lossy(second);
    assert!(second_str.starts_with("\x1b[?2026h"));
    assert!(second_str.ends_with("\x1b[?2026l"));
    assert!(!second_str.contains('a'));
}

#[test]
fn map_terminal_events_handles_keys_paste_mouse_resize_focus() {
    let key_ev = TermEvent::Key(termina::event::KeyEvent::new(
        TermKeyCode::Char('z'),
        TermModifiers::CONTROL,
    ));
    assert_eq!(
        map_terminal_event(key_ev),
        Some(InputEvent::Key(KeyEvent::new(
            KeyCode::Char('z'),
            KeyModifiers::CONTROL,
        )))
    );

    let paste_ev = TermEvent::Paste("hello\nworld".to_owned());
    assert_eq!(
        map_terminal_event(paste_ev),
        Some(InputEvent::Paste("hello\nworld".to_owned()))
    );

    let mouse_ev = TermEvent::Mouse(termina::event::MouseEvent {
        kind: TermMouseEventKind::Down(TermMouseButton::Left),
        column: 12,
        row: 5,
        modifiers: TermModifiers::SHIFT,
    });
    assert_eq!(
        map_terminal_event(mouse_ev),
        Some(InputEvent::Mouse(MouseEvent {
            kind: MouseKind::Down(MouseButton::Left),
            column: 12,
            row: 5,
            modifiers: KeyModifiers::SHIFT,
        }))
    );

    assert_eq!(
        map_terminal_event(TermEvent::WindowResized(window(120, 40))),
        Some(InputEvent::Resize {
            cols: 120,
            rows: 40
        })
    );
    assert_eq!(
        map_terminal_event(TermEvent::FocusIn),
        Some(InputEvent::FocusGained)
    );
    assert_eq!(
        map_terminal_event(TermEvent::FocusOut),
        Some(InputEvent::FocusLost)
    );
}

#[test]
fn frame_serializer_resets_sgr_when_switching_from_colored_undercurl_to_plain_or_none() {
    let mut grid = CellGrid::new(4, 1);
    grid.set_cell(
        0,
        0,
        "A",
        Color::Rgb(205, 214, 244),
        Color::Reset,
        Some(Color::Rgb(243, 139, 168)),
        CellModifiers::UNDERCURL,
    );
    grid.set_cell(
        0,
        1,
        "B",
        Color::Rgb(205, 214, 244),
        Color::Reset,
        None,
        CellModifiers::UNDERLINE,
    );
    grid.set_cell(
        0,
        2,
        "C",
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );

    let mut serializer = FrameSerializer::new();
    let bytes = serializer.serialize(&grid);
    let text = String::from_utf8_lossy(bytes);

    let pos_a = text.find('A').expect("cell A emitted");
    let pos_b = text.find('B').expect("cell B emitted");
    let pos_c = text.find('C').expect("cell C emitted");
    assert!(pos_a < pos_b && pos_b < pos_c);

    // Switching from colored undercurl (A) to plain underline without underline_color (B)
    // must reset SGR (`\x1b[0m`) and apply plain underline (`\x1b[4m`).
    let between_ab = &text[pos_a..pos_b];
    assert!(between_ab.contains("\x1b[0m"));
    assert!(between_ab.contains("\x1b[4m"));

    // Switching from plain underline (B) to unstyled (C) must reset SGR (`\x1b[0m`).
    let between_bc = &text[pos_b..pos_c];
    assert!(between_bc.contains("\x1b[0m"));
}

#[test]
fn poll_event_skips_modifier_and_media_events_without_premature_none() {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use termina::event::{KeyEvent as TermKeyEvent, MediaKeyCode, ModifierKeyCode};

    // 1. Non-zero timeout: Modifier + Media followed by real key 'G' must return 'G'
    // and continue polling with remaining timeout rather than returning Ok(None).
    let queue = RefCell::new(VecDeque::from([
        TermEvent::Key(TermKeyEvent::new(
            TermKeyCode::Modifier(ModifierKeyCode::LeftShift),
            TermModifiers::SHIFT,
        )),
        TermEvent::Key(TermKeyEvent::new(
            TermKeyCode::Media(MediaKeyCode::PlayPause),
            TermModifiers::NONE,
        )),
        TermEvent::Key(TermKeyEvent::new(
            TermKeyCode::Char('G'),
            TermModifiers::NONE,
        )),
    ]));
    let mut poll_calls = Vec::new();
    let res = poll_event_with(
        Duration::from_millis(500),
        |dur| {
            poll_calls.push(dur);
            Ok(!queue.borrow().is_empty())
        },
        || Ok(queue.borrow_mut().pop_front().unwrap()),
    )
    .unwrap();

    assert_eq!(
        res,
        Some(InputEvent::Key(KeyEvent::new(
            KeyCode::Char('G'),
            KeyModifiers::NONE
        )))
    );
    assert_eq!(poll_calls.len(), 3);
    assert!(poll_calls[0] <= Duration::from_millis(500));
    assert!(poll_calls[1] <= poll_calls[0]);
    assert!(poll_calls[2] <= poll_calls[1]);

    // 2. Zero timeout (burst draining): Modifier event before another buffered event
    // must NOT break burst draining with Ok(None).
    let burst_queue = RefCell::new(VecDeque::from([
        TermEvent::Key(TermKeyEvent::new(
            TermKeyCode::Modifier(ModifierKeyCode::RightControl),
            TermModifiers::CONTROL,
        )),
        TermEvent::Key(TermKeyEvent::new(
            TermKeyCode::Char('j'),
            TermModifiers::NONE,
        )),
    ]));
    let mut zero_polls = Vec::new();
    let burst_res = poll_event_with(
        Duration::ZERO,
        |dur| {
            zero_polls.push(dur);
            Ok(!burst_queue.borrow().is_empty())
        },
        || Ok(burst_queue.borrow_mut().pop_front().unwrap()),
    )
    .unwrap();
    assert_eq!(
        burst_res,
        Some(InputEvent::Key(KeyEvent::new(
            KeyCode::Char('j'),
            KeyModifiers::NONE
        )))
    );
    assert_eq!(zero_polls, vec![Duration::ZERO, Duration::ZERO]);

    // 3. Only ignored events before timeout expires -> returns Ok(None) once poll returns false.
    let only_ignored = RefCell::new(VecDeque::from([TermEvent::Key(TermKeyEvent::new(
        TermKeyCode::Modifier(ModifierKeyCode::LeftAlt),
        TermModifiers::ALT,
    ))]));
    let none_res = poll_event_with(
        Duration::from_millis(50),
        |_| Ok(!only_ignored.borrow().is_empty()),
        || Ok(only_ignored.borrow_mut().pop_front().unwrap()),
    )
    .unwrap();
    assert_eq!(none_res, None);
}

fn typed(bytes: &[u8]) -> Vec<InputEvent> {
    let mut parser = termina::Parser::default();
    parser.parse(bytes, false);
    std::iter::from_fn(|| parser.pop())
        .filter_map(map_terminal_event)
        .collect()
}

/// Regression: with crossterm, the reply to a color query was typed into the open file.
#[test]
fn replies_of_the_terminal_are_never_typed() {
    let j = InputEvent::Key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE));
    for reply in [
        "\x1b]11;rgb:1e1e/1e1e/2e2e\x07",
        "\x1b]11;rgb:1e1e/1e1e/2e2e\x1b\\",
        "\x1b]52;c;Om0K\x07",
        "\x1bP1$r0m\x1b\\",
        "\x1b[?62;22c",
        "\x1b[12;5R",
        "\x1b[?7u",
    ] {
        assert_eq!(
            typed(format!("{reply}j").as_bytes()),
            std::slice::from_ref(&j),
            "{reply:?}"
        );
    }
}

#[test]
fn mouse_reports_are_zero_based_and_never_wrap() {
    for (report, column, row) in [("\x1b[<0;13;6M", 12, 5), ("\x1b[<0;0;0M", 0, 0)] {
        assert_eq!(
            typed(report.as_bytes()),
            [InputEvent::Mouse(MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                column,
                row,
                modifiers: KeyModifiers::NONE,
            })]
        );
    }
}

#[test]
fn leaving_undoes_every_mode_that_entering_sets() {
    let (enter, leave) = (
        std::str::from_utf8(ENTER_MODES).unwrap(),
        std::str::from_utf8(LEAVE_MODES).unwrap(),
    );
    let modes: Vec<&str> = enter
        .split("\x1b[?")
        .filter_map(|part| part.split_once('h').map(|(mode, _)| mode))
        .collect();
    assert_eq!(modes.len(), 8);
    for mode in modes {
        assert!(leave.contains(&format!("\x1b[?{mode}l")), "{mode}");
    }
    assert!(enter.ends_with("\x1b[>7u") && leave.contains("\x1b[<1u"));
}

#[test]
fn a_copy_through_the_terminal_carries_the_text_in_base64() {
    let command = copy_command("a\x1b\\b").to_string();
    assert_eq!(command, "\x1b]52;c;YRtcYg==\x1b\\");
}

fn shown(serializer: &mut FrameSerializer, color: Option<Color>) -> String {
    let mut grid = CellGrid::new(2, 1);
    grid.set_cursor_color(color);
    String::from_utf8_lossy(serializer.serialize(&grid)).into_owned()
}

#[test]
fn the_cursors_color_is_sent_when_it_changes_and_given_back() {
    let (white, red) = (Color::Rgb(255, 255, 255), Color::Rgb(255, 0, 10));
    let mut serializer = FrameSerializer::new();
    assert!(!shown(&mut serializer, None).contains("\x1b]"));
    let first = shown(&mut serializer, Some(white));
    assert!(first.contains("\x1b]12;#ffffff\x1b\\"), "{first:?}");
    assert!(!shown(&mut serializer, Some(white)).contains("\x1b]"));
    let next = shown(&mut serializer, Some(red));
    assert!(next.contains("\x1b]12;#ff000a\x1b\\"), "{next:?}");
    // After a suspend the terminal has its own color again.
    serializer.invalidate_all();
    let again = shown(&mut serializer, Some(red));
    assert!(again.contains("\x1b]12;#ff000a\x1b\\"), "{again:?}");
    let back = shown(&mut serializer, None);
    assert!(back.contains("\x1b]112\x1b\\"), "{back:?}");
    assert!(!shown(&mut serializer, None).contains("\x1b]"));
}

#[test]
fn a_cursor_without_a_color_of_its_own_sends_nothing() {
    let mut no_color = FrameSerializer::with_no_color(true);
    assert!(!shown(&mut no_color, Some(Color::Rgb(1, 2, 3))).contains("\x1b]"));
    let mut serializer = FrameSerializer::new();
    assert!(!shown(&mut serializer, Some(Color::Reset)).contains("\x1b]"));
}

#[test]
fn leaving_gives_the_cursors_color_back_only_if_it_was_changed() {
    let leave = |colored| {
        let mut out = Vec::new();
        write_leave(&mut out, colored).unwrap();
        String::from_utf8(out).unwrap()
    };
    assert_eq!(leave(false).as_bytes(), LEAVE_MODES);
    assert!(leave(true).contains("\x1b]112\x1b\\"));
}
