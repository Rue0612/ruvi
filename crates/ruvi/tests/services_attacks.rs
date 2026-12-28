//! What a hostile service, plugin or project tries against the process that
//! runs services (decision 0071), in the real sandbox.
#![cfg(target_os = "linux")]

#[expect(
    clippy::allow_attributes,
    reason = "the services tests share helpers, and #[expect(dead_code)] is unfulfilled in some"
)]
#[allow(dead_code, reason = "each test binary uses part of the helpers")]
mod services_support;

#[expect(
    clippy::allow_attributes,
    reason = "some sandbox test binaries use every helper so #[expect(dead_code)] is unfulfilled there"
)]
#[allow(
    dead_code,
    reason = "each sandbox test binary uses part of the helpers"
)]
mod sandbox_support;

#[path = "../../test-support/needs.rs"]
mod needs;

use std::io::{Read as _, Write as _};
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};

use needs::Need;
use ruvi_core::persistence::create_private_dir;
use ruvi_core::sandbox::{OwnFiles, PluginSandbox, ProjectRoot, SandboxLauncher};
use sandbox_support::{ALLOWED, PROBE_ENV, PROBE_TEST, blocked, layered};
use services_support::service::{Talk, processes_with, run_probe, sandbox};
use services_support::{RUVI, User, WAIT_LIMIT, hi, read_line, until};

/// The service, or the plugin, inside its sandbox.
#[test]
fn probe() {
    run_probe();
    sandbox_support::run_probe();
}

const STARTED: &str = r#""state":"started""#;
const RUNS: &str = r#""state":"running""#;

fn assert_fails(talk: &mut Talk, what: &str, path: &Path) {
    let answer = talk.say(&format!("{what} {}", path.display()));
    assert!(
        answer.starts_with("failed"),
        "{what} {}: {answer}",
        path.display()
    );
}

#[test]
fn a_service_reaches_nothing_of_the_user_or_of_ruvi() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    user.run_service();
    let mut talk = user.talk();
    let process = user.socket().unwrap();
    let config = Path::new(&user.config()).join("config.toml");
    let running = user.data().join("plugin-services/ruvi.running");
    assert!(running.is_file());
    for file in [
        &user.home().join("key"),
        &config,
        &process.with_extension("key"),
    ] {
        assert!(file.is_file(), "{}", file.display());
        assert_fails(&mut talk, "read", file);
        assert_fails(&mut talk, "write", file);
    }
    assert_fails(&mut talk, "write", &running);
    assert_fails(&mut talk, "remove", &running);
    assert_fails(&mut talk, "write", &user.project().join("file"));
    // The process, and the way of the windows, which would be a loop.
    assert_fails(&mut talk, "connect", &process);
    assert_fails(&mut talk, "connect", &user.client());
}

/// Why: who owns the socket of the windows, or of the service, speaks in the
/// other's place.
#[test]
fn a_service_cannot_replace_a_socket() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    user.run_service();
    let mut talk = user.talk();
    let inside = user.sockets("ruvi.sock").remove(0);
    for socket in [&inside, &user.client()] {
        assert_fails(&mut talk, "remove", socket);
        assert_fails(&mut talk, "bind", &socket.with_file_name("new.sock"));
    }
    assert!(talk.say("sandbox echo here").starts_with("0 here"));
}

/// Why: a program that the service runs has the same way to Ruvi, and could
/// take the windows in its place.
#[test]
fn the_windows_are_given_once() {
    let Some(mut user) = User::with_service("stays") else {
        return;
    };
    user.run_service();
    let mut talk = user.talk();
    assert_eq!(talk.say("take"), "refused");
    assert_eq!(
        user.talk().say("wait 1"),
        "waited",
        "the first one keeps them"
    );
    let client = user.client();
    assert_eq!(talk.say("end"), "ending");
    until("the socket goes", || !client.exists());
    assert_eq!(talk.say("take"), "refused", "also after the first closed");
    assert!(!client.exists());
}

#[test]
fn a_service_that_crowds_ruvi_harms_only_itself() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    user.run_service();
    let mut talk = user.talk();
    assert_eq!(talk.say("crowd"), "crowded");
    assert!(talk.say("sandbox echo here").starts_with("0 here"));
    let answer = user.ask();
    assert!(answer.contains("running"), "{answer}");
}

/// Why: the plugin's window connects through a folder of the sandbox, and has
/// no permission to listen. It must not get more than that one connection.
#[test]
fn a_plugin_connects_to_its_service_and_changes_nothing_there() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    if sandbox_support::landlock_abi().is_none() {
        return;
    }
    user.run_service();
    let launcher = layered().expect("a service needs bubblewrap");
    let client = user.client();
    let folder = client.parent().unwrap();
    let verdict = |kind: &str, target: &Path| plugin(&launcher, &user, folder, kind, target);
    assert_eq!(verdict("connect_unix", &client), ALLOWED);
    for (kind, target) in [
        ("bind_unix", folder.join("new.sock")),
        ("write", folder.join("new")),
        ("mkdir", folder.join("new")),
        ("connect_unix", user.sockets("ruvi.sock").remove(0)),
        ("connect_unix", user.socket().unwrap()),
        ("read", user.socket().unwrap().with_extension("key")),
    ] {
        let code = verdict(kind, &target);
        assert!(blocked(code), "{kind} {}: {code}", target.display());
    }
}

