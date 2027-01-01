use crate::needs::{self, Need};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use ruvi_core::site::Site;

use super::{LAST_WORDS, LiveSites, MAX_CONNECTIONS, Place, SiteFilter};

const ASK: &str = "CONNECT api.example.com:443 HTTP/1.1\r\n\r\n";
const CONNECTED: &str = "HTTP/1.1 200 Connection Established\r\n\r\n";

fn listed() -> LiveSites {
    LiveSites::new(["api.example.com".parse::<Site>().unwrap()].into(), None)
}

/// A filter allowing `api.example.com`, which "is" a local echo server.
fn start(socket: &Path) -> SiteFilter {
    start_with(socket, listed())
}

fn start_with(socket: &Path, sites: LiveSites) -> SiteFilter {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    thread::spawn(move || {
        for stream in server.incoming() {
            let stream = stream.unwrap();
            thread::spawn(move || io::copy(&mut &stream, &mut &stream));
        }
    });
    let dial = Arc::new(move |_: &Site| TcpStream::connect(address));
    SiteFilter::with_dialer(socket, sites, dial).unwrap()
}

/// Sends `bytes`, closes the sending side and returns all that comes back.
fn exchange(socket: &Path, bytes: &str) -> String {
    let mut stream = UnixStream::connect(socket).unwrap();
    stream.write_all(bytes.as_bytes()).unwrap();
    stream.shutdown(Shutdown::Write).unwrap();
    let mut reply = String::new();
    stream.read_to_string(&mut reply).unwrap();
    reply
}

#[test]
fn an_allowed_site_is_tunnelled_both_ways() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("filter.sock");
    let _filter = start(&socket);
    let reply = exchange(&socket, &format!("{ASK}hello"));
    assert_eq!(reply, format!("{CONNECTED}hello"));
}

#[test]
fn the_rest_is_answered_with_an_error_and_never_connected() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("filter.sock");
    let _filter = start(&socket);
    let denied = exchange(&socket, "CONNECT evil.com:443 HTTP/1.1\r\n\r\n");
    assert!(denied.starts_with("HTTP/1.1 403 "), "{denied}");
    let plain = exchange(&socket, "GET http://api.example.com/ HTTP/1.1\r\n\r\n");
    assert!(plain.starts_with("HTTP/1.1 400 "), "{plain}");
}

#[test]
fn a_site_that_cannot_be_reached_is_a_bad_gateway() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("filter.sock");
    let sites = listed();
    let dial = Arc::new(|_: &Site| Err(io::Error::from(io::ErrorKind::NotFound)));
    let _filter = SiteFilter::with_dialer(&socket, sites, dial).unwrap();
    assert!(exchange(&socket, ASK).starts_with("HTTP/1.1 502 "));
}

#[test]
fn dropping_the_filter_removes_its_socket() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("filter.sock");
    drop(start(&socket));
    assert!(!socket.exists());
}

#[test]
fn a_file_in_the_way_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("filter.sock");
    std::fs::write(&socket, "keep").unwrap();
    assert!(SiteFilter::start(&socket, LiveSites::default()).is_err());
    assert_eq!(std::fs::read_to_string(&socket).unwrap(), "keep");
}

/// Why: a program can keep a connection, begun or not, and use it after the
/// list changed or what it was for ended.
#[test]
fn a_request_counts_when_it_is_whole() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("filter.sock");
    let sites = listed();
    let _filter = start_with(&socket, sites.clone());
    let mut kept = UnixStream::connect(&socket).unwrap();
    let (begin, rest) = ASK.split_at(10);
    kept.write_all(begin.as_bytes()).unwrap();
    // The filter answers this one after it took the first.
    assert!(exchange(&socket, ASK).starts_with(CONNECTED));
    sites.close();
    sites.set(listed().allowed(), None);
    kept.write_all(rest.as_bytes()).unwrap();
    let mut reply = String::new();
    kept.read_to_string(&mut reply).unwrap();
    assert!(reply.starts_with("HTTP/1.1 403 "), "{reply}");
}

/// Why: saving `config.toml` must apply without a restart.
#[test]
fn a_change_of_the_list_applies_to_new_connections() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("filter.sock");
    let sites = LiveSites::default();
    let _filter = start_with(&socket, sites.clone());
    assert!(exchange(&socket, ASK).starts_with("HTTP/1.1 403 "));
    sites.set(listed().allowed(), None);
    assert_eq!(exchange(&socket, ASK), CONNECTED);
    sites.set([].into(), None);
    assert!(exchange(&socket, ASK).starts_with("HTTP/1.1 403 "));
}

/// Why: a tunnel left open would still reach a site the user took away.
#[test]
fn removing_a_site_closes_its_open_tunnels() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("filter.sock");
    let sites = listed();
    let _filter = start_with(&socket, sites.clone());
    let mut stream = UnixStream::connect(&socket).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream.write_all(ASK.as_bytes()).unwrap();
    let mut reply = vec![0; CONNECTED.len()];
    stream.read_exact(&mut reply).unwrap();
    // A save that keeps the site leaves the tunnel alone.
    sites.set(listed().allowed(), None);
    stream.write_all(b"still").unwrap();
    let mut echoed = [0; 5];
    stream.read_exact(&mut echoed).unwrap();
    assert_eq!(&echoed, b"still");
    sites.set([].into(), None);
    assert_eq!(stream.read(&mut echoed).unwrap(), 0);
}

