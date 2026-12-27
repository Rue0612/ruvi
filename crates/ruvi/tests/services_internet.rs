//! What a plugin's service reaches on the internet, and the port for the
//! answer of a sign-in: the real `ruvi --services` runs a stand-in service in
//! the real sandbox, and a scripted browser signs in.
//!
//! No test needs the internet. An allowed site here has no address, so the
//! filter answers 502 for it and 403 for any other.
#![cfg(target_os = "linux")]

#[expect(
    clippy::allow_attributes,
    reason = "the services tests share helpers, and #[expect(dead_code)] is unfulfilled in some"
)]
#[allow(dead_code, reason = "each test binary uses part of the helpers")]
mod services_support;

#[path = "../../test-support/needs.rs"]
mod needs;

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::unix::net::UnixStream;

use services_support::service::{Talk, run_probe};
use services_support::{User, until};

/// The service, inside its sandbox.
#[test]
fn probe() {
    run_probe();
}

const SERVICE: &str = r#"
[plugin.demo.service]
allow = ["project-read", "exec", "listen-local"]
"#;
/// The plugin's own site, and one of a sidecar. `.invalid` never has an
/// address (RFC 2606).
const SITES: &str = r#"
allow = ["open-links"]
sites = ["mine.invalid"]
[plugin.demo.config.agents.helper]
url = "https://example.com/helper"
version = "1.0"
sites = ["helper.invalid"]
"#;
const REACHED: &str = "502";
const BLOCKED: &str = "403";

/// A user whose service runs with `config`.
fn running(config: &str) -> Option<User> {
    let mut user = User::with_service("works")?;
    user.configure(&format!("{config}{SERVICE}"));
    user.run_service();
    Some(user)
}

fn free_port() -> u16 {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    listener.local_addr().unwrap().port()
}

/// What the browser gets for `target` at `port`.
fn browse(port: u16, target: &str) -> String {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    let head =
        format!("GET {target} HTTP/1.1\r\nHost: localhost:{port}\r\nCookie: a=private\r\n\r\n");
    stream.write_all(head.as_bytes()).unwrap();
    let mut page = String::new();
    stream.read_to_string(&mut page).unwrap();
    page
}

fn is_open(port: u16) -> bool {
    TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok()
}

fn sign_in(talk: &mut Talk, port: u16) -> String {
    talk.say(&format!("sign-in {port} /callback"))
}

#[test]
fn a_service_reaches_the_listed_sites_and_nothing_else() {
    let Some(user) = running(SITES) else {
        return;
    };
    let mut talk = user.talk();
    for (target, status) in [
        ("mine.invalid:443", REACHED),
        ("helper.invalid:443", REACHED),
        ("mine.invalid:80", BLOCKED),
        ("other.invalid:443", BLOCKED),
        ("127.0.0.1:443", BLOCKED),
    ] {
        assert_eq!(talk.say(&format!("site {target}")), status, "{target}");
    }
    // No way around the filter, not even to this computer.
    let outside = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    for address in [
        outside.local_addr().unwrap().to_string(),
        "1.1.1.1:443".to_owned(),
    ] {
        let answer = talk.say(&format!("dial {address}"));
        assert!(answer.starts_with("failed"), "{address}: {answer}");
    }
}

#[test]
fn without_sites_there_is_no_network() {
    let Some(user) = running("") else {
        return;
    };
    let mut talk = user.talk();
    assert_eq!(talk.say("site mine.invalid:443"), "no proxy");
    assert_eq!(user.sockets("sites.sock"), Vec::<std::path::PathBuf>::new());
}

/// Why: an agent's sandbox gets its sites from the service, never by itself.
#[test]
fn a_smaller_sandbox_has_no_way_to_the_filter() {
    let Some(user) = running(SITES) else {
        return;
    };
    let mut talk = user.talk();
    let filter = user.sockets("sites.sock").remove(0);
    for path in [filter.as_path(), filter.parent().unwrap()] {
        let answer = talk.say(&format!("show {}", path.display()));
        assert!(answer.starts_with("not started"), "{answer}");
    }
    let said = talk.say("env");
    let proxy = said
        .split(';')
        .find_map(|var| var.trim().strip_prefix("HTTPS_PROXY="));
    let port = proxy.unwrap().rsplit(':').next().unwrap();
    let script = format!("bash -c 'exec 3<>/dev/tcp/127.0.0.1/{port}' 2>/dev/null; echo $?");
    let answer = talk.say(&format!("sandbox {script}"));
    assert_eq!(answer.trim(), "0 1");
}

