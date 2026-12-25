//! Typed `:set` option enums and mutation operations.

/// Boolean option names supported by `:set`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoolOption {
    /// Soft line wrapping (`wrap`).
    Wrap,
    /// Absolute line numbers (`number` / `nu`).
    Number,
    /// Relative line numbers (`relativenumber` / `rnu`).
    Relativenumber,
    /// Case-insensitive search (`ignorecase` / `ic`).
    IgnoreCase,
    /// Case-sensitive search when pattern has uppercase (`smartcase` / `scs`).
    SmartCase,
    /// Highlight all search matches (`hlsearch` / `hls`).
    HlSearch,
    /// Wrap search around EOF/BOF (`wrapscan` / `ws`).
    WrapScan,
    /// Visible whitespace characters (`list`).
    List,
    /// Highlight cursor line (`cursorline` / `cul`).
    CursorLine,
    /// Synchronized scrolling (`scrollbind` / `scb`).
    ScrollBind,
    /// Expand inserted tabs to spaces (`expandtab` / `et`).
    ExpandTab,
    /// Interactive dirty-buffer confirmation prompt (`confirm` / `cf`).
    Confirm,
    /// Automatic reload of externally modified clean buffers (`autoread` / `ar`).
    AutoRead,
}

/// Numeric option names supported by `:set`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NumberOption {
    /// Tab width in columns (`tabstop` / `ts`).
    TabStop,
    /// Indent shift width (`shiftwidth` / `sw`).
    ShiftWidth,
    /// Minimum vertical scroll margin (`scrolloff` / `so`).
    ScrollOff,
}

/// Preview mode for `:set inccommand`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IncCommandMode {
    /// Live bottom split preview (`inccommand=split`).
    Split,
    /// Disable live split preview (`inccommand=nosplit` / empty).
    NoSplit,
}

/// Parsed `:set` option mutation operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SetOptionOp {
    /// Set, unset, or toggle (`None`) a boolean option.
    Bool {
        /// Target boolean option.
        option: BoolOption,
        /// `Some(true/false)` to set/unset, `None` to toggle (`!`).
        value: Option<bool>,
    },
    /// Set a numeric option value.
    Number {
        /// Target numeric option.
        option: NumberOption,
        /// New numeric value.
        value: usize,
    },
    /// Configure `inccommand` preview mode.
    IncCommand(IncCommandMode),
}
