#![forbid(unsafe_code)]
//! Black-box tests for `map_crossterm_event` (Mouse, Kitty key transitions,
//! Bracketed Paste, Focus, Resize) and `FrameSerializer` (DEC 2026, `Color::Reset`,
//! colored undercurls, `invalidate_all()`, and steady-state diffing).

use crossterm::event::{
    Event as CtEvent, KeyCode as CtKeyCode, KeyEvent as CtKeyEvent, KeyEventKind as CtKeyEventKind,
    KeyEventState as CtKeyEventState, KeyModifiers as CtKeyModifiers, MediaKeyCode,
    ModifierKeyCode, MouseButton as CtMouseButton, MouseEvent as CtMouseEvent,
    MouseEventKind as CtMouseEventKind,
};
use ruvi_tui::tui::{FrameSerializer, map_crossterm_event};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, CursorShape, InputEvent, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEvent, MouseKind,
};

#[test]
fn map_crossterm_event_covers_all_mouse_kinds_and_modifiers() {
    let cases = [
        (
            CtMouseEventKind::Down(CtMouseButton::Left),
            MouseKind::Down(MouseButton::Left),
        ),
        (
            CtMouseEventKind::Down(CtMouseButton::Right),
            MouseKind::Down(MouseButton::Right),
        ),
        (
            CtMouseEventKind::Down(CtMouseButton::Middle),
            MouseKind::Down(MouseButton::Middle),
        ),
        (
            CtMouseEventKind::Up(CtMouseButton::Left),
            MouseKind::Up(MouseButton::Left),
        ),
        (
            CtMouseEventKind::Up(CtMouseButton::Right),
            MouseKind::Up(MouseButton::Right),
        ),
        (
            CtMouseEventKind::Up(CtMouseButton::Middle),
            MouseKind::Up(MouseButton::Middle),
        ),
        (
            CtMouseEventKind::Drag(CtMouseButton::Left),
            MouseKind::Drag(MouseButton::Left),
        ),
        (
            CtMouseEventKind::Drag(CtMouseButton::Right),
            MouseKind::Drag(MouseButton::Right),
        ),
        (
            CtMouseEventKind::Drag(CtMouseButton::Middle),
            MouseKind::Drag(MouseButton::Middle),
        ),
        (CtMouseEventKind::Moved, MouseKind::Moved),
        (CtMouseEventKind::ScrollDown, MouseKind::ScrollDown),
        (CtMouseEventKind::ScrollUp, MouseKind::ScrollUp),
        (CtMouseEventKind::ScrollLeft, MouseKind::ScrollLeft),
        (CtMouseEventKind::ScrollRight, MouseKind::ScrollRight),
    ];

    for (idx, (ct_kind, expected_kind)) in cases.into_iter().enumerate() {
        let col = u16::try_from(idx * 3).unwrap();
        let row = u16::try_from(idx + 1).unwrap();
        let ct_ev = CtEvent::Mouse(CtMouseEvent {
            kind: ct_kind,
            column: col,
            row,
            modifiers: CtKeyModifiers::CONTROL | CtKeyModifiers::ALT | CtKeyModifiers::SHIFT,
        });
        assert_eq!(
            map_crossterm_event(ct_ev),
            Some(InputEvent::Mouse(MouseEvent {
                kind: expected_kind,
                column: col,
                row,
                modifiers: KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT,
            }))
        );
    }
}

