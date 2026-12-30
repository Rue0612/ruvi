//! Vim-compatible buffer search engine (`T2.4`).
//!
//! Provides regex compilation with Vim `\c`/`\C` inline case overrides,
//! `ignorecase`/`smartcase`, multi-line `^`/`$` anchoring, wrapscan navigation,
//! `*`/`#` word-under-cursor matching, `incsearch` origin tracking, search
//! history, and highlight projection onto [`ruvi_core::editor::WindowRenderSnapshot`].

use std::collections::BTreeMap;

use regex::{Regex, RegexBuilder};
use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{BufferRow, CharIdx, VisualRow};
use ruvi_core::editor::BufferId;
use ruvi_core::file_lines::text_end_byte;
use thiserror::Error;

use crate::actions::ModalError;
pub use crate::search_cache::SearchCacheStats;
use crate::search_cache::{
    SearchCache, SharedSearchHighlights, find_next_in_matches, project_matches_with_starts,
};

/// Default maximum number of stored search history patterns.
pub const MAX_SEARCH_HISTORY: usize = 500;

/// Search traversal direction (`/` vs `?`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SearchDirection {
    /// Search forward (`/` / `n` after `/`).
    Forward,
    /// Search backward (`?` / `n` after `?`).
    Backward,
}

impl SearchDirection {
    /// Returns the opposite search direction.
    #[must_use]
    pub const fn reversed(self) -> Self {
        match self {
            Self::Forward => Self::Backward,
            Self::Backward => Self::Forward,
        }
    }
}

/// Search behavior options mirroring Vim's search settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchOptions {
    /// Ignore case in search patterns (`true`).
    pub ignorecase: bool,
    /// Override `ignorecase` when the pattern contains an uppercase character (`true`).
    pub smartcase: bool,
    /// Wrap search around EOF/BOF (`true`).
    pub wrapscan: bool,
    /// Highlight all matches after searching (`true`).
    pub hlsearch: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            ignorecase: true,
            smartcase: true,
            wrapscan: true,
            hlsearch: true,
        }
    }
}

/// Single buffer search match in byte, char, and line coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    /// Inclusive start byte offset in the buffer.
    pub start_byte: usize,
    /// Exclusive end byte offset in the buffer.
    pub end_byte: usize,
    /// Inclusive start character index in the buffer.
    pub start_char: CharIdx,
    /// 0-based logical buffer row where the match begins.
    pub row: BufferRow,
    /// Inclusive UTF-8 byte offset within `row`.
    pub line_byte_start: usize,
    /// Exclusive UTF-8 byte offset within `row` (clamped to line content end).
    pub line_byte_end: usize,
}

/// Resolved navigation jump returned by [`find_next`] or [`SearchEngine`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchJump {
    /// Target match details.
    pub match_info: SearchMatch,
    /// `true` if the search wrapped past EOF or BOF.
    pub wrapped: bool,
    /// 0-based index of the selected match among all buffer matches.
    pub match_index: usize,
    /// Total number of matches in the buffer.
    pub total_matches: usize,
}

/// Errors produced during search compilation or navigation.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum SearchError {
    /// Invalid regular expression syntax.
    #[error("invalid regex pattern: {0}")]
    InvalidRegex(String),
    /// Pattern did not match anywhere in the buffer (`E486`).
    #[error("E486: Pattern not found: {0}")]
    PatternNotFound(String),
    /// Backward search hit top of buffer without wrapping (`E384`).
    #[error("E384: search hit TOP without match")]
    HitTop,
    /// Forward search hit bottom of buffer without wrapping (`E385`).
    #[error("E385: search hit BOTTOM without match")]
    HitBottom,
}

impl From<SearchError> for ModalError {
    fn from(err: SearchError) -> Self {
        match err {
            SearchError::InvalidRegex(msg) => Self::InvalidRegex(msg),
            SearchError::PatternNotFound(pat) => Self::PatternNotFound(pat),
            SearchError::HitTop => Self::HitTop,
            SearchError::HitBottom => Self::HitBottom,
        }
    }
}

