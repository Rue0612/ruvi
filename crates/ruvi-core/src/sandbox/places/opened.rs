//! The open file of a [`Place`], which a service's sandboxes mount.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use super::{Place, Refused};

impl Place {
    /// Opens `real` without following any link in it. `None` when nothing is
    /// there.
    pub(in crate::sandbox) fn find(real: &Path) -> Result<Option<Self>, Refused> {
        let place = Self::open(real, false)?;
        Ok(place.id.is_some().then_some(place))
    }

    /// The file itself, kept open since the check.
    pub(in crate::sandbox) fn file(&self) -> Option<&Arc<File>> {
        self.open.as_ref()
    }
}