#[test]
fn map_crossterm_event_covers_kitty_press_repeat_release_and_special_keys() {
    let kinds = [
        (CtKeyEventKind::Press, KeyEventKind::Press),
        (CtKeyEventKind::Repeat, KeyEventKind::Repeat),
        (CtKeyEventKind::Release, KeyEventKind::Release),
    ];

    for (ct_kind, expected_kind) in kinds {
        let ct_ev = CtEvent::Key(CtKeyEvent {
            code: CtKeyCode::Char('k'),
            modifiers: CtKeyModifiers::SUPER | CtKeyModifiers::HYPER | CtKeyModifiers::META,
            kind: ct_kind,
            state: CtKeyEventState::NONE,
        });
        assert_eq!(
            map_crossterm_event(ct_ev),
            Some(InputEvent::Key(KeyEvent {
                code: KeyCode::Char('k'),
                modifiers: KeyModifiers::SUPER | KeyModifiers::HYPER | KeyModifiers::META,
                kind: expected_kind,
            }))
        );
    }

    let key_pairs = [
        (CtKeyCode::Backspace, KeyCode::Backspace),
        (CtKeyCode::Enter, KeyCode::Enter),
        (CtKeyCode::Left, KeyCode::Left),
        (CtKeyCode::Right, KeyCode::Right),
        (CtKeyCode::Up, KeyCode::Up),
        (CtKeyCode::Down, KeyCode::Down),
        (CtKeyCode::Home, KeyCode::Home),
        (CtKeyCode::End, KeyCode::End),
        (CtKeyCode::PageUp, KeyCode::PageUp),
        (CtKeyCode::PageDown, KeyCode::PageDown),
        (CtKeyCode::Tab, KeyCode::Tab),
        (CtKeyCode::BackTab, KeyCode::BackTab),
        (CtKeyCode::Delete, KeyCode::Delete),
        (CtKeyCode::Insert, KeyCode::Insert),
        (CtKeyCode::F(12), KeyCode::F(12)),
        (CtKeyCode::Null, KeyCode::Null),
        (CtKeyCode::Esc, KeyCode::Esc),
        (CtKeyCode::CapsLock, KeyCode::CapsLock),
        (CtKeyCode::ScrollLock, KeyCode::ScrollLock),
        (CtKeyCode::NumLock, KeyCode::NumLock),
        (CtKeyCode::PrintScreen, KeyCode::PrintScreen),
        (CtKeyCode::Pause, KeyCode::Pause),
        (CtKeyCode::Menu, KeyCode::Menu),
        (CtKeyCode::KeypadBegin, KeyCode::KeypadBegin),
    ];

    for (ct_code, expected_code) in key_pairs {
        let ev = CtEvent::Key(CtKeyEvent::new(ct_code, CtKeyModifiers::NONE));
        assert_eq!(
            map_crossterm_event(ev),
            Some(InputEvent::Key(KeyEvent::new(
                expected_code,
                KeyModifiers::NONE
            )))
        );
    }

    // Standalone modifier and media events are intentionally ignored (None)
    assert_eq!(
        map_crossterm_event(CtEvent::Key(CtKeyEvent::new(
            CtKeyCode::Modifier(ModifierKeyCode::LeftShift),
            CtKeyModifiers::SHIFT,
        ))),
        None
    );
    assert_eq!(
        map_crossterm_event(CtEvent::Key(CtKeyEvent::new(
            CtKeyCode::Media(MediaKeyCode::PlayPause),
            CtKeyModifiers::NONE,
        ))),
        None
    );
}

#[test]
fn map_crossterm_event_covers_paste_focus_and_resize() {
    assert_eq!(
        map_crossterm_event(CtEvent::Paste(
            "fn main() {\n    println!(\"hi\");\n}".to_owned()
        )),
        Some(InputEvent::Paste(
            "fn main() {\n    println!(\"hi\");\n}".to_owned()
        ))
    );
    assert_eq!(
        map_crossterm_event(CtEvent::FocusGained),
        Some(InputEvent::FocusGained)
    );
    assert_eq!(
        map_crossterm_event(CtEvent::FocusLost),
        Some(InputEvent::FocusLost)
    );
    assert_eq!(
        map_crossterm_event(CtEvent::Resize(132, 43)),
        Some(InputEvent::Resize {
            cols: 132,
            rows: 43
        })
    );
}

