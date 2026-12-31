//! Vim-compatible register storage and clipboard synchronization.

use std::collections::BTreeMap;

use crate::editor::{Clipboard, ClipboardError};

/// Classification of register contents controlling paste (`p`/`P`) behavior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RegisterKind {
    /// Character-wise text inserted inline at the cursor.
    #[default]
    Charwise,
    /// Line-wise text inserted on a new line above or below the cursor.
    Linewise,
    /// Rectangular block-wise text with a target display width per row.
    Blockwise,
}

/// Stored register payload.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegisterEntry {
    /// Raw text contents of the register.
    pub text: String,
    /// Selection shape recorded when the text was yanked or deleted.
    pub kind: RegisterKind,
    /// Display width per row for [`RegisterKind::Blockwise`] entries.
    pub block_width: Option<usize>,
}

/// Named or special Vim register identifier.
///
/// Note: Ruvi intentionally excludes the `=` expression register (zero Vimscript invariant).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RegisterName {
    /// Unnamed default register (`"`).
    Unnamed,
    /// Numbered yank/delete history registers (`0`..=`9`).
    Numbered(u8),
    /// Small-delete register (`-`).
    SmallDelete,
    /// Named lowercase register (`a`..=`z`), overwriting on write.
    Named(char),
    /// Named uppercase register (`A`..=`Z`), appending to lowercase `a`..=`z`.
    NamedAppend(char),
    /// Black-hole register (`_`), discarding writes.
    BlackHole,
    /// System clipboard (`+`).
    ClipboardPlus,
    /// Primary/selection clipboard (`*`).
    ClipboardStar,
    /// Read-only last search pattern (`/`).
    LastSearch,
    /// Read-only last Ex command (`:`).
    LastExCommand,
    /// Read-only last inserted text (`.`).
    LastInserted,
    /// Read-only current buffer path (`%`).
    CurrentFile,
    /// Read-only alternate buffer path (`#`).
    AlternateFile,
}

impl RegisterName {
    /// Parses a single register designator character into a [`RegisterName`].
    ///
    /// Returns `None` for unsupported or non-existent registers (including `'='`).
    #[must_use]
    pub const fn parse(ch: char) -> Option<Self> {
        match ch {
            '"' => Some(Self::Unnamed),
            '0'..='9' => Some(Self::Numbered(ch as u8 - b'0')),
            '-' => Some(Self::SmallDelete),
            'a'..='z' => Some(Self::Named(ch)),
            'A'..='Z' => Some(Self::NamedAppend(ch)),
            '_' => Some(Self::BlackHole),
            '+' => Some(Self::ClipboardPlus),
            '*' => Some(Self::ClipboardStar),
            '/' => Some(Self::LastSearch),
            ':' => Some(Self::LastExCommand),
            '.' => Some(Self::LastInserted),
            '%' => Some(Self::CurrentFile),
            '#' => Some(Self::AlternateFile),
            _ => None,
        }
    }

    /// Returns `true` if this register accepts writes (`y`, `d`, `c`, `x`).
    #[must_use]
    pub const fn is_writable(self) -> bool {
        match self {
            Self::Unnamed
            | Self::SmallDelete
            | Self::BlackHole
            | Self::ClipboardPlus
            | Self::ClipboardStar => true,
            Self::Numbered(n) => n <= 9,
            Self::Named(c) => c.is_ascii_lowercase(),
            Self::NamedAppend(c) => c.is_ascii_uppercase(),
            Self::LastSearch
            | Self::LastExCommand
            | Self::LastInserted
            | Self::CurrentFile
            | Self::AlternateFile => false,
        }
    }
}

/// Read-only editor metadata supplied when reading special registers (`%`, `#`, `/`, `:`, `.`).
#[derive(Clone, Copy, Debug, Default)]
pub struct RegisterReadContext<'a> {
    /// Path or display name of the current buffer (`"%`).
    pub current_file: Option<&'a str>,
    /// Path or display name of the alternate buffer (`"#`).
    pub alternate_file: Option<&'a str>,
    /// Most recent search pattern (`"/`).
    pub last_search: Option<&'a str>,
    /// Most recent Ex command (`":`).
    pub last_ex: Option<&'a str>,
    /// Most recent inserted text (`".`).
    pub last_inserted: Option<&'a str>,
}

/// Per-editor register bank managing `"`, `0`..`9`, `-`, `a`..`z`, `+`/`*`, and `unnamedplus`.
#[derive(Clone, Debug, Default)]
pub struct RegisterStore {
    unnamed: Option<RegisterEntry>,
    numbered: [Option<RegisterEntry>; 10],
    small_delete: Option<RegisterEntry>,
    named: BTreeMap<char, RegisterEntry>,
    clipboard_plus: Option<RegisterEntry>,
    clipboard_star: Option<RegisterEntry>,
    last_local_clipboard_text: Option<String>,
    unnamedplus: bool,
    /// While a command makes many changes, `unnamedplus` waits for its end.
    held: Option<Held>,
}

