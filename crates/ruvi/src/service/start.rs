//! Starting a service, once for all the windows of the user.

use std::process::Child;
use std::time::Instant;

use ruvi_core::packages::PackageError;
use ruvi_core::packages::manager::Manager;
use ruvi_core::packages::services::{Service, installed};
use ruvi_protocols::plugin::{ServiceStartResult, ServiceState};

use super::launch::{kill, program_name};
use super::{POLL_EVERY, Question, Services, Start, socket};
use crate::config::{ensure_secure_dir, write_secure_file};

impl Services {
    /// Makes sure that the service of `plugin` runs. `env` names the variables
    /// it gets besides the ones every plugin gets.
    ///
    /// # Errors
    /// Why it doesn't run, for the user.
    pub fn start(&self, plugin: &str, env: &[String]) -> Result<Start, String> {
        let _turn = self.turn(plugin)?;
        // Read again on every start: the user may have changed the plugin
        // since they were asked.
        let service = installed(&self.paths.plugins_dir(), plugin)
            .map_err(|err| err.to_string())?
            .ok_or("its ruvi-plugin.toml has no [service]")?;
        if self.answers(plugin, &service)? {
            return Ok(self.ready(plugin, &service, ServiceState::Running));
        }
        if !self.is_allowed(plugin, &service.url) {
            return Ok(Start::Ask(Question {
                program: program_name(&service.command),
                url: service.url,
            }));
        }
        self.remember(plugin, &service.version)?;
        self.prune(plugin);
        self.clear_log(plugin)?;
        let child = self.spawn(plugin, &service.command, env)?;
        let state = self.wait_for_answer(plugin, &service, child)?;
        Ok(self.ready(plugin, &service, state))
    }

    pub(super) fn answers(&self, plugin: &str, service: &Service) -> Result<bool, String> {
        socket::answers(&self.paths.plugin_data_dir(plugin).join(&service.socket))
    }

    fn ready(&self, plugin: &str, service: &Service, state: ServiceState) -> Start {
        // Without a record the user started it by hand: of what version, only
        // they know.
        let started = std::fs::read_to_string(self.started_file(plugin)).ok();
        Start::Ready(ServiceStartResult {
            state,
            update_pending: started.is_some_and(|version| version != service.version),
        })
    }

    fn remember(&self, plugin: &str, version: &str) -> Result<(), String> {
        let path = self.started_file(plugin);
        path.parent()
            .map_or(Ok(()), ensure_secure_dir)
            .and_then(|()| write_secure_file(&path, version.as_bytes()))
            .map_err(|err| format!("cannot write {}: {err}", path.display()))
    }

    /// Deletes the versions nothing runs any more. When it can't, the next
    /// start does.
    fn prune(&self, plugin: &str) {
        let dirs = crate::packages::dirs(&self.paths);
        let (grammars, servers) = Default::default();
        let pruned = Manager::open(&dirs, &grammars, &servers, false)
            .and_then(|manager| manager.prune_services(plugin, &[]));
        match pruned {
            Ok(()) | Err(PackageError::Busy) => {}
            Err(err) => tracing::warn!(target: "ruvi::plugin", "{plugin}: {err}"),
        }
    }

    /// Waits until the started service answers, and ends it when it doesn't.
    fn wait_for_answer(
        &self,
        plugin: &str,
        service: &Service,
        mut child: Child,
    ) -> Result<ServiceState, String> {
        let name = program_name(&service.command);
        let end = Instant::now() + self.limits.answer;
        loop {
            let ended = child.try_wait().map_err(|err| err.to_string())?;
            let answers = match self.answers(plugin, service) {
                Ok(answers) => answers,
                Err(err) => {
                    kill(child);
                    return Err(err);
                }
            };
            if answers {
                // One that ended found another at work, started by hand.
                return Ok(if ended.is_some() {
                    ServiceState::Running
                } else {
                    reap(child);
                    ServiceState::Started
                });
            }
            if let Some(status) = ended {
                return Err(self.explain(plugin, &format!("{name} ended right away ({status})")));
            }
            if Instant::now() >= end {
                kill(child);
                let seconds = self.limits.answer.as_secs();
                let what = format!("{name} did not answer in {seconds} s, so Ruvi ended it");
                return Err(self.explain(plugin, &what));
            }
            std::thread::sleep(POLL_EVERY);
        }
    }
}

/// Waits for `child` in the background, so that no zombie stays when it ends
/// before Ruvi.
pub(crate) fn reap(mut child: Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}
