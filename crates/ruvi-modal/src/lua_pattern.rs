//! Lua 5.1 string patterns (a port of the matcher in `lstrlib.c`).
//!
//! `mini.ai` textobjects are written as Lua patterns, so the `ai` textobject
//! engine ([`crate::ai`]) needs the exact same matcher to behave like Rue's
//! Neovim setup. Matching is byte oriented and the character classes use the
//! C locale, just like `LuaJIT` inside Neovim. Positions follow Lua: 1-based,
//! with inclusive match ends.

/// One capture of a successful match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Capture {
    /// Position capture `()`: 1-based byte position.
    Position(usize),
    /// Text capture `(...)`: 0-based byte range `[start, end)`.
    Text(usize, usize),
}

/// A successful match, in Lua's `string.find` coordinates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Found {
    /// 1-based position of the first matched byte.
    pub start: usize,
    /// 1-based position of the last matched byte (`start - 1` for an empty match).
    pub end: usize,
    /// Captures in pattern order.
    pub captures: Vec<Capture>,
}

const ESC: u8 = b'%';
const SPECIALS: &[u8] = b"^$*+?.([%-";
const MAX_DEPTH: usize = 400;
const MAX_CAPTURES: usize = 32;

#[derive(Clone, Copy)]
enum CapLen {
    Unfinished,
    Position,
    Len(usize),
}

struct State<'a> {
    src: &'a [u8],
    pat: &'a [u8],
    level: usize,
    caps: [(usize, CapLen); MAX_CAPTURES],
    depth: usize,
    malformed: bool,
}

impl<'a> State<'a> {
    fn new(src: &'a [u8], pat: &'a [u8]) -> Self {
        Self {
            src,
            pat,
            level: 0,
            caps: [(0, CapLen::Unfinished); MAX_CAPTURES],
            depth: 0,
            malformed: false,
        }
    }

    fn pat_at(&self, p: usize) -> u8 {
        self.pat.get(p).copied().unwrap_or(0)
    }

    fn class_end(&mut self, mut p: usize) -> usize {
        let c = self.pat_at(p);
        p += 1;
        if c == ESC {
            if p >= self.pat.len() {
                self.malformed = true;
                return self.pat.len();
            }
            return p + 1;
        }
        if c == b'[' {
            if self.pat_at(p) == b'^' {
                p += 1;
            }
            loop {
                if p >= self.pat.len() {
                    self.malformed = true;
                    return self.pat.len();
                }
                let cc = self.pat[p];
                p += 1;
                if cc == ESC && p < self.pat.len() {
                    p += 1;
                }
                if self.pat_at(p) == b']' {
                    break;
                }
            }
            return p + 1;
        }
        p
    }

    fn match_bracket_class(&self, c: u8, mut p: usize, ec: usize) -> bool {
        let mut sig = true;
        if self.pat_at(p + 1) == b'^' {
            sig = false;
            p += 1;
        }
        p += 1;
        while p < ec {
            if self.pat[p] == ESC {
                p += 1;
                if match_class(c, self.pat_at(p)) {
                    return sig;
                }
            } else if self.pat_at(p + 1) == b'-' && p + 2 < ec {
                p += 2;
                if self.pat[p - 2] <= c && c <= self.pat[p] {
                    return sig;
                }
            } else if self.pat[p] == c {
                return sig;
            }
            p += 1;
        }
        !sig
    }

    fn single_match(&self, c: u8, p: usize, ep: usize) -> bool {
        match self.pat_at(p) {
            b'.' => true,
            ESC => match_class(c, self.pat_at(p + 1)),
            b'[' => self.match_bracket_class(c, p, ep - 1),
            pc => pc == c,
        }
    }

    fn do_match(&mut self, s: usize, p: usize) -> Option<usize> {
        self.depth += 1;
        let res = if self.depth > MAX_DEPTH || self.malformed {
            None
        } else {
            self.do_match_inner(s, p)
        };
        self.depth -= 1;
        res
    }