/// Whether the clipboard owes the unnamed register's text once released.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    Unchanged,
    Changed,
}

impl RegisterStore {
    /// Creates an empty [`RegisterStore`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns whether `unnamedplus` synchronization with the system clipboard is enabled.
    #[must_use]
    pub const fn unnamedplus(&self) -> bool {
        self.unnamedplus
    }

    /// Enables or disables `unnamedplus` synchronization.
    pub const fn set_unnamedplus(&mut self, enabled: bool) {
        self.unnamedplus = enabled;
    }

    /// Keeps `unnamedplus` from writing to the system clipboard until
    /// [`Self::release_clipboard`], so that `:g/x/d` writes it once and not
    /// once for each line. Returns `false` when it is already held.
    pub fn hold_clipboard(&mut self) -> bool {
        let holds = self.held.is_none();
        self.held.get_or_insert(Held::Unchanged);
        holds
    }

    /// Writes the last yank or delete since [`Self::hold_clipboard`] to the
    /// clipboard, if there was one.
    pub fn release_clipboard(&mut self, clipboard: &mut dyn Clipboard) {
        if self.held.take() == Some(Held::Changed)
            && let Some(entry) = self.unnamed.clone()
        {
            self.sync_clipboard(RegisterName::Unnamed, &entry, clipboard, "command");
        }
    }

    /// Returns a stored entry for direct inspection without querying external clipboards.
    #[must_use]
    pub fn get(&self, name: RegisterName) -> Option<&RegisterEntry> {
        match name {
            RegisterName::Unnamed => self.unnamed.as_ref(),
            RegisterName::Numbered(n) => self.numbered.get(usize::from(n))?.as_ref(),
            RegisterName::SmallDelete => self.small_delete.as_ref(),
            RegisterName::Named(c) => self.named.get(&c),
            RegisterName::NamedAppend(c) => self.named.get(&c.to_ascii_lowercase()),
            RegisterName::ClipboardPlus => self.clipboard_plus.as_ref(),
            RegisterName::ClipboardStar => self.clipboard_star.as_ref(),
            RegisterName::BlackHole
            | RegisterName::LastSearch
            | RegisterName::LastExCommand
            | RegisterName::LastInserted
            | RegisterName::CurrentFile
            | RegisterName::AlternateFile => None,
        }
    }

    /// Appends `entry` to named lowercase register `lower` (`"A`..`"Z` semantics) and
    /// returns the full merged [`RegisterEntry`].
    pub fn append_named(&mut self, lower: char, entry: RegisterEntry) -> RegisterEntry {
        if !lower.is_ascii_lowercase() {
            return entry;
        }
        let Some(existing) = self.named.get_mut(&lower) else {
            self.named.insert(lower, entry.clone());
            return entry;
        };

        if existing.kind == RegisterKind::Charwise && entry.kind == RegisterKind::Charwise {
            existing.text.push_str(&entry.text);
            existing.block_width = None;
        } else if existing.kind == RegisterKind::Linewise || entry.kind == RegisterKind::Linewise {
            existing.kind = RegisterKind::Linewise;
            existing.block_width = None;
            if !existing.text.is_empty() && !existing.text.ends_with('\n') {
                existing.text.push('\n');
            }
            existing.text.push_str(&entry.text);
        } else {
            // Blockwise combined with Charwise or Blockwise: join line-by-line with '\n'.
            existing.kind = RegisterKind::Charwise;
            existing.block_width = None;
            if !existing.text.is_empty() && !existing.text.ends_with('\n') {
                existing.text.push('\n');
            }
            existing.text.push_str(&entry.text);
        }
        existing.clone()
    }

    /// Directly stores a [`RegisterEntry`] into a writable register.
    pub fn set(&mut self, name: RegisterName, entry: RegisterEntry) {
        match name {
            RegisterName::Unnamed => self.unnamed = Some(entry),
            RegisterName::Numbered(n) if n <= 9 => self.numbered[usize::from(n)] = Some(entry),
            RegisterName::SmallDelete => self.small_delete = Some(entry),
            RegisterName::Named(c) if c.is_ascii_lowercase() => {
                self.named.insert(c, entry);
            }
            RegisterName::NamedAppend(c) if c.is_ascii_uppercase() => {
                let lower = c.to_ascii_lowercase();
                let _ = self.append_named(lower, entry);
            }
            RegisterName::ClipboardPlus => self.clipboard_plus = Some(entry),
            RegisterName::ClipboardStar => self.clipboard_star = Some(entry),
            _ => {}
        }
    }

