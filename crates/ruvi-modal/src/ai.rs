//! `mini.ai` textobjects: `a`/`i` objects that search around and ahead.
//!
//! A port of the search in `mini.ai` (the version pinned in Rue's Neovim
//! lockfile), so `di(`, `ci"`, `daa`, `vif` and friends pick the same region
//! as Rue's Neovim. Objects are Lua patterns, matched with
//! [`crate::lua_pattern`]. The search first looks in the reference lines, then
//! in `n_lines` lines around them, and prefers the narrowest region that covers
//! the cursor (or Visual selection), else the next one to the right.
//!
//! Latin letters without an `ai` object (`w`, `W`, `s`, `p`, `B`, ...) fall back to
//! the Vim objects, just like `mini.ai`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use ruvi_core::buffer::Buffer;

pub(crate) use crate::actions::AiSearch;
use crate::lua_pattern::{self, Capture};

/// A buffer position: 1-based line and 1-based byte column. The column can
/// be one past the line's end, meaning the line break.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AiPos {
    pub line: usize,
    pub col: usize,
}

/// A found region; `to` is `None` for an empty region before `from`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AiRegion {
    pub from: AiPos,
    pub to: Option<AiPos>,
}

/// End-exclusive 1-based byte span in the joined neighborhood.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    from: usize,
    to: usize,
}

impl Span {
    /// `mini.ai`'s `new_span(from, to)` for an inclusive `to`.
    const fn new(from: usize, to_incl: usize) -> Self {
        Self {
            from,
            to: to_incl + 1,
        }
    }
}

/// Argument separator spans per bracket match (keyed by slice address and length).
type SeparatorCache = HashMap<(usize, usize), Rc<Vec<(usize, usize)>>>;

type MatchFn = Rc<dyn Fn(&[u8], usize) -> Option<(usize, usize)>>;

#[derive(Clone)]
enum Pat {
    Lua(String),
    Func(MatchFn),
}

/// A nested pattern: each level matches inside the previous one; the last
/// level is also the extraction pattern.
type Nested = Vec<Pat>;

/// Whether `id` has an `ai` object (otherwise the Vim object is used).
pub(crate) fn has_object(id: char) -> bool {
    (id != '?' && !id.is_ascii_alphabetic()) || matches!(id, 'a' | 'b' | 'f' | 'q' | 't')
}

fn lua(p: &str) -> Pat {
    Pat::Lua(p.to_owned())
}

fn spec_for(id: char) -> Option<Vec<Nested>> {
    const INNER_TRIM: &str = "^.%s*().-()%s*.$";
    const INNER: &str = "^.().*().$";
    let pair = |open: &str, extract: &str| vec![vec![lua(open), lua(extract)]];
    Some(match id {
        '(' => pair("%b()", INNER_TRIM),
        ')' => pair("%b()", INNER),
        '[' => pair("%b[]", INNER_TRIM),
        ']' => pair("%b[]", INNER),
        '{' => pair("%b{}", INNER_TRIM),
        '}' => pair("%b{}", INNER),
        '<' => pair("%b<>", INNER_TRIM),
        '>' => pair("%b<>", INNER),
        '\'' => pair("%b''", INNER),
        '"' => pair("%b\"\"", INNER),
        '`' => pair("%b``", INNER),
        'b' => ["%b()", "%b[]", "%b{}"]
            .iter()
            .map(|p| vec![lua(p), lua(INNER)])
            .collect(),
        'q' => ["%b''", "%b\"\"", "%b``"]
            .iter()
            .map(|p| vec![lua(p), lua(INNER)])
            .collect(),
        't' => pair("<(%w-)%f[^<%w][^<>]->.-</%1%s->", "^<.->().*()</.->$"),
        'f' => pair("%f[%w_%.][%w_%.]+%b()", "^.-%(().*()%)$"),
        'a' => argument_spec(),
        _ if !has_object(id) => return None,
        _ => {
            let e = lua_pattern::escape(id.encode_utf8(&mut [0; 4]));
            vec![vec![Pat::Lua(format!("{e}()()[^{e}]-(){e}+%f[^{e}]()"))]]
        }
    })
}

