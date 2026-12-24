//! Crossterm terminal frontend, DEC 2026 single-buffer serializer, panic hook, and `SIGTSTP`.

use std::io::Write;
use std::sync::Once;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossterm::event::{
    self, DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, Event as CtEvent, KeyCode as CtKeyCode,
    KeyEventKind as CtKeyEventKind, KeyModifiers as CtKeyModifiers, KeyboardEnhancementFlags,
    MouseButton as CtMouseButton, MouseEventKind as CtMouseEventKind, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::queue;
use crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use unicode_width::UnicodeWidthStr;

use crate::ui::frontend::{
    Frontend, InputEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseKind, UiError,
};
use crate::ui::grid::{Cell, CellGrid, CellModifiers, Color, CursorShape};

static PANIC_HOOK_ONCE: Once = Once::new();
static TERMINAL_ARMED: AtomicBool = AtomicBool::new(false);

/// Converts a `crossterm::event::Event` into a terminal-agnostic [`InputEvent`].
///
/// Standalone modifier-only or media key events return `None`.
#[must_use]
pub fn map_crossterm_event(ev: CtEvent) -> Option<InputEvent> {
    match ev {
        CtEvent::Key(ke) => {
            let code = map_key_code(ke.code)?;
            let modifiers = map_modifiers(ke.modifiers);
            let kind = match ke.kind {
                CtKeyEventKind::Press => KeyEventKind::Press,
                CtKeyEventKind::Repeat => KeyEventKind::Repeat,
                CtKeyEventKind::Release => KeyEventKind::Release,
            };
            Some(InputEvent::Key(KeyEvent {
                code,
                modifiers,
                kind,
            }))
        }
        CtEvent::Paste(text) => Some(InputEvent::Paste(text)),
        CtEvent::Mouse(me) => Some(InputEvent::Mouse(MouseEvent {
            kind: map_mouse_kind(me.kind),
            column: me.column,
            row: me.row,
            modifiers: map_modifiers(me.modifiers),
        })),
        CtEvent::Resize(cols, rows) => Some(InputEvent::Resize { cols, rows }),
        CtEvent::FocusGained => Some(InputEvent::FocusGained),
        CtEvent::FocusLost => Some(InputEvent::FocusLost),
    }
}

const fn map_key_code(code: CtKeyCode) -> Option<KeyCode> {
    match code {
        CtKeyCode::Backspace => Some(KeyCode::Backspace),
        CtKeyCode::Enter => Some(KeyCode::Enter),
        CtKeyCode::Left => Some(KeyCode::Left),
        CtKeyCode::Right => Some(KeyCode::Right),
        CtKeyCode::Up => Some(KeyCode::Up),
        CtKeyCode::Down => Some(KeyCode::Down),
        CtKeyCode::Home => Some(KeyCode::Home),
        CtKeyCode::End => Some(KeyCode::End),
        CtKeyCode::PageUp => Some(KeyCode::PageUp),
        CtKeyCode::PageDown => Some(KeyCode::PageDown),
        CtKeyCode::Tab => Some(KeyCode::Tab),
        CtKeyCode::BackTab => Some(KeyCode::BackTab),
        CtKeyCode::Delete => Some(KeyCode::Delete),
        CtKeyCode::Insert => Some(KeyCode::Insert),
        CtKeyCode::F(n) => Some(KeyCode::F(n)),
        CtKeyCode::Char(c) => Some(KeyCode::Char(c)),
        CtKeyCode::Null => Some(KeyCode::Null),
        CtKeyCode::Esc => Some(KeyCode::Esc),
        CtKeyCode::CapsLock => Some(KeyCode::CapsLock),
        CtKeyCode::ScrollLock => Some(KeyCode::ScrollLock),
        CtKeyCode::NumLock => Some(KeyCode::NumLock),
        CtKeyCode::PrintScreen => Some(KeyCode::PrintScreen),
        CtKeyCode::Pause => Some(KeyCode::Pause),
        CtKeyCode::Menu => Some(KeyCode::Menu),
        CtKeyCode::KeypadBegin => Some(KeyCode::KeypadBegin),
        CtKeyCode::Media(_) | CtKeyCode::Modifier(_) => None,
    }
}

const fn map_modifiers(mods: CtKeyModifiers) -> KeyModifiers {
    let mut out = KeyModifiers::NONE;
    if mods.contains(CtKeyModifiers::SHIFT) {
        out = out.union(KeyModifiers::SHIFT);
    }
    if mods.contains(CtKeyModifiers::CONTROL) {
        out = out.union(KeyModifiers::CONTROL);
    }
    if mods.contains(CtKeyModifiers::ALT) {
        out = out.union(KeyModifiers::ALT);
    }
    if mods.contains(CtKeyModifiers::SUPER) {
        out = out.union(KeyModifiers::SUPER);
    }
    if mods.contains(CtKeyModifiers::HYPER) {
        out = out.union(KeyModifiers::HYPER);
    }
    if mods.contains(CtKeyModifiers::META) {
        out = out.union(KeyModifiers::META);
    }
    out
}

const fn map_mouse_button(btn: CtMouseButton) -> MouseButton {
    match btn {
        CtMouseButton::Left => MouseButton::Left,
        CtMouseButton::Right => MouseButton::Right,
        CtMouseButton::Middle => MouseButton::Middle,
    }
}

const fn map_mouse_kind(kind: CtMouseEventKind) -> MouseKind {
    match kind {
        CtMouseEventKind::Down(b) => MouseKind::Down(map_mouse_button(b)),
        CtMouseEventKind::Up(b) => MouseKind::Up(map_mouse_button(b)),
        CtMouseEventKind::Drag(b) => MouseKind::Drag(map_mouse_button(b)),
        CtMouseEventKind::Moved => MouseKind::Moved,
        CtMouseEventKind::ScrollDown => MouseKind::ScrollDown,
        CtMouseEventKind::ScrollUp => MouseKind::ScrollUp,
        CtMouseEventKind::ScrollLeft => MouseKind::ScrollLeft,
        CtMouseEventKind::ScrollRight => MouseKind::ScrollRight,
    }
}

/// Sends `SIGTSTP` to the current process group safely without `unsafe` code.
#[cfg(unix)]
pub fn send_sigtstp() -> Result<(), UiError> {
    rustix::process::kill_current_process_group(rustix::process::Signal::TSTP)
        .map_err(|err| UiError::Io(std::io::Error::from_raw_os_error(err.raw_os_error())))
}

/// Returns an unsupported error on non-Unix platforms where `SIGTSTP` does not exist.
#[cfg(not(unix))]
pub fn send_sigtstp() -> Result<(), UiError> {
    Err(UiError::Other(
        "SIGTSTP unsupported on this platform".to_owned(),
    ))
}

/// Single-buffer ANSI frame serializer with DEC 2026 synchronized output and minimal SGR diffing.
#[derive(Clone, Debug)]
pub struct FrameSerializer {
    prev_grid: CellGrid,
    invalidated: bool,
    last_shape: Option<CursorShape>,
    buf: Vec<u8>,
}

impl Default for FrameSerializer {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameSerializer {
    /// Creates a new [`FrameSerializer`] with a pre-allocated output buffer.
    #[must_use]
    pub fn new() -> Self {
        Self {
            prev_grid: CellGrid::new(0, 0),
            invalidated: true,
            last_shape: None,
            buf: Vec::with_capacity(16 * 1024),
        }
    }

    /// Forces the next [`Self::serialize`] call to emit every cell regardless of prior state.
    pub fn invalidate_all(&mut self) {
        self.invalidated = true;
        self.last_shape = None;
    }

    /// Diffs `grid` against the previous presented frame and returns the complete ANSI byte payload.
    ///
    /// Wraps output in DEC 2026 synchronized update markers (`\x1b[?2026h` ... `\x1b[?2026l`),
    /// supports transparent `Color::Reset` backgrounds and colored undercurls (`\x1b[4:3m` +
    /// `\x1b[58;2;r;g;bm`), and performs zero steady-state heap allocations once buffers are warm.
    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub fn serialize(&mut self, grid: &CellGrid) -> &[u8] {
        self.buf.clear();
        // DEC 2026 synchronized output begin + hide cursor during diff application
        self.buf.extend_from_slice(b"\x1b[?2026h\x1b[?25l");

        let full_redraw = self.invalidated
            || self.prev_grid.width() != grid.width()
            || self.prev_grid.height() != grid.height();

        if full_redraw {
            self.buf.extend_from_slice(b"\x1b[0m");
        }

        let mut sgr_dirty = false;
        let mut cur_fg = Color::Reset;
        let mut cur_bg = Color::Reset;
        let mut cur_ul: Option<Color> = None;
        let mut cur_mods = CellModifiers::NONE;
        let mut cursor_at: Option<(u16, u16)> = None;

        let width = grid.width();
        let height = grid.height();

        for row in 0..height {
            for col in 0..width {
                let Some(cell) = grid.get(row, col) else {
                    continue;
                };

                if !full_redraw
                    && let Some(prev) = self.prev_grid.get(row, col)
                    && cells_equal(grid, cell, &self.prev_grid, prev)
                {
                    continue;
                }

                // Trailing spacer cells of a 2-column grapheme are filled by emitting the first cell.
                if cell.is_continuation {
                    continue;
                }

                if cursor_at != Some((row, col)) {
                    push_cup(&mut self.buf, row, col);
                }

                let need_full_reset = (cur_mods.contains(CellModifiers::BOLD)
                    && !cell.modifiers.contains(CellModifiers::BOLD))
                    || (cur_mods.contains(CellModifiers::DIM)
                        && !cell.modifiers.contains(CellModifiers::DIM))
                    || (cur_mods.contains(CellModifiers::ITALIC)
                        && !cell.modifiers.contains(CellModifiers::ITALIC))
                    || (cur_mods.contains(CellModifiers::UNDERLINE)
                        && !cell.modifiers.contains(CellModifiers::UNDERLINE))
                    || (cur_mods.contains(CellModifiers::UNDERCURL)
                        && !cell.modifiers.contains(CellModifiers::UNDERCURL))
                    || (cur_mods.contains(CellModifiers::REVERSE)
                        && !cell.modifiers.contains(CellModifiers::REVERSE))
                    || (cur_ul.is_some() && cell.underline_color.is_none());

                if need_full_reset {
                    self.buf.extend_from_slice(b"\x1b[0m");
                    cur_fg = Color::Reset;
                    cur_bg = Color::Reset;
                    cur_ul = None;
                    cur_mods = CellModifiers::NONE;
                }

                if cell.modifiers != cur_mods {
                    if cell.modifiers.contains(CellModifiers::BOLD)
                        && !cur_mods.contains(CellModifiers::BOLD)
                    {
                        self.buf.extend_from_slice(b"\x1b[1m");
                    }
                    if cell.modifiers.contains(CellModifiers::DIM)
                        && !cur_mods.contains(CellModifiers::DIM)
                    {
                        self.buf.extend_from_slice(b"\x1b[2m");
                    }
                    if cell.modifiers.contains(CellModifiers::ITALIC)
                        && !cur_mods.contains(CellModifiers::ITALIC)
                    {
                        self.buf.extend_from_slice(b"\x1b[3m");
                    }
                    if cell.modifiers.contains(CellModifiers::UNDERLINE)
                        && !cur_mods.contains(CellModifiers::UNDERLINE)
                    {
                        self.buf.extend_from_slice(b"\x1b[4m");
                    }
                    if cell.modifiers.contains(CellModifiers::UNDERCURL)
                        && !cur_mods.contains(CellModifiers::UNDERCURL)
                    {
                        self.buf.extend_from_slice(b"\x1b[4:3m");
                    }
                    if cell.modifiers.contains(CellModifiers::REVERSE)
                        && !cur_mods.contains(CellModifiers::REVERSE)
                    {
                        self.buf.extend_from_slice(b"\x1b[7m");
                    }
                    cur_mods = cell.modifiers;
                    sgr_dirty = true;
                }

                if cell.fg != cur_fg {
                    push_fg(&mut self.buf, cell.fg);
                    cur_fg = cell.fg;
                    sgr_dirty = true;
                }

                if cell.bg != cur_bg {
                    push_bg(&mut self.buf, cell.bg);
                    cur_bg = cell.bg;
                    sgr_dirty = true;
                }

                if cell.underline_color != cur_ul {
                    if let Some(ul) = cell.underline_color {
                        push_underline_color(&mut self.buf, ul);
                        sgr_dirty = true;
                    }
                    cur_ul = cell.underline_color;
                }

                let text = grid.resolve_grapheme(&cell.grapheme);
                self.buf.extend_from_slice(text.as_bytes());
                let w = u16::try_from(UnicodeWidthStr::width(text)).unwrap_or(1);
                if w == 0 || col.saturating_add(w) >= width {
                    cursor_at = None;
                } else {
                    cursor_at = Some((row, col + w));
                }
            }
        }

        if sgr_dirty {
            self.buf.extend_from_slice(b"\x1b[0m");
        }

        let shape = grid.cursor_shape();
        if full_redraw || self.last_shape != Some(shape) {
            let seq: &[u8] = match shape {
                CursorShape::Block => b"\x1b[2 q",
                CursorShape::Underline => b"\x1b[4 q",
                CursorShape::Bar => b"\x1b[6 q",
            };
            self.buf.extend_from_slice(seq);
            self.last_shape = Some(shape);
        }

        if let Some((cr, cc)) = grid.cursor_pos() {
            push_cup(&mut self.buf, cr, cc);
            self.buf.extend_from_slice(b"\x1b[?25h");
        }

        // DEC 2026 synchronized output end
        self.buf.extend_from_slice(b"\x1b[?2026l");

        self.prev_grid.copy_from(grid);
        self.invalidated = false;
        &self.buf
    }
}

fn cells_equal(a_grid: &CellGrid, a: &Cell, b_grid: &CellGrid, b: &Cell) -> bool {
    a.fg == b.fg
        && a.bg == b.bg
        && a.underline_color == b.underline_color
        && a.modifiers == b.modifiers
        && a.is_continuation == b.is_continuation
        && a_grid.resolve_grapheme(&a.grapheme) == b_grid.resolve_grapheme(&b.grapheme)
}

fn push_cup(buf: &mut Vec<u8>, row: u16, col: u16) {
    buf.extend_from_slice(b"\x1b[");
    push_u16(buf, row.saturating_add(1));
    buf.push(b';');
    push_u16(buf, col.saturating_add(1));
    buf.push(b'H');
}

fn push_fg(buf: &mut Vec<u8>, color: Color) {
    match color {
        Color::Reset => buf.extend_from_slice(b"\x1b[39m"),
        Color::Rgb(r, g, b) => {
            buf.extend_from_slice(b"\x1b[38;2;");
            push_u8(buf, r);
            buf.push(b';');
            push_u8(buf, g);
            buf.push(b';');
            push_u8(buf, b);
            buf.push(b'm');
        }
        Color::Indexed(idx) => {
            buf.extend_from_slice(b"\x1b[38;5;");
            push_u8(buf, idx);
            buf.push(b'm');
        }
    }
}

fn push_bg(buf: &mut Vec<u8>, color: Color) {
    match color {
        Color::Reset => buf.extend_from_slice(b"\x1b[49m"),
        Color::Rgb(r, g, b) => {
            buf.extend_from_slice(b"\x1b[48;2;");
            push_u8(buf, r);
            buf.push(b';');
            push_u8(buf, g);
            buf.push(b';');
            push_u8(buf, b);
            buf.push(b'm');
        }
        Color::Indexed(idx) => {
            buf.extend_from_slice(b"\x1b[48;5;");
            push_u8(buf, idx);
            buf.push(b'm');
        }
    }
}

fn push_underline_color(buf: &mut Vec<u8>, color: Color) {
    match color {
        Color::Reset => buf.extend_from_slice(b"\x1b[59m"),
        Color::Rgb(r, g, b) => {
            buf.extend_from_slice(b"\x1b[58;2;");
            push_u8(buf, r);
            buf.push(b';');
            push_u8(buf, g);
            buf.push(b';');
            push_u8(buf, b);
            buf.push(b'm');
        }
        Color::Indexed(idx) => {
            buf.extend_from_slice(b"\x1b[58;5;");
            push_u8(buf, idx);
            buf.push(b'm');
        }
    }
}

fn push_u8(buf: &mut Vec<u8>, n: u8) {
    push_u16(buf, u16::from(n));
}

fn push_u16(buf: &mut Vec<u8>, mut n: u16) {
    if n == 0 {
        buf.push(b'0');
        return;
    }
    let mut digits = [0u8; 5];
    let mut len = 0usize;
    while n > 0 {
        digits[len] = b'0' + u8::try_from(n % 10).unwrap_or(0);
        n /= 10;
        len += 1;
    }
    for i in (0..len).rev() {
        buf.push(digits[i]);
    }
}

enum TtyWriter {
    #[cfg(unix)]
    DevTty(std::fs::File),
    #[cfg_attr(unix, expect(dead_code, reason = "used on non-Unix targets"))]
    Stdout(std::io::Stdout),
}

impl TtyWriter {
    fn open() -> Result<Self, UiError> {
        #[cfg(unix)]
        {
            let tty = std::fs::OpenOptions::new()
                .write(true)
                .open("/dev/tty")
                .map_err(|e| {
                    UiError::TerminalUnavailable(format!("failed to open /dev/tty: {e}"))
                })?;
            Ok(Self::DevTty(tty))
        }
        #[cfg(not(unix))]
        {
            Ok(Self::Stdout(std::io::stdout()))
        }
    }

    fn open_best_effort() -> Result<Self, UiError> {
        #[cfg(unix)]
        {
            let tty = std::fs::OpenOptions::new().write(true).open("/dev/tty")?;
            Ok(Self::DevTty(tty))
        }
        #[cfg(not(unix))]
        {
            Ok(Self::Stdout(std::io::stdout()))
        }
    }
}

impl Write for TtyWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            #[cfg(unix)]
            Self::DevTty(f) => f.write(buf),
            Self::Stdout(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            #[cfg(unix)]
            Self::DevTty(f) => f.flush(),
            Self::Stdout(s) => s.flush(),
        }
    }
}

