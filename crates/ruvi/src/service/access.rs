//! What a service is and may do in one project, from the user's files alone:
//! `config.toml` and the installed manifest.

#[cfg(target_os = "linux")]
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use ruvi_core::packages::plugin_manifest::PluginManifestFile;
use ruvi_core::packages::plugins::{PluginSpec, source_dir};
use ruvi_core::packages::service_access::{ServiceAccess, ServiceRequest};
use ruvi_core::packages::services::{Service, installed};
#[cfg(target_os = "linux")]
use ruvi_core::sandbox::SandboxPolicy;
use ruvi_core::sandbox::{OwnFiles, ProjectRoot};
use ruvi_core::site::Site;
#[cfg(target_os = "linux")]
use ruvi_core::site::blocked_sites_message;

use super::Services;
use crate::config::RuviConfig;
#[cfg(target_os = "linux")]
use crate::external_plugins::confirm::sanitize_line;
use crate::external_plugins::own_files;
use crate::services_process::socket_folders;

/// An installed service and what it may do in one project. Elsewhere than on
/// Linux nothing starts it, so only its access counts.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    #[cfg(target_os = "linux")]
    pub service: Service,
    pub access: ServiceAccess,
    #[cfg(target_os = "linux")]
    parts: Parts,
}

/// What a [`ServiceRequest`] borrows.
#[derive(Clone, Debug)]
struct Parts {
    spec: PluginSpec,
    opened: ProjectRoot,
    sites: Vec<Site>,
    sidecars: Vec<String>,
    plugins_dir: PathBuf,
    data_dir: PathBuf,
    private: Vec<PathBuf>,
    own_files: OwnFiles,
    path_var: Option<OsString>,
    home: Option<PathBuf>,
    config_home: Option<PathBuf>,
}

impl Parts {
    /// Calls `with` with everything a service's access is resolved from.
    fn request<T>(&self, service: &Service, with: impl FnOnce(&ServiceRequest) -> T) -> T {
        let private: Vec<&Path> = self.private.iter().map(PathBuf::as_path).collect();
        with(&ServiceRequest {
            spec: &self.spec,
            opened: &self.opened,
            program: &service.command.program,
            requested: &service.request,
            sites: &self.sites,
            sidecars: &self.sidecars,
            plugins_dir: &self.plugins_dir,
            data_dir: &self.data_dir,
            private: &private,
            own_files: &self.own_files,
            path_var: self.path_var.as_deref(),
            home: self.home.as_deref(),
            config_home: self.config_home.as_deref(),
        })
    }
}

impl Found {
    /// Makes what its sandbox needs to exist, and gives the sandbox's rules.
    ///
    /// # Errors
    /// Why it can't run, for the user.
    #[cfg(target_os = "linux")]
    pub(crate) fn prepare(&self) -> Result<SandboxPolicy, String> {
        let policy = self
            .parts
            .request(&self.service, |request| self.access.prepare(request));
        policy.map_err(|err| err.to_string())
    }

    /// Which of its sites `config` still gives it. It reads the project's
    /// disk, which can hang.
    #[cfg(target_os = "linux")]
    pub(crate) fn sites_left(&self, config: &RuviConfig) -> BTreeSet<Site> {
        let mut specs = config.plugin_specs().into_iter();
        let Some(spec) = specs.find(|spec| spec.name == self.parts.spec.name) else {
            return BTreeSet::new();
        };
        let parts = Parts {
            spec,
            ..self.parts.clone()
        };
        parts.request(&self.service, |request| self.access.sites_left(request))
    }

    /// Plugin name of this service.
    #[cfg(target_os = "linux")]
    pub(crate) fn plugin(&self) -> &str {
        &self.parts.spec.name
    }

    /// What to log about sites the service asked for (or started with) that
    /// are not in `allowed`.
    #[cfg(target_os = "linux")]
    pub(crate) fn blocked_sites(
        &self,
        config: Option<&RuviConfig>,
        allowed: &BTreeSet<Site>,
    ) -> Option<String> {
        let spec = config
            .and_then(|cfg| {
                cfg.plugin_specs()
                    .into_iter()
                    .find(|spec| spec.name == self.parts.spec.name)
            })
            .unwrap_or_else(|| self.parts.spec.clone());
        let mut requested = self.parts.sites.clone();
        for site in &self.access.sites {
            if !requested.contains(site) {
                requested.push(site.clone());
            }
        }
        let allowed: Vec<Site> = allowed.iter().cloned().collect();
        let table = spec.sites_table(Some(&self.access.project));
        blocked_sites_message(&spec.name, &requested, &allowed, &table)
    }

    /// File name of its program, for the user.
    #[cfg(target_os = "linux")]
    pub(crate) fn name(&self) -> String {
        let program = self.service.command.program.file_name().unwrap_or_default();
        sanitize_line(&program.to_string_lossy())
    }
}

impl Services {
    /// Finds the service of `plugin` for the folder `opened` in Ruvi, with the
    /// user's `$PATH`. It reads the project's disk, which can hang.
    ///
    /// # Errors
    /// Why it can't run there, for the user.
    pub(crate) fn find(
        &self,
        plugin: &str,
        opened: &ProjectRoot,
        path_var: Option<&OsStr>,
    ) -> Result<Found, String> {
        // Read again on every start: the user may have changed it since.
        let (config, warnings) = RuviConfig::load_for_reload_warnings(&self.paths)?;
        let specs = config.plugin_specs();
        let Some(spec) = specs.iter().find(|spec| spec.name == plugin) else {
            let why = warnings.first().map_or("", String::as_str);
            let missing = format!("config.toml has no [plugin.{plugin}] {why}");
            return Err(missing.trim_end().to_owned());
        };
        let plugins_dir = self.paths.plugins_dir();
        let service = installed(&plugins_dir, plugin)
            .map_err(|err| err.to_string())?
            .ok_or("its ruvi-plugin.toml has no [service]")?;
        let manifest = PluginManifestFile::load(&source_dir(&plugins_dir, plugin), plugin);
        let manifest = manifest.map_err(|err| err.to_string())?;
        let mut private = vec![self.paths.config_file(), self.paths.state_dir.clone()];
        private.extend(socket_folders(&self.paths));
        let names = specs.iter().map(|spec| spec.name.clone());
        let parts = Parts {
            spec: spec.clone(),
            opened: opened.clone(),
            sites: manifest.permissions.sites,
            sidecars: manifest.sidecars.unwrap_or_default().config,
            data_dir: self.paths.plugin_data_dir(plugin),
            private,
            own_files: own_files(&self.paths, names),
            path_var: path_var.map(OsStr::to_owned),
            home: std::env::var_os("HOME").map(PathBuf::from),
            config_home: std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
            plugins_dir,
        };
        ruvi_core::persistence::create_private_dir(&parts.data_dir)
            .map_err(|err| format!("cannot make {}: {err}", parts.data_dir.display()))?;
        let access = parts.request(&service, ServiceAccess::resolve);
        Ok(Found {
            access: access.map_err(|err| err.to_string())?,
            #[cfg(target_os = "linux")]
            service,
            #[cfg(target_os = "linux")]
            parts,
        })
    }
}
