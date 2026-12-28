//! Migrator from `config_version` 4 to 5: plugins have no `network`
//! permission any more (decision 0057), so `allow` loses it. Nothing takes its
//! place: only the user can say which `sites` a plugin reaches.

use toml_edit::DocumentMut;

use super::capabilities;

const NETWORK: &str = "network";

/// Removes `"network"` from every plugin's `allow`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every migrator has this signature"
)]
pub(super) fn migrate(doc: &mut DocumentMut) -> Result<(), String> {
    capabilities::remove(doc, NETWORK);
    Ok(())
}

#[cfg(test)]
#[path = "v4_to_v5_tests.rs"]
mod tests;
