//! Migrator from `config_version` 5 to 6: no plugin changes a project's Git
//! data (decision 0072), so `allow` loses `git-write`.

use toml_edit::DocumentMut;

use super::capabilities;

const GIT_WRITE: &str = "git-write";

/// Removes `"git-write"` from every plugin's `allow`.
#[expect(
    clippy::unnecessary_wraps,
    reason = "every migrator has this signature"
)]
pub(super) fn migrate(doc: &mut DocumentMut) -> Result<(), String> {
    capabilities::remove(doc, GIT_WRITE);
    Ok(())
}

#[cfg(test)]
#[path = "v5_to_v6_tests.rs"]
mod tests;
