//! Layout of the active tab and the immutable [`RenderSnapshot`] the
//! frontend draws.

use std::sync::OnceLock;

use super::breakpoints::window_breakpoints;
use super::virtual_lines::shown_virtual_lines;
use super::*;

fn empty_diff_highlights() -> Arc<BTreeMap<BufferRow, DiffRowKind>> {
    static EMPTY: OnceLock<Arc<BTreeMap<BufferRow, DiffRowKind>>> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(Arc::default))
}

fn empty_diff_filler_before() -> Arc<BTreeMap<BufferRow, u16>> {
    static EMPTY: OnceLock<Arc<BTreeMap<BufferRow, u16>>> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(Arc::default))
}

/// Immutable per-window snapshot inside [`RenderSnapshot`] for multi-pane rendering.
#[derive(Clone, Debug)]
pub struct WindowRenderSnapshot {
    /// Window identifier.
    pub window_id: WindowId,
    /// Displayed buffer identifier.
    pub buffer_id: BufferId,
    /// Outer terminal-cell rectangle allocated to this window (including statusline row).
    pub rect: Rect,
    /// The row of its statusline when that is under a list's panel rather
    /// than in `rect`.
    pub statusline_below: Option<u16>,
    /// `O(1)` shared snapshot of the buffer's [`ropey::Rope`].
    pub rope: ropey::Rope,
    /// Buffer version at snapshot time.
    pub version: BufferVersion,
    /// Soft-wrapped display map matching this window's viewport and options.
    pub display_map: Arc<DisplayMap>,
    /// Topmost visible visual row.
    pub top_visual_row: VisualRow,
    /// Leftmost visible display column.
    pub left_col: DisplayCol,
    /// Cursor position as `(buffer_row, buffer_char_idx, visual_point)`.
    pub cursor: (BufferRow, CharIdx, VisualPoint),
    /// Window-local display options.
    pub options: WindowOptions,
    /// Whether the displayed buffer has unsaved changes.
    pub dirty: bool,
    /// Whether the displayed buffer is read-only.
    pub readonly: bool,
    /// Whether the displayed buffer was truncated on load.
    pub truncated: bool,
    /// Whether the displayed buffer triggered the large-file/long-line safety guard.
    pub large_file_guard: bool,
    /// Whether the displayed buffer triggered the binary-file safety guard.
    pub binary_guard: bool,
    /// Whether the displayed buffer was decoded lossily from non-UTF-8 bytes.
    pub encoding_lossy: bool,
    /// Display path/name of the buffer, if bound to a file.
    pub file_name: Option<String>,
    /// Whether the buffer stands for a view ruvi draws (only its name shows).
    pub view: bool,
    /// The panel of a quickfix or location-list window, drawn in place of
    /// its text.
    pub list: Option<Arc<crate::list_panel::ListPanel>>,
    /// Whether this window is the currently focused window.
    pub active: bool,
    /// Per-row diff classification when paired in diff mode or with virtual lines.
    pub diff_highlights: Arc<BTreeMap<BufferRow, DiffRowKind>>,
    /// Virtual lines drawn before each visible buffer row.
    pub virtual_lines: BTreeMap<BufferRow, Vec<VirtualLine>>,
    /// The headings and titles of a list of texts.
    pub list_rows: BTreeMap<BufferRow, ListRow>,
    /// Per-row inline changed byte ranges `(start, end)` for visible modified rows in diff mode.
    pub diff_inline: BTreeMap<BufferRow, Vec<(usize, usize)>>,
    /// Number of virtual filler rows inserted immediately before each buffer row.
    pub diff_filler_before: Arc<BTreeMap<BufferRow, u16>>,
    /// Number of virtual filler rows appended after the last buffer row.
    pub diff_filler_eof: u16,
    /// Search match byte ranges `(start, end)` per visible buffer row.
    pub search_highlights: BTreeMap<BufferRow, Vec<(usize, usize)>>,
    /// Global `(current, total)` search match count for the statusline.
    pub search_match_count: Option<(usize, usize)>,
    /// Just-yanked text byte ranges `(start, end)` per buffer row (flash).
    pub yank_highlights: BTreeMap<BufferRow, Vec<(usize, usize)>>,
    /// Uses of what is under the cursor: byte ranges `(start, end)` per visible row.
    pub word_uses: BTreeMap<BufferRow, Vec<(usize, usize)>>,
    /// Focused search match `(row, start_byte, end_byte)` for `CurSearch` highlight.
    pub current_search_match: Option<(BufferRow, usize, usize)>,
    /// Tree-sitter highlight spans for the visible rows.
    pub syntax_highlights: BTreeMap<BufferRow, crate::highlight::RowHighlights>,
    /// Visible rows where a fold starts: `true` when that fold is closed.
    pub fold_markers: BTreeMap<BufferRow, bool>,
    /// Visible rows holding a mark (`a`-`z`, `A`-`Z`) when `mark_signs` is on.
    pub mark_signs: BTreeMap<BufferRow, char>,
    /// Visible rows with a breakpoint (`:help debug`).
    pub breakpoints: BTreeMap<BufferRow, crate::breakpoints::BreakpointKind>,
    /// Where the debugged program stopped, and the values next to the code.
    pub stop: WindowStop,
    /// Visible rows that differ from the Git index (`git_signs`).
    pub git_signs: BTreeMap<BufferRow, crate::git_signs::GitCell>,
    /// Lines of the buffer added, changed and removed since the index.
    pub git_counts: crate::git_signs::GitCounts,
    /// Who last changed the cursor's row, to show after its text.
    pub line_blame: Option<(BufferRow, String)>,
    /// Indent guide cells per visible row (`indent_guides`), drawn over the
    /// line from display column 0.
    pub indent_guides: BTreeMap<BufferRow, crate::indent_guides::GuideRow>,
    /// Todo comment highlights per visible row (`todo_comments`).
    pub todo_comments: BTreeMap<BufferRow, crate::todo_comments::TodoRow>,
    /// Language server diagnostics per visible row (signs, undercurls, virtual text).
    pub diagnostics: BTreeMap<BufferRow, crate::diagnostics::DiagnosticRow>,
    /// Diagnostics of the whole buffer by severity (`Error`, `Warn`, `Info`, `Hint`).
    pub diagnostic_counts: [usize; 4],
    /// File type of the displayed buffer (`rust`, `markdown`, ...), if known.
    pub filetype: Option<String>,
    /// Line ending the displayed buffer is saved with.
    pub line_ending: crate::buffer::LineEnding,
}

