//! `[windows]` as the terminal reads it: it never splits the screen
//! (decision 0051). `"split"` stays in [`WindowOpen`] for the graphical
//! frontend, and for `:diffsplit`. `"panel"` is for lists alone.

use ruvi_core::placement::{WindowOpen, WindowPlacement};
use serde::de::{Deserialize, Deserializer, Error};

const NO_SPLITS: &str = "there are no splits in the terminal: use \"tab\" (:help window-placement)";
const ONLY_LISTS: &str = "only lists open as a \"panel\" (:help window-placement)";

/// Reads `[windows]`, refusing `"split"` everywhere but in `diff`, and
/// `"panel"` everywhere but in `lists`.
pub(super) fn terminal_placement<'de, D>(deserializer: D) -> Result<WindowPlacement, D::Error>
where
    D: Deserializer<'de>,
{
    let placement = WindowPlacement::deserialize(deserializer)?;
    let asked = [
        Some(placement.open),
        placement.help,
        placement.lists,
        placement.split,
    ];
    if asked.contains(&Some(WindowOpen::Split)) {
        return Err(D::Error::custom(NO_SPLITS));
    }
    let not_lists = [
        Some(placement.open),
        placement.help,
        placement.split,
        placement.diff,
    ];
    if not_lists.contains(&Some(WindowOpen::Panel)) {
        return Err(D::Error::custom(ONLY_LISTS));
    }
    Ok(placement)
}
