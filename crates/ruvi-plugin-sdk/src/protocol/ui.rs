//! UI view and message types for the external plugin protocol.

use serde::{Deserialize, Serialize};

use super::ChatBlockRef;

/// How a view is placed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ViewKind {
    /// Centered floating window.
    #[default]
    Float,
    /// Panel along the right edge, beside the editor.
    PanelRight,
    /// Panel along the bottom edge.
    PanelBottom,
    /// The home screen: fills the editor area with no border, centered, and
    /// never takes the keyboard. Only the plugin `config.toml`'s `home` names
    /// may open one, after `home/show`, and Ruvi closes it as soon as you
    /// open a file, change the text or enter Insert mode (decision 0019).
    Home,
}

/// Named styles a span can use. Ruvi maps each one to a key of the active
/// theme, so a plugin never picks a color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Style {
    /// Normal text.
    #[default]
    Normal,
    /// Headings and titles.
    Title,
    /// Secondary, dimmed text.
    Muted,
    /// Highlighted text (names, links).
    Accent,
    /// Key names in a legend (`i install`).
    Key,
    /// Something went well (installed).
    Ok,
    /// Needs attention (update available).
    Warn,
    /// Failed.
    Error,
    /// Neutral information.
    Info,
    /// The brand color (ruvi's rust orange in the built-in theme).
    Brand,
    /// The darker brand color, for shading next to [`Style::Brand`].
    BrandDark,
    /// The screen's background, for text on a colored background.
    Background,
}

/// A run of text with one style.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    /// Text; control characters are shown escaped, never interpreted.
    pub text: String,
    /// Style of the text.
    #[serde(default)]
    pub style: Style,
    /// Background: the color of this style fills the cells behind the text
    /// (for example under a half block `▀`). Omitted: the view's background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg: Option<Style>,
}

/// A key a view reacts to. Pressing it sends `ui/key` with `action`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewKey {
    /// Key in Vim notation (`i`, `<CR>`, `<C-r>`).
    pub key: String,
    /// Plugin-chosen name sent back in `ui/key`.
    pub action: String,
    /// Shown in the view's key legend and which-key.
    #[serde(default)]
    pub desc: String,
    /// The key answers what the chosen card ([`View::cards`]) asks, so it
    /// works only once the user could read all of the card. Until then, and
    /// without a card, Ruvi keeps it. An older Ruvi ignores this and always
    /// sends the key.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reads: bool,
}

/// Everything Ruvi needs to draw a view. Ruvi owns scrolling, the cursor
/// line, `q`/`<Esc>` to close, and the colors.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// Placement.
    #[serde(default)]
    pub kind: ViewKind,
    /// Title, on the first row. Ruvi writes the plugin's name beside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Width as a percentage of the screen (1-100). Omitted: Ruvi's
    /// configured default for this kind of view.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u8>,
    /// Height as a percentage of the screen (1-100). A float is only as tall
    /// as its lines need, and never taller than this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u8>,
    /// Content, one entry per line.
    #[serde(default)]
    pub lines: Vec<Vec<Span>>,
    /// Show a movable cursor line, so the view works as a list. `ui/key`
    /// then carries the selected line.
    #[serde(default)]
    pub list: bool,
    /// Line of a list to move the cursor to, counted from 0. Omitted: the
    /// first line when it opens, and the same line on an update. An older
    /// Ruvi ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<usize>,
    /// Lines of a list the cursor may stop on, counted from 0, in rising
    /// order: the choices, not the headings, notes or empty lines. Omitted:
    /// every line. An older Ruvi ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selectable: Option<Vec<usize>>,
    /// Keys the view reacts to.
    #[serde(default)]
    pub keys: Vec<ViewKey>,
    /// A box for one line of text between the lines. It has the keyboard
    /// first. An older Ruvi ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<ViewField>,
    /// A line the user can copy whole. An older Ruvi ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<ViewCopy>,
    /// What shows under a list while its cursor is on a line. Ruvi changes it
    /// as the cursor moves, and doesn't tell the plugin. An older Ruvi
    /// ignores it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<ViewDetail>,
    /// Lines of a list that belong together, in rising order. The cursor
    /// goes from card to card and nowhere else, so there is no `selectable`,
    /// `field` or `copy`. An older Ruvi ignores it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cards: Vec<ViewCard>,
    /// Plugin-chosen name of the text that the view shows, without a `list`
    /// or a `field`. Once the user could read all of it, `ui/key` and
    /// `ui/closed` send it back as `read`. An older Ruvi ignores it, and
    /// never says that anything was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
}

