//! First-run consent prompt for `ruvi-home` on systems without a plugin
//! sandbox (decision 0006 & decision 0019).
//!
//! On macOS and Windows, Ruvi ships `home = ""` with `[plugin.ruvi-home]`
//! commented out so it never downloads or tries to start an unsandboxed plugin
//! without explicit consent. On first launch without a file, Ruvi presents a
//! one-time choice dialog explaining the caveat. Approving persists
//! `allow_unsandboxed = true` and `home = "ruvi-home"` to `config.toml`,
//! syncs `ruvi-home`, and displays the home screen without restarting Ruvi.

use ruvi_core::overlays::{DialogChoice, DialogKind, DialogSnapshot};
use ruvi_core::packages::plugins;
use ruvi_core::sandbox::Unsandboxed;

use super::dialog::DialogResolution;
use crate::*;

/// Name of the shipped home screen plugin.
const HOME_PLUGIN: &str = "ruvi-home";
/// Choice index for enabling `ruvi-home` unsandboxed.
pub(crate) const ENABLE_CHOICE: usize = 0;
/// Choice index for keeping plugins off (also the default and cancel choice).
pub(crate) const KEEP_OFF_CHOICE: usize = 1;

/// Returns `Some(os)` when Ruvi should present the first-run unsandboxed
/// consent dialog: first launch (no `config.toml` yet), on a system without a
/// sandbox, started without a file, directory, or stdin.
#[must_use]
pub(crate) fn should_prompt(
    first_start: bool,
    unsandboxed: Option<Unsandboxed>,
    cli: &ParsedCli,
    editor: &EditorState,
) -> Option<Unsandboxed> {
    let os = unsandboxed?;
    let no_file =
        cli.files.is_empty() && cli.pending_tree_dir.is_none() && app::plugin_ui::is_blank(editor);
    (first_start && no_file).then_some(os)
}

/// Builds the choice dialog shown on first launch without a file on `os`.
#[must_use]
pub(crate) fn dialog(os: Unsandboxed) -> DialogSnapshot {
    let caveat = match os {
        Unsandboxed::Windows => {
            "Ruvi has no plugin sandbox on Windows (run Ruvi under WSL for the Linux sandbox)."
        }
        Unsandboxed::Other => "Ruvi has no plugin sandbox on this system yet.",
    };
    DialogSnapshot::new(
        "Enable home screen without a sandbox?",
        vec![
            caveat.to_owned(),
            "Enabling ruvi-home downloads its code from the internet. Without a sandbox, the \
             plugin can do anything you can do on this computer, such as reading and deleting \
             your files."
                .to_owned(),
            "Your choice is saved in config.toml (allow_unsandboxed = true).".to_owned(),
        ],
        vec![
            DialogChoice::approve("Enable ruvi-home (unsandboxed)"),
            DialogChoice::new("Keep plugins off", Some('n')),
        ],
        KEEP_OFF_CHOICE,
    )
    .select(KEEP_OFF_CHOICE)
    .of_kind(DialogKind::Caution)
}

/// Handles the user's answer to the first-run unsandboxed home dialog.
pub(crate) fn answer(
    os: Unsandboxed,
    resolution: DialogResolution,
    editor: &EditorState,
    modal: &mut ModalEngine,
    config: &mut RuviConfig,
    services: &mut RuntimeServices,
) {
    if resolution != DialogResolution::Chosen(ENABLE_CHOICE) {
        return;
    }
    let Some(paths) = services.xdg_paths.clone() else {
        return;
    };
    let config_path = paths.config_file();
    match crate::config::shipped::enable_unsandboxed_home(&config_path, os) {
        Ok(true) => {}
        Ok(false) => {
            log::info!(
                "kept existing user-authored {} unchanged",
                config_path.display()
            );
            return;
        }
        Err(err) => {
            log::warn!("cannot write {}: {err}", config_path.display());
            modal.set_status_message(Some(format!("cannot update config.toml: {err}")));
            return;
        }
    }
    if let Ok(updated) =
        toml::from_str::<RuviConfig>(crate::config::shipped::unsandboxed_home_config_text(os))
    {
        *config = updated;
    }
    if !app::plugin_ui::is_working(editor, modal) {
        services
            .late_plugins
            .wait_for_home(Some(HOME_PLUGIN), services.externals.as_ref());
    }
    if plugins::read_manifest(&paths.plugins_dir(), HOME_PLUGIN).is_some() {
        app::late_plugins::plugins_installed(
            &[HOME_PLUGIN.to_owned()],
            editor,
            modal,
            config,
            services,
        );
    } else {
        packages::spawn_sync(
            paths,
            config,
            packages::WhenBusy::Wait,
            services.event_tx.clone(),
            app::package_events::sync_events(),
        );
    }
}

#[cfg(test)]
#[path = "unsandboxed_home_tests.rs"]
mod tests;
