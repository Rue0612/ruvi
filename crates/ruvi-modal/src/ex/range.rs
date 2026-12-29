//! Line addresses and ranges: `12`, `.`, `$`, `'a`, `/text/`, `+3`, `%`, `*`.

use ruvi_core::buffer::Buffer;

use super::{line_content_str_and_start, scan_delimited_segment};
use crate::actions::ModalError;
use crate::search::{SearchOptions, compile_search_regex};

/// One line address.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LineAddr {
    /// 1-based line number.
    Line(usize),
    /// Current cursor line (`.`).
    Current,
    /// Last line in buffer (`$`).
    Last,
    /// Buffer or visual mark (`'a`, `'<`, `'>`).
    Mark(char),
    /// The next (`/text/`) or previous (`?text?`) line that matches.
    Pattern {
        /// What to look for; empty is the last search.
        pattern: String,
        /// Look below the cursor, not above it.
        forward: bool,
    },
    /// Lines after (`+3`) or before (`-3`) another address.
    Offset(Box<LineAddr>, isize),
}

/// The lines an Ex command works on.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LineRange {
    /// Entire buffer (`%`).
    WholeBuffer,
    /// Single line address (e.g. `:12` or `:.s/...`).
    Single(LineAddr),
    /// Inclusive line range (e.g. `:1,5` or `:'<,'>` or `:.,$`).
    Span(LineAddr, LineAddr),
    /// `:2;+1`: the second address counts from the first, not from the cursor.
    SpanFromFirst(LineAddr, LineAddr),
}

/// Splits a leading range off `input`: `(range, remainder)`.
pub(super) fn parse_leading_range(input: &str) -> Result<(Option<LineRange>, &str), ModalError> {
    let s = input.trim_start();
    if let Some(rest) = s.strip_prefix('%') {
        return Ok((Some(LineRange::WholeBuffer), rest));
    }
    if let Some(rest) = s.strip_prefix('*') {
        let selection = LineRange::Span(LineAddr::Mark('<'), LineAddr::Mark('>'));
        return Ok((Some(selection), rest));
    }

    let (first, after_first) = match parse_line_addr(s)? {
        Some((addr, rest)) => (Some(addr), rest),
        None => (None, s),
    };
    let separated = after_first.trim_start();
    let from_first = separated.starts_with(';');
    let Some(after) = separated.strip_prefix([',', ';']) else {
        return Ok((first.map(LineRange::Single), after_first));
    };
    let after = after.trim_start();
    // A missing address is the cursor line: `:,5d`, `:2,d`.
    let first = first.unwrap_or(LineAddr::Current);
    let (second, rest) = parse_line_addr(after)?.unwrap_or((LineAddr::Current, after));
    if rest.trim_start().starts_with([',', ';']) {
        return Err(ModalError::InvalidCommandArgs(format!(
            "E16: Invalid range: {input}"
        )));
    }
    let range = if from_first {
        LineRange::SpanFromFirst(first, second)
    } else {
        LineRange::Span(first, second)
    };
    Ok((Some(range), rest))
}

/// One address with its offsets, as in `.+3` or `/fn/-1`.
pub(super) fn parse_line_addr(s: &str) -> Result<Option<(LineAddr, &str)>, ModalError> {
    let base = parse_base_addr(s)?;
    let (mut addr, mut rest) = match base {
        Some((addr, rest)) => (Some(addr), rest),
        None => (None, s),
    };
    loop {
        let signed = rest.trim_start();
        let (sign, digits) = if let Some(after) = signed.strip_prefix('+') {
            (1, after)
        } else if let Some(after) = signed.strip_prefix('-') {
            (-1, after)
        } else if addr.is_some() && rest.starts_with(|c: char| c.is_ascii_digit()) {
            (1, rest)
        } else {
            break;
        };
        let len = digits.bytes().take_while(u8::is_ascii_digit).count();
        let count = if len == 0 {
            1
        } else {
            digits[..len]
                .parse::<isize>()
                .map_err(|_| too_big(digits))?
        };
        let from = addr.unwrap_or(LineAddr::Current);
        addr = Some(LineAddr::Offset(Box::new(from), sign * count));
        rest = &digits[len..];
    }
    Ok(addr.map(|addr| (addr, rest)))
}

fn too_big(digits: &str) -> ModalError {
    let len = digits.bytes().take_while(u8::is_ascii_digit).count();
    ModalError::InvalidCommandArgs(format!("line number overflow: {}", &digits[..len]))
}

fn parse_base_addr(s: &str) -> Result<Option<(LineAddr, &str)>, ModalError> {
    let Some(first) = s.chars().next() else {
        return Ok(None);
    };
    let rest = &s[first.len_utf8()..];
    Ok(Some(match first {
        '.' => (LineAddr::Current, rest),
        '$' => (LineAddr::Last, rest),
        '\'' => {
            let mark = rest.chars().next().ok_or_else(|| {
                ModalError::InvalidCommandArgs("missing mark name after '".to_owned())
            })?;
            (LineAddr::Mark(mark), &rest[mark.len_utf8()..])
        }
        '/' | '?' => {
            let (pattern, rest, _) = scan_delimited_segment(rest, first);
            let forward = first == '/';
            (LineAddr::Pattern { pattern, forward }, rest)
        }
        '0'..='9' => {
            let len = s.bytes().take_while(u8::is_ascii_digit).count();
            let line = s[..len].parse().map_err(|_| too_big(s))?;
            (LineAddr::Line(line), &s[len..])
        }
        _ => return Ok(None),
    }))
}