/// Interactive terminal [`Frontend`] backed by `crossterm` (`use-dev-tty`) and `/dev/tty` on Unix
/// (falling back to `stdout` on non-Unix targets).
///
/// Arms raw mode, alternate screen, Kitty keyboard enhancement (fire-and-forget without
/// blocking capability probes), bracketed paste, focus events, and mouse capture, and
/// cleanly restores all terminal state on [`Drop`], `suspend_prepare`, and panics.
pub struct CrosstermFrontend {
    tty: TtyWriter,
    serializer: FrameSerializer,
    armed: bool,
}

impl CrosstermFrontend {
    /// Opens `/dev/tty` (or `stdout` on non-Unix platforms), installs the terminal-restoring
    /// panic hook, and arms TUI modes.
    ///
    /// Does **not** perform blocking terminal capability probes before Frame 1.
    pub fn new() -> Result<Self, UiError> {
        let tty = TtyWriter::open()?;

        install_panic_hook();

        let mut frontend = Self {
            tty,
            serializer: FrameSerializer::new(),
            armed: false,
        };
        frontend.arm_terminal()?;
        Ok(frontend)
    }

    fn arm_terminal(&mut self) -> Result<(), UiError> {
        terminal::enable_raw_mode()?;
        self.armed = true;
        TERMINAL_ARMED.store(true, Ordering::SeqCst);

        let mut init_buf = Vec::with_capacity(256);
        // Fire-and-forget Kitty enhancement flags (never probe supports_keyboard_enhancement)
        if let Err(err) = queue!(
            init_buf,
            EnterAlternateScreen,
            EnableBracketedPaste,
            EnableFocusChange,
            EnableMouseCapture,
            PushKeyboardEnhancementFlags(
                KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                    | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                    | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
            )
        )
        .and_then(|()| self.tty.write_all(&init_buf))
        .and_then(|()| self.tty.flush())
        {
            let _ = self.disarm_terminal();
            return Err(err.into());
        }
        Ok(())
    }

