//! Where Ruvi has no plugin sandbox, no plugin with sites starts
//! (decision 0057).

use std::path::PathBuf;

use ruvi_core::sandbox::{Unsandboxed, refuse_sites};

use super::launch::Launch;
use super::session::StartError;
use crate::site_filter::OnDenied;

/// Never built here.
#[derive(Debug)]
pub(super) enum SiteGate {}

impl SiteGate {
    pub fn open(launch: &Launch, _on_denied: Option<OnDenied>) -> Result<Option<Self>, StartError> {
        if launch.sites.is_none() {
            return Ok(None);
        }
        let reason = refuse_sites(None, Unsandboxed::current()).unwrap_or_default();
        Err(StartError::Sandbox(reason))
    }

    pub fn socket(&self) -> PathBuf {
        match *self {}
    }
}
