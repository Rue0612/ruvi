//! Per-buffer syntax trees kept in sync with buffer edits, for the editor.
//!
//! [`SyntaxMap::sync`] runs once per frame: it attaches a grammar to newly
//! visible buffers (by file path), feeds pending edits to their trees, and
//! parses within a time budget. Large files finish over several frames.

use std::cell::OnceCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ropey::Rope;

use crate::buffer::{Buffer, SyntaxEdits};
use crate::coords::BufferRow;
use crate::editor::BufferId;
use crate::highlight::{HighlightGroup, RowHighlights};
use crate::treesitter::{FoldRange, GrammarRegistry, Syntax, SyntaxError};

struct Entry {
    /// Path the grammar was detected from (re-detected when it changes).
    path: Option<PathBuf>,
    /// `None` when no grammar applies to this buffer.
    syntax: Option<Syntax>,
    /// Capture index → highlight group for this grammar's query.
    groups: Vec<Option<HighlightGroup>>,
    /// Fold ranges of the current tree, computed on first use: querying
    /// `folds.scm` over a whole big file costs milliseconds, too much to
    /// repeat after every keystroke when nothing asks for the folds.
    folds: OnceCell<Vec<FoldRange>>,
    /// `folds` lags behind the tree.
    folds_dirty: bool,
}

/// Syntax state for every buffer, driven by a [`GrammarRegistry`].
#[derive(Default)]
pub struct SyntaxMap {
    registry: Option<Arc<GrammarRegistry>>,
    entries: BTreeMap<BufferId, Entry>,
    /// Edits drained from buffers by the last [`SyntaxMap::sync`] calls.
    drained: Vec<(BufferId, SyntaxEdits)>,
}

impl std::fmt::Debug for SyntaxMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyntaxMap")
            .field("buffers", &self.entries.len())
            .finish_non_exhaustive()
    }
}

impl SyntaxMap {
    /// Uses `registry` to find grammars; all buffers are re-detected.
    pub fn set_registry(&mut self, registry: Arc<GrammarRegistry>) {
        self.registry = Some(registry);
        self.entries.clear();
    }

    /// Updates the syntax trees of `visible` buffers, spending at most `budget` parsing.
    ///
    /// Buffers that no longer exist are forgotten. Returns `true` when some
    /// parse is still unfinished and `sync` should run again soon.
    pub fn sync(
        &mut self,
        buffers: &mut BTreeMap<BufferId, Buffer>,
        visible: &[BufferId],
        budget: Duration,
    ) -> bool {
        self.entries.retain(|id, _| buffers.contains_key(id));
        let Some(registry) = self.registry.clone() else {
            return false;
        };
        let start = Instant::now();
        let mut pending = false;
        for &id in visible {
            let Some(buf) = buffers.get_mut(&id) else {
                continue;
            };
            let path = buf.path().cloned();
            let stale = self.entries.get(&id).is_none_or(|e| e.path != path);
            if stale {
                // A fresh tree parses the whole text; earlier edits are irrelevant.
                record(&mut self.drained, id, buf.take_syntax_edits());
                self.entries.insert(id, new_entry(&registry, path));
            }
            let Some(entry) = self.entries.get_mut(&id) else {
                continue;
            };
            let edits = buf.take_syntax_edits();
            let Some(syntax) = entry.syntax.as_mut() else {
                record(&mut self.drained, id, edits);
                continue;
            };
            match &edits {
                SyntaxEdits::Incremental(edits) => syntax.edit(edits),
                SyntaxEdits::Reset => syntax.invalidate(),
            }
            record(&mut self.drained, id, edits);
            let needs_parse = syntax.tree().is_none() || syntax.is_paused() || stale_tree(syntax);
            if needs_parse {
                entry.folds_dirty = true;
                let left = budget.saturating_sub(start.elapsed());
                if matches!(syntax.parse(buf.rope(), left), Err(SyntaxError::Timeout)) {
                    pending = true;
                }
            }
            // Fold ranges are dropped once per finished parse and recomputed
            // when next asked for.
            if entry.folds_dirty && !syntax.is_paused() {
                entry.folds = OnceCell::new();
                entry.folds_dirty = false;
            }
        }
        pending
    }

    /// Takes the buffer edits that [`SyntaxMap::sync`] consumed since the last
    /// call, in order, so other row-based state (closed folds) can follow them.
    pub fn take_drained_edits(&mut self) -> Vec<(BufferId, SyntaxEdits)> {
        std::mem::take(&mut self.drained)
    }