    fn disarm_terminal(&mut self) -> Result<(), UiError> {
        if !self.armed {
            return Ok(());
        }
        self.armed = false;
        TERMINAL_ARMED.store(false, Ordering::SeqCst);
        restore_terminal_with_writer(&mut self.tty)
    }
}

impl Drop for CrosstermFrontend {
    fn drop(&mut self) {
        let _ = self.disarm_terminal();
    }
}

impl Frontend for CrosstermFrontend {
    fn size(&self) -> Result<(u16, u16), UiError> {
        Ok(terminal::size()?)
    }

    fn poll_event(&mut self, timeout: Duration) -> Result<Option<InputEvent>, UiError> {
        poll_crossterm_event(timeout)
    }

    fn render(&mut self, grid: &CellGrid) -> Result<(), UiError> {
        let payload = self.serializer.serialize(grid);
        self.tty.write_all(payload)?;
        self.tty.flush()?;
        Ok(())
    }

    fn invalidate_all(&mut self) {
        self.serializer.invalidate_all();
    }

    fn suspend_prepare(&mut self) -> Result<(), UiError> {
        self.disarm_terminal()
    }

    fn resume_rearm(&mut self) -> Result<(), UiError> {
        self.arm_terminal()?;
        self.invalidate_all();
        Ok(())
    }
}