/// Word extracted at or after the cursor for `*` / `#` searches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WordMatch {
    /// Extracted Vim keyword text.
    pub word: String,
    /// Absolute buffer byte offset where the keyword starts.
    pub start_byte: usize,
}

/// Strips inline Vim `\c` / `\C` case flags from `pattern` while respecting `\\`.
///
/// Returns `(stripped_pattern, case_insensitive_override)`. When multiple
/// `\c` / `\C` markers are present, the last one takes precedence.
#[must_use]
pub fn strip_case_flags(pattern: &str) -> (String, Option<bool>) {
    let mut effective = String::with_capacity(pattern.len());
    let mut override_ci: Option<bool> = None;
    let mut chars = pattern.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.peek().copied() {
                Some('c') => {
                    chars.next();
                    override_ci = Some(true);
                }
                Some('C') => {
                    chars.next();
                    override_ci = Some(false);
                }
                Some(next) => {
                    chars.next();
                    effective.push('\\');
                    effective.push(next);
                }
                None => {
                    effective.push('\\');
                }
            }
        } else {
            effective.push(ch);
        }
    }

    (effective, override_ci)
}

/// Returns `true` if `pattern` contains any unescaped uppercase character.
///
/// Escaped regex tokens such as `\W`, `\D`, `\S`, `\B`, `\A`, and `\Z` are
/// ignored so they do not defeat `smartcase`.
#[must_use]
pub fn has_uppercase_char(pattern: &str) -> bool {
    let mut escaped = false;
    for ch in pattern.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch.is_uppercase() {
            return true;
        }
    }
    false
}

/// Compiles a search regex obeying `\c`/`\C`, `ignorecase`, `smartcase`, and multi-line `^`/`$`.
pub fn compile_search_regex(
    pattern: &str,
    opts: SearchOptions,
    force_ignorecase_only: bool,
) -> Result<Regex, ModalError> {
    let (effective, inline_override) = strip_case_flags(pattern);
    if effective.is_empty() {
        return Err(ModalError::InvalidRegex("empty search pattern".to_owned()));
    }

    let ci = match inline_override {
        Some(forced) => forced,
        None => {
            opts.ignorecase
                && (force_ignorecase_only || !(opts.smartcase && has_uppercase_char(&effective)))
        }
    };

    RegexBuilder::new(&effective)
        .multi_line(true)
        .case_insensitive(ci)
        .build()
        .map_err(|err| ModalError::InvalidRegex(err.to_string()))
}

pub(crate) fn line_content_byte_len(buf: &Buffer, row: usize) -> usize {
    let rope = buf.rope();
    if row >= rope.len_lines() {
        return 0;
    }
    let slice = rope.line(row);
    let mut len = slice.len_bytes();
    if len > 0 && slice.byte(len - 1) == b'\n' {
        len -= 1;
        if len > 0 && slice.byte(len - 1) == b'\r' {
            len -= 1;
        }
    }
    len
}

/// Position used to decide whether a forward match lies after the cursor.
///
/// Like Vim's `searchit()` (`matchpos.col - (ptr[matchpos.col] == NUL)`), a match that
/// starts at the end of a non-empty line counts as starting on the line's last character,
/// where the Normal-mode cursor sits after jumping to it. Without this, `/$` followed by
/// `n` keeps finding the same end-of-line match.
pub(crate) fn forward_effective_start(buf: &Buffer, m: &SearchMatch) -> usize {
    let row = m.row.0;
    let content_len = line_content_byte_len(buf, row);
    let row_start = buf.rope().line_to_byte(row);
    if content_len > 0 && m.start_byte == row_start + content_len {
        let rope = buf.rope();
        rope.char_to_byte(rope.byte_to_char(m.start_byte) - 1)
    } else {
        m.start_byte
    }
}

