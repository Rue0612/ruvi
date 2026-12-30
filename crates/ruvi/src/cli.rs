//! Command-line argument parsing for Ruvi (`$EDITOR` compatible).
//!
//! Handles `--version`, `--help`, `+line`, and `file[:line[:col]]` positional
//! specifications. Existing paths on disk (including filenames containing `:`)
//! are checked via `Path::exists()` *before* splitting on `:` so literal
//! colon-bearing filenames always open cleanly.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use clap::Parser;

use crate::debuggers::{DebuggerArgs, DebuggerCommand};

/// Runs one of the modes in which Ruvi starts a program for itself, when the
/// first of `args` asks for one. Returns its exit code; `None` starts the editor.
#[must_use]
pub fn run_as_helper(mut args: impl Iterator<Item = OsString>) -> Option<i32> {
    let mode = args.next()?;
    if mode == ruvi_core::sandbox::SANDBOX_EXEC_FLAG {
        Some(crate::sandbox_exec::run(args))
    } else if mode == ruvi_core::sandbox::SITE_BRIDGE_FLAG {
        Some(crate::sandbox_exec::run_site_bridge(args))
    } else if mode == crate::services_process::SERVICES_FLAG {
        Some(crate::services_process::run(args))
    } else {
        None
    }
}

/// Raw CLI arguments parsed by `clap` before TTY checks.
#[derive(Parser, Debug, Clone, PartialEq, Eq)]
#[command(
    name = "ruvi",
    version,
    about = "Ruvi terminal text editor",
    long_about = None
)]
pub struct CliArgs {
    /// Positional file targets (`file`, `file:line`, `file:line:col`) and `+line` jumps.
    #[arg(value_name = "FILE[:LINE[:COL]]")]
    pub specs: Vec<String>,
    /// Install Tree-sitter grammar packages from the catalog (e.g. `rust,lua`), then exit.
    #[arg(long, value_name = "LANG", value_delimiter = ',', num_args = 1..)]
    pub install_grammar: Vec<String>,
    /// Uninstall Tree-sitter grammar packages, then exit.
    #[arg(long, value_name = "LANG", value_delimiter = ',', num_args = 1..)]
    pub remove_grammar: Vec<String>,
    /// Update installed grammars to the catalog's pinned commits (`rust,lua` or `all`), then exit.
    #[arg(long, value_name = "LANG|all", value_delimiter = ',', num_args = 1..)]
    pub update_grammar: Vec<String>,
    /// Swap grammars back to their previous version (undo an update or removal), then exit.
    #[arg(long, value_name = "LANG", value_delimiter = ',', num_args = 1..)]
    pub rollback_grammar: Vec<String>,
    /// List installed and installable Tree-sitter grammars, then exit.
    #[arg(long)]
    pub list_grammars: bool,
    /// Install language servers from the catalog (e.g. `rust_analyzer,lua_ls`), then exit.
    #[arg(long, value_name = "SERVER", value_delimiter = ',', num_args = 1..)]
    pub install_server: Vec<String>,
    /// Uninstall language servers installed by Ruvi, then exit.
    #[arg(long, value_name = "SERVER", value_delimiter = ',', num_args = 1..)]
    pub remove_server: Vec<String>,
    /// Update installed language servers to the catalog's pinned versions (`taplo` or `all`), then exit.
    #[arg(long, value_name = "SERVER|all", value_delimiter = ',', num_args = 1..)]
    pub update_server: Vec<String>,
    /// Swap language servers back to their previous version, then exit.
    #[arg(long, value_name = "SERVER", value_delimiter = ',', num_args = 1..)]
    pub rollback_server: Vec<String>,
    /// Install external plugins listed as `[plugin.<name>]` in `config.toml` (`harness` or `all`), then exit.
    #[arg(long, value_name = "PLUGIN|all", value_delimiter = ',', num_args = 1..)]
    pub install_plugin: Vec<String>,
    /// Move installed plugins to the newest release matching `version` in `config.toml` (`harness` or `all`), then exit.
    #[arg(long, value_name = "PLUGIN|all", value_delimiter = ',', num_args = 1..)]
    pub update_plugin: Vec<String>,
    /// Uninstall external plugins (kept as the previous version), then exit.
    #[arg(long, value_name = "PLUGIN", value_delimiter = ',', num_args = 1..)]
    pub remove_plugin: Vec<String>,
    /// Swap external plugins back to their previous version, then exit.
    #[arg(long, value_name = "PLUGIN", value_delimiter = ',', num_args = 1..)]
    pub rollback_plugin: Vec<String>,
    /// List `[plugin.<name>]` tables and the installed plugins, then exit.
    #[arg(long)]
    pub list_plugins: bool,
    /// Install everything `config.toml` and `packages.lock` ask for, at the locked versions, then exit.
    #[arg(long)]
    pub sync: bool,
    /// List known language servers and where each one was found, then exit.
    #[arg(long)]
    pub list_servers: bool,
    #[command(flatten)]
    pub debuggers: DebuggerArgs,
}