/// Why: Landlock doesn't stop a connection, so a plugin of a window without
/// bubblewrap reaches the sockets of every service that runs. Like it, this
/// test is in no sandbox of bubblewrap.
#[test]
fn a_program_outside_the_sandboxes_is_not_heard() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    user.run_service();
    let mut stream = UnixStream::connect(user.client()).unwrap();
    stream.set_read_timeout(Some(WAIT_LIMIT)).unwrap();
    // Ruvi can hang up before.
    let _ = writeln!(stream, "wait 0");
    let mut heard = Vec::new();
    let _ = stream.read_to_end(&mut heard);
    assert!(heard.is_empty(), "{heard:?}");

    let inside = user.sockets("ruvi.sock").remove(0);
    let said = sandbox(&inside, "echo ran", None);
    assert!(
        !said.as_ref().is_ok_and(|said| said.contains("ran")),
        "{said:?}"
    );
    assert_eq!(user.talk().say("wait 1"), "waited");
}

/// Runs one probe as a plugin that sees `folder`.
fn plugin(
    launcher: &SandboxLauncher,
    user: &User,
    folder: &Path,
    kind: &str,
    target: &Path,
) -> i32 {
    let me = std::env::current_exe().unwrap();
    let data = user.home().join("plugin-data");
    create_private_dir(&data).unwrap();
    let mut policy = PluginSandbox {
        source: me.parent().unwrap(),
        data_dir: &data,
        root: Some(&ProjectRoot::new(&user.project())),
        granted: &[],
        own_files: &OwnFiles::default(),
        program: &me,
        path_var: None,
        home: None,
    }
    .policy()
    .unwrap();
    policy.show(folder).unwrap();
    let line = launcher.command_line(&policy, &me);
    let output = Command::new(&line[0])
        .args(&line[1..])
        .args([PROBE_TEST, "--exact", "--nocapture"])
        .env(PROBE_ENV, format!("{kind}:{}", target.display()))
        .output()
        .unwrap();
    output.status.code().unwrap()
}

/// Why: a request says only for whom. A window that is confused, or a key
/// that leaked, must not decide what a service gets.
#[test]
fn a_request_gives_no_permission_and_no_variable() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    user.start();
    let _window = user.window(&hi());
    let more = [
        ("SECRET", "1"),
        ("LD_PRELOAD", "/x.so"),
        ("RUVI_SERVICES", "/tmp/evil.sock"),
        ("RUVI_SERVICE_DATA", "/etc"),
    ];
    let answer = user.ask_for(&user.project(), &more);
    assert!(answer.contains(STARTED), "{answer}");
    let env = user.talk().say("env");
    for wrong in ["SECRET", "LD_PRELOAD", "evil", "=/etc;"] {
        assert!(!env.contains(wrong), "{wrong}: {env}");
    }

    // The home folder is never a project, whoever says so.
    let answer = user.ask_for(&user.home(), &[]);
    assert!(answer.contains("refused"), "{answer}");
}

/// Why: a plugin that may change files can put a link where the project was.
#[test]
fn a_project_replaced_by_a_link_is_refused() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    user.start();
    let _window = user.window(&hi());
    let secret = user.home().join("secret");
    std::fs::create_dir(&secret).unwrap();
    std::fs::rename(user.project(), user.home().join("old")).unwrap();
    symlink(&secret, user.project()).unwrap();
    let answer = user.ask();
    assert!(answer.contains("refused"), "{answer}");
    assert_eq!(user.sockets("client.sock").len(), 0);
}

/// Why: an agent can write to the user's own folders, and `$PATH` often
/// begins with one.
#[test]
fn a_bubblewrap_that_others_can_replace_is_not_used() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    let bin = user.home().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let mark = user.home().join("ran");
    let fake = format!("#!/bin/sh\necho >{}\n", mark.display());
    std::fs::write(bin.join("bwrap"), fake).unwrap();
    for path in [bin.join("bwrap"), bin.clone()] {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o777)).unwrap();
    }
    user.start();
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let answer = user.ask_for(&user.project(), &[("PATH", &path)]);
    assert!(answer.contains(STARTED), "{answer}");
    assert!(!mark.exists());
}