/// Finds all non-overlapping matches of `regex` in `buf` (zero-width match safe).
#[must_use]
pub fn find_all_matches(buf: &Buffer, regex: &Regex) -> Vec<SearchMatch> {
    let rope = buf.rope();
    let text = rope.to_string();
    let text_end = text_end_byte(rope).0;
    let mut out = Vec::new();

    // No line starts after the last line break.
    let in_lines = |m: &regex::Match<'_>| m.start() <= text_end;
    for m in regex.find_iter(&text).take_while(in_lines) {
        let start_byte = m.start();
        let end_byte = m.end();
        let start_char = CharIdx(rope.byte_to_char(start_byte));
        let row_idx = rope.byte_to_line(start_byte);
        let row_start_byte = rope.line_to_byte(row_idx);
        let row_content_end_abs = row_start_byte + line_content_byte_len(buf, row_idx);

        let line_byte_start = start_byte
            .saturating_sub(row_start_byte)
            .min(row_content_end_abs.saturating_sub(row_start_byte));
        let line_byte_end = end_byte
            .min(row_content_end_abs)
            .saturating_sub(row_start_byte)
            .max(line_byte_start);

        out.push(SearchMatch {
            start_byte,
            end_byte,
            start_char,
            row: BufferRow(row_idx),
            line_byte_start,
            line_byte_end,
        });
    }

    out
}

/// Finds the `count`-th match relative to `from_byte` in `dir`, strictly skipping `from_byte`.
pub fn find_next(
    buf: &Buffer,
    regex: &Regex,
    from_byte: usize,
    dir: SearchDirection,
    count: usize,
    wrapscan: bool,
) -> Result<SearchJump, SearchError> {
    find_next_with_mode(
        buf,
        regex,
        regex.as_str(),
        from_byte,
        dir,
        count,
        wrapscan,
        false,
    )
}

/// Finds the `count`-th match relative to `from_byte` in `dir`, optionally matching
/// inclusively at `from_byte` (for live `incsearch` preview).
#[expect(clippy::too_many_arguments, reason = "explicit search options")]
pub fn find_next_with_mode(
    buf: &Buffer,
    regex: &Regex,
    display_pattern: &str,
    from_byte: usize,
    dir: SearchDirection,
    count: usize,
    wrapscan: bool,
    inclusive: bool,
) -> Result<SearchJump, SearchError> {
    let matches = find_all_matches(buf, regex);
    find_next_in_matches(
        buf,
        &matches,
        display_pattern,
        from_byte,
        dir,
        count,
        wrapscan,
        inclusive,
    )
}