/// A grammar-package command that runs instead of the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GrammarCommand {
    /// `--install-grammar`.
    Install(Vec<String>),
    /// `--remove-grammar`.
    Remove(Vec<String>),
    /// `--update-grammar` (`all` = every installed catalog grammar).
    Update(Vec<String>),
    /// `--rollback-grammar`.
    Rollback(Vec<String>),
    /// `--list-grammars`.
    List,
}

/// A language-server command that runs instead of the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerCommand {
    /// `--install-server`.
    Install(Vec<String>),
    /// `--remove-server`.
    Remove(Vec<String>),
    /// `--update-server` (`all` = every installed server).
    Update(Vec<String>),
    /// `--rollback-server`.
    Rollback(Vec<String>),
    /// `--list-servers`.
    List,
}

/// An external-plugin command that runs instead of the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginCommand {
    /// `--install-plugin` (`all` = every `[plugin.<name>]` table).
    Install(Vec<String>),
    /// `--remove-plugin`.
    Remove(Vec<String>),
    /// `--update-plugin` (`all` = every installed plugin).
    Update(Vec<String>),
    /// `--rollback-plugin`.
    Rollback(Vec<String>),
    /// `--list-plugins`.
    List,
}

/// A parsed file target with optional 1-based line and column coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTarget {
    /// Target filesystem path.
    pub path: PathBuf,
    /// Optional 1-based initial line number.
    pub line: Option<usize>,
    /// Optional 1-based initial column number (1-based char column).
    pub col: Option<usize>,
}

/// Fully resolved CLI invocation ready for editor initialization.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedCli {
    /// Ordered list of file targets to open.
    pub files: Vec<FileTarget>,
    /// Optional directory passed on the CLI to open in the File Tree explorer.
    pub pending_tree_dir: Option<PathBuf>,
    /// Optional `+line` jump supplied as a standalone argument.
    pub initial_line: Option<usize>,
    /// Grammar-package command to run instead of opening the editor.
    pub grammar_command: Option<GrammarCommand>,
    /// Language-server command to run instead of opening the editor.
    pub server_command: Option<ServerCommand>,
    /// Debugger command to run instead of opening the editor.
    pub debugger_command: Option<DebuggerCommand>,
    /// External-plugin command to run instead of opening the editor.
    pub plugin_command: Option<PluginCommand>,
    /// `--sync`: install what `config.toml` and `packages.lock` ask for, then exit.
    pub sync_packages: bool,
}

impl ParsedCli {
    /// Returns the initial `(line, col)` 1-based jump for the primary buffer, if any.
    #[must_use]
    pub fn primary_cursor(&self) -> (Option<usize>, Option<usize>) {
        if let Some(first) = self.files.first() {
            (first.line.or(self.initial_line), first.col)
        } else {
            (self.initial_line, None)
        }
    }
}

/// Parses process arguments from `std::env::args_os()`.
///
/// Handles `--help` and `--version` immediately (exiting cleanly with status `0`
/// even when `stdout` is piped) before any terminal checks run.
#[must_use]
pub fn parse_cli() -> ParsedCli {
    let args = CliArgs::parse();
    resolve_cli_args(&args)
}

/// Parses CLI arguments from an arbitrary iterator without touching process globals.
///
/// Useful for unit and integration tests covering `--help`, `--version`, `+line`,
/// and `file:line:col` parsing.
pub fn parse_cli_from<I, T>(args: I) -> Result<ParsedCli, clap::Error>
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let parsed = CliArgs::try_parse_from(args)?;
    Ok(resolve_cli_args(&parsed))
}

impl ParsedCli {
    /// Whether the project is found from the shell's working directory: it is
    /// that directory, or a path that starts there.
    #[must_use]
    pub fn starts_in_shell_dir(&self) -> bool {
        let first = || self.files.first().map(|file| &file.path);
        let named = self.pending_tree_dir.as_ref().or_else(first);
        named.is_none_or(|path| path.is_relative())
    }
}