#[test]
fn a_connection_too_many_is_told_so_and_works_once_one_ends() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("filter.sock");
    let _filter = start(&socket);
    let open = || {
        let mut stream = UnixStream::connect(&socket).unwrap();
        stream.write_all(ASK.as_bytes()).unwrap();
        let mut reply = [0; CONNECTED.len()];
        stream.read_exact(&mut reply).unwrap();
        stream
    };
    let mut crowd: Vec<_> = (0..MAX_CONNECTIONS).map(|_| open()).collect();
    let refused = exchange(&socket, ASK);
    assert!(refused.starts_with("HTTP/1.1 503 "), "{refused}");

    crowd.pop();
    let again = std::iter::repeat_with(|| {
        thread::sleep(Duration::from_millis(20));
        exchange(&socket, ASK)
    });
    assert!(again.take(100).any(|reply| reply == CONNECTED));
}

/// A tunnel through a filter in `dir`, and both its ends.
fn tunnel_to_a_site(dir: &Path) -> (SiteFilter, UnixStream, TcpStream) {
    let socket = dir.join("filter.sock");
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = server.local_addr().unwrap();
    let dial = Arc::new(move |_: &Site| TcpStream::connect(address));
    let filter = SiteFilter::with_dialer(&socket, listed(), dial).unwrap();
    let mut client = UnixStream::connect(&socket).unwrap();
    client.write_all(ASK.as_bytes()).unwrap();
    let (site, _) = server.accept().unwrap();
    let mut reply = [0; CONNECTED.len()];
    client.read_exact(&mut reply).unwrap();
    (filter, client, site)
}

/// Why: agents share the places of one filter, and one that left must not
/// keep its place because a site doesn't hang up.
#[test]
fn a_tunnel_ends_when_the_client_left_and_the_site_stays() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (_filter, mut client, mut site) = tunnel_to_a_site(dir.path());

    // While the client is there, silence ends nothing.
    thread::sleep(LAST_WORDS * 3);
    site.write_all(b"late").unwrap();
    let mut late = [0; 4];
    client.read_exact(&mut late).unwrap();

    client.shutdown(Shutdown::Write).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    assert_eq!(client.read(&mut late).unwrap(), 0);
}

#[test]
fn a_tunnel_ends_when_the_site_takes_nothing() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let (_filter, mut client, _site) = tunnel_to_a_site(dir.path());
    client
        .set_write_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    // Until every buffer on the way is full, and then the tunnel is gone.
    let bytes = vec![0; 64 * 1024];
    let ended = std::iter::repeat_with(|| client.write_all(&bytes))
        .find_map(Result::err)
        .unwrap();
    // The second when it closes with bytes that it hasn't read.
    let gone = [io::ErrorKind::BrokenPipe, io::ErrorKind::ConnectionReset];
    assert!(gone.contains(&ended.kind()), "{ended}");
}

#[test]
fn a_thread_that_panics_gives_its_place_back() {
    let open = Arc::default();
    let place = Place::take(&open);
    assert_eq!(place.taken, 1);
    let ended = thread::spawn(move || {
        let _place = place;
        panic!("a tunnel without a thread");
    });
    assert!(ended.join().is_err());
    assert_eq!(Place::take(&open).taken, 1);
}

/// What the user is told after the plugin asks for each of `hosts`.
fn told(sites: &LiveSites, hosts: impl Iterator<Item = String>) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("filter.sock");
    let told: Arc<Mutex<Vec<String>>> = Arc::default();
    let record = Arc::clone(&told);
    sites.on_refused(move |what| record.lock().unwrap().push(what.to_owned()));
    let _filter = start_with(&socket, sites.clone());
    for host in hosts {
        let reply = exchange(&socket, &format!("CONNECT {host}:443 HTTP/1.1\r\n\r\n"));
        assert!(reply.starts_with("HTTP/1.1 403 "), "{host}: {reply}");
    }
    told.lock().unwrap().clone()
}

// Why: a plugin picks what it asks for, so telling every try would fill the
// messages and the log, also through one restart after another.
#[test]
fn a_refused_site_is_told_once_and_only_so_many_are() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let sites = listed();
    let evil = || std::iter::repeat_n("evil.example.com".to_owned(), 3);
    assert_eq!(told(&sites, evil()), ["evil.example.com"]);
    let more = told(&sites, (0..50).map(|n| format!("h{n}.example.com")));
    assert_eq!(more.len(), 31);
    assert_eq!(more[30], "h30.example.com; Ruvi won't list any more");
    assert_eq!(told(&sites, evil()), Vec::<String>::new());
}

// Why: the message at the start says how to allow these, and another one
// would take its place on the screen.
#[test]
fn a_site_that_was_named_at_the_start_is_not_told_again() {
    if !needs::available(&[Need::UnixSocket]) {
        return;
    }
    let sites = listed();
    sites.already_named(["named.example.com".parse().unwrap()].into());
    let asked = ["named.example.com", "other.example.com"].map(str::to_owned);
    assert_eq!(told(&sites, asked.into_iter()), ["other.example.com"]);
}
