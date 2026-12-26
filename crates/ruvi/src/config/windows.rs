//! `[windows]` as the terminal reads it: it never splits the screen
//! (decision 0050). `"split"` stays in [`WindowOpen`] for the graphical
//! frontend, and for `:diffsplit`.

use ruvi_core::placement::{WindowOpen, WindowPlacement};
use serde::de::{Deserialize, Deserializer, Error};

const NO_SPLITS: &str = "there are no splits in the terminal: use \"tab\" (:help window-placement)";

/// Reads `[windows]`, refusing `"split"` everywhere but in `diff`.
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
    Ok(placement)
}
