//! Layout of the active tab and the immutable [`RenderSnapshot`] the
//! frontend draws.

use super::virtual_lines::shown_virtual_lines;
use super::*;

impl EditorState {
    /// Computes window rectangles, dividers, and the content rectangle for the active tabpage.
    #[must_use]
    pub fn compute_tab_layout(
        &self,
        term_cols: u16,
        term_rows: u16,
    ) -> (Vec<WindowRect>, Vec<Divider>, Rect) {
        let cmdline_rows: u16 = u16::from(term_rows >= 2);
        let tabline_rows: u16 = u16::from(self.tabline_shown(term_rows));
        let content_area = Rect {
            row: tabline_rows,
            col: 0,
            width: term_cols,
            height: term_rows
                .saturating_sub(tabline_rows + cmdline_rows)
                .saturating_sub(self.tab_dock_rows(self.active_tab)),
        };
        let active_tab = &self.tab_pages[&self.active_tab];
        let (rects, dividers) = active_tab
            .root
            .compute_layout_for_active(content_area, active_tab.active_window);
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
        let old_active_top = self.windows[&self.active_window].top_visual_row;

        for wr in rects {
            let Some(win) = self.windows.get_mut(&wr.window_id) else {
                continue;
            };
            let Some(buf) = self.buffers.get(&win.buffer_id) else {
                continue;
            };
            let gutter = gutter_fn(buf.len_lines(), &win.options);
            let text_cols = wr.rect.width.saturating_sub(gutter).max(1);
            let text_rows = if wr.rect.height >= 2 {
                wr.rect.height - 1
            } else {
                1
            };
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
            .map(|tid| {
                let tp = &self.tab_pages[tid];
                let dirty = tp.root.window_ids().into_iter().any(|wid| {
                    self.windows
                        .get(&wid)
                        .and_then(|w| self.buffers.get(&w.buffer_id))
                        .is_some_and(Buffer::is_dirty)
                });
                let label = tp.label.clone().unwrap_or_else(|| {
                    let shown = self.windows.get(&tp.active_window).map(|w| w.buffer_id);
                    let buffer = shown.and_then(|id| self.buffers.get(&id));
                    match buffer.and_then(|b| b.path()) {
                        Some(p) => self.tab_path_label(p),
                        None => shown
                            .and_then(|id| self.unsaved_name(id))
                            .unwrap_or("[No Name]")
                            .to_owned(),
                    }
                });
                TabSnapshot {
                    id: *tid,
                    label,
                    active: *tid == self.active_tab,
                    dirty,
                    window_count: tp.root.window_ids().len(),
                    hovered: self.hovered_tab == Some(*tid),
                }
            })
            .collect()
    }

    /// Tab label for a file: relative to the working directory when inside it,
    /// directories shortened to one letter (`c/r/s/main.rs`).
    pub(super) fn tab_path_label(&self, path: &std::path::Path) -> String {
        let shown = self
            .statusline
            .cwd
            .as_deref()
            .and_then(|cwd| path.strip_prefix(cwd).ok())
            .unwrap_or(path);
        shorten_dirs(&shown.to_string_lossy())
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

        let active_tab = &self.tab_pages[&self.active_tab];
        let (rects, dividers) = active_tab
            .root
            .compute_layout_for_active(self.last_layout_area, active_tab.active_window);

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
                                dc.left_highlights.clone(),
                                dc.left_inline.clone(),
                                dc.left_filler_before.clone(),
                                dc.left_filler_eof,
                            )
                        } else if wr.window_id == dc.right_win {
                            (
                                dc.right_highlights.clone(),
                                dc.right_inline.clone(),
                                dc.right_filler_before.clone(),
                                dc.right_filler_eof,
                            )
                        } else {
                            (BTreeMap::new(), BTreeMap::new(), BTreeMap::new(), 0)
                        }
                    } else {
                        (BTreeMap::new(), BTreeMap::new(), BTreeMap::new(), 0)
                    };

                let virtual_lines = shown_virtual_lines(w).map_or_else(BTreeMap::new, |lines| {
                    if diff_highlights.is_empty() {
                        diff_highlights.clone_from(&lines.row_kinds);
                    }
                    lines.before.clone()
                });

                let is_active_win = wr.window_id == self.active_window;
                let (search_highlights, current_search_match, search_match_count) = if is_active_win
                {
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
                let syntax_highlights = self.window_syntax_highlights(w, b, wr.rect.height);
                let fold_markers = self.window_fold_markers(w, b, wr.rect.height);
                let mark_signs = self.window_mark_signs(w, b, wr.rect.height);
                let indent_guides = self.window_indent_guides(w, b, wr.rect.height);
                let todo_comments =
                    self.window_todo_comments(w, b, wr.rect.height, &syntax_highlights);
                let diagnostics = self.window_diagnostics(w, b, wr.rect.height);
                let diagnostic_counts = if self.diagnostics.is_empty() {
                    [0; 4]
                } else {
                    crate::diagnostics::counts(&self.diagnostics.for_buffer(w.buffer_id, b))
                };

                Some(WindowRenderSnapshot {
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
                    file_name: self.shown_file_name(w.buffer_id),
                    view: self.is_view_buffer(w.buffer_id),
                    active: is_active_win,
                    diff_highlights,
                    virtual_lines,
                    diff_inline,
                    diff_filler_before,
                    diff_filler_eof,
                    search_highlights,
                    search_match_count,
                    current_search_match,
                    yank_highlights,
                    syntax_highlights,
                    fold_markers,
                    mark_signs,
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
            file_name: self.shown_file_name(win.buffer_id),
            view: self.is_view_buffer(win.buffer_id),
            cmdline,
            status_msg: status_msg.map(str::to_owned),
            status_msg_top: status_msg.map_or(0, |msg| self.message_pager.top_for(msg)),
            floats: self.floats.clone(),
            cursor_float: self
                .completion_menu
                .clone()
                .or_else(|| self.cursor_float.as_ref().map(|f| f.float.clone())),
            mode: mode.to_owned(),
            tabs,
            windows,
            dividers,
            visual_selection: self.visual_selection.clone(),
            substitute_preview: self.substitute_preview_snapshot(win, buf),
            confirm_prompt: self.confirm_prompt.clone(),
            progress: self.progress.clone(),
            dialog: self.dialog.clone(),
            statusline: self.statusline.clone(),
            showtabline: self.showtabline,
            dock_rows: self.tab_dock_rows(self.active_tab),
            tab_close: self.tab_close.clone(),
        }
    }
}