/// Some lines of a [`View`] that are one choice, such as a question with its
/// reason and its answers. Ruvi draws them as one block.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewCard {
    /// Plugin-chosen name sent back in `ui/key`, no other card's. Line
    /// numbers can change while a key is on its way; this can't.
    pub id: String,
    /// Its first line, counted from 0.
    pub first: usize,
    /// Its last line.
    pub last: usize,
    /// It waits for the user: its bar has the color of what needs them. Say
    /// it in the text too, as a color is never the only sign.
    #[serde(default)]
    pub waits: bool,
}

/// More about one line of a [`View`] that is a list, such as the text that
/// the line is the title of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewDetail {
    /// The line it is about, counted from 0.
    pub line: usize,
    /// What it says, one entry per line.
    pub lines: Vec<Vec<Span>>,
}

/// The line of a [`View`] that the user can copy, such as a web address. Ruvi
/// copies it, only when the user asks, and doesn't tell the plugin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewCopy {
    /// The line to copy, counted from 0. The cursor doesn't stop on it.
    pub text: usize,
    /// Line of a list that copies it when chosen, counted from 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<usize>,
}

/// The text field of a [`View`]. `<CR>` sends its text as `ui/field/submit`
/// and empties it. The plugin never gets the text before that.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewField {
    /// What to write, shown over the field.
    pub label: String,
    /// How the screen hides the text. Omitted: it shows the text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<FieldMask>,
    /// How many of the view's lines go above the field, as plain text. In a
    /// `list` view the lines below are the ones to choose from. Omitted: all
    /// lines are above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<usize>,
}

/// How a [`ViewField`] hides its text on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FieldMask {
    /// A dot for each character, as for a password.
    All,
    /// The first characters stay readable, so that you can tell whether you
    /// pasted the right code: at most 10, and never over a third of the text.
    AllButStart,
}

/// `ui/field/submit` notification (Ruvi → plugin): the user pressed `<CR>` in
/// the view's field. The text may be a secret, so `Debug` leaves it out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiFieldSubmitParams {
    /// The view.
    pub view: ViewId,
    /// What the user wrote: one line, never empty.
    pub text: String,
}

impl std::fmt::Debug for UiFieldSubmitParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiFieldSubmitParams")
            .field("view", &self.view)
            .finish_non_exhaustive()
    }
}

impl View {
    /// The card that line `line` is in.
    #[must_use]
    pub fn card_at(&self, line: usize) -> Option<&ViewCard> {
        let after = self.cards.partition_point(|card| card.first <= line);
        let card = self.cards.get(after.checked_sub(1)?)?;
        (line <= card.last).then_some(card)
    }

    /// Whether the cursor of a list may stop on line `line`.
    #[must_use]
    pub fn can_select(&self, line: usize) -> bool {
        line < self.lines.len()
            && (self.cards.is_empty() || self.card_at(line).is_some_and(|c| c.first == line))
            && self.copy.is_none_or(|copy| copy.text != line)
            && self
                .selectable
                .as_ref()
                .is_none_or(|choices| choices.binary_search(&line).is_ok())
    }
}

/// `ui/open` result and the `window` of other `ui/*` calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ViewId(pub u64);

/// `ui/open` result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiOpenResult {
    /// The new view.
    pub view: ViewId,
    /// Columns a line has before it wraps. A list view's cursor mark is
    /// already taken off. Omitted: the screen is too small to draw the view,
    /// the view is a `home`, or this Ruvi does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cols: Option<u16>,
    /// Rows of content shown at once, above the key legend. Omitted as
    /// `cols` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u16>,
}

/// `ui/resized` notification: the room of an open view changed, because the
/// terminal or the view itself did. See [`UiOpenResult`] for the fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiResizedParams {
    /// The view.
    pub view: ViewId,
    /// Columns a line has before it wraps.
    pub cols: u16,
    /// Rows of content shown at once.
    pub rows: u16,
}