impl EditorState {
    /// The screen between the tabline and the command line, without what is
    /// kept free for a docked box.
    pub(super) fn screen_content(&self, term_cols: u16, term_rows: u16) -> Rect {
        let cmdline_rows: u16 = u16::from(term_rows >= 2);
        let tabline_rows: u16 = u16::from(self.tabline_shown(term_rows));
        Rect {
            row: tabline_rows,
            col: 0,
            width: term_cols,
            height: term_rows
                .saturating_sub(tabline_rows + cmdline_rows)
                .saturating_sub(self.tab_dock_rows(self.active_tab)),
        }
    }

    /// Computes window rectangles, dividers, and the content rectangle for the active tabpage.
    #[must_use]
    pub fn compute_tab_layout(
        &self,
        term_cols: u16,
        term_rows: u16,
    ) -> (Vec<WindowRect>, Vec<Divider>, Rect) {
        let content = self.screen_content(term_cols, term_rows);
        let content_area = if self.debug_panel_open() {
            self.debug_areas(content).0
        } else {
            self.split_side_panel(content).0
        };
        let active_tab = &self.tab_pages[&self.active_tab];
        let (rects, dividers) = self.windows_layout(&active_tab.root, content_area);
        (rects, dividers, content_area)
    }

    /// Synchronizes viewports, [`DisplayMap`]s, cursor visibility, and `scrollbind` for all
    /// visible windows in the active tabpage.
    pub fn sync_visible_viewports(
        &mut self,
        term_cols: u16,
        term_rows: u16,
        gutter_fn: impl Fn(usize, &WindowOptions) -> u16,
    ) {
        let (rects, _, content_area) = self.compute_tab_layout(term_cols, term_rows);
        self.last_layout_area = content_area;
        self.last_debug_areas = self
            .debug_areas(self.screen_content(term_cols, term_rows))
            .1;
        let old_active_top = self.windows[&self.active_window].top_visual_row;
        let below = self.window_above_panels(&self.tab_pages[&self.active_tab].root);

        for wr in rects {
            let Some(win) = self.windows.get_mut(&wr.window_id) else {
                continue;
            };
            let Some(buf) = self.buffers.get(&win.buffer_id) else {
                continue;
            };
            let gutter = gutter_fn(buf.len_lines(), &win.options);
            let text_cols = wr.rect.width.saturating_sub(gutter).max(1);
            win.statusline_below = below == Some(wr.window_id);
            let text_rows = win.text_rows(wr.rect.height);
            win.viewport = (text_cols, text_rows);
            rebuild_window_display_map(win, buf);
            ensure_cursor_visible_in_window(win, buf);
        }

        self.sync_scrollbind_from_active(old_active_top);
        self.refresh_diff_cache();
    }