/// `MiniAi.gen_spec.argument()` with its defaults.
fn argument_spec() -> Vec<Nested> {
    let cache: Rc<RefCell<SeparatorCache>> = Rc::default();
    let sep: MatchFn = Rc::new(move |s: &[u8], init: usize| {
        let key = (s.as_ptr() as usize, s.len());
        let spans = cache
            .borrow_mut()
            .entry(key)
            .or_insert_with(|| Rc::new(arg_separator_spans(s)))
            .clone();
        (0..spans.len().saturating_sub(1))
            .find(|&i| init <= spans[i].0)
            .map(|i| (spans[i].0, spans[i + 1].1))
    });

    let side = |is_bracket: bool, left: bool| -> fn(&[u8]) -> Option<usize> {
        match (is_bracket, left) {
            (true, true) => |s| (lua_pattern::find(s, b"^,", 1).is_none()).then_some(2),
            (false, true) => |s| lua_pattern::find(s, b"^,", 1).map(|m| m.end + 1),
            (true, false) => |s| {
                lua_pattern::find(s, b",$", 1)
                    .is_none()
                    .then(|| s.len().wrapping_sub(1))
            },
            (false, false) => |s| lua_pattern::find(s, b",$", 1).map(|m| m.start - 1),
        }
    };
    let match_and_include =
        |left_bracket: bool, left_include: bool, right_bracket: bool, right_include: bool| {
            let find_left = side(left_bracket, true);
            let find_right = side(right_bracket, false);
            let f: MatchFn = Rc::new(move |s: &[u8], init: usize| {
                if init > 1 {
                    return None;
                }
                let left_after = find_left(s)?;
                let right_before = find_right(s)?;
                let left = if left_include { 1 } else { left_after };
                let right = if right_include { s.len() } else { right_before };
                Some((left, right))
            });
            Pat::Func(f)
        };

    let first = "^%s*()().-()%s*,()$";
    let nonfirst = "^(),%s*().-()()%s*$";
    let single = "^%s*().-()%s*$";
    let mut out = Vec::new();
    for bracket in ["%b()", "%b[]", "%b{}"] {
        let tails = [
            (match_and_include(true, false, false, true), first),
            (match_and_include(false, true, false, false), nonfirst),
            (match_and_include(false, true, true, false), nonfirst),
            (match_and_include(true, false, true, false), single),
        ];
        for (m, extract) in tails {
            out.push(vec![lua(bracket), Pat::Func(sep.clone()), m, lua(extract)]);
        }
    }
    out
}

/// `H.arg_get_separator_spans` for separator `,` and the default exclusions.
fn arg_separator_spans(s: &[u8]) -> Vec<(usize, usize)> {
    if s.len() <= 2 {
        return Vec::new();
    }
    let left = (1, 1);
    let right = (s.len(), s.len());
    let positions = |m: &lua_pattern::Found| -> Option<(usize, usize)> {
        match m.captures.as_slice() {
            [Capture::Position(l), Capture::Position(r)] => Some((*l, *r)),
            _ => None,
        }
    };
    let sep_spans: Vec<(usize, usize)> = lua_pattern::find_all(s, b"(),()")
        .iter()
        .filter_map(positions)
        .map(|(l, r)| (l, r - 1))
        .collect();
    if sep_spans.is_empty() {
        return vec![left, right];
    }
    let inner = &s[1..s.len() - 1];
    let mut forbidden = Vec::new();
    for pat in ["%b\"\"", "%b''", "%b()", "%b[]", "%b{}"] {
        let p = format!("(){pat}()");
        for m in lua_pattern::find_all(inner, p.as_bytes()) {
            if let Some((l, r)) = positions(&m) {
                forbidden.push((l + 1, r));
            }
        }
    }
    let mut res = vec![left];
    res.extend(
        sep_spans
            .into_iter()
            .filter(|x| !forbidden.iter().any(|f| f.0 <= x.0 && x.1 <= f.1)),
    );
    res.push(right);
    res
}