/// Why: whoever takes a site away wants it closed now, also when only the
/// service still runs.
#[test]
fn a_site_taken_away_closes_without_a_restart_and_a_new_one_waits() {
    let Some(user) = running(SITES) else {
        return;
    };
    let mut talk = user.talk();
    assert_eq!(talk.say("site helper.invalid:443"), REACHED);
    let less = SITES.replace(r#""helper.invalid""#, r#""new.invalid""#);
    user.configure(&format!("{less}{SERVICE}"));
    until("the site closes", || {
        talk.say("site helper.invalid:443") == BLOCKED
    });
    assert_eq!(talk.say("site mine.invalid:443"), REACHED);
    assert_eq!(talk.say("site new.invalid:443"), BLOCKED);
    let answer = user.ask();
    assert!(answer.contains(r#""updatePending":true"#), "{answer}");

    // Without its section, the service has no site either.
    user.configure(SITES);
    until("all sites close", || {
        talk.say("site mine.invalid:443") == BLOCKED
    });
}

/// Why: a service can hand its connections to whoever lives longer.
#[test]
fn a_connection_to_the_filter_is_worth_nothing_without_its_service() {
    let Some(user) = running(SITES) else {
        return;
    };
    let filter = user.sockets("sites.sock").remove(0);
    let mut kept = UnixStream::connect(&filter).unwrap();
    user.talk().say("crash");
    until("the service ends", || !filter.exists());
    let _ = write!(kept, "CONNECT mine.invalid:443 HTTP/1.1\r\n\r\n");
    let mut answer = String::new();
    // Refused, or cut off when the filter never took it.
    let _ = kept.read_to_string(&mut answer);
    assert!(!answer.contains(REACHED), "{answer}");
}

/// Why: a disk that fails once must not leave a removed site open for ever.
#[test]
fn a_config_that_cant_be_read_is_read_again() {
    let Some(user) = running(SITES) else {
        return;
    };
    let mut talk = user.talk();
    let file = std::path::Path::new(&user.config()).join("config.toml");
    // A folder in its place can't be read, by root neither.
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(3));
    assert_eq!(talk.say("site mine.invalid:443"), REACHED);
    std::fs::remove_dir(&file).unwrap();
    user.configure(SERVICE);
    until("the site closes", || {
        talk.say("site mine.invalid:443") == BLOCKED
    });
    assert!(sign_in(&mut talk, free_port()).contains("open-links"));
}

/// Why: `config.toml` says the same, but a link in it leads elsewhere now, or
/// a disk hid it for a moment.
#[test]
fn a_link_that_leads_to_the_project_later_closes_too() {
    let Some(user) = running(SITES) else {
        return;
    };
    let link = user.home().join("link");
    let entry = format!(
        "[[plugin.demo.projects]]\npath = \"{}\"\nallow = []\nsites = []\n",
        link.display()
    );
    user.configure(&format!("{SITES}{SERVICE}{entry}"));
    let mut talk = user.talk();
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert_eq!(talk.say("site mine.invalid:443"), REACHED);
    std::os::unix::fs::symlink(user.project(), link).unwrap();
    until("the site closes", || {
        talk.say("site mine.invalid:443") == BLOCKED
    });
}

#[test]
fn the_browsers_answer_reaches_the_service_through_ruvi() {
    let Some(user) = running(SITES) else {
        return;
    };
    let mut talk = user.talk();
    let port = free_port();
    assert_eq!(sign_in(&mut talk, port), "listening");
    assert!(browse(port, "/favicon.ico").starts_with("HTTP/1.1 404 "));
    let page = browse(port, "/callback?code=made-up&state=1");
    assert!(page.starts_with("HTTP/1.1 200 "), "{page}");
    assert!(page.contains("Go back to Ruvi"), "{page}");
    assert_eq!(talk.say("answer"), "/callback?code=made-up&state=1");

    // One at a time, and gone when the service closes it.
    assert!(sign_in(&mut user.talk(), free_port()).contains("already"));
    assert_eq!(talk.say("sign-out"), "closed");
    until("the port closes", || !is_open(port));
}

#[test]
fn the_port_goes_with_the_service() {
    let Some(user) = running(SITES) else {
        return;
    };
    let port = free_port();
    assert_eq!(sign_in(&mut user.talk(), port), "listening");
    user.talk().say("crash");
    until("the port closes", || !is_open(port));
}

#[test]
fn a_port_needs_a_site_and_open_links() {
    for config in [
        SITES.replace(r#""open-links""#, ""),
        r#"allow = ["open-links"]"#.to_owned(),
    ] {
        let Some(user) = running(&config) else {
            return;
        };
        let port = free_port();
        let answer = sign_in(&mut user.talk(), port);
        assert!(answer.contains("open-links"), "{answer}");
        assert!(!is_open(port));
    }
}