    /// Highlight spans for `rows` of buffer `id`, keyed by row.
    #[must_use]
    pub fn row_highlights(
        &self,
        id: BufferId,
        rope: &Rope,
        rows: std::ops::Range<usize>,
    ) -> BTreeMap<BufferRow, RowHighlights> {
        let mut out: BTreeMap<BufferRow, RowHighlights> = BTreeMap::new();
        let Some(entry) = self.entries.get(&id) else {
            return out;
        };
        let Some(syntax) = entry.syntax.as_ref() else {
            return out;
        };
        let lines = rope.len_lines();
        let first = rows.start.min(lines);
        let last = rows.end.min(lines);
        if first >= last {
            return out;
        }
        let start_byte = rope.line_to_byte(first);
        let end_byte = rope.line_to_byte(last);
        let spans = syntax.highlights(rope, start_byte..end_byte, Duration::from_millis(4));
        for span in spans {
            let Some(group) = entry.groups.get(span.capture as usize).copied().flatten() else {
                continue;
            };
            // Split multi-line spans (block comments, strings) per row.
            let mut row = rope.byte_to_line(span.start_byte);
            let mut from = span.start_byte;
            while from < span.end_byte && row < last {
                let row_start = rope.line_to_byte(row);
                let row_end = rope.line_to_byte(row + 1).min(span.end_byte);
                if row_end > from {
                    out.entry(BufferRow(row)).or_default().push((
                        from - row_start,
                        row_end - row_start,
                        group,
                    ));
                }
                from = row_end;
                row += 1;
            }
        }
        out
    }

    /// Foldable row ranges of buffer `id` (empty without a grammar or
    /// `folds.scm`). `rope` is the buffer's text; computed once per parse.
    #[must_use]
    pub fn fold_ranges(&self, id: BufferId, rope: &Rope) -> &[FoldRange] {
        let Some(entry) = self.entries.get(&id) else {
            return &[];
        };
        entry.folds.get_or_init(|| {
            entry
                .syntax
                .as_ref()
                .map_or_else(Vec::new, |s| s.fold_ranges(rope))
        })
    }

    /// The [`SyntaxMap::fold_ranges`] of buffer `id` that start on a row in
    /// `rows`, without querying the whole file when they are not cached yet.
    #[must_use]
    pub fn fold_ranges_starting_in(
        &self,
        id: BufferId,
        rope: &Rope,
        rows: std::ops::Range<usize>,
    ) -> Vec<FoldRange> {
        let Some(entry) = self.entries.get(&id) else {
            return Vec::new();
        };
        if let Some(folds) = entry.folds.get() {
            return folds
                .iter()
                .filter(|f| rows.contains(&f.start_row))
                .copied()
                .collect();
        }
        entry
            .syntax
            .as_ref()
            .map_or_else(Vec::new, |s| s.fold_ranges_starting_in(rope, rows))
    }

    /// indent-blankline's scope around `(row, byte_col)` in buffer `id`: the
    /// innermost named node over `(row, 0)..(row, byte_col)` or an ancestor
    /// whose type makes a scope in this language. Returns its start row,
    /// end row and exclusive end byte column.
    #[must_use]
    pub fn indent_scope(
        &self,
        id: BufferId,
        row: usize,
        byte_col: usize,
    ) -> Option<(usize, usize, usize)> {
        let syntax = self.entries.get(&id)?.syntax.as_ref()?;
        let lang = syntax.config().name();
        let types = crate::indent_guides::scope_node_types(lang)?;
        let tree = syntax.tree()?;
        let mut node = tree.root_node().named_descendant_for_point_range(
            tree_sitter::Point::new(row, 0),
            tree_sitter::Point::new(row, byte_col),
        );
        while let Some(n) = node {
            if n.end_byte() <= n.start_byte() {
                break;
            }
            let kind = n.kind();
            if types.contains(&kind) && !crate::indent_guides::excluded_scope_node(lang, kind) {
                let end = n.end_position();
                return Some((n.start_position().row, end.row, end.column));
            }
            node = n.parent();
        }
        None
    }

    /// Grammar name attached to buffer `id`, if any.
    #[must_use]
    pub fn language(&self, id: BufferId) -> Option<&str> {
        self.entries
            .get(&id)?
            .syntax
            .as_ref()
            .map(|s| s.config().name())
    }
}