/// `ui/update` parameters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiUpdateParams {
    /// View to replace.
    pub view: ViewId,
    /// New content. The cursor line stays where it was when it still exists.
    /// A view with nothing to choose stays scrolled where it was, or starts at
    /// the top when its title is another one.
    #[serde(flatten)]
    pub content: View,
}

/// `ui/closed` notification: the user closed the view.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiClosedParams {
    /// The view.
    pub view: ViewId,
    /// The [`View::page`] it showed, if the user could read all of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<String>,
}

/// `ui/close` parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ViewRef {
    /// The view.
    pub view: ViewId,
}

/// `ui/key` notification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiKeyParams {
    /// The view.
    pub view: ViewId,
    /// The `action` of the [`ViewKey`].
    pub action: String,
    /// Selected line (0-based) of a `list` view: the first one of a card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    /// The `id` of the selected card ([`View::cards`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    /// The [`View::page`] it showed when the key was pressed, if the user
    /// could read all of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read: Option<String>,
}

/// Severity of `ui/notify` and `log`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Level {
    /// Debug detail (log only).
    Debug,
    /// Normal message.
    #[default]
    Info,
    /// Warning.
    Warn,
    /// Error.
    Error,
}

/// `ui/notify` and `log` parameters.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageParams {
    /// Text.
    pub message: String,
    /// Severity.
    #[serde(default)]
    pub level: Level,
}

/// One selectable answer in [`UiConfirmParams`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmChoice {
    /// Identifier returned in [`UiConfirmResult::choice`] when picked.
    pub id: String,
    /// Label shown to the user.
    pub label: String,
    /// Optional single-letter shortcut.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<char>,
}

/// `home/show` parameters (Ruvi → plugin): what the home may point the user
/// to (decision 0024) and the available editor area.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeShowParams {
    /// Every command the user can type now: the built-ins (each alias as
    /// its own entry), then the commands of the installed plugins.
    #[serde(default)]
    pub commands: Vec<HomeCommand>,
    /// Available editor area width in terminal columns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cols: Option<u16>,
    /// Available editor area height in terminal rows (excluding the
    /// statusline and command line).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<u16>,
}

/// One command the user can type, for [`HomeShowParams`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeCommand {
    /// Name without the `:` (`help`, `q`, `Harness`).
    pub name: String,
    /// Short description, as completion shows it.
    #[serde(default)]
    pub desc: String,
}

/// What answering a [`UiConfirmParams`] question risks. It only changes how
/// the question looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConfirmKind {
    /// An ordinary question.
    #[default]
    Plain,
    /// An answer gives a permission or needs care: in the warning color.
    Caution,
    /// An answer destroys something for good: in the error color, and the
    /// question says that it can't be undone.
    Danger,
}

impl ConfirmKind {
    /// Whether this is an ordinary question, which the message leaves out.
    #[must_use]
    pub fn is_plain(&self) -> bool {
        *self == Self::Plain
    }
}

/// `ui/confirm` parameters (Plugin → Ruvi): ask the user a choice question
/// through Ruvi's standard choice dialog.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiConfirmParams {
    /// Short dialog title (Ruvi writes `Plugin <name>` beside it).
    pub title: String,
    /// Question body shown to the user.
    pub message: String,
    /// Ordered answers (1..=9).
    pub choices: Vec<ConfirmChoice>,
    /// What the question risks.
    #[serde(default, skip_serializing_if = "ConfirmKind::is_plain")]
    pub kind: ConfirmKind,
    /// Choice id returned if the user cancels; `None` returns `null`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_id: Option<String>,
    /// Choice id selected initially; `None` selects the cancel choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_id: Option<String>,
    /// Choice id that says yes: the user's approve key picks it, and Ruvi
    /// shows the key on it. Never the cancel choice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approve_id: Option<String>,
    /// Ask in this block of the plugin's chat instead of in a dialog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<ChatBlockRef>,
}

/// `ui/confirm` result.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiConfirmResult {
    /// Chosen choice id, or `None` when cancelled without a `cancel_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choice: Option<String>,
}
