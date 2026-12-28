//! A plugin's service from its start to its end (decision 0071): the real
//! `ruvi --services` runs a stand-in service in the real sandbox. What a
//! hostile one tries is in `services_attacks.rs`.
#![cfg(target_os = "linux")]

#[expect(
    clippy::allow_attributes,
    reason = "the services tests share helpers, and #[expect(dead_code)] is unfulfilled in some"
)]
#[allow(dead_code, reason = "each test binary uses part of the helpers")]
mod services_support;

#[path = "../../test-support/needs.rs"]
mod needs;

use std::time::{Duration, Instant};

use services_support::service::{Talk, run_probe};
use services_support::{User, hi, mode, read_line, until};

/// The service, inside its sandbox.
#[test]
fn probe() {
    run_probe();
}

const RUNS: &str = r#""state":"running""#;
const STARTED: &str = r#""state":"started""#;

#[test]
fn it_starts_once_and_takes_every_window() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    user.run_service();
    let answer = user.ask();
    assert!(answer.contains(RUNS), "{answer}");
    assert!(answer.contains(r#""updatePending":false"#), "{answer}");

    let (mut first, mut second) = (user.talk(), user.talk());
    let file = user.project().join("file");
    let read = format!("read {}", file.display());
    assert_eq!(first.say(&read), "project");
    assert_eq!(second.say(&read), "project");
    assert_eq!(mode(&user.client()), 0o600);
    assert_eq!(mode(user.client().parent().unwrap()), 0o700);
}

/// Why: a service that copies the project must leave out what the user ignores
/// everywhere, and its sandbox hides the user's own file.
#[test]
fn it_reads_the_users_ignore_rules() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    let rules = user.home().join(".config/git/ignore");
    std::fs::create_dir_all(rules.parent().unwrap()).unwrap();
    std::fs::write(&rules, ".env").unwrap();
    user.run_service();
    let mut talk = user.talk();
    let copy = talk.say("run cat \"$RUVI_SERVICE_IGNORE\"");
    assert!(copy.contains("Some(0) .env"), "{copy}");
    let own = talk.say(&format!("read {}", rules.display()));
    assert!(own.starts_with("failed"), "{own}");
}

/// Why: two windows open the chat at the same time.
#[test]
fn windows_that_ask_at_once_get_one() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    user.start();
    let user = &user;
    let answers = std::thread::scope(|scope| {
        let windows = [(); 5].map(|()| scope.spawn(|| user.ask()));
        windows.map(|window| window.join().unwrap())
    });
    let count = |state: &str| answers.iter().filter(|a| a.contains(state)).count();
    assert_eq!((count(STARTED), count(RUNS)), (1, 4), "{answers:?}");
}

#[test]
fn each_project_has_its_own() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    let other = user.home().join("code/other");
    std::fs::create_dir(&other).unwrap();
    std::fs::write(other.join("file"), "other").unwrap();
    user.run_service();
    let mine = user.client();
    let answer = user.ask_for(&other, &[]);
    assert!(answer.contains(STARTED), "{answer}");

    let sockets = user.sockets("client.sock");
    assert_eq!(sockets.len(), 2);
    let its = sockets.iter().find(|socket| **socket != mine).unwrap();
    let say = |file: &std::path::Path| format!("read {}", file.display());
    let (mut first, mut second) = (Talk::to(&mine), Talk::to(its));
    assert_eq!(second.say(&say(&other.join("file"))), "other");
    for (talk, file) in [
        (&mut first, other.join("file")),
        (&mut second, user.project().join("file")),
    ] {
        let answer = talk.say(&say(&file));
        assert!(answer.starts_with("failed"), "{answer}");
    }
}

/// Why: Rue's rule is that the work ends first, and then all of it goes.
#[test]
fn it_goes_on_after_the_last_window_and_then_everything_ends() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    let process = user.run_service();
    let mut talk = user.talk();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(user.ended(process), None, "no window, but a service");
    assert_eq!(talk.say("wait 1"), "waited");
    assert_eq!(talk.say("end"), "ending");
    assert!(user.wait(process).success());
    assert_eq!(user.sockets("client.sock").len(), 0);
    assert_eq!(user.sockets("ruvi.sock").len(), 0);
    assert_eq!(user.sockets("ruvi.running").len(), 0);
}