/// A tree exists but is older than the text only while paused; otherwise
/// edits were applied and the incremental parse must run.
fn stale_tree(syntax: &Syntax) -> bool {
    syntax.has_pending_edits()
}

fn record(drained: &mut Vec<(BufferId, SyntaxEdits)>, id: BufferId, edits: SyntaxEdits) {
    if !matches!(&edits, SyntaxEdits::Incremental(e) if e.is_empty()) {
        drained.push((id, edits));
    }
}

fn new_entry(registry: &GrammarRegistry, path: Option<PathBuf>) -> Entry {
    let syntax = path
        .as_deref()
        .and_then(|p| registry.detect(p))
        .and_then(|name| match registry.load(&name) {
            Ok(config) => Some(config),
            Err(err) => {
                tracing::warn!("syntax highlighting off: {err}");
                None
            }
        })
        .and_then(|config| Syntax::new(config).ok());
    let groups = syntax.as_ref().map_or_else(Vec::new, |s| {
        s.config()
            .highlights()
            .capture_names()
            .iter()
            .map(|name| HighlightGroup::from_capture(name))
            .collect()
    });
    Entry {
        path,
        syntax,
        groups,
        folds: OnceCell::new(),
        folds_dirty: true,
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    use crate::buffer::Buffer;
    use crate::coords::{BufferRow, ByteIdx};
    use crate::editor::{BufferId, EditorState};
    use crate::highlight::HighlightGroup;
    use crate::treesitter::{GrammarRegistry, install_package, read_manifest};
    use crate::tx::{ChangeSet, Edit, Transaction, TxOrigin};

    const BUDGET: Duration = Duration::from_secs(5);

    fn registry() -> (tempfile::TempDir, Arc<GrammarRegistry>) {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/grammars/json");
        let tmp = tempfile::tempdir().unwrap();
        install_package(
            tmp.path(),
            &fixture,
            None,
            &read_manifest(&fixture).unwrap(),
        )
        .unwrap();
        let registry = Arc::new(GrammarRegistry::new(Some(tmp.path().to_path_buf())));
        (tmp, registry)
    }

    fn editor_with(text: &str, path: &str) -> (EditorState, BufferId) {
        let mut editor = EditorState::new();
        let id = editor.open_text(text, Some(PathBuf::from(path)));
        editor.switch_buffer(id);
        (editor, id)
    }

    fn groups_on_row(editor: &EditorState, row: usize) -> Vec<(String, HighlightGroup)> {
        let snap = editor.render_snapshot("NORMAL", None, None);
        let win = &snap.windows[0];
        let line = win.rope.line(row).to_string();
        win.syntax_highlights
            .get(&BufferRow(row))
            .into_iter()
            .flatten()
            .map(|&(s, e, g)| (line[s..e].to_owned(), g))
            .collect()
    }

    #[test]
    fn highlights_visible_buffer_and_follows_edits() {
        let (_tmp, registry) = registry();
        let (mut editor, id) = editor_with("{\"a\": 1}\n[true]\n", "/x/data.json");
        // Without a registry nothing is highlighted.
        assert!(!editor.sync_syntax(BUDGET));
        assert_eq!(groups_on_row(&editor, 0), [] as [_; 0]);

        editor.set_grammar_registry(registry);
        assert!(!editor.sync_syntax(BUDGET));
        assert_eq!(editor.buffer_language(id), Some("json"));
        let row0 = groups_on_row(&editor, 0);
        assert!(
            row0.contains(&("1".into(), HighlightGroup::Number)),
            "{row0:?}"
        );
        assert!(
            row0.contains(&("\"a\"".into(), HighlightGroup::StringSpecial)),
            "{row0:?}"
        );
        let row1 = groups_on_row(&editor, 1);
        assert!(
            row1.contains(&("true".into(), HighlightGroup::ConstantBuiltin)),
            "{row1:?}"
        );

        // Insert a number on row 1; the incremental reparse picks it up.
        let rope = editor.buffer(id).unwrap().rope().clone();
        let at = rope.line_to_byte(1) + 1;
        let tx = Transaction::new(
            ChangeSet::single(Edit::new(ByteIdx(at), ByteIdx(at), "42, "), &rope).unwrap(),
            None,
            None,
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx).unwrap();
        editor.sync_syntax(BUDGET);
        let row1 = groups_on_row(&editor, 1);
        assert!(
            row1.contains(&("42".into(), HighlightGroup::Number)),
            "{row1:?}"
        );
    }

    #[test]
    fn exposes_fold_ranges_of_visible_buffers() {
        let (_tmp, registry) = registry();
        let (mut editor, id) = editor_with("{\n  \"a\": [\n    1\n  ]\n}\n", "/x/a.json");
        assert_eq!(editor.fold_ranges(id), [] as [_; 0]);
        editor.set_grammar_registry(registry);
        editor.sync_syntax(BUDGET);
        let rows: Vec<(usize, usize)> = editor
            .fold_ranges(id)
            .iter()
            .map(|f| (f.start_row, f.end_row))
            .collect();
        assert_eq!(rows, [(0, 4), (1, 3)]);
    }

    fn edit_bytes(editor: &mut EditorState, id: BufferId, start: usize, end: usize, text: &str) {
        let rope = editor.buffer(id).unwrap().rope().clone();
        let tx = Transaction::new(
            ChangeSet::single(Edit::new(ByteIdx(start), ByteIdx(end), text), &rope).unwrap(),
            None,
            None,
            None,
            TxOrigin::User,
        );
        editor.commit_active(tx).unwrap();
    }

    #[test]
    fn zc_zo_za_zm_zr_follow_fold_ranges() {
        let (_tmp, registry) = registry();
        let text = "[\n  1\n]\n{\n  \"a\": [\n    2\n  ]\n}\n";
        let (mut editor, _id) = editor_with(text, "/x/a.json");
        editor.set_grammar_registry(registry);
        editor.sync_syntax(BUDGET);
        let row5 = editor.active_buffer().rope().line_to_char(5);
        editor.set_cursor(crate::coords::CharIdx(row5));

        assert!(editor.fold_close(1));
        assert_eq!(editor.closed_folds(), [(4, 6)]);
        assert_eq!(editor.closed_fold_at(5), Some((4, 6)));
        let dm = editor.active_window().display_map().clone();
        assert_eq!(
            dm.closed_fold_at(BufferRow(6)),
            Some((BufferRow(4), BufferRow(6)))
        );
        let text = &dm.folds()[0].text;
        assert_eq!(
            (text.head.as_str(), text.summary.as_str()),
            ("  \"a\": ", "[...]")
        );

        // A second `zc` closes the enclosing fold; `zo` opens one level.
        assert!(editor.fold_close(1));
        assert_eq!(editor.closed_fold_at(5), Some((3, 7)));
        assert!(editor.fold_open(1));
        assert_eq!(editor.closed_folds(), [(4, 6)]);
        assert!(editor.fold_toggle(1));
        assert_eq!(editor.closed_folds(), []);
        assert!(editor.fold_toggle(1));
        assert_eq!(editor.closed_folds(), [(4, 6)]);

        editor.fold_close_all();
        assert_eq!(editor.closed_folds(), [(0, 2), (3, 7), (4, 6)]);
        editor.fold_open_all();
        assert_eq!(editor.closed_folds(), []);

        // No fold on the last line.
        let last = editor.active_buffer().rope().line_to_char(8);
        editor.set_cursor(crate::coords::CharIdx(last));
        assert!(!editor.fold_close(1));
        assert!(!editor.fold_toggle(1));
    }

    #[test]
    fn fold_markers_and_clicks_toggle_folds() {
        let (_tmp, registry) = registry();
        let text = "[\n  1\n]\n{\n  \"a\": [\n    2\n  ]\n}\n";
        let (mut editor, _id) = editor_with(text, "/x/a.json");
        let mut opts = editor.active_window().options.clone();
        opts.foldcolumn = true;
        editor.set_window_options(opts);
        editor.set_grammar_registry(registry);
        editor.sync_syntax(BUDGET);
        let markers = |editor: &EditorState| -> Vec<(usize, bool)> {
            let snap = editor.render_snapshot("NORMAL", None, None);
            snap.windows[0]
                .fold_markers
                .iter()
                .map(|(r, &c)| (r.0, c))
                .collect()
        };
        assert_eq!(markers(&editor), [(0, false), (3, false), (4, false)]);

        // Clicking an open fold's marker closes it; inner markers hide.
        assert!(editor.toggle_fold_starting_at(3));
        assert_eq!(editor.closed_folds(), [(3, 7)]);
        assert_eq!(markers(&editor), [(0, false), (3, true)]);
        // Clicking it again opens it.
        assert!(editor.toggle_fold_starting_at(3));
        assert_eq!(editor.closed_folds(), []);
        // No fold starts on row 1.
        assert!(!editor.toggle_fold_starting_at(1));
    }

    #[test]
    fn closed_folds_follow_edits() {
        let (_tmp, registry) = registry();
        let text = "[\n  1\n]\n{\n  \"a\": [\n    2\n  ]\n}\n";
        let (mut editor, id) = editor_with(text, "/x/a.json");
        editor.set_grammar_registry(registry);
        editor.sync_syntax(BUDGET);
        editor.fold_close_all();

        // A line inserted above every fold moves them all down.
        edit_bytes(&mut editor, id, 0, 0, "0\n");
        editor.sync_syntax(BUDGET);
        assert_eq!(editor.closed_folds(), [(1, 3), (4, 8), (5, 7)]);

        // Deleting the first fold's lines drops it and moves the rest up.
        let rope = editor.buffer(id).unwrap().rope().clone();
        edit_bytes(
            &mut editor,
            id,
            rope.line_to_byte(1),
            rope.line_to_byte(4),
            "",
        );
        editor.sync_syntax(BUDGET);
        assert_eq!(editor.closed_folds(), [(1, 5), (2, 4)]);
        let dm = editor.active_window().display_map().clone();
        assert_eq!(
            dm.closed_fold_at(BufferRow(3)),
            Some((BufferRow(1), BufferRow(5)))
        );

        // Reloading the text from disk forgets closed folds.
        editor
            .buffer_mut(id)
            .unwrap()
            .replace_from_disk(Buffer::from_text("{\n}\n"));
        editor.sync_syntax(BUDGET);
        assert_eq!(editor.closed_folds(), []);
    }

    #[test]
    fn reload_reparses_from_scratch() {
        let (_tmp, registry) = registry();
        let (mut editor, id) = editor_with("[\"a\",\n2]\n", "/x/a.json");
        editor.set_grammar_registry(registry);
        editor.sync_syntax(BUDGET);
        assert!(groups_on_row(&editor, 1).contains(&("2".into(), HighlightGroup::Number)));

        // A reload replaces the text wholesale; the tree is rebuilt from scratch.
        editor
            .buffer_mut(id)
            .unwrap()
            .replace_from_disk(Buffer::from_text("[null]\n"));
        editor.sync_syntax(BUDGET);
        let row0 = groups_on_row(&editor, 0);
        assert!(
            row0.contains(&("null".into(), HighlightGroup::ConstantBuiltin)),
            "{row0:?}"
        );
    }

    #[test]
    fn unknown_or_disabled_languages_stay_plain() {
        let (tmp, _registry) = registry();
        let (mut editor, id) = editor_with("{\"a\": 1}\n", "/x/notes.txt");
        let disabled = GrammarRegistry::new(Some(tmp.path().to_path_buf())).with_disabled(["json"]);
        editor.set_grammar_registry(Arc::new(GrammarRegistry::new(Some(
            tmp.path().to_path_buf(),
        ))));
        editor.sync_syntax(BUDGET);
        assert_eq!(editor.buffer_language(id), None);
        assert_eq!(groups_on_row(&editor, 0), [] as [_; 0]);

        let (mut editor, id) = editor_with("{\"a\": 1}\n", "/x/a.json");
        editor.set_grammar_registry(Arc::new(disabled));
        editor.sync_syntax(BUDGET);
        assert_eq!(editor.buffer_language(id), None);
    }

    #[test]
    fn large_files_parse_across_several_syncs() {
        let (_tmp, registry) = registry();
        let items: Vec<String> = (0..60_000).map(|i| format!("{{\"k\": {i}}}")).collect();
        let text = format!("[\n{}\n]\n", items.join(",\n"));
        let (mut editor, _id) = editor_with(&text, "/x/big.json");
        editor.set_grammar_registry(registry);
        let mut syncs = 0;
        while editor.sync_syntax(Duration::from_millis(1)) {
            syncs += 1;
            assert!(syncs < 100_000);
        }
        assert!(syncs > 0, "a 1 ms budget should not parse this in one go");
        assert!(!editor.syntax_pending());
        assert!(groups_on_row(&editor, 1).contains(&("0".into(), HighlightGroup::Number)));
    }
}
