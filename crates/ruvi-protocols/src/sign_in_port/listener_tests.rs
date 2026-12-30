use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::thread::JoinHandle;

use ruvi_plugin_sdk::services::Wait;

use super::*;
use crate::needs::{self, Need};
use crate::port::{first_given, own_port};

const LONG: Duration = Duration::from_secs(20);

/// A service that asked for a port.
struct Asked {
    lines: Lines,
    ports: Arc<SignInPorts>,
    served: JoinHandle<io::Result<()>>,
    port: u16,
}

impl Asked {
    fn next(&mut self) -> Option<SignInAnswer> {
        let line = self.lines.next(Wait::Until(Instant::now() + LONG));
        Some(serde_json::from_slice(&line.unwrap()?.text).unwrap())
    }

    fn browser(&self) -> TcpStream {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).unwrap();
        stream.set_read_timeout(Some(LONG)).unwrap();
        stream
    }

    fn get(&self, target: &str) -> String {
        let port = self.port;
        let cookie = "Cookie: session=private\r\n";
        self.send(&format!(
            "GET {target} HTTP/1.1\r\nHost: localhost:{port}\r\n{cookie}\r\n"
        ))
    }

    fn send(&self, request: &str) -> String {
        let mut stream = self.browser();
        stream.write_all(request.as_bytes()).unwrap();
        let mut reply = String::new();
        let _ = stream.read_to_string(&mut reply);
        reply
    }

    fn is_closed(&self) -> bool {
        TcpStream::connect((Ipv4Addr::LOCALHOST, self.port)).is_err()
    }
}

fn ask_for(ports: &Arc<SignInPorts>, port: u16) -> Asked {
    let (service, ruvi) = UnixStream::pair().unwrap();
    let served = {
        let ports = Arc::clone(ports);
        let asked = SignInListen {
            port,
            path: "/callback".to_owned(),
        };
        std::thread::spawn(move || ports.serve(&Lines::new(ruvi), &asked))
    };
    Asked {
        lines: Lines::new(service),
        ports: Arc::clone(ports),
        served,
        port,
    }
}

fn sites() -> LiveSites {
    LiveSites::new(["a.example.com".parse().unwrap()].into(), None)
}

fn open(limits: Limits) -> Asked {
    let ports = Arc::new(SignInPorts::with_limits(true, sites(), limits).unwrap());
    let mut asked = ask_for(&ports, own_port());
    assert_eq!(asked.next(), Some(SignInAnswer::Listening {}));
    asked
}

fn can_run() -> bool {
    needs::available(&[Need::UnixSocket, Need::LocalTcp])
}

/// Why: the system gave a port that a test had let go to another test.
#[test]
fn a_tests_port_is_its_own() {
    if !can_run() {
        return;
    }
    let (one, other) = (own_port(), own_port());
    assert_ne!(one, other);
    assert!(one < first_given() && other < first_given());
}

#[test]
fn the_service_gets_the_code_and_the_browser_a_fixed_page() {
    if !can_run() {
        return;
    }
    let mut asked = open(Limits::default());
    let page = asked.get("/callback?code=1&state=2");
    assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
    assert!(page.ends_with(PAGE), "{page}");
    // Why: a cookie of localhost belongs to the user's other programs.
    let line = asked.lines.next(Wait::Forever).unwrap().unwrap();
    assert_eq!(
        String::from_utf8(line.text).unwrap(),
        r#"{"method":"sign-in/answer","params":{"target":"/callback?code=1&state=2"}}"#
    );
}

#[test]
fn anything_else_gets_nothing_and_isnt_passed_on() {
    if !can_run() {
        return;
    }
    let mut asked = open(Limits::default());
    assert!(asked.get("/favicon.ico").starts_with("HTTP/1.1 404 "));
    let evil = "GET /callback?code=0 HTTP/1.1\r\nHost: evil.example.com\r\n\r\n";
    assert!(asked.send(evil).starts_with("HTTP/1.1 404 "));
    let long = "a".repeat(MAX_HEAD_LEN);
    let long = format!("GET /callback HTTP/1.1\r\nCookie: {long}\r\n\r\n");
    assert_eq!(asked.send(&long), "");
    // The real one still counts, and is the first that the service hears of.
    asked.get("/callback?code=1");
    let target = "/callback?code=1".to_owned();
    assert_eq!(asked.next(), Some(SignInAnswer::Answer { target }));
}

