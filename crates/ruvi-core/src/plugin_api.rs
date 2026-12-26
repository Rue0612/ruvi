//! Shared vocabulary of the external plugin API (T7.1/T7.2).
//!
//! External plugins are separate programs that talk to Ruvi over JSON-RPC on
//! stdio (see `ruvi_protocols::plugin` and `:help plugin-api`). This module
//! re-exports the protocol version, [`Capability`] permissions, and editor
//! event names from [`ruvi_plugin_sdk::protocol`], and defines the host-only
//! [`Grants`] permission resolver.
//!
//! Plugins are **secure by default**: a plugin can only use what its manifest
//! asks for *and* the user allowed in its `[plugin.<name>]` table. Everything else
//! is refused.

use std::collections::BTreeSet;

pub use ruvi_plugin_sdk::protocol::{
    Capability, EVENT_NAMES, PROTOCOL_VERSION, STATE_EVENT_NAMES, UnknownCapability,
};

/// What a plugin may do: the capabilities it asked for that the user allowed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grants {
    /// Asked for and allowed.
    pub granted: BTreeSet<Capability>,
    /// Asked for but not allowed. Ruvi tells the user, and calls that need
    /// one of these fail with a permission error.
    pub missing: BTreeSet<Capability>,
}

impl Grants {
    /// Intersects what the manifest `requested` with what the user `allowed`.
    ///
    /// A capability the user allowed but the plugin never asked for is not
    /// granted: a plugin cannot gain a permission by asking for it later.
    #[must_use]
    pub fn resolve(requested: &[Capability], allowed: &[Capability]) -> Self {
        let allowed: BTreeSet<Capability> = allowed.iter().copied().collect();
        let (granted, missing) = requested.iter().partition(|c| allowed.contains(c));
        Self { granted, missing }
    }

    /// Whether the plugin may use `capability`.
    #[must_use]
    pub fn allows(&self, capability: Capability) -> bool {
        self.granted.contains(&capability)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_through_from_str() {
        for c in Capability::ALL {
            assert_eq!(c.name().parse::<Capability>(), Ok(c));
            assert_eq!(c.to_string(), c.name());
            assert_ne!(c.describe(), "");
        }
        assert!("root".parse::<Capability>().is_err());
    }

    #[test]
    fn grants_only_what_was_both_requested_and_allowed() {
        let g = Grants::resolve(
            &[Capability::Ui, Capability::PackagesWrite],
            &[Capability::Ui, Capability::Network],
        );
        assert!(g.allows(Capability::Ui));
        assert!(
            !g.allows(Capability::Network),
            "allowed but never requested"
        );
        assert!(!g.allows(Capability::PackagesWrite));
        assert_eq!(
            g.missing.into_iter().collect::<Vec<_>>(),
            [Capability::PackagesWrite]
        );
    }

    #[test]
    fn nothing_is_granted_by_default() {
        let g = Grants::resolve(&Capability::ALL, &[]);
        assert!(g.granted.is_empty());
        assert_eq!(g.missing.len(), Capability::ALL.len());
    }
}