    fn do_match_inner(&mut self, mut s: usize, mut p: usize) -> Option<usize> {
        loop {
            if p >= self.pat.len() {
                return Some(s);
            }
            match self.pat[p] {
                b'(' => {
                    return if self.pat_at(p + 1) == b')' {
                        self.start_capture(s, p + 2, CapLen::Position)
                    } else {
                        self.start_capture(s, p + 1, CapLen::Unfinished)
                    };
                }
                b')' => return self.end_capture(s, p + 1),
                ESC if self.pat_at(p + 1) == b'b' => {
                    s = self.match_balance(s, p + 2)?;
                    p += 4;
                    continue;
                }
                ESC if self.pat_at(p + 1) == b'f' => {
                    p += 2;
                    if self.pat_at(p) != b'[' {
                        self.malformed = true;
                        return None;
                    }
                    let ep = self.class_end(p);
                    let prev = if s == 0 { 0 } else { self.src[s - 1] };
                    let cur = self.src.get(s).copied().unwrap_or(0);
                    if self.match_bracket_class(prev, p, ep - 1)
                        || !self.match_bracket_class(cur, p, ep - 1)
                    {
                        return None;
                    }
                    p = ep;
                    continue;
                }
                ESC if self.pat_at(p + 1).is_ascii_digit() => {
                    s = self.match_capture(s, self.pat_at(p + 1))?;
                    p += 2;
                    continue;
                }
                b'$' if p + 1 == self.pat.len() => {
                    return (s == self.src.len()).then_some(s);
                }
                _ => {}
            }
            let ep = self.class_end(p);
            if self.malformed {
                return None;
            }
            let m = s < self.src.len() && self.single_match(self.src[s], p, ep);
            match self.pat_at(ep) {
                b'?' if ep < self.pat.len() => {
                    if m && let Some(res) = self.do_match(s + 1, ep + 1) {
                        return Some(res);
                    }
                    p = ep + 1;
                }
                b'*' if ep < self.pat.len() => return self.max_expand(s, p, ep),
                b'+' if ep < self.pat.len() => {
                    return if m {
                        self.max_expand(s + 1, p, ep)
                    } else {
                        None
                    };
                }
                b'-' if ep < self.pat.len() => return self.min_expand(s, p, ep),
                _ => {
                    if !m {
                        return None;
                    }
                    s += 1;
                    p = ep;
                }
            }
        }
    }

    fn max_expand(&mut self, s: usize, p: usize, ep: usize) -> Option<usize> {
        let mut i = 0;
        while s + i < self.src.len() && self.single_match(self.src[s + i], p, ep) {
            i += 1;
        }
        loop {
            if let Some(res) = self.do_match(s + i, ep + 1) {
                return Some(res);
            }
            if i == 0 {
                return None;
            }
            i -= 1;
        }
    }

    fn min_expand(&mut self, mut s: usize, p: usize, ep: usize) -> Option<usize> {
        loop {
            if let Some(res) = self.do_match(s, ep + 1) {
                return Some(res);
            }
            if s < self.src.len() && self.single_match(self.src[s], p, ep) {
                s += 1;
            } else {
                return None;
            }
        }
    }

    fn start_capture(&mut self, s: usize, p: usize, what: CapLen) -> Option<usize> {
        if self.level >= MAX_CAPTURES {
            self.malformed = true;
            return None;
        }
        self.caps[self.level] = (s, what);
        self.level += 1;
        let res = self.do_match(s, p);
        if res.is_none() {
            self.level -= 1;
        }
        res
    }

    fn end_capture(&mut self, s: usize, p: usize) -> Option<usize> {
        let Some(l) = (0..self.level)
            .rev()
            .find(|&l| matches!(self.caps[l].1, CapLen::Unfinished))
        else {
            self.malformed = true;
            return None;
        };
        self.caps[l].1 = CapLen::Len(s - self.caps[l].0);
        let res = self.do_match(s, p);
        if res.is_none() {
            self.caps[l].1 = CapLen::Unfinished;
        }
        res
    }