/// `H.string_find`: `^` patterns only match at the start, and `x.-y`
/// patterns are shrunk to the smallest match ending at the same place.
fn string_find(s: &[u8], pattern: &str, init: usize) -> Option<(usize, usize)> {
    let pat = pattern.as_bytes();
    if pat.first() == Some(&b'^') {
        if init > 1 {
            return None;
        }
        return lua_pattern::find(s, pat, 1).map(|m| (m.start, m.end));
    }
    let special = lua_pattern::find(pat, b"(.)%.%-", 1).is_some_and(
        |m| !matches!(m.captures.first(), Some(Capture::Text(a, _)) if pat[*a] == b'%'),
    );
    let first = lua_pattern::find(s, pat, init)?;
    if !special {
        return Some((first.start, first.end));
    }
    let (mut from, mut to) = (first.start, first.end);
    let mut cur = Some((from, to));
    while let Some((cf, ct)) = cur {
        if ct != to {
            break;
        }
        (from, to) = (cf, ct);
        cur = lua_pattern::find(s, pat, cf + 1).map(|m| (m.start, m.end));
    }
    Some((from, to))
}

fn iterate_matched_spans(line: &[u8], nested: &[Pat], f: &mut dyn FnMut(Span)) {
    let mut visited = std::collections::HashSet::new();
    process(line, nested, 0, 0, &mut visited, f);
}

fn process(
    level_line: &[u8],
    nested: &[Pat],
    level: usize,
    offset: usize,
    visited: &mut std::collections::HashSet<(usize, usize)>,
    f: &mut dyn FnMut(Span),
) {
    let pat = &nested[level];
    let is_same_balanced = matches!(pat, Pat::Lua(p)
        if p.len() == 4 && p.starts_with("%b") && p.as_bytes()[2] == p.as_bytes()[3]);
    let mut init = 1;
    while init <= level_line.len() {
        let found = match pat {
            Pat::Lua(p) => string_find(level_line, p, init),
            Pat::Func(func) => func(level_line, init),
        };
        let Some((from, to)) = found else { break };
        if level + 1 == nested.len() {
            let span = Span::new(from + offset, to + offset);
            if visited.insert((span.from, span.to)) {
                f(span);
            }
        } else if from <= to + 1 && to <= level_line.len() && from >= 1 {
            let sub = &level_line[from - 1..to.max(from - 1)];
            process(sub, nested, level + 1, offset + from - 1, visited, f);
        }
        init = if is_same_balanced { to } else { from } + 1;
    }
}

fn is_covering(span: Option<Span>, to_cover: Option<Span>) -> bool {
    let (Some(span), Some(c)) = (span, to_cover) else {
        return false;
    };
    if span.from == span.to {
        return false;
    }
    if c.from == c.to {
        return span.from <= c.from && c.to < span.to;
    }
    span.from <= c.from && c.to <= span.to
}

fn is_on_left(a: Span, b: Span) -> bool {
    a.from <= b.from && a.to <= b.to
}

fn is_better_covering(candidate: Span, current: Option<Span>, reference: Span) -> Option<bool> {
    let cand = is_covering(Some(candidate), Some(reference));
    let cur = is_covering(current, Some(reference));
    match (cand, cur) {
        (true, true) => {
            let current = current.expect("covering implies some");
            Some(candidate.to - candidate.from < current.to - current.from)
        }
        (true, false) => Some(true),
        (false, true) => Some(false),
        (false, false) => None,
    }
}

