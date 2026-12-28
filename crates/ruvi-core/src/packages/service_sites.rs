//! The sites that a service reaches, and the folders that have a say in it.

use std::collections::BTreeSet;

use super::{ServiceAccess, ServiceRequest};
use crate::packages::PackageError;
use crate::packages::plugins::{PluginSpec, ResolvedPluginSpec};
use crate::sandbox::{GitDirs, ProjectRoot};
use crate::site::{Site, granted_sites};

impl ServiceAccess {
    /// The folders it reaches and what `spec` gives there: the one in the
    /// window, those inside the project with an entry of their own, and the
    /// repository of a linked worktree.
    pub(super) fn folders_given(
        &self,
        spec: &PluginSpec,
        opened: &ProjectRoot,
    ) -> Vec<(ProjectRoot, ResolvedPluginSpec)> {
        let git = self.git.as_ref();
        let common = git.map(|git| ProjectRoot::new(&git.common));
        let folders = std::iter::once(opened.clone()).chain(common);
        let given = folders.map(|folder| {
            let given = spec.resolved_for_project(&folder);
            (folder, given)
        });
        let mut roots = vec![self.project.real()];
        // Its Git data has what is in every folder of the repository.
        roots.extend(git.map(GitDirs::repository));
        let inside = roots.iter().flat_map(|root| spec.resolved_inside(root));
        given.chain(inside).collect()
    }

    /// Which of its sites `request`, with a newer `spec`, still gives in every
    /// folder it reaches. None when the user turned the service off or a list
    /// is wrong.
    #[must_use]
    pub fn sites_left(&self, request: &ServiceRequest) -> BTreeSet<Site> {
        let project = &self.project;
        let own = (project.clone(), request.spec.resolved_for_project(project));
        let mut left = self.sites.clone();
        for (folder, given) in self
            .folders_given(request.spec, request.opened)
            .into_iter()
            .chain([own])
        {
            let sites = service_sites(request, &folder, &given).unwrap_or_default();
            left.retain(|site| given.service.is_some() && sites.contains(site));
        }
        left
    }
}

/// The sites that a service reaches in `folder`, where the user gives the
/// plugin what is `resolved`.
pub(super) fn service_sites(
    request: &ServiceRequest,
    folder: &ProjectRoot,
    resolved: &ResolvedPluginSpec,
) -> Result<BTreeSet<Site>, PackageError> {
    let mut sites = granted_sites(request.sites, &resolved.sites);
    if let Some(key) = request.sidecars {
        sites.extend(request.spec.sidecar_sites(key, folder)?);
    }
    Ok(sites)
}