/// The last row a command may name. A text that ends with a newline has no
/// line after it, though the cursor can go there.
pub(crate) fn last_text_row(buf: &Buffer) -> usize {
    let rows = buf.len_lines().max(1);
    let rope = buf.rope();
    let ends_with_newline = rows > 1 && rope.line_to_byte(rows - 1) == rope.len_bytes();
    if ends_with_newline {
        rows - 2
    } else {
        rows - 1
    }
}

/// What addresses are read against.
pub(crate) struct Addresses<'a> {
    pub(crate) buf: &'a Buffer,
    pub(crate) cursor_row: usize,
    /// The last search, for `//`.
    pub(crate) last_search: Option<&'a str>,
    pub(crate) options: SearchOptions,
}

impl Addresses<'_> {
    /// The 1-based line of `addr`, which may be outside the text.
    pub(crate) fn line(&self, addr: &LineAddr) -> Result<isize, ModalError> {
        self.line_from(addr, self.cursor_row)
    }

    fn line_from(&self, addr: &LineAddr, cursor_row: usize) -> Result<isize, ModalError> {
        let last_row = last_text_row(self.buf);
        let row = match addr {
            LineAddr::Line(line) => return Ok(line.cast_signed()),
            LineAddr::Offset(from, by) => {
                return Ok(self.line_from(from, cursor_row)?.saturating_add(*by));
            }
            LineAddr::Current => cursor_row.min(last_row),
            LineAddr::Last => last_row,
            LineAddr::Mark(m) => self
                .buf
                .mark(*m)
                .map(|point| point.row.0.min(last_row))
                .ok_or_else(|| {
                    ModalError::InvalidCommandArgs(format!("E20: Mark '{m}' not set"))
                })?,
            LineAddr::Pattern { pattern, forward } => {
                self.matching_row(pattern, *forward, cursor_row)?
            }
        };
        Ok(row.cast_signed() + 1)
    }

    fn matching_row(
        &self,
        pattern: &str,
        forward: bool,
        cursor_row: usize,
    ) -> Result<usize, ModalError> {
        let pattern = self.pattern_or_last(pattern)?;
        let regex = compile_search_regex(pattern, self.options, false)?;
        let rows = last_text_row(self.buf) + 1;
        // Every other line first, then around to the cursor line.
        (1..=rows)
            .map(|step| {
                let step = if forward { step } else { rows - step };
                (cursor_row + step) % rows
            })
            .find(|&row| regex.is_match(&line_content_str_and_start(self.buf, row).1))
            .ok_or_else(|| ModalError::PatternNotFound(pattern.to_owned()))
    }

    /// `pattern`, or the last search when it is empty.
    pub(crate) fn pattern_or_last<'p>(&'p self, pattern: &'p str) -> Result<&'p str, ModalError> {
        if !pattern.is_empty() {
            return Ok(pattern);
        }
        self.last_search
            .filter(|last| !last.is_empty())
            .ok_or_else(|| ModalError::PatternNotFound("no previous regular expression".to_owned()))
    }

    /// The first and last line of `range`, 1-based and not checked.
    pub(crate) fn ends(&self, range: &LineRange) -> Result<(isize, isize), ModalError> {
        Ok(match range {
            LineRange::WholeBuffer => (1, last_text_row(self.buf).cast_signed() + 1),
            LineRange::Single(addr) => {
                let line = self.line(addr)?;
                (line, line)
            }
            LineRange::Span(first, last) => (self.line(first)?, self.line(last)?),
            LineRange::SpanFromFirst(first, last) => {
                let line = self.line(first)?;
                let row = usize::try_from(line - 1).unwrap_or(0);
                (line, self.line_from(last, row)?)
            }
        })
    }

    /// Inclusive 0-based rows of `range`; the cursor row without one. Line 0
    /// is the first line, as in Neovim.
    pub(crate) fn rows(&self, range: Option<&LineRange>) -> Result<(usize, usize), ModalError> {
        let last_row = last_text_row(self.buf);
        let Some(range) = range else {
            let row = self.cursor_row.min(last_row);
            return Ok((row, row));
        };
        let (first, last) = self.ends(range)?;
        let row = |line: isize| {
            usize::try_from(line)
                .ok()
                .map(|line| line.saturating_sub(1))
                .filter(|&row| row <= last_row)
                .ok_or_else(|| {
                    ModalError::InvalidCommandArgs(format!("E16: Invalid range: line {line}"))
                })
        };
        let (first, last) = (row(first)?, row(last)?);
        if first > last {
            return Err(ModalError::InvalidCommandArgs(
                "E16: Invalid range: start > end".to_owned(),
            ));
        }
        Ok((first, last))
    }
}

/// Resolves `range` against `buf` and `cursor_row` into inclusive 0-based
/// `(start_row, end_row)`. `last_search` and `options` serve `/text/`.
pub fn resolve_line_range(
    buf: &Buffer,
    range: Option<&LineRange>,
    cursor_row: usize,
    last_search: Option<&str>,
    options: SearchOptions,
) -> Result<(usize, usize), ModalError> {
    Addresses {
        buf,
        cursor_row,
        last_search,
        options,
    }
    .rows(range)
}
