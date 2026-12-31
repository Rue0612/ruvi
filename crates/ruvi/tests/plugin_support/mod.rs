//! A plugin in `sh` that a real plugin host runs.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ruvi_core::plugin_api::Capability;
use ruvi_core::sandbox::ProjectRoot;
use ruvi_protocols::plugin::CommandRunParams;
use ruvi_protocols::plugin_host::{HostEvent, HostOptions, Launch, PluginDef, PluginHost};

/// How long the plugin may take to answer.
const ANSWER_LIMIT: Duration = Duration::from_secs(10);
/// Pause between polls of the host.
const POLL_EVERY: Duration = Duration::from_millis(10);
const NAME: &str = "demo";

/// Answers `initialize` and `shutdown`. For `command/run` it does `ON_RUN`,
/// which answers with `say`.
const SCRIPT: &str = r#"
send() { printf 'Content-Length: %d\r\n\r\n%s' "${#1}" "$1"; }
say() { send "{\"jsonrpc\":\"2.0\",\"id\":$id,\"error\":{\"code\":-32000,\"message\":\"$1\"}}"; }
while true; do
  len=0
  while IFS= read -r line; do
    line=$(printf '%s' "$line" | tr -d '\r')
    [ -z "$line" ] && break
    case "$line" in Content-Length:*) len=${line#*: } ;; esac
  done
  [ "$len" -gt 0 ] || exit 0
  MSG=$(head -c "$len")
  id=$(printf '%s' "$MSG" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$MSG" in
    *'"method":"initialize"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":{\"protocolVersion\":1}}" ;;
    *'"method":"command/run"'*)
      ON_RUN ;;
    *'"method":"shutdown"'*)
      send "{\"jsonrpc\":\"2.0\",\"id\":$id,\"result\":null}" ;;
    *'"method":"exit"'*) exit 0 ;;
  esac
done
"#;

/// The plugin and the host that runs it.
pub struct ShellPlugin {
    pub host: PluginHost,
    /// What the user was told.
    pub notices: Vec<String>,
    _dir: tempfile::TempDir,
}

impl ShellPlugin {
    /// One that does `on_run`, with the arguments `args` and what `change` sets.
    pub fn new(on_run: &str, args: &[String], change: impl FnOnce(&mut Launch)) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let folder = |name: &str| -> PathBuf {
            let path = dir.path().join(name);
            std::fs::create_dir(&path).expect("mkdir");
            path
        };
        let (source, project) = (folder("source"), folder("project"));
        std::fs::write(source.join("run.sh"), SCRIPT.replace("ON_RUN", on_run)).expect("write");
        let mut command = vec!["sh".to_owned(), "run.sh".to_owned()];
        command.extend_from_slice(args);
        let mut launch = Launch {
            name: NAME.to_owned(),
            command,
            cwd: source,
            data_dir: dir.path().join("data"),
            root: Some(ProjectRoot::new(&project)),
            // A shell plugin runs `sed`, `tr` and `head`.
            granted: vec![Capability::Exec],
            ..Launch::default()
        };
        change(&mut launch);
        let mut host = PluginHost::new(HostOptions::default(), Arc::new(|| {}));
        host.register(PluginDef {
            launch,
            activation_events: BTreeSet::default(),
            missing: Vec::new(),
        });
        Self {
            host,
            notices: Vec::new(),
            _dir: dir,
        }
    }

    /// Runs its command and returns its answer, or why there is none.
    pub fn run(&mut self) -> String {
        self.host.run_command(
            NAME,
            CommandRunParams {
                name: "Demo".to_owned(),
                args: String::new(),
                range: None,
            },
        );
        let mut answer = None;
        self.poll_until(|event| {
            if let HostEvent::CommandFinished { result, .. } = event {
                answer = Some(result.clone());
            }
            answer.is_some()
        });
        answer
            .expect("an answer")
            .expect_err("the plugin answers with an error")
    }

    /// Takes the host's events until one is `done`, or for too long.
    pub fn poll_until(&mut self, mut done: impl FnMut(&HostEvent) -> bool) {
        let end = Instant::now() + ANSWER_LIMIT;
        while Instant::now() < end {
            let mut found = false;
            for event in self.host.poll() {
                if let HostEvent::Notice { message, .. } = &event {
                    self.notices.push(message.clone());
                }
                found |= done(&event);
            }
            if found {
                return;
            }
            std::thread::sleep(POLL_EVERY);
        }
    }
}
