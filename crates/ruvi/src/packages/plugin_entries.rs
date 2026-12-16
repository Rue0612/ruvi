//! The plugin entries of `config.toml` (`[plugin.<name>]`): validation and
//! the list Ruvi installs (decision 0023).

use ruvi_core::packages::plugins::PluginSpec;

use crate::config::RuviConfig;

/// Problems in the plugin entries of `config.toml`, one line each (invalid
/// fields, a `name` that disagrees with the header). Plugins with problems
/// are not installed.
#[must_use]
pub fn config_problems(config: &RuviConfig) -> Vec<String> {
    let mut problems = Vec::new();
    for (key, spec) in &config.plugin {
        if !spec.name.is_empty() && spec.name != *key {
            problems.push(format!(
                "config.toml [plugin.{key}]: remove `name = \"{}\"`, the name is the section header",
                spec.name
            ));
        } else if let Err(e) = (PluginSpec {
            name: key.clone(),
            ..spec.clone()
        })
        .validate()
        {
            problems.push(format!("config.toml [plugin.{key}]: {e}"));
        }
    }
    problems
}

/// Whether `config` declares any plugin. Startup loads the external plugin
/// host only then.
#[must_use]
pub fn declares_plugins(config: &RuviConfig) -> bool {
    !config.plugin_specs().is_empty()
}

/// The valid plugin entries, sorted by name.
pub(super) fn plugin_specs(config: &RuviConfig) -> Vec<PluginSpec> {
    config
        .plugin_specs()
        .into_iter()
        .filter(|spec| spec.validate().is_ok())
        .collect()
}

#[cfg(test)]
#[path = "plugin_entries_tests.rs"]
mod tests;
