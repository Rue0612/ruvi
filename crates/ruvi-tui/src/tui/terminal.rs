//! Terminal frontend on `termina`, DEC 2026 single-buffer serializer, panic hook, and `SIGTSTP`.

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use termina::escape::osc::{Osc, Selection};
use termina::event::{
    Event as TermEvent, KeyCode as TermKeyCode, KeyEventKind as TermKeyEventKind,
    Modifiers as TermModifiers, MouseButton as TermMouseButton,
    MouseEventKind as TermMouseEventKind,
};
use termina::{EventReader, PlatformTerminal, Terminal};
use unicode_width::UnicodeWidthStr;

use super::doubtful_width;
use crate::ui::frontend::{
    Frontend, InputEvent, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
    MouseKind, UiError,
};
use crate::ui::grid::{Cell, CellGrid, CellModifiers, Color, CursorShape};

static TERMINAL_ARMED: AtomicBool = AtomicBool::new(false);
/// Whether the terminal's cursor may have a color of ours.
static CURSOR_COLORED: AtomicBool = AtomicBool::new(false);

/// Alternate screen, bracketed paste, focus events, mouse (clicks, drags, moves, with SGR
/// coordinates) and the Kitty keyboard flags for unambiguous escape codes, event types and
/// alternate keys (1 + 2 + 4). Sent without asking first whether the terminal knows them.
const ENTER_MODES: &[u8] = b"\x1b[?1049h\x1b[?2004h\x1b[?1004h\
\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1015h\x1b[?1006h\x1b[>7u";

/// Ends a synchronized update left open, resets attributes and the cursor, then undoes
/// [`ENTER_MODES`] in reverse.
const LEAVE_MODES: &[u8] = b"\x1b[?2026l\x1b[0m\x1b[0 q\x1b[?25h\
\x1b[<1u\x1b[?1006l\x1b[?1015l\x1b[?1003l\x1b[?1002l\x1b[?1000l\
\x1b[?1004l\x1b[?2004l\x1b[?1049l";

/// Gives the cursor the terminal's own color again (OSC 112).
const RESET_CURSOR_COLOR: &[u8] = b"\x1b]112\x1b\\";

/// Undoes [`ENTER_MODES`], and the cursor's color if it was changed.
fn write_leave(out: &mut impl Write, colored: bool) -> std::io::Result<()> {
    if colored {
        out.write_all(RESET_CURSOR_COLOR)?;
    }
    out.write_all(LEAVE_MODES)
}

/// Converts a `termina` event into a terminal-agnostic [`InputEvent`].
///
/// Standalone modifier or media keys return `None`, and so do the terminal's replies to
/// queries: they must never count as typed text.
#[must_use]
pub fn map_terminal_event(ev: TermEvent) -> Option<InputEvent> {
    match ev {
        TermEvent::Key(ke) => {
            let code = map_key_code(ke.code)?;
            let modifiers = map_modifiers(ke.modifiers);
            let kind = match ke.kind {
                TermKeyEventKind::Press => KeyEventKind::Press,
                TermKeyEventKind::Repeat => KeyEventKind::Repeat,
                TermKeyEventKind::Release => KeyEventKind::Release,
            };
            Some(InputEvent::Key(KeyEvent {
                code,
                modifiers,
                kind,
            }))
        }
        TermEvent::Paste(text) => Some(InputEvent::Paste(text)),
        TermEvent::Mouse(me) => Some(InputEvent::Mouse(MouseEvent {
            kind: map_mouse_kind(me.kind),
            column: me.column,
            row: me.row,
            modifiers: map_modifiers(me.modifiers),
        })),
        TermEvent::WindowResized(size) => Some(InputEvent::Resize {
            cols: size.cols,
            rows: size.rows,
        }),
        TermEvent::FocusIn => Some(InputEvent::FocusGained),
        TermEvent::FocusOut => Some(InputEvent::FocusLost),
        TermEvent::Csi(_) | TermEvent::Osc(_) | TermEvent::Dcs(_) => None,
    }
}