    /// Returns immutable tabpage summaries in display order for tabline rendering and hit-testing.
    #[must_use]
    pub fn tab_snapshots(&self) -> Vec<TabSnapshot> {
        self.tab_order
            .iter()
            .zip(self.tab_labels())
            .map(|(tid, label)| {
                let tp = &self.tab_pages[tid];
                let dirty = tp.root.window_ids().into_iter().any(|wid| {
                    self.windows
                        .get(&wid)
                        .and_then(|w| self.buffers.get(&w.buffer_id))
                        .is_some_and(Buffer::is_dirty)
                });
                let preview = tp.root.window_ids().len() == 1
                    && self
                        .windows
                        .get(&tp.active_window)
                        .is_some_and(|w| self.is_preview(w.buffer_id));
                let hovered = self.hovered_tab == Some(*tid);
                TabSnapshot {
                    id: *tid,
                    label,
                    active: *tid == self.active_tab,
                    dirty,
                    window_count: tp.root.window_ids().len(),
                    hovered,
                    preview,
                    preview_word: if preview {
                        self.preview_word_shown(hovered)
                    } else {
                        ""
                    },
                }
            })
            .collect()
    }

    /// Produces an immutable [`RenderSnapshot`] of the active window, buffer, tabs, and splits.
    #[must_use]
    #[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
    pub fn render_snapshot(
        &self,
        mode: &str,
        cmdline: Option<CmdlineSnapshot>,
        status_msg: Option<&str>,
    ) -> RenderSnapshot {
        let win = &self.windows[&self.active_window];
        let buf = &self.buffers[&win.buffer_id];
        let (buf_row, byte_col) = cursor_row_byte_col_for(win.cursor, buf);
        let vis_pt = win
            .display_map
            .buffer_to_visual(buf_row, byte_col, buf.rope());

        let tabs = self.tab_snapshots();

        let root = &self.tab_pages[&self.active_tab].root;
        let (rects, dividers) = self.windows_layout(root, self.last_layout_area);

        let diff_cache = self.active_diff_cache();
        let diff_ref = diff_cache.as_deref();

        let windows = rects
            .into_iter()
            .filter_map(|wr| {
                let w = self.windows.get(&wr.window_id)?;
                let b = self.buffers.get(&w.buffer_id)?;
                let (w_row, w_col) = cursor_row_byte_col_for(w.cursor, b);
                let w_vis = w.display_map.buffer_to_visual(w_row, w_col, b.rope());
                let (mut diff_highlights, diff_inline, diff_filler_before, diff_filler_eof) =
                    if let Some(dc) = diff_ref {
                        if wr.window_id == dc.left_win {
                            (
                                Arc::clone(&dc.left_highlights),
                                self.window_diff_inline(dc, true, w, wr.rect.height),
                                Arc::clone(&dc.left_filler_before),
                                dc.left_filler_eof,
                            )
                        } else if wr.window_id == dc.right_win {
                            (
                                Arc::clone(&dc.right_highlights),
                                self.window_diff_inline(dc, false, w, wr.rect.height),
                                Arc::clone(&dc.right_filler_before),
                                dc.right_filler_eof,
                            )
                        } else {
                            (
                                empty_diff_highlights(),
                                BTreeMap::new(),
                                empty_diff_filler_before(),
                                0,
                            )
                        }
                    } else {
                        (
                            empty_diff_highlights(),
                            BTreeMap::new(),
                            empty_diff_filler_before(),
                            0,
                        )
                    };

                let mut virtual_lines =
                    shown_virtual_lines(w).map_or_else(BTreeMap::new, |lines| {
                        if diff_highlights.is_empty() && !lines.row_kinds.is_empty() {
                            diff_highlights = Arc::new(lines.row_kinds.clone());
                        }
                        lines.before.clone()
                    });
                // A message stays next to the line above it.
                if !w.diagnostic_lines.is_empty() {
                    let vis = visible_buffer_rows(w, wr.rect.height);
                    for (row, messages) in w
                        .diagnostic_lines
                        .range(BufferRow(vis.start)..BufferRow(vis.end))
                    {
                        let at: &mut Vec<_> = virtual_lines.entry(*row).or_default();
                        at.splice(0..0, messages.iter().cloned());
                    }
                }

                let is_active_win = wr.window_id == self.active_window;
                let searched = is_active_win && w.buffer_id == self.search_buffer;
                let (search_highlights, current_search_match, search_match_count) = if searched {
                    (
                        self.window_search_highlights(w, wr.rect.height),
                        self.current_search_match,
                        self.window_search_match_count(w_row, w_col),
                    )
                } else {
                    (BTreeMap::new(), None, None)
                };

                let yank_highlights = self
                    .yank_flash
                    .as_ref()
                    .filter(|f| f.buffer_id == w.buffer_id)
                    .map(|f| f.rows.clone())
                    .unwrap_or_default();
                let (syntax_highlights, todo_context) =
                    self.window_syntax_highlights(w, b, wr.rect.height);
                let fold_markers = self.window_fold_markers(w, b, wr.rect.height);
                let mark_signs = self.window_mark_signs(w, b, wr.rect.height);
                let breakpoints = window_breakpoints(w, b, wr.rect.height);
                let stop = self.window_stop(w, b, wr.rect.height);
                let git_signs = self.window_git_signs(w, wr.rect.height);
                let git_counts = self.git_counts(w);
                let line_blame = is_active_win.then(|| self.line_blame(w)).flatten();
                let indent_guides = self.window_indent_guides(w, b, wr.rect.height);
                let todo_comments = self.window_todo_comments(
                    w,
                    b,
                    wr.rect.height,
                    &syntax_highlights,
                    &todo_context,
                );
                let diagnostics = self.window_diagnostics(w, b, wr.rect.height);
                let diagnostic_counts = if self.diagnostics.is_empty() {
                    [0; 4]
                } else {
                    self.diagnostics.counts_for_buffer(w.buffer_id, b)
                };

                Some(WindowRenderSnapshot {
                    statusline_below: w.statusline_below.then(|| self.statusline_row()),
                    window_id: wr.window_id,
                    buffer_id: w.buffer_id,
                    rect: wr.rect,
                    rope: b.rope().clone(),
                    version: b.version(),
                    display_map: Arc::clone(&w.display_map),
                    top_visual_row: w.top_visual_row,
                    left_col: w.left_col,
                    cursor: (w_row, w.cursor, w_vis),
                    options: w.options.clone(),
                    dirty: b.is_dirty(),
                    readonly: b.readonly(),
                    truncated: b.truncated(),
                    large_file_guard: b.large_file_guard(),
                    binary_guard: b.binary_guard(),
                    encoding_lossy: b.encoding_lossy(),
                    file_name: self.shown_file_name(w.buffer_id),
                    view: self.is_view_buffer(w.buffer_id),
                    list: self.list_panel(w, wr.rect.height).map(Arc::new),
                    active: is_active_win,
                    diff_highlights,
                    virtual_lines,
                    list_rows: shown_virtual_lines(w)
                        .map_or_else(BTreeMap::new, |lines| lines.list_rows.clone()),
                    diff_inline,
                    diff_filler_before,
                    diff_filler_eof,
                    search_highlights,
                    search_match_count,
                    current_search_match,
                    yank_highlights,
                    word_uses: self.window_word_uses(w, b, wr.rect.height),
                    syntax_highlights,
                    fold_markers,
                    mark_signs,
                    breakpoints,
                    stop,
                    git_signs,
                    git_counts,
                    line_blame,
                    indent_guides,
                    todo_comments,
                    diagnostics,
                    diagnostic_counts,
                    filetype: self.buffer_filetype(w.buffer_id, b),
                    line_ending: b.line_ending(),
                })
            })
            .collect();

        RenderSnapshot {
            rope: buf.rope().clone(),
            buffer_id: win.buffer_id,
            window_id: win.id,
            version: buf.version(),
            display_map: Arc::clone(&win.display_map),
            top_visual_row: win.top_visual_row,
            left_col: win.left_col,
            cursor: (buf_row, win.cursor, vis_pt),
            options: win.options.clone(),
            dirty: buf.is_dirty(),
            readonly: buf.readonly(),
            truncated: buf.truncated(),
            large_file_guard: buf.large_file_guard(),
            binary_guard: buf.binary_guard(),
            encoding_lossy: buf.encoding_lossy(),
            file_name: self.shown_file_name(win.buffer_id),
            view: self.is_view_buffer(win.buffer_id),
            cmdline,
            status_msg: status_msg.map(str::to_owned),
            status_msg_severity: crate::message_pager::MessageSeverity::Info,
            status_msg_unread: 0,
            status_msg_top: status_msg.map_or(0, |msg| self.message_pager.top_for(msg)),
            floats: self.floats.clone(),
            cursor_float: self
                .completion_menu
                .clone()
                .or_else(|| self.cursor_float.as_ref().map(|f| f.float.clone())),
            signature: self.signature.clone(),
            mode: mode.to_owned(),
            tabs,
            windows,
            dividers,
            visual_selection: self.visual_selection.clone(),
            substitute_preview: self.substitute_preview_snapshot(win, buf),
            confirm_prompt: self.confirm_prompt.clone(),
            replace_question: self.replace_question.clone(),
            progress: self.progress.clone(),
            dialog: self.dialog.clone(),
            statusline: self.statusline.clone(),
            showtabline: self.showtabline,
            dock_rows: self.tab_dock_rows(self.active_tab),
            side_panel: self.side_panel_shown(),
            debug: self
                .shown_debug_view()
                .map(|view| (view.clone(), self.last_debug_areas)),
            tab_close: self.tab_close.clone(),
            macro_recording: None,
            pending_cmd: None,
        }
    }
}
