//! The plugin entries of `config.toml` (`[plugins.<name>]`, and the
//! deprecated `[[plugin]]`): validation and the list Ruvi installs
//! (decision 0020).

use ruvi_core::packages::plugins::PluginSpec;

use crate::config::RuviConfig;

/// What the deprecated array-of-tables form looks like in messages.
const DEPRECATED_FORM: &str = "[[plugin]]";

/// Problems in the plugin entries of `config.toml`, one line each (invalid
/// fields, repeated names). Plugins with problems are not installed.
#[must_use]
pub fn config_problems(config: &RuviConfig) -> Vec<String> {
    let mut problems = Vec::new();
    for (key, spec) in &config.plugins.entries {
        if !spec.name.is_empty() && spec.name != *key {
            problems.push(format!(
                "config.toml [plugins.{key}]: remove `name = \"{}\"`, the name is the section header",
                spec.name
            ));
        } else if let Err(e) = (PluginSpec {
            name: key.clone(),
            ..spec.clone()
        })
        .validate()
        {
            problems.push(format!("config.toml [plugins.{key}]: {e}"));
        }
    }
    for (i, spec) in config.plugin.iter().enumerate() {
        if let Err(e) = spec.validate() {
            problems.push(format!("config.toml {DEPRECATED_FORM} #{}: {e}", i + 1));
        } else if config.plugins.entries.contains_key(&spec.name)
            || config.plugin[..i].iter().any(|p| p.name == spec.name)
        {
            problems.push(format!(
                "config.toml {DEPRECATED_FORM} #{}: plugin `{}` is listed twice",
                i + 1,
                spec.name
            ));
        }
    }
    problems
}

/// A line telling the user that `config.toml` still uses `[[plugin]]`, or
/// `None` when it does not (decision 0020).
#[must_use]
pub fn deprecated_form_warning(config: &RuviConfig) -> Option<String> {
    let first = config.plugin.first()?;
    Some(format!(
        "config.toml: [[plugin]] is deprecated; rename it to [plugins.{}] (and [plugin.config.*] to [plugins.{}.config.*]). See :help packages",
        first.name, first.name
    ))
}

/// Whether `config` declares any plugin, in either form. Startup loads the
/// external plugin host only then.
#[must_use]
pub fn declares_plugins(config: &RuviConfig) -> bool {
    !config.plugin_specs().is_empty()
}

/// The valid, unique plugin entries (keyed tables first, then `[[plugin]]`).
pub(super) fn plugin_specs(config: &RuviConfig) -> Vec<PluginSpec> {
    let mut specs: Vec<PluginSpec> = Vec::new();
    for spec in config.plugin_specs() {
        if spec.validate().is_ok() && !specs.iter().any(|p| p.name == spec.name) {
            specs.push(spec);
        }
    }
    specs
}

#[cfg(test)]
#[path = "plugin_entries_tests.rs"]
mod tests;