fn is_better_span(
    candidate: Span,
    current: Option<Span>,
    reference: Span,
    search: AiSearch,
) -> bool {
    if is_covering(Some(reference), Some(candidate)) || candidate == reference {
        return false;
    }
    match search {
        AiSearch::Cover => is_better_covering(candidate, current, reference).unwrap_or(false),
        AiSearch::CoverOrNext => {
            if let Some(res) = is_better_covering(candidate, current, reference) {
                return res;
            }
            if !is_on_left(reference, candidate) {
                return false;
            }
            current.is_none_or(|cur| {
                candidate.from.abs_diff(reference.from) < cur.from.abs_diff(reference.from)
            })
        }
        AiSearch::Next => {
            if is_covering(Some(candidate), Some(reference)) || !is_on_left(reference, candidate) {
                return false;
            }
            current.is_none_or(|cur| {
                candidate.from.abs_diff(reference.from) < cur.from.abs_diff(reference.from)
            })
        }
        AiSearch::Prev => {
            if is_covering(Some(candidate), Some(reference)) || !is_on_left(candidate, reference) {
                return false;
            }
            current.is_none_or(|cur| {
                candidate.to.abs_diff(reference.to) < cur.to.abs_diff(reference.to)
            })
        }
    }
}

struct BestMatch {
    span: Span,
    extract: String,
}

fn find_best_match(
    text: &[u8],
    spec: &[Nested],
    reference: Span,
    search: AiSearch,
) -> Option<BestMatch> {
    let mut best: Option<(Span, usize)> = None;
    for (i, nested) in spec.iter().enumerate() {
        iterate_matched_spans(text, nested, &mut |span| {
            if is_better_span(span, best.map(|b| b.0), reference, search) {
                best = Some((span, i));
            }
        });
    }
    let (span, i) = best?;
    let Some(Pat::Lua(extract)) = spec[i].last() else {
        return None;
    };
    Some(BestMatch {
        span,
        extract: extract.clone(),
    })
}

/// `H.extract_span`: the `a` or `i` part of a matched span (span-local).
fn extract_span(s: &[u8], extract: &str, inner: bool) -> Option<Span> {
    let m = lua_pattern::find(s, extract.as_bytes(), 1)?;
    if m.captures.is_empty() {
        return Some(if s.is_empty() {
            Span::new(0, 0)
        } else {
            Span::new(1, s.len())
        });
    }
    let pos: Vec<usize> = m
        .captures
        .iter()
        .map(|c| match c {
            Capture::Position(p) => Some(*p),
            Capture::Text(..) => None,
        })
        .collect::<Option<_>>()?;
    let (a, i) = match pos.as_slice() {
        [p1, p2] => (Span::new(1, s.len()), Span { from: *p1, to: *p2 }),
        [p1, p2, p3, p4] => (Span { from: *p1, to: *p4 }, Span { from: *p2, to: *p3 }),
        _ => return None,
    };
    Some(if inner { i } else { a })
}

/// The lines around the reference region, joined with `\n`.
struct Neighborhood {
    line_start: usize,
    lines: Vec<Vec<u8>>,
    text: Vec<u8>,
    n_neighbors: usize,
}

impl Neighborhood {
    fn new(buf: &Buffer, reference: AiRegion, n: usize) -> Self {
        let total = buf.len_lines().max(1);
        let to_line = reference.to.unwrap_or(reference.from).line;
        let line_start = reference.from.line.saturating_sub(n).max(1);
        let line_end = (to_line + n).min(total);
        let mut lines = Vec::new();
        for row in line_start - 1..line_end {
            let mut bytes = line_content(buf, row).into_bytes();
            bytes.push(b'\n');
            lines.push(bytes);
        }
        let text = lines.concat();
        Self {
            line_start,
            lines,
            text,
            n_neighbors: n,
        }
    }

    fn pos_to_offset(&self, pos: AiPos) -> usize {
        let mut offset = 0;
        let mut line = self.line_start;
        while line < pos.line {
            offset += self.lines.get(line - self.line_start).map_or(0, Vec::len);
            line += 1;
        }
        offset + pos.col
    }

    fn offset_to_pos(&self, offset: usize) -> AiPos {
        let mut line_num = 1;
        let mut line_offset = 0;
        while line_num <= self.lines.len() && line_offset + self.lines[line_num - 1].len() < offset
        {
            line_offset += self.lines[line_num - 1].len();
            line_num += 1;
        }
        AiPos {
            line: self.line_start + line_num - 1,
            col: offset - line_offset,
        }
    }

