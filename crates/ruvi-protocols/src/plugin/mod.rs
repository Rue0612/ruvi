//! The external plugin protocol, version [`PROTOCOL_VERSION`] (T7.1).
//!
//! A plugin is a separate program, written in any language. Ruvi starts it
//! with its stdin and stdout connected to Ruvi and speaks **JSON-RPC 2.0**
//! over the same `Content-Length` framing as LSP ([`crate::codec`],
//! [`crate::jsonrpc`]). The plugin's stderr goes to Ruvi's log.
//!
//! This module re-exports the canonical wire types, method names, and error
//! codes from [`ruvi_plugin_sdk::protocol`] and defines the host-side
//! permission table ([`Access`], [`plugin_method_access`], [`PLUGIN_METHODS`]).
//! The full description, with examples, is `:help plugin-api`
//! (`crates/ruvi/docs/plugin-api.md`); keep both in step.
//!
//! # Life cycle
//!
//! 1. Ruvi → plugin `initialize` ([`InitializeParams`] → [`InitializeResult`]).
//! 2. Ruvi → plugin `initialized` (notification). The plugin may now call Ruvi.
//! 3. Calls in both directions.
//! 4. Ruvi → plugin `shutdown` (request), then `exit` (notification).
//!
//! # Permissions
//!
//! Every plugin → Ruvi method but `log` needs one or more [`Capability`]s ([`plugin_method_access`]).
//! Ruvi answers a call the plugin was not granted with
//! [`PERMISSION_DENIED`] and an unknown method with
//! [`crate::jsonrpc::error_codes::METHOD_NOT_FOUND`].
//!
//! # Positions
//!
//! Lines and columns are 0-based. A column counts Unicode scalar values
//! (`char`s), not bytes or UTF-16 units, so every language can index a line
//! without extra work.

pub use ruvi_plugin_sdk::protocol::*;

/// What a plugin → Ruvi method needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Every plugin may call it.
    Open,
    /// Only a plugin that has a service and a `[plugin.<name>.service]`
    /// section in the user's `config.toml`, which the host checks.
    Service,
    /// Only a plugin granted every capability in this slice.
    Needs(&'static [Capability]),
    /// A plugin granted every capability in `all` may call it on anything;
    /// one granted only `owned` may call it on what it owns (the transcript
    /// buffer of a tab it opened, decision 0022), which the host checks.
    Scoped {
        /// Capabilities that allow any target.
        all: &'static [Capability],
        /// Capabilities that allow the plugin's own targets.
        owned: &'static [Capability],
    },
}