    /// Records a yank operation into the target register (and `"0` / `"` / clipboard).
    pub fn write_yank(
        &mut self,
        explicit: Option<RegisterName>,
        entry: RegisterEntry,
        clipboard: &mut dyn Clipboard,
    ) {
        let explicit = explicit.filter(|&r| r != RegisterName::Unnamed);
        let target = explicit.unwrap_or(RegisterName::Unnamed);
        if target == RegisterName::BlackHole || !target.is_writable() {
            return;
        }
        let effective = if let RegisterName::NamedAppend(c) = target {
            self.append_named(c.to_ascii_lowercase(), entry)
        } else {
            if explicit.is_none() {
                self.numbered[0] = Some(entry.clone());
            } else {
                self.set(target, entry.clone());
            }
            entry
        };
        self.unnamed = Some(effective.clone());
        self.sync_clipboard(target, &effective, clipboard, "yank");
    }

    /// Records a delete/change operation into the target register (and `"1`..`"9` / `"-` / `"`).
    pub fn write_delete(
        &mut self,
        explicit: Option<RegisterName>,
        entry: RegisterEntry,
        is_linewise_or_multiline: bool,
        clipboard: &mut dyn Clipboard,
    ) {
        let explicit = explicit.filter(|&r| r != RegisterName::Unnamed);
        let target = explicit.unwrap_or(RegisterName::Unnamed);
        if target == RegisterName::BlackHole || !target.is_writable() {
            return;
        }
        let effective = if let RegisterName::NamedAppend(c) = target {
            self.append_named(c.to_ascii_lowercase(), entry)
        } else {
            if explicit.is_none() {
                if is_linewise_or_multiline {
                    for idx in (2..=9).rev() {
                        self.numbered[idx] = self.numbered[idx - 1].take();
                    }
                    self.numbered[1] = Some(entry.clone());
                } else {
                    self.small_delete = Some(entry.clone());
                }
            } else {
                self.set(target, entry.clone());
            }
            entry
        };
        self.unnamed = Some(effective.clone());
        self.sync_clipboard(target, &effective, clipboard, "delete");
    }

    fn sync_clipboard(
        &mut self,
        target: RegisterName,
        effective: &RegisterEntry,
        clipboard: &mut dyn Clipboard,
        op_name: &str,
    ) {
        let explicit = matches!(
            target,
            RegisterName::ClipboardPlus | RegisterName::ClipboardStar
        );
        if self.unnamedplus && !explicit && self.held.is_some() {
            self.held = Some(Held::Changed);
            return;
        }
        if self.unnamedplus || explicit {
            self.clipboard_plus = Some(effective.clone());
            self.clipboard_star = Some(effective.clone());
            self.last_local_clipboard_text = Some(effective.text.clone());
            if let Err(ClipboardError::Failed(msg)) = clipboard.set_text(&effective.text) {
                log::debug!("clipboard write failed in {op_name}: {msg}");
            }
        }
    }

    /// Reads a register, falling back to `clipboard` when appropriate.
    pub fn read(
        &mut self,
        name: RegisterName,
        clipboard: &mut dyn Clipboard,
        ctx: &RegisterReadContext<'_>,
    ) -> Option<RegisterEntry> {
        match name {
            RegisterName::CurrentFile => ctx.current_file.map(|s| RegisterEntry {
                text: s.to_owned(),
                kind: RegisterKind::Charwise,
                block_width: None,
            }),
            RegisterName::AlternateFile => ctx.alternate_file.map(|s| RegisterEntry {
                text: s.to_owned(),
                kind: RegisterKind::Charwise,
                block_width: None,
            }),
            RegisterName::LastSearch => ctx.last_search.map(|s| RegisterEntry {
                text: s.to_owned(),
                kind: RegisterKind::Charwise,
                block_width: None,
            }),
            RegisterName::LastExCommand => ctx.last_ex.map(|s| RegisterEntry {
                text: s.to_owned(),
                kind: RegisterKind::Charwise,
                block_width: None,
            }),
            RegisterName::LastInserted => ctx.last_inserted.map(|s| RegisterEntry {
                text: s.to_owned(),
                kind: RegisterKind::Charwise,
                block_width: None,
            }),
            RegisterName::ClipboardPlus | RegisterName::ClipboardStar => {
                if let Ok(text) = clipboard.get_text() {
                    let cached = self
                        .clipboard_plus
                        .as_ref()
                        .or(self.clipboard_star.as_ref());
                    if self.last_local_clipboard_text.as_deref() == Some(text.as_str())
                        && let Some(entry) = cached
                    {
                        return Some(entry.clone());
                    }
                    if !text.is_empty() {
                        return Some(RegisterEntry {
                            text,
                            kind: RegisterKind::Charwise,
                            block_width: None,
                        });
                    }
                }
                self.get(name).cloned()
            }
            RegisterName::Unnamed if self.unnamedplus && self.held != Some(Held::Changed) => {
                if let Ok(text) = clipboard.get_text() {
                    if self.last_local_clipboard_text.as_deref() == Some(text.as_str())
                        && let Some(entry) = &self.unnamed
                    {
                        return Some(entry.clone());
                    }
                    if !text.is_empty() {
                        return Some(RegisterEntry {
                            text,
                            kind: RegisterKind::Charwise,
                            block_width: None,
                        });
                    }
                }
                self.unnamed.clone()
            }
            _ => self.get(name).cloned(),
        }
    }
}