/// Polls `crossterm::event` up to `timeout` and returns the next mapped [`InputEvent`], if any.
pub fn poll_crossterm_event(timeout: Duration) -> Result<Option<InputEvent>, UiError> {
    poll_event_with(timeout, event::poll, event::read)
}

fn poll_event_with<P, R>(
    timeout: Duration,
    mut poll_fn: P,
    mut read_fn: R,
) -> Result<Option<InputEvent>, UiError>
where
    P: FnMut(Duration) -> std::io::Result<bool>,
    R: FnMut() -> std::io::Result<CtEvent>,
{
    let deadline = (!timeout.is_zero()).then(|| Instant::now().checked_add(timeout));
    loop {
        let remaining = match deadline {
            None => Duration::ZERO,
            Some(Some(dl)) => dl.saturating_duration_since(Instant::now()),
            Some(None) => timeout,
        };
        if !poll_fn(remaining)? {
            return Ok(None);
        }
        let ev = read_fn()?;
        if let Some(mapped) = map_crossterm_event(ev) {
            return Ok(Some(mapped));
        }
    }
}

fn install_panic_hook() {
    PANIC_HOOK_ONCE.call_once(|| {
        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if TERMINAL_ARMED.swap(false, Ordering::SeqCst) {
                let _ = restore_terminal_best_effort();
            }
            prev_hook(info);
        }));
    });
}

