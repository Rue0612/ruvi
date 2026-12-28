//! What a window asks the process, after its hello: one request for each
//! connection, and one answer.
//!
//! Nothing here says what a service may do. The process reads that from the
//! user's files, so a request only says which plugin, where and for whom.

use std::ffi::OsString;
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use ruvi_core::sandbox::ProjectRoot;
use ruvi_protocols::plugin::ServiceStartResult;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// The most a request or an answer may be: room for all the variables.
pub(super) const MAX_LINE_BYTES: usize = 4 * 1024 * 1024;

/// Any bytes: a path or a variable need not be text.
pub(super) type Bytes = Vec<u8>;

/// The one line a window says after its hello.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", deny_unknown_fields)]
pub(super) enum Request {
    /// Make sure that the service runs.
    #[serde(rename = "service/start")]
    Start(StartParams),
    /// End the plugin's services in every project, and start none while this
    /// connection is open.
    #[serde(rename = "service/hold")]
    Hold {
        /// Its name.
        plugin: String,
    },
}

/// The parameters of [`Request::Start`].
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct StartParams {
    pub plugin: String,
    /// The folder open in the window, as the user opened it.
    pub opened: Bytes,
    /// Its real path when the window opened it.
    pub real: Bytes,
    /// The links that led the user there. They are told and not looked up
    /// again: a plugin that made one can have changed it since.
    pub links: Vec<Bytes>,
    /// Whether one of them was a plugin's.
    pub by_plugin: bool,
    /// Whether the window knew all of the way there.
    pub way_is_known: bool,
    /// The variables that plugins get, and those the plugin's table names.
    pub env: Vec<(Bytes, Bytes)>,
}

impl StartParams {
    pub(super) fn new(
        plugin: &str,
        opened: &ProjectRoot,
        env: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> Self {
        let bytes = |path: &Path| path.as_os_str().as_bytes().to_vec();
        let env = env.into_iter();
        Self {
            plugin: plugin.to_owned(),
            opened: bytes(opened.path()),
            real: bytes(opened.real()),
            links: opened.links().iter().map(|link| bytes(link)).collect(),
            by_plugin: opened.chosen_by_plugin(),
            way_is_known: opened.way_is_known(),
            env: env.map(|(k, v)| (k.into_vec(), v.into_vec())).collect(),
        }
    }

    /// The folder, as the window opened it.
    ///
    /// # Errors
    /// When one of its paths isn't a full one.
    pub(super) fn project(&self) -> Result<ProjectRoot, String> {
        let path = |bytes: &Bytes| {
            let path = PathBuf::from(OsString::from_vec(bytes.clone()));
            let is_full = path.is_absolute();
            is_full
                .then_some(path)
                .ok_or("the project has no full path")
        };
        let links = self.links.iter().map(path).collect::<Result<_, _>>()?;
        let (opened, real) = (path(&self.opened)?, path(&self.real)?);
        Ok(ProjectRoot::opened_elsewhere(
            opened,
            real,
            links,
            self.by_plugin,
            self.way_is_known,
        ))
    }

    pub(super) fn env(&self) -> Vec<(OsString, OsString)> {
        let text = |bytes: &Bytes| OsString::from_vec(bytes.clone());
        let env = self.env.iter();
        env.map(|(name, value)| (text(name), text(value))).collect()
    }
}

/// The answer to a [`Request`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Reply {
    /// The service runs and takes connections.
    Runs(ServiceStartResult),
    /// None of the plugin's services runs, nor will while the window waits.
    Held,
    /// It wasn't done, for the reason the user reads.
    Refused(String),
}

/// Sends `message` as one line.
pub(super) fn send(mut stream: &UnixStream, message: &impl Serialize) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    stream.write_all(&line)
}

/// Reads one line, for as long as the stream's own limit.
pub(super) fn receive<T: DeserializeOwned>(stream: &UnixStream) -> io::Result<T> {
    let mut line = Vec::new();
    let mut reader = BufReader::new(stream).take(MAX_LINE_BYTES as u64);
    reader.read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(serde_json::from_slice(&line)?)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    /// Why: the process must not think better of a project than the window did,
    /// which saw the links before a plugin could change them.
    #[test]
    fn a_project_arrives_as_the_window_opened_it() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().canonicalize().unwrap();
        std::fs::create_dir(base.join("project")).unwrap();
        std::fs::create_dir(base.join("data")).unwrap();
        symlink(base.join("project"), base.join("data/link")).unwrap();
        symlink("loop", base.join("loop")).unwrap();
        let plain = ProjectRoot::new(&base.join("project"));
        let linked = ProjectRoot::new(&base.join("data/link"));
        let linked = linked.checked_against(&[base.join("data")]);
        let far = plain.clone().opened_from(&base.join("loop"), true);
        assert!(linked.chosen_by_plugin() && !far.way_is_known());
        for opened in [plain, linked, far] {
            let line = serde_json::to_vec(&StartParams::new("demo", &opened, [])).unwrap();
            let params: StartParams = serde_json::from_slice(&line).unwrap();
            assert_eq!(params.project().unwrap(), opened);
        }
    }
}