// Why: browsers open connections ahead of time and leave them silent.
#[test]
fn silent_browsers_dont_hold_the_port() {
    if !can_run() {
        return;
    }
    let mut asked = open(Limits::default());
    let silent: Vec<_> = (0..MAX_GUESTS * 2).map(|_| asked.browser()).collect();
    assert!(asked.get("/callback").starts_with("HTTP/1.1 200 "));
    assert!(matches!(asked.next(), Some(SignInAnswer::Answer { .. })));
    drop(silent);

    let request = Duration::from_millis(50);
    let asked = open(Limits {
        request,
        ..Limits::default()
    });
    let mut slow = asked.browser();
    slow.write_all(b"GET /call").unwrap();
    assert_eq!(slow.read(&mut [0; 1]).unwrap_or(0), 0);
}

#[test]
fn the_port_closes_with_the_service_the_limit_and_ruvi() {
    if !can_run() {
        return;
    }
    let asked = open(Limits::default());
    asked.lines.stream().shutdown(Shutdown::Both).unwrap();
    asked.served.join().unwrap().unwrap();
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, asked.port)).is_err());

    let mut asked = open(Limits::default());
    asked.ports.close();
    assert!(asked.is_closed());
    assert_eq!(asked.next(), None);
    let mut late = ask_for(&asked.ports, asked.port);
    assert!(matches!(late.next(), Some(SignInAnswer::Refused { .. })));

    let limit = Duration::from_millis(50);
    let mut asked = open(Limits {
        open: limit,
        ..Limits::default()
    });
    assert_eq!(asked.next(), None);
    assert!(asked.is_closed());
}

/// Why: a program that another thread starts holds a copy of each listener
/// for an instant, and the port must be closed all the same.
#[test]
fn a_closed_port_answers_nobody_while_a_copy_is_held() {
    if !can_run() {
        return;
    }
    let port = own_port();
    let listeners = listen(port).unwrap();
    let copies: Vec<_> = listeners.0.iter().map(TcpListener::try_clone).collect();
    drop(listeners);
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
    assert!(TcpStream::connect((Ipv6Addr::LOCALHOST, port)).is_err());
    drop(copies);
}

#[test]
fn a_service_that_may_not_sign_in_reads_why() {
    if !can_run() {
        return;
    }
    for (may_open, sites) in [(false, sites()), (true, LiveSites::default())] {
        let ports = Arc::new(SignInPorts::new(may_open, sites).unwrap());
        let mut asked = ask_for(&ports, own_port());
        let reason = MAY_NOT.to_owned();
        assert_eq!(asked.next(), Some(SignInAnswer::Refused { reason }));
        assert!(asked.is_closed());
    }
}

#[test]
fn the_port_closes_with_the_last_site() {
    if !can_run() {
        return;
    }
    let mut asked = open(Limits::default());
    asked
        .ports
        .sites
        .set(std::collections::BTreeSet::new(), None);
    assert_eq!(asked.next(), None);
    assert!(asked.is_closed());
}

/// Why: any page of the browser can send answers, and a service that doesn't
/// read must not hold up its own end.
#[test]
fn a_flood_of_answers_holds_up_nothing() {
    if !can_run() {
        return;
    }
    let mut asked = open(Limits::default());
    let target = format!("/callback?{}", "a".repeat(8000));
    until_full(&asked, &target);
    let start = Instant::now();
    asked.ports.close();
    assert!(start.elapsed() < Duration::from_secs(5));
    // What was taken arrives whole.
    while let Some(answer) = asked.next() {
        assert!(matches!(answer, SignInAnswer::Answer { target: t } if t == target));
    }
}

/// Sends `target` until the service has no room, which the browser is told.
fn until_full(asked: &Asked, target: &str) {
    for _ in 0..1000 {
        if asked.get(target).starts_with("HTTP/1.1 404 ") {
            return;
        }
    }
    panic!("every answer was taken");
}

#[test]
fn a_second_port_and_a_busy_one_are_refused() {
    if !can_run() {
        return;
    }
    let first = open(Limits::default());
    let mut second = ask_for(&first.ports, own_port());
    let Some(SignInAnswer::Refused { reason }) = second.next() else {
        panic!("it has two ports");
    };
    assert!(reason.contains("already"), "{reason}");

    let other = Arc::new(SignInPorts::new(true, sites()).unwrap());
    let mut busy = ask_for(&other, first.port);
    let Some(SignInAnswer::Refused { reason }) = busy.next() else {
        panic!("it took the port of another program");
    };
    assert!(reason.contains(&first.port.to_string()), "{reason}");
    // It has none now, so it may ask again.
    let mut again = ask_for(&other, own_port());
    assert_eq!(again.next(), Some(SignInAnswer::Listening {}));
}