fn restore_terminal_best_effort() -> Result<(), UiError> {
    let mut tty = TtyWriter::open_best_effort()?;
    restore_terminal_with_writer(&mut tty)
}

fn restore_terminal_with_writer(writer: &mut impl Write) -> Result<(), UiError> {
    let mut cleanup = Vec::with_capacity(128);
    // Close any open synchronized update, reset attributes & cursor shape, show cursor
    cleanup.extend_from_slice(b"\x1b[?2026l\x1b[0m\x1b[0 q\x1b[?25h");
    let _ = queue!(
        cleanup,
        PopKeyboardEnhancementFlags,
        DisableMouseCapture,
        DisableFocusChange,
        DisableBracketedPaste,
        LeaveAlternateScreen
    );
    let write_res = writer.write_all(&cleanup).and_then(|()| writer.flush());
    let raw_res = terminal::disable_raw_mode();
    write_res?;
    raw_res?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn map_crossterm_events_handles_keys_paste_mouse_resize_focus() {
        let key_ev = CtEvent::Key(crossterm::event::KeyEvent::new(
            CtKeyCode::Char('z'),
            CtKeyModifiers::CONTROL,
        ));
        assert_eq!(
            map_crossterm_event(key_ev),
            Some(InputEvent::Key(KeyEvent::new(
                KeyCode::Char('z'),
                KeyModifiers::CONTROL,
            )))
        );

        let paste_ev = CtEvent::Paste("hello\nworld".to_owned());
        assert_eq!(
            map_crossterm_event(paste_ev),
            Some(InputEvent::Paste("hello\nworld".to_owned()))
        );

        let mouse_ev = CtEvent::Mouse(crossterm::event::MouseEvent {
            kind: CtMouseEventKind::Down(CtMouseButton::Left),
            column: 12,
            row: 5,
            modifiers: CtKeyModifiers::SHIFT,
        });
        assert_eq!(
            map_crossterm_event(mouse_ev),
            Some(InputEvent::Mouse(MouseEvent {
                kind: MouseKind::Down(MouseButton::Left),
                column: 12,
                row: 5,
                modifiers: KeyModifiers::SHIFT,
            }))
        );

        assert_eq!(
            map_crossterm_event(CtEvent::Resize(120, 40)),
            Some(InputEvent::Resize {
                cols: 120,
                rows: 40
            })
        );
        assert_eq!(
            map_crossterm_event(CtEvent::FocusGained),
            Some(InputEvent::FocusGained)
        );
        assert_eq!(
            map_crossterm_event(CtEvent::FocusLost),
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

        use crossterm::event::{KeyEvent as CtKeyEvent, MediaKeyCode, ModifierKeyCode};

        // 1. Non-zero timeout: Modifier + Media followed by real key 'G' must return 'G'
        // and continue polling with remaining timeout rather than returning Ok(None).
        let queue = RefCell::new(VecDeque::from([
            CtEvent::Key(CtKeyEvent::new(
                CtKeyCode::Modifier(ModifierKeyCode::LeftShift),
                CtKeyModifiers::SHIFT,
            )),
            CtEvent::Key(CtKeyEvent::new(
                CtKeyCode::Media(MediaKeyCode::PlayPause),
                CtKeyModifiers::NONE,
            )),
            CtEvent::Key(CtKeyEvent::new(CtKeyCode::Char('G'), CtKeyModifiers::NONE)),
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
            CtEvent::Key(CtKeyEvent::new(
                CtKeyCode::Modifier(ModifierKeyCode::RightControl),
                CtKeyModifiers::CONTROL,
            )),
            CtEvent::Key(CtKeyEvent::new(CtKeyCode::Char('j'), CtKeyModifiers::NONE)),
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
        let only_ignored = RefCell::new(VecDeque::from([CtEvent::Key(CtKeyEvent::new(
            CtKeyCode::Modifier(ModifierKeyCode::LeftAlt),
            CtKeyModifiers::ALT,
        ))]));
        let none_res = poll_event_with(
            Duration::from_millis(50),
            |_| Ok(!only_ignored.borrow().is_empty()),
            || Ok(only_ignored.borrow_mut().pop_front().unwrap()),
        )
        .unwrap();
        assert_eq!(none_res, None);
    }
}