    #[expect(
        clippy::many_single_char_names,
        reason = "names follow Lua's lstrlib.c"
    )]
    fn match_balance(&mut self, s: usize, p: usize) -> Option<usize> {
        if p + 1 >= self.pat.len() {
            self.malformed = true;
            return None;
        }
        if s >= self.src.len() || self.src[s] != self.pat[p] {
            return None;
        }
        let (b, e) = (self.pat[p], self.pat[p + 1]);
        let mut cont = 1usize;
        let mut i = s + 1;
        while i < self.src.len() {
            let c = self.src[i];
            if c == e {
                cont -= 1;
                if cont == 0 {
                    return Some(i + 1);
                }
            } else if c == b {
                cont += 1;
            }
            i += 1;
        }
        None
    }

    fn match_capture(&mut self, s: usize, l: u8) -> Option<usize> {
        let idx = usize::from(l.checked_sub(b'1')?);
        if idx >= self.level {
            self.malformed = true;
            return None;
        }
        let (start, CapLen::Len(len)) = self.caps[idx] else {
            self.malformed = true;
            return None;
        };
        if self.src.len() - s >= len && self.src[start..start + len] == self.src[s..s + len] {
            Some(s + len)
        } else {
            None
        }
    }

    fn captures(&self) -> Vec<Capture> {
        self.caps[..self.level]
            .iter()
            .map(|&(start, len)| match len {
                CapLen::Position => Capture::Position(start + 1),
                CapLen::Len(n) => Capture::Text(start, start + n),
                CapLen::Unfinished => Capture::Text(start, start),
            })
            .collect()
    }
}

fn match_class(c: u8, cl: u8) -> bool {
    let res = match cl.to_ascii_lowercase() {
        b'a' => c.is_ascii_alphabetic(),
        b'c' => c.is_ascii_control(),
        b'd' => c.is_ascii_digit(),
        b'l' => c.is_ascii_lowercase(),
        b'p' => c.is_ascii_punctuation(),
        b's' => matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c),
        b'u' => c.is_ascii_uppercase(),
        b'w' => c.is_ascii_alphanumeric(),
        b'x' => c.is_ascii_hexdigit(),
        b'z' => c == 0,
        _ => return cl == c,
    };
    if cl.is_ascii_uppercase() { !res } else { res }
}

/// Lua's `string.find(s, pattern, init)` (Lua 5.1 semantics; `init` is 1-based).
pub(crate) fn find(s: &[u8], pat: &[u8], init: usize) -> Option<Found> {
    let init = init.saturating_sub(1).min(s.len());
    let anchor = pat.first() == Some(&b'^');
    let p0 = usize::from(anchor);
    if !anchor && !pat.iter().any(|b| SPECIALS.contains(b)) {
        let pos = s[init..]
            .windows(pat.len().max(1))
            .position(|w| w == pat)
            .map(|i| i + init);
        let pos = if pat.is_empty() { Some(init) } else { pos };
        return pos.map(|start| Found {
            start: start + 1,
            end: start + pat.len(),
            captures: Vec::new(),
        });
    }
    let mut s1 = init;
    loop {
        let mut st = State::new(s, pat);
        if let Some(e) = st.do_match(s1, p0) {
            return Some(Found {
                start: s1 + 1,
                end: e,
                captures: st.captures(),
            });
        }
        if st.malformed || anchor || s1 >= s.len() {
            return None;
        }
        s1 += 1;
    }
}

/// Every match of `pat` in `s`, in the order Lua's `string.gsub` visits them.
pub(crate) fn find_all(s: &[u8], pat: &[u8]) -> Vec<Found> {
    let anchor = pat.first() == Some(&b'^');
    let p0 = usize::from(anchor);
    let mut out = Vec::new();
    let mut src = 0;
    loop {
        let mut st = State::new(s, pat);
        let e = st.do_match(src, p0);
        if let Some(e) = e {
            out.push(Found {
                start: src + 1,
                end: e,
                captures: st.captures(),
            });
        }
        if st.malformed {
            break;
        }
        match e {
            Some(e) if e > src => src = e,
            _ if src < s.len() => src += 1,
            _ => break,
        }
        if anchor {
            break;
        }
    }
    out
}