/// The permission a plugin → Ruvi method needs; `None` for an unknown method.
///
/// This table is the single place that maps methods to permissions; the host
/// checks it before it looks at the parameters.
#[must_use]
pub fn plugin_method_access(method: &str) -> Option<Access> {
    use methods as m;
    const UI: &[Capability] = &[Capability::Ui];
    const UI_AND_PROJECT_READ: &[Capability] = &[Capability::Ui, Capability::ProjectRead];
    const EDITOR_READ: &[Capability] = &[Capability::EditorRead];
    const HELP_READ: &[Capability] = &[Capability::HelpRead];
    const UI_AND_EDITOR_READ: &[Capability] = &[Capability::Ui, Capability::EditorRead];
    const EDITOR_WRITE: &[Capability] = &[Capability::EditorWrite];
    const REVIEW: &[Capability] = &[Capability::Review];
    const REVIEW_AND_PROJECT_READ: &[Capability] = &[Capability::Review, Capability::ProjectRead];
    const OPEN_LINKS: &[Capability] = &[Capability::OpenLinks];
    const PULL_REQUESTS: &[Capability] = &[Capability::PullRequests];
    const PACKAGES_READ: &[Capability] = &[Capability::PackagesRead];
    const PACKAGES_WRITE: &[Capability] = &[Capability::PackagesWrite];

    let access = match method {
        m::LOG => Access::Open,
        m::UI_OPEN
        | m::UI_UPDATE
        | m::UI_CLOSE
        | m::UI_NOTIFY
        | m::UI_CONFIRM
        | m::UI_FLOW_OPEN
        | m::UI_FLOW_UPDATE
        | m::UI_FLOW_FOCUS
        | m::UI_FLOW_CLOSE
        | m::UI_INPUT_OPEN
        | m::UI_INPUT_CLOSE
        | m::COMMAND_REGISTER
        | m::TAB_OPEN
        | m::TAB_FOCUS
        | m::CHAT_APPEND
        | m::CHAT_WRITE
        | m::CHAT_UPDATE
        | m::CHAT_PENDING
        | m::CHAT_PLACE
        | m::UI_PENDING
        | m::HOME_UPDATE
        | m::HOME_CLOSE
        | m::UI_INPUT_RESTORE
        | m::UI_INPUT_SUBJECT
        | m::UI_INPUT_STATUS => Access::Needs(UI),
        m::EDITOR_OPEN => Access::Needs(UI_AND_PROJECT_READ),
        m::EDITOR_STATE | m::EDITOR_TEXT | m::EDITOR_SUBSCRIBE | m::EDITOR_DIAGNOSTICS => {
            Access::Needs(EDITOR_READ)
        }
        // It points at lines, so it needs to be able to read them.
        m::EDITOR_DIAGNOSTICS_SET => Access::Needs(UI_AND_EDITOR_READ),
        m::HELP_TOPICS | m::HELP_KEYS => Access::Needs(HELP_READ),
        m::EDITOR_EDIT => Access::Needs(EDITOR_WRITE),
        m::EDITOR_STREAM_OPEN | m::EDITOR_STREAM_WRITE | m::EDITOR_STREAM_CLOSE => Access::Scoped {
            all: EDITOR_WRITE,
            owned: UI,
        },
        // They load the project files they name.
        m::REVIEW_PROPOSE | m::REVIEW_UPDATE => Access::Needs(REVIEW_AND_PROJECT_READ),
        m::REVIEW_FOCUS => Access::Needs(REVIEW),
        m::BROWSER_OPEN => Access::Needs(OPEN_LINKS),
        m::PULL_REQUEST_BROWSE => Access::Needs(PULL_REQUESTS),
        m::SERVICE_START => Access::Service,
        m::PACKAGES_LIST => Access::Needs(PACKAGES_READ),
        m::PACKAGES_RUN => Access::Needs(PACKAGES_WRITE),
        _ => return None,
    };
    Some(access)
}

/// Every plugin → Ruvi method, for docs and tests.
pub const PLUGIN_METHODS: &[&str] = &[
    methods::UI_OPEN,
    methods::UI_UPDATE,
    methods::UI_CLOSE,
    methods::UI_NOTIFY,
    methods::UI_CONFIRM,
    methods::UI_FLOW_OPEN,
    methods::UI_FLOW_UPDATE,
    methods::UI_FLOW_FOCUS,
    methods::UI_FLOW_CLOSE,
    methods::UI_INPUT_OPEN,
    methods::UI_INPUT_CLOSE,
    methods::COMMAND_REGISTER,
    methods::EDITOR_STATE,
    methods::EDITOR_TEXT,
    methods::EDITOR_OPEN,
    methods::EDITOR_DIAGNOSTICS,
    methods::EDITOR_DIAGNOSTICS_SET,
    methods::HELP_TOPICS,
    methods::HELP_KEYS,
    methods::EDITOR_EDIT,
    methods::EDITOR_SUBSCRIBE,
    methods::EDITOR_STREAM_OPEN,
    methods::EDITOR_STREAM_WRITE,
    methods::EDITOR_STREAM_CLOSE,
    methods::REVIEW_PROPOSE,
    methods::REVIEW_UPDATE,
    methods::REVIEW_FOCUS,
    methods::TAB_OPEN,
    methods::TAB_FOCUS,
    methods::BROWSER_OPEN,
    methods::PULL_REQUEST_BROWSE,
    methods::SERVICE_START,
    methods::CHAT_APPEND,
    methods::CHAT_WRITE,
    methods::CHAT_UPDATE,
    methods::CHAT_PENDING,
    methods::CHAT_PLACE,
    methods::UI_PENDING,
    methods::HOME_UPDATE,
    methods::HOME_CLOSE,
    methods::UI_INPUT_RESTORE,
    methods::UI_INPUT_SUBJECT,
    methods::UI_INPUT_STATUS,
    methods::PACKAGES_LIST,
    methods::PACKAGES_RUN,
    methods::LOG,
];

#[cfg(test)]
mod tests;
