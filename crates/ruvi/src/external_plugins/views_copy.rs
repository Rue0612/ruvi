//! The line of a view that the user can copy ([`ViewCopy`], decision 0102).
//!
//! The plugin only says which line it is. Ruvi draws it in a style of its own,
//! and copies it when the user presses the choice for it, [`COPY`] or the line
//! itself. A plugin has no way to copy without that.
//!
//! [`ViewCopy`]: ruvi_protocols::plugin::ViewCopy

use ruvi_core::visible_text::is_invisible;
use ruvi_modal::{KeyCode, KeyPress};
use ruvi_protocols::plugin::View;

use super::super::views_draw::{Shown, content_rows, row_index, shown_scroll};
use super::{OpenView, PluginViews, Rect, can_stop};
use crate::plugin::{HostRequest, PluginContext};

/// Most characters of the text to copy.
const MAX_COPY_CHARS: usize = 4096;
/// The key that copies.
const COPY_KEY: char = 'y';
/// The same key, as the view's legend names it.
const COPY: (&str, &str) = ("y", "copy");
/// Said instead of copying what the user can't see.
const OUT_OF_SIGHT: &str = "Nothing copied: scroll to the text first";

/// The text the user can copy from `view`: its whole line, without the spaces
/// around it.
pub(super) fn text(view: &View) -> Option<String> {
    let line = view.lines.get(view.copy?.text)?;
    let whole: String = line.iter().map(|span| span.text.as_str()).collect();
    Some(whole.trim().to_owned())
}

/// Whether line `line` of `view` is its text to copy.
pub(in crate::external_plugins) fn is_text(view: &View, line: usize) -> bool {
    view.copy.is_some_and(|copy| copy.text == line)
}

/// Whether `key` copies the text of a view that has one.
pub(super) fn is_copy_key(key: KeyPress) -> bool {
    let key = key.normalized();
    key.code == KeyCode::Char(COPY_KEY) && !key.modifiers.ctrl && !key.modifiers.alt
}

/// The key that the legend of `view` shows for copying.
pub(in crate::external_plugins) fn copy_legend(
    view: &View,
) -> Option<(&'static str, &'static str)> {
    view.copy.map(|_| COPY)
}

/// Checks the text to copy of `view`. It may be pasted in a shell, so it has no
/// line break, and nothing the screen wouldn't show.
pub(super) fn check(view: &View) -> Result<(), String> {
    let Some(copy) = view.copy else {
        return Ok(());
    };
    let text = text(view).ok_or("`copy.text` is not a line of the view")?;
    if text.is_empty() {
        return Err("the line to copy is empty".to_owned());
    }
    if text.chars().count() > MAX_COPY_CHARS {
        return Err(format!(
            "the line to copy may have at most {MAX_COPY_CHARS} characters"
        ));
    }
    if text.chars().any(is_invisible) {
        return Err("the line to copy has a control or invisible character".to_owned());
    }
    if copy.choice.is_some_and(|line| !can_stop(view, line)) {
        return Err("`copy.choice` is not a line of the list to choose from".to_owned());
    }
    Ok(())
}

impl OpenView {
    /// Whether some of the text to copy is on the screen, in a window at
    /// `rect`. Not all of it: a long one may never fit.
    fn shows_text(&mut self, rect: Rect) -> bool {
        let Some(copy) = self.view.copy else {
            return false;
        };
        let inner_cols = usize::from(rect.width.saturating_sub(2));
        let rows = content_rows(&self.view, rect);
        let index = row_index(self.wrapped.get_mut(), &self.view, inner_cols);
        let shown = Shown {
            view: &self.view,
            field: self.field.as_ref(),
            cursor: self.cursor,
            copied: self.copied,
            scroll: self.scroll,
        };
        let first = shown_scroll(shown, index, self.scroll, rows);
        let (start, height) = index.span(copy.text);
        start < first + rows && start + height > first
    }
}

impl PluginViews {
    /// Copies the text of the topmost view, on a screen of size `term`, and
    /// shows it as selected. Nothing the user can't see is copied.
    pub(super) fn copy_top(&mut self, term: (u16, u16)) {
        let rect = self
            .views
            .last()
            .and_then(|v| self.rect_of(&v.view, term.0, term.1));
        let Some(open) = self.views.last_mut() else {
            return;
        };
        open.copied = rect.is_some_and(|rect| open.shows_text(rect));
        self.to_copy = if open.copied {
            text(&open.view).map(HostRequest::Copy)
        } else {
            Some(HostRequest::Message(OUT_OF_SIGHT.to_owned()))
        };
    }

    /// Copies when the cursor of the topmost view is on the choice for it.
    pub(super) fn copy_if_chosen(&mut self, term: (u16, u16)) {
        let chosen = |v: &OpenView| v.view.copy.and_then(|c| c.choice) == Some(v.cursor);
        if self.views.last().is_some_and(chosen) {
            self.copy_top(term);
        }
    }

    /// Copies when `key` asks for it. Returns whether the key is used up: the
    /// plugin still gets the key of its choice.
    pub(super) fn copy_key(&mut self, key: KeyPress, term: (u16, u16)) -> bool {
        let Some(open) = self.views.last_mut() else {
            return false;
        };
        open.copied = false;
        if open.view.copy.is_some() && is_copy_key(key) {
            self.copy_top(term);
            return true;
        }
        if key.code == KeyCode::Enter && key.modifiers.is_empty() {
            self.copy_if_chosen(term);
        }
        false
    }

    /// Hands what the user asked to copy to the app.
    pub(super) fn request_copy(&mut self, cx: &mut PluginContext<'_>) {
        if let Some(request) = self.to_copy.take() {
            cx.request(request);
        }
    }
}

#[cfg(test)]
#[path = "views_copy_tests.rs"]
mod tests;