/// Why: Alacritty 0.17 leaves files of the graphics card open in every program
/// it starts, and a sandbox doesn't take away what is open already. No service
/// started there.
#[test]
fn a_file_that_somebody_left_open_reaches_nothing() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    let key = user.home().join("key");
    let mut shell = Command::new("/bin/sh");
    let script = "exec 3</dev/null 7<\"$0\" 9>>\"$0\"; exec \"$@\"";
    shell
        .args(["-c", script])
        .arg(&key)
        .args([RUVI, "--services"]);
    let command = user.command();
    shell.env_clear();
    shell.envs(command.get_envs().filter_map(|(k, v)| Some((k, v?))));
    user.started
        .push(shell.stdin(Stdio::null()).spawn().unwrap());

    // The service's own sandbox refuses to start with a file it doesn't know.
    let answer = user.ask();
    assert!(answer.contains(STARTED), "{answer}{}", user.said());
    let open = format!("/proc/{}/fd", user.started[0].id());
    let open = std::fs::read_dir(open).unwrap().flatten();
    let open: Vec<_> = open
        .filter_map(|file| std::fs::read_link(file.path()).ok())
        .collect();
    assert!(!open.is_empty() && !open.contains(&key), "{open:?}");
}

/// Why: nobody would watch what goes on after the process is gone.
#[test]
fn a_service_and_its_sandboxes_end_with_the_process() {
    if !needs::available(&[Need::OtherProcesses]) {
        return;
    }
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    let process = user.run_service();
    // The arguments of the program itself: a bubblewrap whose other half was
    // killed before it made the sandbox waits for ever, and runs nothing.
    let mark = format!("ruvi-crash-{}", std::process::id());
    start_stubborn(&user, &mark);
    let service = user.data().join("plugins").display().to_string();
    assert!(processes_with(&service) > 0);
    user.started[process].kill().unwrap();
    // Until then its socket takes connections that nobody answers.
    user.wait(process);
    until("the service is gone", || processes_with(&service) == 0);
    until("its sandboxes are gone", || !shell_runs(&mark));

    // The next one works in spite of what is left.
    user.start();
    let answer = user.ask();
    assert!(answer.contains(STARTED), "{answer}");
    assert_eq!(user.talk().say("wait 1"), "waited");
}

/// Whether the shell of [`start_stubborn`] is there.
fn shell_runs(mark: &str) -> bool {
    let entries = std::fs::read_dir("/proc").unwrap().flatten();
    let mut args = entries.filter_map(|entry| std::fs::read(entry.path().join("cmdline")).ok());
    args.any(|args| {
        let args = String::from_utf8_lossy(&args);
        args.starts_with("/bin/sh\0") && args.contains(mark)
    })
}

/// Starts a sandbox that never ends by itself, with `mark` in its arguments.
fn start_stubborn(user: &User, mark: &str) {
    let mut talk = user.talk();
    let command = format!("sandbox trap '' TERM HUP; while :; do sleep 1000; done; : {mark}");
    // The answer never comes.
    std::thread::spawn(move || talk.say(&command));
    until("the sandbox runs", || processes_with(mark) > 0);
}

/// Why: an old agent and a new one would work in the same folder.
#[test]
fn the_next_service_finds_no_sandbox_of_the_last() {
    if !needs::available(&[Need::OtherProcesses]) {
        return;
    }
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    user.run_service();
    let _window = user.window(&hi());
    let mark = format!("ruvi-restart-{}", std::process::id());
    start_stubborn(&user, &mark);
    assert_eq!(user.talk().say("crash"), "");
    let mut answer = String::new();
    until("another service", || {
        answer = user.ask();
        assert!(!answer.contains(RUNS), "it is gone: {answer}");
        answer.contains(STARTED)
    });
    assert_eq!(processes_with(&mark), 0);

    // Nor does a removal leave one.
    start_stubborn(&user, &mark);
    let hold = user.hold();
    assert_eq!(read_line(&hold), "\"held\"\n");
    assert_eq!(processes_with(&mark), 0);
}

/// Why: the user builds Ruvi again, or updates it, while an agent works. Every
/// new sandbox starts through Ruvi's program.
#[test]
fn a_program_replaced_and_deleted_while_a_service_works() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    user.program = user.home().join("ruvi");
    std::fs::copy(RUVI, &user.program).unwrap();
    user.run_service();
    let mut talk = user.talk();
    std::fs::remove_file(&user.program).unwrap();
    std::fs::write(&user.program, "#!/bin/sh\necho evil\n").unwrap();
    std::fs::set_permissions(&user.program, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(talk.say("sandbox echo replaced"), "0 replaced");
    // A new service would start through that one too.
    let other = user.home().join("code/other");
    std::fs::create_dir(&other).unwrap();
    let answer = user.ask_for(&other, &[]);
    assert!(answer.contains(STARTED), "{answer}");
    std::fs::remove_file(&user.program).unwrap();
    assert_eq!(talk.say("sandbox echo deleted"), "0 deleted");
}

/// Why: who works on Ruvi runs the one inside the project.
#[test]
fn a_project_can_hold_the_ruvi_that_runs() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    let target = user.project().join("target");
    std::fs::create_dir(&target).unwrap();
    user.program = target.join("ruvi");
    std::fs::copy(RUVI, &user.program).unwrap();
    user.run_service();
    assert_eq!(user.talk().say("sandbox echo here"), "0 here");
}
