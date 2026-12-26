//! Width-aware column layout and status labels for the `:packages` screen.

use ruvi_core::packages::manager::Kind;
use ruvi_core::packages::status::{Entry, State};
use ruvi_tui::ui::{Color, UiTheme};

/// Minimum width reserved for version text on narrow terminals.
const MIN_VERSION_W: usize = 12;
const MIN_NAME_W: usize = 8;
const MAX_NAME_W: usize = 28;
const FULL_KIND_W: usize = 7;
const FULL_STATE_W: usize = 26;
const COMPACT_KIND_W: usize = 4;
const COMPACT_STATE_W: usize = 11;
/// Name width a narrow window keeps before it shows the kind or the version:
/// names cut shorter look alike (`markdown`, `markdown_inline`).
const COMPACT_NAME_W: usize = 12;
/// Minimum name width before the compact layout drops the status column too.
const MIN_COMPACT_NAME_W: usize = 4;

pub(super) struct RowText {
    pub(super) label: &'static str,
    pub(super) version: String,
    pub(super) color: Color,
}

/// Width-aware column positions and bounds inside the `:packages` float.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ColumnLayout {
    pub(super) compact: bool,
    pub(super) name_col: usize,
    pub(super) name_w: usize,
    pub(super) kind_col: usize,
    pub(super) kind_w: usize,
    pub(super) state_col: usize,
    pub(super) state_w: usize,
    pub(super) version_col: usize,
    pub(super) version_w: usize,
}

/// The kind and version widths and the gap of a window `avail` columns wide.
/// The version goes first, then the kind (both 0), so the name stays readable.
fn compact_columns(avail: usize, max_name_w: usize) -> (usize, usize, usize) {
    let name = max_name_w.min(COMPACT_NAME_W);
    let gap = if avail >= 40 { 2 } else { 1 };
    let without_version = name + COMPACT_KIND_W + COMPACT_STATE_W + 2 * gap;
    if avail >= without_version + gap + MIN_VERSION_W {
        (COMPACT_KIND_W, MIN_VERSION_W, gap)
    } else if avail >= without_version {
        (COMPACT_KIND_W, 0, gap)
    } else {
        (0, 0, gap)
    }
}

impl ColumnLayout {
    pub(super) fn compute(inner_cols: usize, marker_w: usize, max_name_w: usize) -> Self {
        let avail = inner_cols.saturating_sub(marker_w);
        let full_name_w = max_name_w.clamp(MIN_NAME_W, MAX_NAME_W);
        let full_gap = 2;
        let full_needed = full_name_w
            + full_gap
            + FULL_KIND_W
            + full_gap
            + FULL_STATE_W
            + full_gap
            + MIN_VERSION_W;
        let (compact, name_w, kind_w, state_w, gap) = if avail >= full_needed {
            (false, full_name_w, FULL_KIND_W, FULL_STATE_W, full_gap)
        } else {
            let (kind_w, version_w, gap) = compact_columns(avail, max_name_w);
            let state_w = if avail >= COMPACT_STATE_W + gap + MIN_COMPACT_NAME_W {
                COMPACT_STATE_W
            } else {
                0
            };
            let others = [kind_w, state_w, version_w];
            let used: usize = others.iter().filter(|w| **w > 0).map(|w| w + gap).sum();
            let name_w = full_name_w.min(avail.saturating_sub(used));
            (true, name_w, kind_w, state_w, gap)
        };
        let shows_version = !compact || compact_columns(avail, max_name_w).1 > 0;
        let name_col = marker_w;
        let kind_col = name_col + name_w + gap;
        let state_col = kind_col + if kind_w > 0 { kind_w + gap } else { 0 };
        let version_col = if shows_version {
            state_col + state_w + gap
        } else {
            inner_cols
        };
        Self {
            compact,
            name_col,
            name_w,
            kind_col,
            kind_w,
            state_col,
            state_w,
            version_col,
            version_w: inner_cols.saturating_sub(version_col),
        }
    }
}

pub(in crate::features::packages) const fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Grammar => "grammar",
        Kind::Server => "server",
        Kind::Plugin => "plugin",
    }
}

pub(super) const fn compact_kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Grammar => "gram",
        Kind::Server => "srv",
        Kind::Plugin => "plug",
    }
}

const fn compact_status_label(state: &State) -> &'static str {
    match state {
        State::Installed => "installed",
        State::Outdated => "outdated",
        State::Available => "available",
        State::InPath(_) => "in PATH",
        State::Unsupported => "unsupported",
        State::Unlisted => "unlisted",
    }
}

pub(super) fn row_text(e: &Entry, failed: bool, compact: bool, theme: &UiTheme) -> RowText {
    let version = |v: &Option<String>| v.clone().unwrap_or_default();
    let label = if failed {
        "failed"
    } else if compact {
        compact_status_label(&e.state)
    } else {
        e.status_label()
    };
    let (version, color) = match &e.state {
        _ if failed => (version(&e.installed), theme.packages_failed_fg),
        State::Installed => (version(&e.installed), theme.packages_ok_fg),
        // A plugin's entry asks for a release range, not one version.
        State::Outdated if e.kind == Kind::Plugin => (
            format!(
                "{} (wants {})",
                version(&e.installed),
                version(&e.available)
            ),
            theme.packages_outdated_fg,
        ),
        State::Outdated => (
            format!("{} -> {}", version(&e.installed), version(&e.available)),
            theme.packages_outdated_fg,
        ),
        State::Available => (version(&e.available), theme.gutter_fg),
        State::InPath(path) => (path.display().to_string(), theme.packages_ok_fg),
        State::Unsupported => (String::new(), theme.gutter_fg),
        State::Unlisted => (version(&e.installed), theme.gutter_fg),
    };
    RowText {
        label,
        version,
        color,
    }
}