    fn region_to_span(&self, region: AiRegion) -> Span {
        let to = region.to.unwrap_or(region.from);
        Span {
            from: self.pos_to_offset(region.from),
            to: self.pos_to_offset(to) + usize::from(region.to.is_some()),
        }
    }

    fn span_to_region(&self, span: Span) -> AiRegion {
        AiRegion {
            from: self.offset_to_pos(span.from),
            to: (span.from < span.to).then(|| self.offset_to_pos(span.to - 1)),
        }
    }
}

/// Line `row` (0-based) without its line break.
pub(crate) fn line_content(buf: &Buffer, row: usize) -> String {
    let rope = buf.rope();
    if row >= rope.len_lines() {
        return String::new();
    }
    let mut s = rope.line(row).to_string();
    if s.ends_with('\n') {
        s.pop();
    }
    if s.ends_with('\r') {
        s.pop();
    }
    s
}

/// Options for [`find_textobject`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct AiFind {
    pub id: char,
    pub inner: bool,
    pub search: AiSearch,
    pub n_times: usize,
    pub n_lines: usize,
    pub reference: AiRegion,
}

/// `MiniAi.find_textobject`: the region of the `a`/`i` object `id`, or `None`.
pub(crate) fn find_textobject(buf: &Buffer, opts: AiFind) -> Option<AiRegion> {
    let spec = spec_for(opts.id)?;
    let regions = find_regions(
        buf,
        &spec,
        Search {
            method: opts.search,
            n_times: opts.n_times,
            n_lines: opts.n_lines,
            reference: opts.reference,
        },
        |s, extract| extract_span(s, extract, opts.inner).map(|span| vec![span]),
    )?;
    regions.first().copied()
}

/// How to search for a pattern spec around a reference region.
#[derive(Clone, Copy)]
struct Search {
    method: AiSearch,
    n_times: usize,
    n_lines: usize,
    reference: AiRegion,
}

/// The search shared by `mini.ai` and `mini.surround`: finds the best match
/// `n_times`, then `extract` turns the matched text into span-local spans.
/// The result is never inside the reference region.
fn find_regions(
    buf: &Buffer,
    spec: &[Nested],
    opts: Search,
    extract: impl Fn(&[u8], &str) -> Option<Vec<Span>>,
) -> Option<Vec<AiRegion>> {
    if opts.n_times == 0 {
        return None;
    }
    let mut neigh = Neighborhood::new(buf, opts.reference, 0);
    let mut reference_span = neigh.region_to_span(opts.reference);

    let find_next =
        |neigh: &mut Neighborhood, reference_span: &mut Span, cur: Span| -> Option<BestMatch> {
            if let Some(res) = find_best_match(&neigh.text, spec, cur, opts.method) {
                return Some(res);
            }
            if opts.n_lines == 0 || neigh.n_neighbors > 0 {
                return None;
            }
            let cur_region = neigh.span_to_region(cur);
            *neigh = Neighborhood::new(buf, opts.reference, opts.n_lines);
            *reference_span = neigh.region_to_span(opts.reference);
            let cur = neigh.region_to_span(cur_region);
            find_best_match(&neigh.text, spec, cur, opts.method)
        };

    let mut found = None;
    let mut cur = reference_span;
    for _ in 0..opts.n_times {
        let res = find_next(&mut neigh, &mut reference_span, cur)?;
        cur = res.span;
        found = Some(res);
    }
    let found = found?;

    let extract_global = |neigh: &Neighborhood, best: &BestMatch| -> Option<Vec<Span>> {
        let s = neigh.text.get(best.span.from - 1..best.span.to - 1)?;
        let offset = best.span.from - 1;
        let spans = extract(s, &best.extract)?;
        Some(
            spans
                .into_iter()
                .map(|l| Span {
                    from: l.from + offset,
                    to: l.to + offset,
                })
                .collect(),
        )
    };
    let outer = |spans: &[Span]| -> Option<Span> {
        Some(Span {
            from: spans.first()?.from,
            to: spans.last()?.to,
        })
    };

    let mut spans = extract_global(&neigh, &found)?;
    if is_covering(Some(reference_span), outer(&spans)) {
        let again = find_next(&mut neigh, &mut reference_span, found.span)?;
        spans = extract_global(&neigh, &again)?;
        if is_covering(Some(reference_span), outer(&spans)) {
            return None;
        }
    }
    Some(spans.into_iter().map(|s| neigh.span_to_region(s)).collect())
}