const fn map_key_code(code: TermKeyCode) -> Option<KeyCode> {
    match code {
        TermKeyCode::Backspace => Some(KeyCode::Backspace),
        TermKeyCode::Enter => Some(KeyCode::Enter),
        TermKeyCode::Left => Some(KeyCode::Left),
        TermKeyCode::Right => Some(KeyCode::Right),
        TermKeyCode::Up => Some(KeyCode::Up),
        TermKeyCode::Down => Some(KeyCode::Down),
        TermKeyCode::Home => Some(KeyCode::Home),
        TermKeyCode::End => Some(KeyCode::End),
        TermKeyCode::PageUp => Some(KeyCode::PageUp),
        TermKeyCode::PageDown => Some(KeyCode::PageDown),
        TermKeyCode::Tab => Some(KeyCode::Tab),
        TermKeyCode::BackTab => Some(KeyCode::BackTab),
        TermKeyCode::Delete => Some(KeyCode::Delete),
        TermKeyCode::Insert => Some(KeyCode::Insert),
        TermKeyCode::Function(n) => Some(KeyCode::F(n)),
        TermKeyCode::Char(c) => Some(KeyCode::Char(c)),
        TermKeyCode::Null => Some(KeyCode::Null),
        TermKeyCode::Escape => Some(KeyCode::Esc),
        TermKeyCode::CapsLock => Some(KeyCode::CapsLock),
        TermKeyCode::ScrollLock => Some(KeyCode::ScrollLock),
        TermKeyCode::NumLock => Some(KeyCode::NumLock),
        TermKeyCode::PrintScreen => Some(KeyCode::PrintScreen),
        TermKeyCode::Pause => Some(KeyCode::Pause),
        TermKeyCode::Menu => Some(KeyCode::Menu),
        TermKeyCode::KeypadBegin => Some(KeyCode::KeypadBegin),
        TermKeyCode::Media(_) | TermKeyCode::Modifier(_) => None,
    }
}

const fn map_modifiers(mods: TermModifiers) -> KeyModifiers {
    let mut out = KeyModifiers::NONE;
    if mods.contains(TermModifiers::SHIFT) {
        out = out.union(KeyModifiers::SHIFT);
    }
    if mods.contains(TermModifiers::CONTROL) {
        out = out.union(KeyModifiers::CONTROL);
    }
    if mods.contains(TermModifiers::ALT) {
        out = out.union(KeyModifiers::ALT);
    }
    if mods.contains(TermModifiers::SUPER) {
        out = out.union(KeyModifiers::SUPER);
    }
    if mods.contains(TermModifiers::HYPER) {
        out = out.union(KeyModifiers::HYPER);
    }
    if mods.contains(TermModifiers::META) {
        out = out.union(KeyModifiers::META);
    }
    out
}

const fn map_mouse_button(btn: TermMouseButton) -> MouseButton {
    match btn {
        TermMouseButton::Left => MouseButton::Left,
        TermMouseButton::Right => MouseButton::Right,
        TermMouseButton::Middle => MouseButton::Middle,
    }
}