/// Returns `true` if `ch` is a Vim keyword character (`[[:alnum:]_]`).
#[must_use]
pub fn is_vim_keyword(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// Extracts the Vim keyword at or to the right of `cursor` on the current line,
/// along with its absolute start byte offset in `buf`.
#[must_use]
pub fn word_match_under_cursor(buf: &Buffer, cursor: CharIdx) -> Option<WordMatch> {
    let rope = buf.rope();
    if rope.len_chars() == 0 {
        return None;
    }

    let clamped_char = cursor.0.min(rope.len_chars().saturating_sub(1));
    let row = rope.byte_to_line(rope.char_to_byte(clamped_char));
    let line_start_char = rope.line_to_char(row);
    let line_start_byte = rope.line_to_byte(row);
    let content_bytes = line_content_byte_len(buf, row);
    if content_bytes == 0 {
        return None;
    }

    let line_slice = rope.byte_slice(line_start_byte..line_start_byte + content_bytes);
    let line_text = line_slice.to_string();
    let local_char_idx = clamped_char.saturating_sub(line_start_char);

    let char_offsets: Vec<(usize, char)> = line_text.char_indices().collect();
    if char_offsets.is_empty() {
        return None;
    }

    let mut pos = local_char_idx.min(char_offsets.len() - 1);
    if !is_vim_keyword(char_offsets[pos].1) {
        let mut found = None;
        for (idx, (_, ch)) in char_offsets.iter().enumerate().skip(pos) {
            if is_vim_keyword(*ch) {
                found = Some(idx);
                break;
            }
        }
        pos = found?;
    }

    let mut start_idx = pos;
    while start_idx > 0 && is_vim_keyword(char_offsets[start_idx - 1].1) {
        start_idx -= 1;
    }

    let mut end_idx = pos + 1;
    while end_idx < char_offsets.len() && is_vim_keyword(char_offsets[end_idx].1) {
        end_idx += 1;
    }

    let start_local_byte = char_offsets[start_idx].0;
    let end_local_byte = if end_idx < char_offsets.len() {
        char_offsets[end_idx].0
    } else {
        line_text.len()
    };

    Some(WordMatch {
        word: line_text[start_local_byte..end_local_byte].to_owned(),
        start_byte: line_start_byte + start_local_byte,
    })
}

/// Extracts the Vim keyword at or to the right of `cursor` on the current line (`*` / `#`).
#[must_use]
pub fn word_under_cursor(buf: &Buffer, cursor: CharIdx) -> Option<String> {
    word_match_under_cursor(buf, cursor).map(|wm| wm.word)
}

/// Formats a literal keyword into a whole-word regex pattern (`\b...\b`).
#[must_use]
pub fn whole_word_pattern(word: &str) -> String {
    format!(r"\b{}\b", regex::escape(word))
}

/// Type alias for projected per-row search highlight byte spans and focused match.
pub type ProjectedSearchHighlights = (
    BTreeMap<BufferRow, Vec<(usize, usize)>>,
    Option<(BufferRow, usize, usize)>,
);

/// Projects `matches` (and optional `current_match`) into row-local UTF-8 byte ranges
/// compatible with [`ruvi_core::editor::WindowRenderSnapshot`].
#[must_use]
pub fn project_matches_to_highlights(
    buf: &Buffer,
    matches: &[SearchMatch],
    current_match: Option<SearchMatch>,
) -> ProjectedSearchHighlights {
    let (per_row, _) = project_matches_with_starts(buf, matches);
    let cur = current_match.map(|m| (m.row, m.line_byte_start, m.line_byte_end));
    (per_row, cur)
}

/// Stateful search engine managing options, pattern history, `incsearch` origin, and `hlsearch`.
#[derive(Clone, Debug)]
pub struct SearchEngine {
    options: SearchOptions,
    last_pattern: Option<String>,
    last_dir: SearchDirection,
    last_force_ignorecase_only: bool,
    highlight_active: bool,
    history: Vec<String>,
    incsearch_origin: Option<(CharIdx, VisualRow)>,
    cache: SearchCache,
}

impl Default for SearchEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl SearchEngine {
    /// Creates a new [`SearchEngine`] with default Vim-compatible [`SearchOptions`].
    #[must_use]
    pub fn new() -> Self {
        Self::with_options(SearchOptions::default())
    }

    /// Creates a new [`SearchEngine`] with explicit [`SearchOptions`].
    #[must_use]
    pub const fn with_options(options: SearchOptions) -> Self {
        Self {
            options,
            last_pattern: None,
            last_dir: SearchDirection::Forward,
            last_force_ignorecase_only: false,
            highlight_active: false,
            history: Vec::new(),
            incsearch_origin: None,
            cache: SearchCache::new(),
        }
    }

    /// Returns cache hit/miss instrumentation counters.
    #[must_use]
    pub const fn cache_stats(&self) -> SearchCacheStats {
        self.cache.stats()
    }

    /// Returns the active [`SearchOptions`].
    #[must_use]
    pub const fn options(&self) -> SearchOptions {
        self.options
    }

    /// Returns a mutable reference to the active [`SearchOptions`].
    pub const fn options_mut(&mut self) -> &mut SearchOptions {
        &mut self.options
    }

    /// Replaces the active [`SearchOptions`].
    pub fn set_options(&mut self, options: SearchOptions) {
        self.options = options;
        if !self.options.hlsearch {
            self.highlight_active = false;
            self.cache.clear_highlights();
        }
    }

    /// Returns the most recently executed search pattern, if any.
    #[must_use]
    pub fn last_pattern(&self) -> Option<&str> {
        self.last_pattern.as_deref()
    }

    /// Sets the most recent search pattern without executing a search (e.g. from `:s`).
    pub fn set_last_pattern(&mut self, pattern: impl Into<String>, dir: SearchDirection) {
        self.last_pattern = Some(pattern.into());
        self.last_dir = dir;
        self.last_force_ignorecase_only = false;
    }

    /// Returns the direction of the most recent search.
    #[must_use]
    pub const fn last_dir(&self) -> SearchDirection {
        self.last_dir
    }

    /// Returns `true` when `hlsearch` is enabled and highlights are currently visible.
    #[must_use]
    pub const fn highlight_active(&self) -> bool {
        self.highlight_active && self.options.hlsearch
    }

    /// Explicitly sets whether search highlights are currently active.
    pub const fn set_highlight_active(&mut self, active: bool) {
        self.highlight_active = active && self.options.hlsearch;
    }

    /// Clears active search highlighting (`<Esc>` / `:noh`).
    pub fn clear_highlight(&mut self) {
        self.highlight_active = false;
        self.cache.clear_highlights();
    }

    /// Returns the recorded search history (oldest to newest).
    #[must_use]
    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// Replaces the search history (e.g. when restoring from `state.bin`).
    pub fn set_history(&mut self, history: Vec<String>) {
        self.history = history;
        if self.history.len() > MAX_SEARCH_HISTORY {
            let drain = self.history.len() - MAX_SEARCH_HISTORY;
            self.history.drain(..drain);
        }
    }

    /// Pushes `pattern` onto search history, skipping empty strings and consecutive duplicates.
    pub fn push_history(&mut self, pattern: impl Into<String>) {
        let pat = pattern.into();
        if pat.is_empty() {
            return;
        }
        if self.history.last().is_some_and(|last| last == &pat) {
            return;
        }
        self.history.push(pat);
        if self.history.len() > MAX_SEARCH_HISTORY {
            let drain = self.history.len() - MAX_SEARCH_HISTORY;
            self.history.drain(..drain);
        }
    }

    /// Returns the saved `(cursor, top_visual_row)` origin for live `incsearch`, if active.
    #[must_use]
    pub const fn incsearch_origin(&self) -> Option<(CharIdx, VisualRow)> {
        self.incsearch_origin
    }

    /// Records the `incsearch` origin before entering `/` or `?` command-line mode.
    pub const fn set_incsearch_origin(&mut self, origin: Option<(CharIdx, VisualRow)>) {
        self.incsearch_origin = origin;
    }

    /// Takes and clears the recorded `incsearch` origin.
    pub const fn take_incsearch_origin(&mut self) -> Option<(CharIdx, VisualRow)> {
        self.incsearch_origin.take()
    }

    /// Compiles and executes a committed search for `pattern` (or `last_pattern` if empty),
    /// recording history, direction, and activating `hlsearch`.
    pub fn execute_search(
        &mut self,
        buf: &Buffer,
        from_byte: usize,
        pattern: &str,
        dir: SearchDirection,
        count: usize,
    ) -> Result<SearchJump, ModalError> {
        self.execute_search_in(BufferId(0), buf, from_byte, pattern, dir, count)
    }

    /// Buffer-ID-keyed variant of [`Self::execute_search`] that populates and reuses the cache.
    pub fn execute_search_in(
        &mut self,
        buffer_id: BufferId,
        buf: &Buffer,
        from_byte: usize,
        pattern: &str,
        dir: SearchDirection,
        count: usize,
    ) -> Result<SearchJump, ModalError> {
        let effective_pattern = if pattern.is_empty() {
            self.last_pattern
                .clone()
                .ok_or_else(|| ModalError::InvalidRegex("no previous search pattern".to_owned()))?
        } else {
            pattern.to_owned()
        };

        let force_ic_only = pattern.is_empty() && self.last_force_ignorecase_only;
        let opts = self.options;
        let entry =
            self.cache
                .ensure_entry(buffer_id, buf, &effective_pattern, opts, force_ic_only)?;
        let jump = find_next_in_matches(
            buf,
            &entry.matches,
            &effective_pattern,
            from_byte,
            dir,
            count,
            opts.wrapscan,
            false,
        )
        .map_err(ModalError::from);

        self.last_pattern = Some(effective_pattern.clone());
        self.last_dir = dir;
        self.last_force_ignorecase_only = force_ic_only;
        self.push_history(effective_pattern);
        if self.options.hlsearch {
            self.highlight_active = true;
        }

        jump
    }

    /// Evaluates a live `incsearch` preview without mutating history or `last_pattern`.
    pub fn preview_incsearch(
        &mut self,
        buf: &Buffer,
        origin_byte: usize,
        pattern: &str,
        dir: SearchDirection,
    ) -> Result<SearchJump, ModalError> {
        self.preview_incsearch_in(BufferId(0), buf, origin_byte, pattern, dir)
    }

    /// Buffer-ID-keyed variant of [`Self::preview_incsearch`] that populates the search cache.
    pub fn preview_incsearch_in(
        &mut self,
        buffer_id: BufferId,
        buf: &Buffer,
        origin_byte: usize,
        pattern: &str,
        dir: SearchDirection,
    ) -> Result<SearchJump, ModalError> {
        let opts = self.options;
        let entry = self
            .cache
            .ensure_entry(buffer_id, buf, pattern, opts, false)?;
        find_next_in_matches(
            buf,
            &entry.matches,
            pattern,
            origin_byte,
            dir,
            1,
            opts.wrapscan,
            dir == SearchDirection::Forward,
        )
        .map_err(ModalError::from)
    }

    /// Repeats the last search (`n` when `reverse == false`, `N` when `reverse == true`).
    pub fn repeat_last(
        &mut self,
        buf: &Buffer,
        from_byte: usize,
        reverse: bool,
        count: usize,
    ) -> Result<SearchJump, ModalError> {
        self.repeat_last_in(BufferId(0), buf, from_byte, reverse, count)
    }

    /// Buffer-ID-keyed variant of [`Self::repeat_last`] that reuses cached matches in `O(log M)`.
    pub fn repeat_last_in(
        &mut self,
        buffer_id: BufferId,
        buf: &Buffer,
        from_byte: usize,
        reverse: bool,
        count: usize,
    ) -> Result<SearchJump, ModalError> {
        let pattern = self
            .last_pattern
            .clone()
            .ok_or_else(|| ModalError::PatternNotFound("no previous search pattern".to_owned()))?;
        let dir = if reverse {
            self.last_dir.reversed()
        } else {
            self.last_dir
        };
        let opts = self.options;
        let force_ic = self.last_force_ignorecase_only;
        let entry = self
            .cache
            .ensure_entry(buffer_id, buf, &pattern, opts, force_ic)?;
        if opts.hlsearch {
            self.highlight_active = true;
        }
        find_next_in_matches(
            buf,
            &entry.matches,
            &pattern,
            from_byte,
            dir,
            count,
            opts.wrapscan,
            false,
        )
        .map_err(ModalError::from)
    }

    /// Searches for the whole word under `cursor` (`*` when `forward == true`, `#` otherwise).
    pub fn search_word_under_cursor(
        &mut self,
        buf: &Buffer,
        cursor: CharIdx,
        forward: bool,
        count: usize,
    ) -> Result<SearchJump, ModalError> {
        self.search_word_under_cursor_in(BufferId(0), buf, cursor, forward, count)
    }

    /// Buffer-ID-keyed variant of [`Self::search_word_under_cursor`] that populates the cache.
    pub fn search_word_under_cursor_in(
        &mut self,
        buffer_id: BufferId,
        buf: &Buffer,
        cursor: CharIdx,
        forward: bool,
        count: usize,
    ) -> Result<SearchJump, ModalError> {
        let wm = word_match_under_cursor(buf, cursor)
            .ok_or_else(|| ModalError::PatternNotFound("No identifier under cursor".to_owned()))?;
        let pattern = whole_word_pattern(&wm.word);
        let dir = if forward {
            SearchDirection::Forward
        } else {
            SearchDirection::Backward
        };
        let opts = self.options;
        let entry = self
            .cache
            .ensure_entry(buffer_id, buf, &pattern, opts, true)?;
        let jump = find_next_in_matches(
            buf,
            &entry.matches,
            &pattern,
            wm.start_byte,
            dir,
            count,
            opts.wrapscan,
            false,
        )
        .map_err(ModalError::from);

        self.last_pattern = Some(pattern.clone());
        self.last_dir = dir;
        self.last_force_ignorecase_only = true;
        self.push_history(pattern);
        if self.options.hlsearch {
            self.highlight_active = true;
        }

        jump
    }

    /// Every match of the last search, and turns their highlight on.
    pub(crate) fn matches_in(
        &mut self,
        buffer_id: BufferId,
        buf: &Buffer,
    ) -> Result<&[SearchMatch], ModalError> {
        let pattern = self
            .last_pattern
            .as_deref()
            .ok_or_else(|| ModalError::PatternNotFound("no previous search pattern".to_owned()))?;
        self.highlight_active |= self.options.hlsearch;
        let force_ic = self.last_force_ignorecase_only;
        let entry = self
            .cache
            .ensure_entry(buffer_id, buf, pattern, self.options, force_ic)?;
        Ok(&entry.matches)
    }

    /// Computes highlight spans for `buf` if `highlight_active()` is `true`.
    #[must_use]
    pub fn project_highlights(
        &mut self,
        buf: &Buffer,
        current_match: Option<SearchMatch>,
    ) -> ProjectedSearchHighlights {
        let Some((hl, _, cur)) = self.project_highlights_shared_in(BufferId(0), buf, current_match)
        else {
            return (BTreeMap::new(), None);
        };
        ((*hl).clone(), cur)
    }

    /// Returns cached shared highlights for `last_pattern` if `highlight_active()` is `true`.
    pub(crate) fn project_highlights_shared_in(
        &mut self,
        buffer_id: BufferId,
        buf: &Buffer,
        current_match: Option<SearchMatch>,
    ) -> Option<SharedSearchHighlights> {
        if !self.highlight_active() {
            return None;
        }
        let pattern = self.last_pattern.clone()?;
        let (hl, starts) = self
            .cache
            .ensure_highlights(
                buffer_id,
                buf,
                &pattern,
                self.options,
                self.last_force_ignorecase_only,
            )
            .ok()?;
        let cur = current_match.map(|m| (m.row, m.line_byte_start, m.line_byte_end));
        Some((hl, starts, cur))
    }

    /// Returns cached shared highlights for an `incsearch` preview pattern without requiring
    /// `highlight_active()` to be set.
    pub(crate) fn preview_highlights_shared_in(
        &mut self,
        buffer_id: BufferId,
        buf: &Buffer,
        pattern: &str,
        current_match: Option<SearchMatch>,
    ) -> Option<SharedSearchHighlights> {
        let (hl, starts) = self
            .cache
            .ensure_highlights(buffer_id, buf, pattern, self.options, false)
            .ok()?;
        let cur = current_match.map(|m| (m.row, m.line_byte_start, m.line_byte_end));
        Some((hl, starts, cur))
    }
}