/// Left and right parts of a surrounding (`mini.surround`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SurroundRegions {
    pub left: AiRegion,
    pub right: AiRegion,
}

/// `mini.surround` input spec for `id` (what `sd`/`sr` search for).
fn surround_input_spec(id: char) -> Option<Vec<Nested>> {
    Some(match id {
        '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | 'b' | 'f' => spec_for(id)?,
        't' => vec![vec![
            lua("<(%w-)%f[^<%w][^<>]->.-</%1>"),
            lua("^<.->().*()</[^/]->$"),
        ]],
        'q' => ["'.-'", "\".-\"", "`.-`"]
            .iter()
            .map(|p| vec![lua(p), lua("^.().*().$")])
            .collect(),
        '?' => return None,
        _ => {
            let e = lua_pattern::escape(id.encode_utf8(&mut [0; 4]));
            vec![vec![Pat::Lua(format!("{e}().-(){e}"))]]
        }
    })
}

/// `mini.surround` output for `id` (what `sa`/`sr` insert), or `None` when
/// it needs a prompt (`f`, `t`, `?`), which Ruvi does not ask yet.
pub(crate) fn surround_output(id: char) -> Option<(String, String)> {
    let pair = |l: &str, r: &str| Some((l.to_owned(), r.to_owned()));
    match id {
        '(' => pair("( ", " )"),
        ')' | 'b' => pair("(", ")"),
        '[' => pair("[ ", " ]"),
        ']' => pair("[", "]"),
        '{' => pair("{ ", " }"),
        '}' => pair("{", "}"),
        '<' => pair("< ", " >"),
        '>' => pair("<", ">"),
        'q' => pair("\"", "\""),
        'f' | 't' | '?' => None,
        c => {
            let s = c.to_string();
            Some((s.clone(), s))
        }
    }
}

/// `H.extract_surr_spans`: left and right parts inside a matched span.
fn extract_surr_spans(s: &[u8], extract: &str) -> Option<Vec<Span>> {
    let m = lua_pattern::find(s, extract.as_bytes(), 1)?;
    let pos: Vec<usize> = m
        .captures
        .iter()
        .map(|c| match c {
            Capture::Position(p) => Some(*p),
            Capture::Text(..) => None,
        })
        .collect::<Option<_>>()?;
    match pos.as_slice() {
        [p1, p2] => Some(vec![
            Span { from: 1, to: *p1 },
            Span {
                from: *p2,
                to: s.len() + 1,
            },
        ]),
        [p1, p2, p3, p4] => Some(vec![
            Span { from: *p1, to: *p2 },
            Span { from: *p3, to: *p4 },
        ]),
        _ => None,
    }
}