const fn map_mouse_kind(kind: TermMouseEventKind) -> MouseKind {
    match kind {
        TermMouseEventKind::Down(b) => MouseKind::Down(map_mouse_button(b)),
        TermMouseEventKind::Up(b) => MouseKind::Up(map_mouse_button(b)),
        TermMouseEventKind::Drag(b) => MouseKind::Drag(map_mouse_button(b)),
        TermMouseEventKind::Moved => MouseKind::Moved,
        TermMouseEventKind::ScrollDown => MouseKind::ScrollDown,
        TermMouseEventKind::ScrollUp => MouseKind::ScrollUp,
        TermMouseEventKind::ScrollLeft => MouseKind::ScrollLeft,
        TermMouseEventKind::ScrollRight => MouseKind::ScrollRight,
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

/// Returns `true` when the `NO_COLOR` environment variable is set and non-empty
/// (<https://no-color.org/>).
#[must_use]
pub fn no_color_enabled() -> bool {
    std::env::var_os("NO_COLOR").is_some_and(|val| !val.is_empty())
}

/// Single-buffer ANSI frame serializer with DEC 2026 synchronized output and minimal SGR diffing.
#[derive(Clone, Debug)]
pub struct FrameSerializer {
    prev_grid: CellGrid,
    invalidated: bool,
    last_shape: Option<CursorShape>,
    cursor_color: Option<Color>,
    no_color: bool,
    buf: Vec<u8>,
}

impl Default for FrameSerializer {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameSerializer {
    /// Creates a new [`FrameSerializer`] with a pre-allocated output buffer and color output enabled.
    #[must_use]
    pub fn new() -> Self {
        Self::with_no_color(false)
    }

    /// Creates a new [`FrameSerializer`] that omits foreground, background, and underline-color
    /// SGR sequences when `no_color` is `true` while preserving text modifiers (`BOLD`,
    /// `UNDERLINE`, `UNDERCURL`, `REVERSE`, etc.).
    #[must_use]
    pub fn with_no_color(no_color: bool) -> Self {
        Self {
            prev_grid: CellGrid::new(0, 0),
            invalidated: true,
            last_shape: None,
            cursor_color: None,
            no_color,
            buf: Vec::with_capacity(16 * 1024),
        }
    }

    /// Returns whether `NO_COLOR` mode is active on this serializer.
    #[must_use]
    pub const fn no_color(&self) -> bool {
        self.no_color
    }

    /// The modifiers the terminal gets for a cell: without colors, a
    /// [`CellModifiers::MARKED`] cell is reversed and a
    /// [`CellModifiers::MARKED_SUBTLE`] cell is underlined.
    fn shown_modifiers(&self, mut mods: CellModifiers) -> CellModifiers {
        if self.no_color {
            if mods.contains(CellModifiers::MARKED) {
                mods.insert(CellModifiers::REVERSE);
            }
            if mods.contains(CellModifiers::MARKED_SUBTLE) {
                mods.insert(CellModifiers::UNDERLINE);
            }
        }
        mods.remove(CellModifiers::MARKED | CellModifiers::MARKED_SUBTLE);
        mods
    }

    /// Asks for the cursor's color when it changed, and again on a full
    /// redraw, since the terminal may have its own back.
    fn push_cursor_color(&mut self, color: Option<Color>, full_redraw: bool) {
        let color = color.filter(|color| !self.no_color && matches!(color, Color::Rgb(..)));
        let changed = self.cursor_color != color;
        self.cursor_color = color;
        if let Some(Color::Rgb(red, green, blue)) = color {
            if changed || full_redraw {
                let _ = write!(self.buf, "\x1b]12;#{red:02x}{green:02x}{blue:02x}\x1b\\");
            }
        } else if changed {
            self.buf.extend_from_slice(RESET_CURSOR_COLOR);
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
            // Cells before this column are written whatever they held.
            let mut spoiled = 0;
            for col in 0..width {
                let Some(cell) = grid.get(row, col) else {
                    continue;
                };

                if !full_redraw
                    && col >= spoiled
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

                let mods = self.shown_modifiers(cell.modifiers);
                let need_full_reset = (cur_mods.contains(CellModifiers::BOLD)
                    && !mods.contains(CellModifiers::BOLD))
                    || (cur_mods.contains(CellModifiers::DIM)
                        && !mods.contains(CellModifiers::DIM))
                    || (cur_mods.contains(CellModifiers::ITALIC)
                        && !mods.contains(CellModifiers::ITALIC))
                    || (cur_mods.contains(CellModifiers::UNDERLINE)
                        && !mods.contains(CellModifiers::UNDERLINE))
                    || (cur_mods.contains(CellModifiers::UNDERCURL)
                        && !mods.contains(CellModifiers::UNDERCURL))
                    || (cur_mods.contains(CellModifiers::REVERSE)
                        && !mods.contains(CellModifiers::REVERSE))
                    || (!self.no_color && cur_ul.is_some() && cell.underline_color.is_none());

                if need_full_reset {
                    self.buf.extend_from_slice(b"\x1b[0m");
                    cur_fg = Color::Reset;
                    cur_bg = Color::Reset;
                    cur_ul = None;
                    cur_mods = CellModifiers::NONE;
                }

                if mods != cur_mods {
                    if mods.contains(CellModifiers::BOLD) && !cur_mods.contains(CellModifiers::BOLD)
                    {
                        self.buf.extend_from_slice(b"\x1b[1m");
                    }
                    if mods.contains(CellModifiers::DIM) && !cur_mods.contains(CellModifiers::DIM) {
                        self.buf.extend_from_slice(b"\x1b[2m");
                    }
                    if mods.contains(CellModifiers::ITALIC)
                        && !cur_mods.contains(CellModifiers::ITALIC)
                    {
                        self.buf.extend_from_slice(b"\x1b[3m");
                    }
                    if mods.contains(CellModifiers::UNDERLINE)
                        && !cur_mods.contains(CellModifiers::UNDERLINE)
                    {
                        self.buf.extend_from_slice(b"\x1b[4m");
                    }
                    if mods.contains(CellModifiers::UNDERCURL)
                        && !cur_mods.contains(CellModifiers::UNDERCURL)
                    {
                        self.buf.extend_from_slice(b"\x1b[4:3m");
                    }
                    if mods.contains(CellModifiers::REVERSE)
                        && !cur_mods.contains(CellModifiers::REVERSE)
                    {
                        self.buf.extend_from_slice(b"\x1b[7m");
                    }
                    cur_mods = mods;
                    sgr_dirty = true;
                }

                if !self.no_color {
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
                }

                let text = grid.resolve_grapheme(&cell.grapheme);
                if let Some(end) = doubtful_width::put(&mut self.buf, (row, col), width, text) {
                    spoiled = end;
                    cursor_at = None;
                    continue;
                }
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

        self.push_cursor_color(grid.cursor_color(), full_redraw);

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

pub(super) fn push_cup(buf: &mut Vec<u8>, row: u16, col: u16) {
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

/// Reads input events. A clone may wait in another thread while the frontend draws.
#[derive(Clone, Debug)]
pub struct InputReader(EventReader);

impl InputReader {
    /// Waits up to `timeout` for the next mapped [`InputEvent`], if any.
    ///
    /// Fails when the terminal is gone.
    pub fn poll(&self, timeout: Duration) -> Result<Option<InputEvent>, UiError> {
        poll_event_with(
            timeout,
            |remaining| self.0.poll(Some(remaining), |_| true),
            || self.0.read(|_| true),
        )
    }
}

/// Interactive terminal [`Frontend`] on `termina`: the standard streams, or the controlling
/// terminal in place of one that is redirected.
///
/// Arms raw mode and `ENTER_MODES`, and restores the terminal on [`Drop`],
/// `suspend_prepare`, and panics.
pub struct TerminalFrontend {
    terminal: PlatformTerminal,
    serializer: FrameSerializer,
    armed: bool,
}

impl TerminalFrontend {
    /// Opens the terminal, installs the terminal-restoring panic hook, and arms TUI modes.
    ///
    /// Does **not** perform blocking terminal capability probes before Frame 1.
    pub fn new() -> Result<Self, UiError> {
        let mut terminal = PlatformTerminal::new().map_err(|err| {
            UiError::TerminalUnavailable(format!("failed to open the terminal: {err}"))
        })?;
        // `termina` restores the line settings itself after this.
        terminal.set_panic_hook(|out| {
            if TERMINAL_ARMED.swap(false, Ordering::SeqCst) {
                let colored = CURSOR_COLORED.swap(false, Ordering::SeqCst);
                let _ = write_leave(out, colored).and_then(|()| out.flush());
            }
        });

        let mut frontend = Self {
            terminal,
            serializer: FrameSerializer::with_no_color(no_color_enabled()),
            armed: false,
        };
        frontend.arm_terminal()?;
        Ok(frontend)
    }

    /// Returns a reader of this terminal's input for another thread.
    #[must_use]
    pub fn input_reader(&self) -> InputReader {
        InputReader(self.terminal.event_reader())
    }

    fn arm_terminal(&mut self) -> Result<(), UiError> {
        self.terminal.enter_raw_mode()?;
        self.armed = true;
        TERMINAL_ARMED.store(true, Ordering::SeqCst);

        if let Err(err) = self.write_now(ENTER_MODES) {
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
        let colored = CURSOR_COLORED.swap(false, Ordering::SeqCst);
        let written = write_leave(&mut self.terminal, colored).and_then(|()| self.terminal.flush());
        let cooked = self.terminal.enter_cooked_mode();
        written?;
        cooked?;
        Ok(())
    }

    fn write_now(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.terminal.write_all(bytes)?;
        self.terminal.flush()
    }
}

impl Drop for TerminalFrontend {
    fn drop(&mut self) {
        let _ = self.disarm_terminal();
    }
}

impl Frontend for TerminalFrontend {
    fn size(&self) -> Result<(u16, u16), UiError> {
        let size = self.terminal.get_dimensions()?;
        Ok((size.cols, size.rows))
    }

    fn poll_event(&mut self, timeout: Duration) -> Result<Option<InputEvent>, UiError> {
        self.input_reader().poll(timeout)
    }

    fn render(&mut self, grid: &CellGrid) -> Result<(), UiError> {
        let payload = self.serializer.serialize(grid);
        if grid.cursor_color().is_some() {
            CURSOR_COLORED.store(true, Ordering::SeqCst);
        }
        self.terminal.write_all(payload)?;
        self.terminal.flush()?;
        Ok(())
    }

    fn invalidate_all(&mut self) {
        self.serializer.invalidate_all();
    }

    fn copy(&mut self, text: &str) -> Result<(), UiError> {
        write!(self.terminal, "{}", copy_command(text))?;
        self.terminal.flush()?;
        Ok(())
    }

    fn suspend_prepare(&mut self) -> Result<(), UiError> {
        self.disarm_terminal()
    }

    fn resume_rearm(&mut self) -> Result<(), UiError> {
        self.arm_terminal()?;
        self.invalidate_all();
        Ok(())
    }

    fn write_osc52(&mut self, text: &str) -> Result<(), UiError> {
        crate::tui::osc52::write_osc52(&mut self.terminal, text)?;
        Ok(())
    }
}

/// What asks the terminal to copy `text` (OSC 52). In base64, so nothing in it
/// can end the command.
const fn copy_command(text: &str) -> Osc<'_> {
    Osc::SetSelection(Selection::CLIPBOARD, text)
}

fn poll_event_with<P, R>(
    timeout: Duration,
    mut poll_fn: P,
    mut read_fn: R,
) -> Result<Option<InputEvent>, UiError>
where
    P: FnMut(Duration) -> std::io::Result<bool>,
    R: FnMut() -> std::io::Result<TermEvent>,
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
        if let Some(mapped) = map_terminal_event(ev) {
            return Ok(Some(mapped));
        }
    }
}

#[cfg(test)]
#[path = "terminal_tests.rs"]
mod tests;
