//! The site filter of one running plugin (decision 0057).

use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use ruvi_core::sandbox::{ProjectRoot, Unsandboxed, refuse_sites};
use tempfile::TempDir;

use super::launch::Launch;
use super::session::{DATA_DIR_MODE, StartError};
use crate::site_filter::{OnDenied, SiteFilter};

/// Where the user's private sockets live, when the system has such a place.
const RUNTIME_DIR_VAR: &str = "XDG_RUNTIME_DIR";
const DIR_PREFIX: &str = "ruvi-sites-";
const SOCKET_NAME: &str = "filter.sock";

/// A running filter and the private directory of its socket. Both go away
/// with it.
#[derive(Debug)]
pub(super) struct SiteGate {
    _filter: SiteFilter,
    dir: TempDir,
}

impl SiteGate {
    /// Starts the filter for the sites of `launch`; `None` when its manifest
    /// lists none.
    ///
    /// # Errors
    /// [`StartError::Sandbox`] when nothing would keep the plugin to them.
    pub fn open(launch: &Launch, on_denied: Option<OnDenied>) -> Result<Option<Self>, StartError> {
        let Some(sites) = &launch.sites else {
            return Ok(None);
        };
        if let Some(reason) = refuse_sites(launch.sandbox.as_ref(), Unsandboxed::current()) {
            return Err(StartError::Sandbox(reason));
        }
        let failed = |error| StartError::Sandbox(format!("cannot start the site filter: {error}"));
        let dir = tempfile::Builder::new()
            .prefix(DIR_PREFIX)
            .permissions(Permissions::from_mode(DATA_DIR_MODE))
            .tempdir_in(base_dir())
            .map_err(failed)?;
        if shares_a_project(dir.path(), launch.root.as_ref().map(ProjectRoot::path)) {
            return Err(StartError::Sandbox(format!(
                "the project holds {}, where other plugins could use its sites",
                base_dir().display()
            )));
        }
        let filter =
            SiteFilter::start_with_denial(&dir.path().join(SOCKET_NAME), sites.clone(), on_denied)
                .map_err(failed)?;
        Ok(Some(Self {
            _filter: filter,
            dir,
        }))
    }

    pub fn socket(&self) -> PathBuf {
        self.dir.path().join(SOCKET_NAME)
    }
}

fn base_dir() -> PathBuf {
    std::env::var_os(RUNTIME_DIR_VAR)
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute() && dir.is_dir())
        .unwrap_or_else(std::env::temp_dir)
}

/// Whether a plugin that may read the project would find the socket there.
fn shares_a_project(dir: &Path, root: Option<&Path>) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    root.is_some_and(|root| real(dir).starts_with(real(root)))
}

#[cfg(test)]
mod tests {
    use ruvi_core::sandbox::SandboxLauncher;

    use super::*;
    use crate::needs::{self, Need};
    use crate::site_filter::LiveSites;

    fn launch(root: Option<&Path>, bubblewrap: bool) -> Launch {
        Launch {
            sites: Some(LiveSites::default()),
            root: root.map(ProjectRoot::new),
            sandbox: Some(SandboxLauncher {
                bubblewrap: bubblewrap.then(|| PathBuf::from("/usr/bin/bwrap")),
                ..SandboxLauncher::default()
            }),
            ..Launch::default()
        }
    }

    #[test]
    fn the_socket_is_the_users_alone_and_goes_away_with_the_gate() {
        if !needs::available(&[Need::UnixSocket]) {
            return;
        }
        let gate = SiteGate::open(&launch(None, true), None).unwrap().unwrap();
        let socket = gate.socket();
        let dir = socket.parent().unwrap();
        let mode = std::fs::metadata(dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, DATA_DIR_MODE);
        assert!(socket.exists());
        drop(gate);
        assert!(!dir.exists());
    }

    #[test]
    fn sites_need_bubblewrap_and_no_sites_need_nothing() {
        let refused = SiteGate::open(&launch(None, false), None).unwrap_err();
        assert!(refused.to_string().contains("bubblewrap"), "{refused}");
        assert!(SiteGate::open(&Launch::default(), None).unwrap().is_none());
    }

    // Why: another plugin that may read the project would reach these sites.
    #[test]
    fn a_project_that_holds_the_socket_is_refused() {
        let refused = SiteGate::open(&launch(Some(&base_dir()), true), None).unwrap_err();
        assert!(refused.to_string().contains("other plugins"), "{refused}");
    }
}