/// `mini.surround`'s search (`sd`, `sr`): the surrounding `id` around the
/// cursor (`Cover`), or the next / previous one.
pub(crate) fn find_surrounding(
    buf: &Buffer,
    id: char,
    method: AiSearch,
    n_times: usize,
    n_lines: usize,
    cursor: AiPos,
) -> Option<SurroundRegions> {
    let spec = surround_input_spec(id)?;
    let regions = find_regions(
        buf,
        &spec,
        Search {
            method,
            n_times,
            n_lines,
            reference: AiRegion {
                from: cursor,
                to: None,
            },
        },
        extract_surr_spans,
    )?;
    match regions.as_slice() {
        [left, right] => Some(SurroundRegions {
            left: *left,
            right: *right,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs the object on `text` with the cursor at the `|` marker and returns
    /// the selected text.
    fn pick(text: &str, inner: bool, id: char, search: AiSearch, n: usize) -> Option<String> {
        let cursor = text.find('|').expect("cursor marker");
        let clean = text.replacen('|', "", 1);
        let buf = Buffer::from_text(&clean);
        let line = clean[..cursor].matches('\n').count() + 1;
        let col = cursor - clean[..cursor].rfind('\n').map_or(0, |i| i + 1) + 1;
        let region = find_textobject(
            &buf,
            AiFind {
                id,
                inner,
                search,
                n_times: n,
                n_lines: 50,
                reference: AiRegion {
                    from: AiPos { line, col },
                    to: None,
                },
            },
        )?;
        let neigh = Neighborhood::new(&buf, region, 0);
        let span = neigh.region_to_span(region);
        Some(String::from_utf8_lossy(&neigh.text[span.from - 1..span.to - 1]).into_owned())
    }

    fn a(text: &str, id: char) -> Option<String> {
        pick(text, false, id, AiSearch::CoverOrNext, 1)
    }

    fn i(text: &str, id: char) -> Option<String> {
        pick(text, true, id, AiSearch::CoverOrNext, 1)
    }

    #[test]
    fn brackets_cover_then_next() {
        assert_eq!(a("f(a|b) x", ')').as_deref(), Some("(ab)"));
        assert_eq!(i("f(a|b) x", ')').as_deref(), Some("ab"));
        assert_eq!(i("f( a|b ) x", '(').as_deref(), Some("ab"));
        assert_eq!(i("f( a|b ) x", ')').as_deref(), Some(" ab "));
        assert_eq!(i("|x (ab) (cd)", ')').as_deref(), Some("ab"));
        assert_eq!(i("(x (a|b))", 'b').as_deref(), Some("ab"));
        assert_eq!(
            pick("(x (a|b))", true, ')', AiSearch::CoverOrNext, 2).as_deref(),
            Some("x (ab)")
        );
    }

    #[test]
    fn quotes_pair_up_from_the_left() {
        assert_eq!(i("\"a\" |x \"b\"", '"').as_deref(), Some("b"));
        assert_eq!(a("'a|b' x", 'q').as_deref(), Some("'ab'"));
    }

    #[test]
    fn function_call_argument_tag_and_separator() {
        assert_eq!(
            a("x = foo.b|ar(1, 2)", 'f').as_deref(),
            Some("foo.bar(1, 2)")
        );
        assert_eq!(i("x = foo.b|ar(1, 2)", 'f').as_deref(), Some("1, 2"));
        assert_eq!(a("f(a, b|b, c)", 'a').as_deref(), Some(", bb"));
        assert_eq!(i("f(a, b|b, c)", 'a').as_deref(), Some("bb"));
        assert_eq!(a("f(a|a, b)", 'a').as_deref(), Some("aa,"));
        assert_eq!(i("<a href=1>t|t</a>", 't').as_deref(), Some("tt"));
        assert_eq!(a("x_a|b_c", '_').as_deref(), Some("ab_"));
        assert_eq!(i("x_a|b_c", '_').as_deref(), Some("ab"));
    }

    #[test]
    fn next_and_prev() {
        assert_eq!(
            pick("(a) (b|) (c)", true, ')', AiSearch::Next, 1).as_deref(),
            Some("c")
        );
        assert_eq!(
            pick("(a) (b|) (c)", true, ')', AiSearch::Prev, 1).as_deref(),
            Some("a")
        );
    }

    #[test]
    fn multiline_falls_back_to_the_neighborhood() {
        assert_eq!(i("fn x() {\n  |a\n}", '{').as_deref(), Some("a"));
        assert_eq!(i("fn x() {\n  |a\n}", '}').as_deref(), Some("\n  a\n"));
    }

    #[test]
    fn latin_letters_fall_back_to_vim() {
        assert!(!has_object('w'));
        assert!(!has_object('B'));
        assert!(!has_object('?'));
        assert!(has_object('_'));
        assert!(has_object('b'));
    }
}
