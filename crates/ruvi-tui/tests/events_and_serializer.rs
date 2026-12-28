#![forbid(unsafe_code)]
//! Black-box tests for `map_terminal_event` (Mouse, Kitty key transitions,
//! Bracketed Paste, Focus, Resize) and `FrameSerializer` (DEC 2026, `Color::Reset`,
//! colored undercurls, `invalidate_all()`, and steady-state diffing).

use ruvi_tui::tui::{FrameSerializer, map_terminal_event};
use ruvi_tui::ui::{
    CellGrid, CellModifiers, Color, CursorShape, InputEvent, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEvent, MouseKind,
};
use termina::event::{
    Event as TermEvent, KeyCode as TermKeyCode, KeyEvent as TermKeyEvent,
    KeyEventKind as TermKeyEventKind, KeyEventState as TermKeyEventState, MediaKeyCode,
    ModifierKeyCode, Modifiers as TermModifiers, MouseButton as TermMouseButton,
    MouseEvent as TermMouseEvent, MouseEventKind as TermMouseEventKind,
};

const fn window(cols: u16, rows: u16) -> termina::WindowSize {
    termina::WindowSize {
        cols,
        rows,
        pixel_width: None,
        pixel_height: None,
    }
}

#[test]
fn map_terminal_event_covers_all_mouse_kinds_and_modifiers() {
    let cases = [
        (
            TermMouseEventKind::Down(TermMouseButton::Left),
            MouseKind::Down(MouseButton::Left),
        ),
        (
            TermMouseEventKind::Down(TermMouseButton::Right),
            MouseKind::Down(MouseButton::Right),
        ),
        (
            TermMouseEventKind::Down(TermMouseButton::Middle),
            MouseKind::Down(MouseButton::Middle),
        ),
        (
            TermMouseEventKind::Up(TermMouseButton::Left),
            MouseKind::Up(MouseButton::Left),
        ),
        (
            TermMouseEventKind::Up(TermMouseButton::Right),
            MouseKind::Up(MouseButton::Right),
        ),
        (
            TermMouseEventKind::Up(TermMouseButton::Middle),
            MouseKind::Up(MouseButton::Middle),
        ),
        (
            TermMouseEventKind::Drag(TermMouseButton::Left),
            MouseKind::Drag(MouseButton::Left),
        ),
        (
            TermMouseEventKind::Drag(TermMouseButton::Right),
            MouseKind::Drag(MouseButton::Right),
        ),
        (
            TermMouseEventKind::Drag(TermMouseButton::Middle),
            MouseKind::Drag(MouseButton::Middle),
        ),
        (TermMouseEventKind::Moved, MouseKind::Moved),
        (TermMouseEventKind::ScrollDown, MouseKind::ScrollDown),
        (TermMouseEventKind::ScrollUp, MouseKind::ScrollUp),
        (TermMouseEventKind::ScrollLeft, MouseKind::ScrollLeft),
        (TermMouseEventKind::ScrollRight, MouseKind::ScrollRight),
    ];

    for (idx, (term_kind, expected_kind)) in cases.into_iter().enumerate() {
        let col = u16::try_from(idx * 3).unwrap();
        let row = u16::try_from(idx + 1).unwrap();
        let term_ev = TermEvent::Mouse(TermMouseEvent {
            kind: term_kind,
            column: col,
            row,
            modifiers: TermModifiers::CONTROL | TermModifiers::ALT | TermModifiers::SHIFT,
        });
        assert_eq!(
            map_terminal_event(term_ev),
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
fn map_terminal_event_covers_kitty_press_repeat_release_and_special_keys() {
    let kinds = [
        (TermKeyEventKind::Press, KeyEventKind::Press),
        (TermKeyEventKind::Repeat, KeyEventKind::Repeat),
        (TermKeyEventKind::Release, KeyEventKind::Release),
    ];

    for (term_kind, expected_kind) in kinds {
        let term_ev = TermEvent::Key(TermKeyEvent {
            code: TermKeyCode::Char('k'),
            modifiers: TermModifiers::SUPER | TermModifiers::HYPER | TermModifiers::META,
            kind: term_kind,
            state: TermKeyEventState::NONE,
        });
        assert_eq!(
            map_terminal_event(term_ev),
            Some(InputEvent::Key(KeyEvent {
                code: KeyCode::Char('k'),
                modifiers: KeyModifiers::SUPER | KeyModifiers::HYPER | KeyModifiers::META,
                kind: expected_kind,
            }))
        );
    }

    let key_pairs = [
        (TermKeyCode::Backspace, KeyCode::Backspace),
        (TermKeyCode::Enter, KeyCode::Enter),
        (TermKeyCode::Left, KeyCode::Left),
        (TermKeyCode::Right, KeyCode::Right),
        (TermKeyCode::Up, KeyCode::Up),
        (TermKeyCode::Down, KeyCode::Down),
        (TermKeyCode::Home, KeyCode::Home),
        (TermKeyCode::End, KeyCode::End),
        (TermKeyCode::PageUp, KeyCode::PageUp),
        (TermKeyCode::PageDown, KeyCode::PageDown),
        (TermKeyCode::Tab, KeyCode::Tab),
        (TermKeyCode::BackTab, KeyCode::BackTab),
        (TermKeyCode::Delete, KeyCode::Delete),
        (TermKeyCode::Insert, KeyCode::Insert),
        (TermKeyCode::Function(12), KeyCode::F(12)),
        (TermKeyCode::Null, KeyCode::Null),
        (TermKeyCode::Escape, KeyCode::Esc),
        (TermKeyCode::CapsLock, KeyCode::CapsLock),
        (TermKeyCode::ScrollLock, KeyCode::ScrollLock),
        (TermKeyCode::NumLock, KeyCode::NumLock),
        (TermKeyCode::PrintScreen, KeyCode::PrintScreen),
        (TermKeyCode::Pause, KeyCode::Pause),
        (TermKeyCode::Menu, KeyCode::Menu),
        (TermKeyCode::KeypadBegin, KeyCode::KeypadBegin),
    ];

    for (term_code, expected_code) in key_pairs {
        let ev = TermEvent::Key(TermKeyEvent::new(term_code, TermModifiers::NONE));
        assert_eq!(
            map_terminal_event(ev),
            Some(InputEvent::Key(KeyEvent::new(
                expected_code,
                KeyModifiers::NONE
            )))
        );
    }

    // Standalone modifier and media events are intentionally ignored (None)
    assert_eq!(
        map_terminal_event(TermEvent::Key(TermKeyEvent::new(
            TermKeyCode::Modifier(ModifierKeyCode::LeftShift),
            TermModifiers::SHIFT,
        ))),
        None
    );
    assert_eq!(
        map_terminal_event(TermEvent::Key(TermKeyEvent::new(
            TermKeyCode::Media(MediaKeyCode::PlayPause),
            TermModifiers::NONE,
        ))),
        None
    );
}

#[test]
fn map_terminal_event_covers_paste_focus_and_resize() {
    assert_eq!(
        map_terminal_event(TermEvent::Paste(
            "fn main() {\n    println!(\"hi\");\n}".to_owned()
        )),
        Some(InputEvent::Paste(
            "fn main() {\n    println!(\"hi\");\n}".to_owned()
        ))
    );
    assert_eq!(
        map_terminal_event(TermEvent::FocusIn),
        Some(InputEvent::FocusGained)
    );
    assert_eq!(
        map_terminal_event(TermEvent::FocusOut),
        Some(InputEvent::FocusLost)
    );
    assert_eq!(
        map_terminal_event(TermEvent::WindowResized(window(132, 43))),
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
fn map_terminal_event_ignores_all_modifier_and_media_codes_while_preserving_super_hyper() {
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
            map_terminal_event(TermEvent::Key(TermKeyEvent::new(
                TermKeyCode::Modifier(mod_code),
                TermModifiers::NONE,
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
            map_terminal_event(TermEvent::Key(TermKeyEvent::new(
                TermKeyCode::Media(media_code),
                TermModifiers::NONE,
            ))),
            None
        );
    }

    let super_ev = map_terminal_event(TermEvent::Key(TermKeyEvent::new(
        TermKeyCode::Char('x'),
        TermModifiers::SUPER,
    )));
    assert_eq!(
        super_ev,
        Some(InputEvent::Key(KeyEvent::new(
            KeyCode::Char('x'),
            KeyModifiers::SUPER,
        )))
    );

    let hyper_ev = map_terminal_event(TermEvent::Key(TermKeyEvent::new(
        TermKeyCode::Char('y'),
        TermModifiers::HYPER,
    )));
    assert_eq!(
        hyper_ev,
        Some(InputEvent::Key(KeyEvent::new(
            KeyCode::Char('y'),
            KeyModifiers::HYPER,
        )))
    );
}