#[test]
fn frame_serializer_dec2026_reset_bg_colored_undercurl_invalidate_and_diffing() {
    let mut grid = CellGrid::new(6, 2);
    // Cell (0,0): colored bg + bold
    grid.set_cell(
        0,
        0,
        "A",
        Color::Rgb(205, 214, 244),
        Color::Rgb(49, 50, 68),
        None,
        CellModifiers::BOLD,
    );
    // Cell (0,1): transitions back to Color::Reset transparent bg -> must emit \x1b[49m (or \x1b[0m reset)
    // and colored undercurl -> \x1b[4:3m + \x1b[58;2;243;139;168m
    grid.set_cell(
        0,
        1,
        "E",
        Color::Rgb(243, 139, 168),
        Color::Reset,
        Some(Color::Rgb(243, 139, 168)),
        CellModifiers::UNDERCURL | CellModifiers::BOLD,
    );
    // Cell (0,2): indexed undercurl
    grid.set_cell(
        0,
        2,
        "W",
        Color::Indexed(220),
        Color::Reset,
        Some(Color::Indexed(214)),
        CellModifiers::UNDERCURL,
    );
    grid.set_cursor(Some((0, 1)), CursorShape::Bar);

    let mut serializer = FrameSerializer::new();

    // Frame 1: full initial paint
    let frame1 = serializer.serialize(&grid).to_vec();
    let s1 = std::str::from_utf8(&frame1).unwrap();
    assert!(s1.starts_with("\x1b[?2026h"));
    assert!(s1.ends_with("\x1b[?2026l"));
    assert!(s1.contains("\x1b[48;2;49;50;68m"));
    assert!(s1.contains("\x1b[49m"));
    assert!(s1.contains("\x1b[4:3m"));
    assert!(s1.contains("\x1b[58;2;243;139;168m"));
    assert!(s1.contains("\x1b[58;5;214m"));
    assert!(s1.contains("\x1b[6 q")); // Bar cursor
    assert!(s1.contains("\x1b[1;2H")); // 1-based cursor position (row 0, col 1)
    assert!(s1.contains("\x1b[?25h"));

    // Frame 2: identical grid -> minimal steady-state diff (no cell characters re-emitted)
    let frame2 = serializer.serialize(&grid).to_vec();
    let s2 = std::str::from_utf8(&frame2).unwrap();
    assert!(s2.starts_with("\x1b[?2026h"));
    assert!(s2.ends_with("\x1b[?2026l"));
    assert!(frame2.len() < frame1.len() / 2);
    assert!(!s2.contains('A'));
    assert!(!s2.contains('E'));
    assert!(!s2.contains('W'));
    assert!(!s2.contains("\x1b[4:3m"));

    // Frame 3: single-cell change -> only changed cell is emitted
    grid.set_cell(
        1,
        4,
        "Z",
        Color::Reset,
        Color::Reset,
        None,
        CellModifiers::NONE,
    );
    let frame3 = serializer.serialize(&grid).to_vec();
    let s3 = std::str::from_utf8(&frame3).unwrap();
    assert!(s3.contains("\x1b[2;5HZ"));
    assert!(!s3.contains('A'));
    assert!(!s3.contains('E'));

    // Frame 4: invalidate_all() forces complete repaint even when grid is unchanged
    serializer.invalidate_all();
    let frame4 = serializer.serialize(&grid).to_vec();
    let s4 = std::str::from_utf8(&frame4).unwrap();
    assert!(s4.contains('A'));
    assert!(s4.contains('E'));
    assert!(s4.contains('W'));
    assert!(s4.contains('Z'));
    assert!(s4.contains("\x1b[4:3m"));
    assert!(s4.contains("\x1b[6 q"));
}

#[test]
fn map_crossterm_event_ignores_all_modifier_and_media_codes_while_preserving_super_hyper() {
    for mod_code in [
        ModifierKeyCode::LeftShift,
        ModifierKeyCode::RightShift,
        ModifierKeyCode::LeftControl,
        ModifierKeyCode::RightControl,
        ModifierKeyCode::LeftAlt,
        ModifierKeyCode::RightAlt,
        ModifierKeyCode::LeftSuper,
        ModifierKeyCode::RightSuper,
        ModifierKeyCode::LeftHyper,
        ModifierKeyCode::RightHyper,
    ] {
        assert_eq!(
            map_crossterm_event(CtEvent::Key(CtKeyEvent::new(
                CtKeyCode::Modifier(mod_code),
                CtKeyModifiers::NONE,
            ))),
            None
        );
    }

    for media_code in [
        MediaKeyCode::Play,
        MediaKeyCode::Pause,
        MediaKeyCode::Stop,
        MediaKeyCode::TrackNext,
        MediaKeyCode::TrackPrevious,
    ] {
        assert_eq!(
            map_crossterm_event(CtEvent::Key(CtKeyEvent::new(
                CtKeyCode::Media(media_code),
                CtKeyModifiers::NONE,
            ))),
            None
        );
    }

    let super_ev = map_crossterm_event(CtEvent::Key(CtKeyEvent::new(
        CtKeyCode::Char('x'),
        CtKeyModifiers::SUPER,
    )));
    assert_eq!(
        super_ev,
        Some(InputEvent::Key(KeyEvent::new(
            KeyCode::Char('x'),
            KeyModifiers::SUPER,
        )))
    );

    let hyper_ev = map_crossterm_event(CtEvent::Key(CtKeyEvent::new(
        CtKeyCode::Char('y'),
        CtKeyModifiers::HYPER,
    )));
    assert_eq!(
        hyper_ev,
        Some(InputEvent::Key(KeyEvent::new(
            KeyCode::Char('y'),
            KeyModifiers::HYPER,
        )))
    );
}