/// Why: a window that connected just before the end must not be lost, and one
/// that asks during it gets a new service, never the old one.
#[test]
fn a_start_while_one_ends_waits_and_gets_a_new_one() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    user.run_service();
    // Otherwise the process ends with the service.
    let _window = user.window(&hi());
    let old = user.client();
    let mut busy = user.talk();
    // The old one still works after it stopped taking windows.
    assert_eq!(busy.say("end"), "ending");
    until("its socket goes", || {
        Talk::try_to(&old).is_none_or(|mut late| late.say("wait 0").is_empty())
    });
    let answer = user.ask();
    assert!(answer.contains(STARTED), "{answer}");
    assert_eq!(user.talk().say("wait 1"), "waited");
}

#[test]
fn a_service_that_crashed_starts_again() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    let process = user.run_service();
    let _window = user.window(&hi());
    assert_eq!(user.talk().say("crash"), "");
    until("it is gone", || user.sockets("client.sock").is_empty());
    assert_eq!(user.ended(process), None);
    let answer = user.ask();
    assert!(answer.contains(STARTED), "{answer}");
    assert_eq!(user.talk().say("wait 1"), "waited");
}

#[test]
fn an_update_waits_for_the_work_and_so_does_a_new_permission() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    user.run_service();
    let pending = r#""updatePending":true"#;
    user.install("works", 2);
    let answer = user.ask();
    assert!(
        answer.contains(RUNS) && answer.contains(pending),
        "{answer}"
    );
    user.install("works", 1);
    let answer = user.ask();
    assert!(!answer.contains(pending), "{answer}");
    user.grant(r#""project-read", "exec", "listen-local", "project-write""#);
    // The manifest doesn't ask for it, so it changes nothing but the table.
    let answer = user.ask();
    assert!(
        answer.contains(RUNS) && answer.contains(pending),
        "{answer}"
    );
}

/// Why: a removal deletes the files of a service, which must not run then.
#[test]
fn a_removal_ends_it_and_keeps_it_off() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    let process = user.run_service();
    let _window = user.window(&hi());
    let mut talk = user.talk();
    let hold = user.hold();
    assert_eq!(read_line(&hold), "\"held\"\n");
    assert_eq!(talk.read(), "", "it is gone");
    assert_eq!(user.sockets("client.sock").len(), 0);
    let answer = user.ask();
    assert!(answer.contains("being removed"), "{answer}");

    drop(hold);
    let mut answer = String::new();
    until("it may run again", || {
        answer = user.ask();
        !answer.contains("being removed")
    });
    assert!(answer.contains(STARTED), "{answer}");
    assert_eq!(user.ended(process), None);
}

#[test]
fn one_that_dies_says_why_and_where_the_log_is() {
    let Some(mut user) = User::with_service("dies") else {
        return;
    };
    let process = user.start();
    let answer = user.ask();
    assert!(answer.contains("demod ended right away"), "{answer}");
    assert!(answer.contains("cannot read its table"), "{answer}");
    assert!(answer.contains("-service.log"), "{answer}");
    assert_eq!(user.sockets("ruvi.sock").len(), 0);
    assert!(user.wait(process).success(), "nothing is left to do");
}

#[test]
fn one_that_never_gets_ready_is_ended() {
    let Some(mut user) = User::with_service("silent") else {
        return;
    };
    user.start();
    let start = Instant::now();
    let answer = user.ask();
    assert!(answer.contains("did not answer in 10 s"), "{answer}");
    assert!(start.elapsed() >= Duration::from_secs(10));
    assert_eq!(user.sockets("ruvi.sock").len(), 0);
}

/// Why: the user reads this in the editor, and has to know what to write.
#[test]
fn what_the_user_did_not_allow_does_not_start() {
    let Some(mut user) = User::with_service("works") else {
        return;
    };
    user.start();
    let _window = user.window(&hi());
    user.grant(r#""project-read""#);
    let answer = user.ask();
    assert!(
        answer.contains("refused") && answer.contains("exec"),
        "{answer}"
    );

    // Without the section there is no yes, whatever the window says.
    user.configure("");
    let answer = user.ask();
    assert!(
        answer.contains("refused") && answer.contains("[plugin.demo.service]"),
        "{answer}"
    );
    assert_eq!(user.sockets("client.sock").len(), 0);
}
