//! The part of [`Manager`] that installs plugin sidecars (decision 0025),
//! kept apart so `manager.rs` stays small.

use super::super::lock::Lockfile;
use super::super::plugin_manifest::{MANIFEST_NAME, PluginManifestFile};
use super::super::plugins::{self, PluginSpec};
use super::super::programs::{self, Newest};
use super::super::sidecars::{self, SidecarSpec};
use super::{Kind, Manager, Outcome, ProgramRefresh, Report, installed_outcome};

impl Manager<'_> {
    /// Installs a plugin, then the sidecars its config lists, if the plugin
    /// is installed from that config's repository.
    pub(super) fn install_plugin_and_sidecars(
        &self,
        spec: &PluginSpec,
        lock: &Lockfile,
        newest: bool,
        refresh: ProgramRefresh,
        report: &mut Report,
        on_progress: &mut dyn FnMut(Kind, &str),
    ) {
        self.install_plugin(spec, lock, newest, report, on_progress);
        let Some(installed) = self.plugin_manifest(&spec.name) else {
            return;
        };
        if installed.url != spec.url {
            return;
        }
        let source = plugins::source_dir(&self.dirs.plugins, &spec.name);
        if !source.join(MANIFEST_NAME).is_file() {
            return;
        }
        let decl = match PluginManifestFile::load(&source, &spec.name) {
            Ok(file) => file.sidecars,
            Err(e) => {
                report.push(Kind::Plugin, &spec.name, Outcome::Failed(e));
                return;
            }
        };
        let Some(decl) = decl else {
            return;
        };
        for found in sidecars::sidecar_specs(spec, &decl) {
            match found {
                Ok(sidecar) => {
                    self.install_sidecar(&sidecar, lock, newest, report, on_progress);
                    self.install_program(&sidecar, refresh, report, on_progress);
                }
                Err(e) => report.push(Kind::Plugin, &spec.name, Outcome::Failed(e)),
            }
        }
    }

    fn install_sidecar(
        &self,
        spec: &SidecarSpec,
        lock: &Lockfile,
        newest: bool,
        report: &mut Report,
        on_progress: &mut dyn FnMut(Kind, &str),
    ) {
        let root = sidecars::sidecars_root(&self.dirs.plugins);
        let label = spec.label();
        let installed = sidecars::read_installed(&root, &spec.plugin, &spec.name);
        let locked = lock.sidecar(&spec.plugin, &spec.name);
        let current = installed.as_ref().is_some_and(|m| {
            !newest
                && m.url == spec.url
                && plugins::satisfies(&spec.version, &m.version)
                && locked.is_none_or(|l| {
                    l.url != spec.url
                        || !plugins::satisfies(&spec.version, &l.version)
                        || l.rev == m.rev
                })
        });
        if let (Some(m), true) = (&installed, current) {
            report.push(Kind::Plugin, &label, Outcome::UpToDate(m.version.clone()));
            return;
        }
        on_progress(Kind::Plugin, &label);
        let from = installed.as_ref().map(|m| m.version.clone());
        let locked_plugin = locked.map(super::super::lock::LockedSidecar::as_plugin);
        let result = plugins::resolve(&spec.as_plugin_spec(), locked_plugin.as_ref(), newest)
            .and_then(|resolved| {
                if installed
                    .as_ref()
                    .is_some_and(|m| m.url == spec.url && m.rev == resolved.rev)
                {
                    return Ok(None);
                }
                sidecars::install_sidecar(&root, spec, &resolved, locked).map(Some)
            });
        let outcome = match result {
            Ok(Some(m)) => installed_outcome(from, m.version),
            Ok(None) => Outcome::UpToDate(from.unwrap_or_default()),
            Err(e) => Outcome::Failed(e),
        };
        report.push(Kind::Plugin, &label, outcome);
    }

    /// Installs the newest version of the program that an installed sidecar
    /// runs, if it declares one (decision 0058).
    fn install_program(
        &self,
        spec: &SidecarSpec,
        refresh: ProgramRefresh,
        report: &mut Report,
        on_progress: &mut dyn FnMut(Kind, &str),
    ) {
        let sidecars = sidecars::sidecars_root(&self.dirs.plugins);
        if !spec.download || sidecars::read_installed(&sidecars, &spec.plugin, &spec.name).is_none()
        {
            return;
        }
        let (decl, source) = match programs::declared(&self.dirs.plugins, spec) {
            Ok(Some(found)) => found,
            Ok(None) => return,
            Err(e) => return report.push(Kind::Plugin, &spec.label(), Outcome::Failed(e)),
        };
        let label = format!("{}/{}", spec.label(), decl.executable);
        let root = programs::programs_root(&self.dirs.plugins);
        let installed = programs::read_installed(&root, &spec.plugin, &spec.name);
        let current = installed.as_ref().is_some_and(|m| {
            refresh == ProgramRefresh::IfMissing
                && m.url == decl.url
                && m.executable == decl.executable
                && programs::executable_path(&root, &spec.plugin, &spec.name, &decl.executable)
                    .is_file()
        });
        if let (Some(m), true) = (&installed, current) {
            report.push(Kind::Plugin, &label, Outcome::UpToDate(m.version.clone()));
            return;
        }
        on_progress(Kind::Plugin, &label);
        let from = installed.map(|m| m.version);
        let outcome = match programs::install_newest(&root, spec, &decl, &source) {
            Ok(Newest::Installed(m)) => installed_outcome(from, m.version),
            Ok(Newest::Kept(version)) => Outcome::UpToDate(version),
            Err(e) => Outcome::Failed(e),
        };
        report.push(Kind::Plugin, &label, outcome);
    }
}