/// Converts raw [`CliArgs`] into a [`ParsedCli`].
#[must_use]
pub fn resolve_cli_args(args: &CliArgs) -> ParsedCli {
    let mut files = Vec::new();
    let mut pending_tree_dir = None;
    let mut initial_line = None;

    for spec in &args.specs {
        if let Some(line) = parse_plus_line(spec)
            && !Path::new(spec).exists()
        {
            initial_line = Some(line);
            continue;
        }
        let candidate = Path::new(spec);
        if candidate.is_dir() {
            if pending_tree_dir.is_none() {
                pending_tree_dir = Some(candidate.to_path_buf());
            }
            continue;
        }
        files.push(parse_file_spec(spec));
    }

    if let Some(jump_line) = initial_line
        && let Some(first) = files.first_mut()
        && first.line.is_none()
    {
        first.line = Some(jump_line);
    }

    let grammar_command = if !args.install_grammar.is_empty() {
        Some(GrammarCommand::Install(args.install_grammar.clone()))
    } else if !args.remove_grammar.is_empty() {
        Some(GrammarCommand::Remove(args.remove_grammar.clone()))
    } else if !args.update_grammar.is_empty() {
        Some(GrammarCommand::Update(args.update_grammar.clone()))
    } else if !args.rollback_grammar.is_empty() {
        Some(GrammarCommand::Rollback(args.rollback_grammar.clone()))
    } else if args.list_grammars {
        Some(GrammarCommand::List)
    } else {
        None
    };

    let server_command = if !args.install_server.is_empty() {
        Some(ServerCommand::Install(args.install_server.clone()))
    } else if !args.remove_server.is_empty() {
        Some(ServerCommand::Remove(args.remove_server.clone()))
    } else if !args.update_server.is_empty() {
        Some(ServerCommand::Update(args.update_server.clone()))
    } else if !args.rollback_server.is_empty() {
        Some(ServerCommand::Rollback(args.rollback_server.clone()))
    } else if args.list_servers {
        Some(ServerCommand::List)
    } else {
        None
    };

    let plugin_command = if !args.install_plugin.is_empty() {
        Some(PluginCommand::Install(args.install_plugin.clone()))
    } else if !args.remove_plugin.is_empty() {
        Some(PluginCommand::Remove(args.remove_plugin.clone()))
    } else if !args.update_plugin.is_empty() {
        Some(PluginCommand::Update(args.update_plugin.clone()))
    } else if !args.rollback_plugin.is_empty() {
        Some(PluginCommand::Rollback(args.rollback_plugin.clone()))
    } else if args.list_plugins {
        Some(PluginCommand::List)
    } else {
        None
    };

    ParsedCli {
        files,
        pending_tree_dir,
        initial_line,
        grammar_command,
        server_command,
        debugger_command: args.debuggers.command(),
        plugin_command,
        sync_packages: args.sync,
    }
}

/// Parses a `+line` argument (e.g. `"+42"` -> `Some(42)`).
#[must_use]
pub fn parse_plus_line(arg: &str) -> Option<usize> {
    let rest = arg.strip_prefix('+')?;
    if rest.is_empty() || !rest.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    rest.parse::<usize>().ok()
}

/// Parses a single positional target into a [`FileTarget`].
///
/// Checks `Path::new(spec).exists()` **before** splitting on `:` so existing
/// files whose names contain colons (e.g. `foo:12` or `a:b:c.txt`) open directly.
#[must_use]
pub fn parse_file_spec(spec: &str) -> FileTarget {
    if Path::new(spec).exists() {
        return FileTarget {
            path: PathBuf::from(spec),
            line: None,
            col: None,
        };
    }

    if let Some((prefix, last)) = spec.rsplit_once(':')
        && !prefix.is_empty()
        && is_ascii_digits(last)
        && let Ok(last_num) = last.parse::<usize>()
    {
        if let Some((file_part, mid)) = prefix.rsplit_once(':')
            && !file_part.is_empty()
            && is_ascii_digits(mid)
            && let Ok(line_num) = mid.parse::<usize>()
        {
            return FileTarget {
                path: PathBuf::from(file_part),
                line: Some(line_num),
                col: Some(last_num),
            };
        }

        return FileTarget {
            path: PathBuf::from(prefix),
            line: Some(last_num),
            col: None,
        };
    }

    FileTarget {
        path: PathBuf::from(spec),
        line: None,
        col: None,
    }
}

