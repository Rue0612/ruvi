//! The control group that limits one start of a plugin (decision 0144).

use std::ffi::{OsStr, OsString};

use ruvi_core::sandbox::{Limits, Scope, limiter};
use tokio::task::spawn_blocking;

use super::launch::Launch;

/// The limits of one start, or why it has none.
#[derive(Clone, Debug)]
pub(super) struct Group {
    scope: Option<Scope>,
    limits: Limits,
    /// What the user should know when the system can't set limits.
    pub(super) warning: Option<String>,
}

impl Group {
    /// The one for `launch`. The first of this process tries systemd.
    pub(super) async fn of(launch: &Launch) -> Self {
        let mut group = Self::without(launch.limits);
        if !launch.sandbox.as_ref().is_some_and(|s| s.is_limited) {
            return group;
        }
        match spawn_blocking(limiter).await {
            Ok(Ok(limiter)) => {
                group.scope = Some(limiter.scope(&launch.name, launch.limits, &launch.env));
            }
            Ok(Err(why)) => group.warn(why),
            Err(err) => group.warn(&err.to_string()),
        }
        group
    }

    /// One that sets no limit.
    pub(super) const fn without(limits: Limits) -> Self {
        Self {
            scope: None,
            limits,
            warning: None,
        }
    }

    fn warn(&mut self, why: &str) {
        self.warning = Some(format!(
            "runs without a limit of memory and processor: {why} (`:help plugin-limits`)"
        ));
    }

    /// The command that runs `line` with these limits.
    pub(super) fn wrap(&self, line: Vec<OsString>) -> Vec<OsString> {
        match &self.scope {
            Some(scope) => scope.wrap(line),
            None => line,
        }
    }

    /// The variable that this command needs.
    pub(super) fn var(&self) -> Option<(&'static str, &OsStr)> {
        self.scope.as_ref().map(Scope::var)
    }

    /// What the plugin, which has ended, did when it went over its memory.
    pub(super) async fn exceeded(self) -> Option<String> {
        let scope = self.scope?;
        let ran_out = spawn_blocking(move || scope.ran_out_of_memory()).await;
        ran_out.unwrap_or_default().then(|| self.limits.exceeded())
    }
}
