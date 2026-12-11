//! `ruvi --install-server / --remove-server / --list-servers`.
//!
//! Language servers Ruvi installs live in `$XDG_DATA_HOME/ruvi/servers/`;
//! the catalog is Ruvi's built-in list plus `$XDG_CONFIG_HOME/ruvi/servers.toml`.
//! Servers installed some other way (system packages, rustup, Mason) are
//! found in `$PATH`.

use std::io::Write;

use ruvi_core::packages::servers::{
    ServerCatalog, ServerLocation, current_platform, install_server, installed_servers,
    locate_server, remove_server,
};

use crate::cli::ServerCommand;
use crate::config::XdgPaths;

/// Loads the built-in server catalog merged with the user's `servers.toml`, if any.
///
/// A broken user catalog is reported on `err` and otherwise ignored.
pub fn load_catalog(paths: &XdgPaths, err: &mut dyn Write) -> ServerCatalog {
    let mut catalog = ServerCatalog::builtin();
    let user_file = paths.server_catalog_file();
    if let Ok(text) = std::fs::read_to_string(&user_file) {
        match ServerCatalog::from_toml(&text) {
            Ok(user) => catalog.merge(user),
            Err(e) => {
                let _ = writeln!(err, "ruvi: ignoring {}: {e}", user_file.display());
            }
        }
    }
    catalog
}

/// Runs a server command, writing progress to `out` and problems to `err`.
/// Returns the process exit code.
pub fn run(
    command: &ServerCommand,
    paths: &XdgPaths,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let servers_dir = paths.servers_dir();
    let mut code = 0;
    match command {
        ServerCommand::Install(names) => {
            let catalog = load_catalog(paths, err);
            for name in names {
                let _ = writeln!(out, "Installing {name}...");
                match install_server(&catalog, &servers_dir, name) {
                    Ok(manifest) => {
                        let _ = writeln!(out, "Installed {name} {}", manifest.version);
                    }
                    Err(e) => {
                        let _ = writeln!(err, "ruvi: {e}");
                        code = 1;
                    }
                }
            }
        }
        ServerCommand::Remove(names) => {
            for name in names {
                match remove_server(&servers_dir, name) {
                    Ok(true) => {
                        let _ = writeln!(out, "Removed {name}");
                    }
                    Ok(false) => {
                        let _ = writeln!(err, "ruvi: server `{name}` is not installed by Ruvi");
                        code = 1;
                    }
                    Err(e) => {
                        let _ = writeln!(err, "ruvi: {e}");
                        code = 1;
                    }
                }
            }
        }
        ServerCommand::List => {
            let catalog = load_catalog(paths, err);
            let platform = current_platform();
            let installed = installed_servers(&servers_dir);
            let _ = writeln!(out, "Language servers ({}):", servers_dir.display());
            for spec in catalog.iter() {
                let languages = spec.languages.join(", ");
                let status = match locate_server(spec, &servers_dir, &[]) {
                    Some(ServerLocation::Installed(_)) => {
                        let version = installed
                            .iter()
                            .find(|m| m.name == spec.name)
                            .map_or("", |m| m.version.as_str());
                        format!("installed {version}")
                    }
                    Some(ServerLocation::System(path)) => format!("found at {}", path.display()),
                    None if spec.installable_on(&platform) => {
                        format!("not installed: run `ruvi --install-server {}`", spec.name)
                    }
                    None => format!(
                        "not found: install `{}` and put it in $PATH",
                        spec.program()
                    ),
                };
                let _ = writeln!(out, "  {:<14} [{languages}] {status}", spec.name);
            }
            for manifest in &installed {
                if catalog.get(&manifest.name).is_none() {
                    let _ = writeln!(
                        out,
                        "  {:<14} installed {} (not in the catalog)",
                        manifest.name, manifest.version
                    );
                }
            }
        }
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(root: &std::path::Path) -> XdgPaths {
        XdgPaths::from_dirs(root.join("config"), root.join("data"), root.join("state"))
    }

    fn run_to_strings(command: &ServerCommand, paths: &XdgPaths) -> (i32, String, String) {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(command, paths, &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn list_shows_every_catalog_server() {
        let tmp = tempfile::tempdir().unwrap();
        let (code, out, err) = run_to_strings(&ServerCommand::List, &paths(tmp.path()));
        assert_eq!(code, 0, "{err}");
        for name in ["rust_analyzer", "clangd", "jsonls", "taplo", "lua_ls"] {
            assert!(out.contains(&format!("  {name}")), "{out}");
        }
        assert!(out.contains("[c, cpp]"), "{out}");
    }

    #[cfg(unix)]
    #[test]
    fn user_catalog_install_list_and_remove() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let p = paths(tmp.path());
        let bin = tmp.path().join("my-ls");
        std::fs::write(&bin, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o644)).unwrap();
        let sha = ruvi_core::packages::servers::sha256_file(&bin).unwrap();
        std::fs::create_dir_all(&p.config_dir).unwrap();
        std::fs::write(
            p.server_catalog_file(),
            format!(
                "[[server]]\nname = \"myls\"\nlanguages = [\"mylang\"]\ncommand = [\"ruvi-test-my-ls\"]\nversion = \"0.1\"\n\
                 [server.download.{}]\nurl = \"file://{}\"\nsha256 = \"{sha}\"\nbin = \"my-ls\"\n",
                current_platform(),
                bin.display()
            ),
        )
        .unwrap();

        let (_, out, _) = run_to_strings(&ServerCommand::List, &p);
        assert!(
            out.contains("myls") && out.contains("--install-server myls"),
            "{out}"
        );

        let (code, out, err) = run_to_strings(&ServerCommand::Install(vec!["myls".into()]), &p);
        assert_eq!(code, 0, "{err}");
        assert!(out.contains("Installed myls 0.1"), "{out}");
        let (_, out, _) = run_to_strings(&ServerCommand::List, &p);
        assert!(out.contains("installed 0.1"), "{out}");

        let (code, out, _) = run_to_strings(&ServerCommand::Remove(vec!["myls".into()]), &p);
        assert_eq!(code, 0);
        assert!(out.contains("Removed myls"));
        let (code, _, err) = run_to_strings(&ServerCommand::Remove(vec!["myls".into()]), &p);
        assert_eq!(code, 1);
        assert!(err.contains("not installed"), "{err}");
    }

    #[test]
    fn unknown_server_and_bad_user_catalog_are_reported() {
        let tmp = tempfile::tempdir().unwrap();
        let p = paths(tmp.path());
        std::fs::create_dir_all(&p.config_dir).unwrap();
        std::fs::write(p.server_catalog_file(), "not toml [").unwrap();
        let (code, _, err) = run_to_strings(&ServerCommand::Install(vec!["nope".into()]), &p);
        assert_eq!(code, 1);
        assert!(err.contains("ignoring"), "{err}");
        assert!(err.contains("unknown package `nope`"), "{err}");
    }
}
