//! The limits of memory and processor of a plugin and of its service (decision
//! 0144), set by the real systemd of the user who runs the tests.
#![cfg(target_os = "linux")]

#[expect(
    clippy::allow_attributes,
    reason = "the services tests share helpers, and #[expect(dead_code)] is unfulfilled in some"
)]
#[allow(dead_code, reason = "each test binary uses part of the helpers")]
mod services_support;

mod plugin_support;

#[path = "../../test-support/needs.rs"]
mod needs;

use std::num::NonZeroU32;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use needs::{Need, available};
use plugin_support::ShellPlugin;
use ruvi_core::sandbox::{Limits, SandboxLauncher, limiter};
use ruvi_protocols::plugin_host::HostEvent;
use services_support::service::run_probe;
use services_support::{User, hi, until};

/// The service, inside its sandbox.
#[test]
fn probe() {
    run_probe();
}

/// Keeps 40 MB: `tail` holds a line until it ends.
const HOLD_40_MB: &str = "head -c 40000000 /dev/zero | tail";
/// Two of these at once, which wait with the 40 MB each: a `tail` that has
/// ended holds nothing, and the two might take turns.
const HOLD_TWICE: &str = "(head -c 40000000 /dev/zero; sleep 2) | tail >/dev/null & (head -c 40000000 /dev/zero; sleep 2) | tail >/dev/null & wait";
const MEMORY_MB: NonZeroU32 = NonZeroU32::new(64).unwrap();

fn small() -> Limits {
    Limits::PLUGIN.or(Some(MEMORY_MB), None)
}

/// How the editor starts plugins.
fn launcher() -> SandboxLauncher {
    let path_var = std::env::var_os("PATH");
    SandboxLauncher::new(
        PathBuf::from(env!("CARGO_BIN_EXE_ruvi")),
        path_var.as_deref(),
    )
}

fn plugin(on_run: &str) -> Option<ShellPlugin> {
    if !available(&[Need::NestedSandbox, Need::UserSystemd]) {
        return None;
    }
    let plugin = ShellPlugin::new(on_run, &[], |launch| {
        launch.sandbox = Some(launcher());
        launch.limits = small();
    });
    Some(plugin)
}

/// Why: a limit for each process would let two of them take twice as much.
#[test]
fn the_memory_of_all_its_processes_counts() {
    let Some(mut one) = plugin(&format!("{HOLD_40_MB} >/dev/null; say fits")) else {
        return;
    };
    let answer = one.run();
    assert!(answer.ends_with(": fits"), "{answer} {:?}", one.notices);
    assert_eq!(one.notices, [""; 0], "it has its limits");
    one.host.shutdown();

    let Some(mut two) = plugin(&format!("{HOLD_TWICE}; say fits")) else {
        return;
    };
    let answer = two.run();
    assert!(!answer.contains("fits"), "{answer}");
    if two.notices.is_empty() {
        two.poll_until(|event| matches!(event, HostEvent::Notice { .. }));
    }
    let told = two.notices.join("\n");
    assert!(
        told.contains("Plugin demo used more than its 64 MB of memory and was stopped"),
        "{told}"
    );
    assert!(told.contains("restarts the next time it is used"), "{told}");
    two.host.shutdown();
}

/// Why: whoever reaches the user's systemd can run anything as the user, and
/// whoever changes the group has no limits.
#[test]
fn the_plugin_gets_no_way_to_systemd() {
    let look = "say \"[${XDG_RUNTIME_DIR:-}] [${DBUS_SESSION_BUS_ADDRESS:-}] [$(ls /run/user /sys/fs/cgroup 2>/dev/null)]\"";
    let Some(mut plugin) = plugin(look) else {
        return;
    };
    let answer = plugin.run();
    assert!(answer.ends_with(": [] [] []"), "{answer}");
    plugin.host.shutdown();
}

/// Why: a plugin that ended for another reason must not be told to use less.
#[test]
fn another_end_is_not_taken_for_the_memory() {
    let Some(mut plugin) = plugin("kill -9 $$") else {
        return;
    };
    let _ = plugin.run();
    if plugin.notices.is_empty() {
        plugin.poll_until(|event| matches!(event, HostEvent::Notice { .. }));
    }
    let told = plugin.notices.join("\n");
    assert!(told.contains("stopped unexpectedly"), "{told}");
    plugin.host.shutdown();
}

/// Why: nobody looks at a service, so Ruvi says it with the next one.
#[test]
fn a_service_that_took_too_much_is_told_with_the_next_start() {
    if !available(&[Need::UserSystemd]) {
        return;
    }
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    // The test's own runtime folder, with the way to the real systemd.
    let real = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    for name in ["systemd", "bus"] {
        symlink(real.join(name), user.runtime().join(name)).unwrap();
    }
    user.configure(
        "[plugin.demo.service]\nallow = [\"project-read\", \"exec\", \"listen-local\"]\nmemory_mb = 64\n",
    );
    user.run_service();
    let _window = user.window(&hi());
    let mut talk = user.talk();
    let fits = talk.say(&format!("run {HOLD_40_MB} | wc -c"));
    assert!(fits.contains("40000000"), "{fits}");
    assert_eq!(talk.say(&format!("run {HOLD_TWICE}")), "");
    until("it is gone", || user.sockets("client.sock").is_empty());
    let answer = user.ask();
    assert!(answer.contains(r#""state":"started""#), "{answer}");
    assert!(answer.contains("used more than its 64 MB"), "{answer}");
    let answer = user.ask();
    assert!(!answer.contains("told"), "only once: {answer}");
}

/// Prints how much longer the first start and each start take.
#[test]
fn the_limits_are_there_and_quick() {
    if !available(&[Need::UserSystemd]) {
        return;
    }
    let start = std::time::Instant::now();
    let limiter = limiter().expect("the user's systemd sets limits");
    println!("first: {:?}", start.elapsed());
    let scope = limiter.scope("quick", small(), &[]);
    let line = scope.wrap(["/bin/true".into()]);
    let start = std::time::Instant::now();
    let ended = std::process::Command::new(&line[0])
        .args(&line[1..])
        .envs([scope.var()])
        .status();
    println!("each: {:?}", start.elapsed());
    assert!(ended.unwrap().success());
}
