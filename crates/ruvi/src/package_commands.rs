//! The command-line options that change or list packages instead of opening
//! the editor: which one runs, and with what.

use crate::cli::ParsedCli;
use crate::config::{RuviConfig, XdgPaths};
use crate::{debuggers, grammars, packages, servers};

/// Runs the package command that `cli` asks for instead of the editor, if any.
/// Returns its exit code.
pub fn run(cli: &ParsedCli) -> Option<i32> {
    if let Some(command) = &cli.grammar_command {
        return Some(match XdgPaths::resolve() {
            Ok(paths) => {
                let config = RuviConfig::load_for_cli(&paths);
                grammars::run(
                    command,
                    &paths,
                    &config,
                    &mut std::io::stdout(),
                    &mut std::io::stderr(),
                )
            }
            Err(err) => {
                eprintln!("ruvi: {err}");
                1
            }
        });
    }

    if cli.sync_packages {
        return Some(match XdgPaths::resolve() {
            Ok(paths) => {
                let config = RuviConfig::load_for_cli(&paths);
                packages::run_sync(
                    &paths,
                    &config,
                    &mut std::io::stdout(),
                    &mut std::io::stderr(),
                )
            }
            Err(err) => {
                eprintln!("ruvi: {err}");
                1
            }
        });
    }

    if let Some(command) = &cli.plugin_command {
        return Some(match XdgPaths::resolve() {
            Ok(paths) => {
                let config = RuviConfig::load_for_cli(&paths);
                packages::run_plugins(
                    command,
                    &paths,
                    &config,
                    &mut std::io::stdout(),
                    &mut std::io::stderr(),
                )
            }
            Err(err) => {
                eprintln!("ruvi: {err}");
                1
            }
        });
    }

    if let Some(command) = &cli.server_command {
        return Some(match XdgPaths::resolve() {
            Ok(paths) => servers::run(
                command,
                &paths,
                &mut std::io::stdout(),
                &mut std::io::stderr(),
            ),
            Err(err) => {
                eprintln!("ruvi: {err}");
                1
            }
        });
    }

    if let Some(command) = &cli.debugger_command {
        return Some(debuggers::run_command(command));
    }

    None
}