/// Lua's `vim.pesc`: escapes the magic characters of a literal string.
pub(crate) fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for ch in text.chars() {
        if "^$()%.[]*+-?".contains(ch) {
            out.push('%');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(s: &str, p: &str, init: usize) -> Option<(usize, usize)> {
        find(s.as_bytes(), p.as_bytes(), init).map(|m| (m.start, m.end))
    }

    fn positions(s: &str, p: &str) -> Vec<usize> {
        find(s.as_bytes(), p.as_bytes(), 1)
            .map(|m| {
                m.captures
                    .iter()
                    .filter_map(|c| match c {
                        Capture::Position(p) => Some(*p),
                        Capture::Text(..) => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn plain_and_classes() {
        assert_eq!(f("hello world", "o w", 1), Some((5, 7)));
        assert_eq!(f("abc123", "%d+", 1), Some((4, 6)));
        assert_eq!(f("abc123", "%a+", 2), Some((2, 3)));
        assert_eq!(f("  x", "^%s*", 1), Some((1, 2)));
        assert_eq!(f("ab", "^b", 1), None);
        assert_eq!(f("a-b", "[%-]", 1), Some((2, 2)));
        assert_eq!(f("a]b", "[]]", 1), Some((2, 2)));
        assert_eq!(f("xyz", "[^x]", 1), Some((2, 2)));
        assert_eq!(f("abc", "c$", 1), Some((3, 3)));
        assert_eq!(f("abc", "", 2), Some((2, 1)));
    }

    #[test]
    fn balance_frontier_and_backrefs() {
        assert_eq!(f("f(a(b)c) d", "%b()", 1), Some((2, 8)));
        assert_eq!(f("x \"a\" \"b\"", "%b\"\"", 1), Some((3, 5)));
        assert_eq!(f("foo.bar(x)", "%f[%w_%.][%w_%.]+%b()", 1), Some((1, 10)));
        assert_eq!(f("ab cd", "%f[%w]%w+", 2), Some((4, 5)));
        let tag = "<(%w-)%f[^<%w][^<>]->.-</%1%s->";
        assert_eq!(f("x <a href=1>t</a> y", tag, 1), Some((3, 17)));
        assert_eq!(f("<a>x</b>", tag, 1), None);
    }

    #[test]
    fn minimal_and_optional() {
        assert_eq!(f("_a_b_", "_.-_", 1), Some((1, 3)));
        assert_eq!(f("ab", "a?b", 1), Some((1, 2)));
        assert_eq!(f("b", "a?b", 1), Some((1, 1)));
    }

    #[test]
    fn position_captures() {
        assert_eq!(positions("( a )", "^.%s*().-()%s*.$"), vec![3, 4]);
        assert_eq!(positions("(ab)", "^.().*().$"), vec![2, 4]);
        assert_eq!(positions("f(x, y)", "^.-%(().*()%)$"), vec![3, 7]);
        assert_eq!(positions("_x_", "_()()[^_]-()_+%f[^_]()"), vec![2, 2, 3, 4]);
    }

    #[test]
    fn find_all_like_gsub() {
        let all: Vec<_> = find_all(b"a,b,,c", b"(),()")
            .into_iter()
            .map(|m| m.captures)
            .collect();
        assert_eq!(all.len(), 3);
        assert_eq!(all[0], vec![Capture::Position(2), Capture::Position(3)]);
    }

    #[test]
    fn escape_magic() {
        assert_eq!(escape("_"), "_");
        assert_eq!(escape("."), "%.");
        assert_eq!(escape("%"), "%%");
    }
}