fn is_ascii_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use clap::error::ErrorKind;
    use tempfile::tempdir;

    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_shells_directory_counts_unless_a_whole_path_is_named() {
        let starts = |args: &[&str]| {
            let args = ["ruvi"].iter().chain(args).copied();
            parse_cli_from(args).unwrap().starts_in_shell_dir()
        };
        for from_shell in [&[][..], &["."], &["../x.rs"], &["src/x.rs", "/x.rs"]] {
            assert!(starts(from_shell), "{from_shell:?}");
        }
        for named in [&["/"][..], &["/work/x.rs"]] {
            assert!(!starts(named), "{named:?}");
        }
    }

    #[test]
    fn parses_plain_file_and_plus_line() {
        let parsed = parse_cli_from(["ruvi", "+42", "src/main.rs"]).unwrap();
        assert_eq!(parsed.initial_line, Some(42));
        assert_eq!(parsed.files.len(), 1);
        assert_eq!(parsed.files[0].path, PathBuf::from("src/main.rs"));
        assert_eq!(parsed.files[0].line, Some(42));
        assert_eq!(parsed.files[0].col, None);
    }

    #[test]
    fn parses_file_line_and_file_line_col() {
        let dir = tempdir().unwrap();
        let target = dir.path().join("example.rs");
        fs::write(&target, "fn main() {}\n").unwrap();

        let spec_line = format!("{}:15", target.display());
        let parsed_line = parse_file_spec(&spec_line);
        assert_eq!(parsed_line.path, target);
        assert_eq!(parsed_line.line, Some(15));
        assert_eq!(parsed_line.col, None);

        let spec_line_col = format!("{}:15:8", target.display());
        let parsed_lc = parse_file_spec(&spec_line_col);
        assert_eq!(parsed_lc.path, target);
        assert_eq!(parsed_lc.line, Some(15));
        assert_eq!(parsed_lc.col, Some(8));
    }

    #[test]
    fn existing_file_with_colon_is_not_split() {
        let dir = tempdir().unwrap();
        let colon_file = dir.path().join("report:12:34");
        fs::write(&colon_file, "literal colon filename\n").unwrap();

        let raw = colon_file.to_string_lossy().into_owned();
        let parsed = parse_file_spec(&raw);
        assert_eq!(parsed.path, colon_file);
        assert_eq!(parsed.line, None);
        assert_eq!(parsed.col, None);
    }

    #[test]
    fn non_numeric_colon_suffix_is_preserved_as_path() {
        let parsed = parse_file_spec("notes:draft.md");
        assert_eq!(parsed.path, PathBuf::from("notes:draft.md"));
        assert_eq!(parsed.line, None);
        assert_eq!(parsed.col, None);
    }

    #[test]
    fn help_and_version_parse_before_tty_checks() {
        let help_err = parse_cli_from(["ruvi", "--help"]).unwrap_err();
        assert_eq!(help_err.kind(), ErrorKind::DisplayHelp);

        let ver_err = parse_cli_from(["ruvi", "--version"]).unwrap_err();
        assert_eq!(ver_err.kind(), ErrorKind::DisplayVersion);
    }

    #[test]
    fn explicit_file_line_takes_precedence_over_plus_line() {
        let parsed = parse_cli_from(["ruvi", "+10", "lib.rs:99:4"]).unwrap();
        assert_eq!(parsed.initial_line, Some(10));
        assert_eq!(parsed.files[0].path, PathBuf::from("lib.rs"));
        assert_eq!(parsed.files[0].line, Some(99));
        assert_eq!(parsed.files[0].col, Some(4));
    }

    #[test]
    fn grammar_flags_parse_into_commands() {
        let parsed = parse_cli_from(["ruvi", "--install-grammar", "rust,lua", "toml"]).unwrap();
        assert_eq!(
            parsed.grammar_command,
            Some(GrammarCommand::Install(vec![
                "rust".into(),
                "lua".into(),
                "toml".into()
            ]))
        );
        let parsed = parse_cli_from(["ruvi", "--remove-grammar", "lua"]).unwrap();
        assert_eq!(
            parsed.grammar_command,
            Some(GrammarCommand::Remove(vec!["lua".into()]))
        );
        let parsed = parse_cli_from(["ruvi", "--update-grammar", "all"]).unwrap();
        assert_eq!(
            parsed.grammar_command,
            Some(GrammarCommand::Update(vec!["all".into()]))
        );
        let parsed = parse_cli_from(["ruvi", "--list-grammars"]).unwrap();
        assert_eq!(parsed.grammar_command, Some(GrammarCommand::List));
        assert_eq!(
            parse_cli_from(["ruvi", "a.rs"]).unwrap().grammar_command,
            None
        );
    }
}
