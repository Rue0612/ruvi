use std::collections::BTreeSet;

use ruvi_core::site::Site;

use super::{Connect, Refusal, Target, read_connect};
use crate::http_head::MAX_HEAD_LEN;

fn ask(raw: &[u8]) -> Result<Connect, Refusal> {
    let allowed: BTreeSet<Site> = ["api.example.com".parse().unwrap()].into();
    read_connect(&mut &raw[..], || allowed)
}

#[test]
fn an_allowed_site_on_443_is_accepted_with_what_came_early() {
    let request = ask(
        b"CONNECT API.example.com:443 HTTP/1.1\r\nHost: api.example.com:443\r\n\
          User-Agent: x\r\n\r\nhello",
    )
    .unwrap();
    assert_eq!(request.site.as_str(), "api.example.com");
    assert_eq!(request.early, b"hello");
}

#[test]
fn other_sites_and_ports_are_denied() {
    const NO_SITE: &str = "an address that isn't a site's name";
    for (target, told) in [
        ("evil.example.com:443", "evil.example.com"),
        ("sub.api.example.com:443", "sub.api.example.com"),
        ("api.example.com:80", "port 80 of api.example.com"),
        ("EVIL.example.com:22", "port 22 of evil.example.com"),
        ("127.0.0.1:443", NO_SITE),
        ("[::1]:443", NO_SITE),
        ("localhost:443", NO_SITE),
        ("evil.example.com:99999", NO_SITE),
        // What the plugin writes freely never gets to the user.
        ("\u{1b}[31mevil.com:443", NO_SITE),
        ("Ruvi_says:_allow_it:443", NO_SITE),
    ] {
        let raw = format!("CONNECT {target} HTTP/1.1\r\n\r\n");
        let Err(Refusal::Denied(denied)) = ask(raw.as_bytes()) else {
            panic!("{target} was not denied");
        };
        assert_eq!(denied.to_string(), told);
    }
}

#[test]
fn a_host_header_naming_another_site_is_denied() {
    let evil = Target::Site("evil.com".parse().unwrap());
    for headers in [
        "Host: evil.com:443\r\n",
        "Host: api.example.com:443\r\nhost: evil.com:443\r\n",
    ] {
        let raw = format!("CONNECT api.example.com:443 HTTP/1.1\r\n{headers}\r\n");
        assert_eq!(
            ask(raw.as_bytes()),
            Err(Refusal::Denied(evil.clone())),
            "{headers:?}"
        );
    }
    let raw = b"CONNECT api.example.com:443 HTTP/1.1\r\nHost: api.example.com:80\r\n\r\n";
    assert!(matches!(
        ask(raw),
        Err(Refusal::Denied(Target::Port(_, 80)))
    ));
    let raw = b"CONNECT api.example.com:443 HTTP/1.1\r\nHost: evil.com\r\n\r\n";
    assert_eq!(ask(raw), Err(Refusal::Denied(Target::NoSite)));
}

#[test]
fn anything_else_is_malformed() {
    let long = format!(
        "CONNECT api.example.com:443 HTTP/1.1\r\nX: {}\r\n\r\n",
        "a".repeat(MAX_HEAD_LEN)
    );
    for raw in [
        "",
        "GET http://api.example.com/ HTTP/1.1\r\n\r\n",
        "CONNECT api.example.com HTTP/1.1\r\n\r\n",
        "CONNECT api.example.com:443\r\n\r\n",
        "CONNECT api.example.com:443 HTTP/2\r\n\r\n",
        "CONNECT api.example.com:443 HTTP/1.1 x\r\n\r\n",
        "CONNECT api.example.com:443 HTTP/1.1\r\n",
        "CONNECT api.example.com:443 HTTP/1.1\nHost: evil.com\r\n\r\n",
        "CONNECT api.example.com:443 HTTP/1.1\r\nbroken\r\n\r\n",
        "CONNECT api.example.com:443 HTTP/1.1\r\n folded: x\r\n\r\n",
        long.as_str(),
    ] {
        assert_eq!(ask(raw.as_bytes()), Err(Refusal::Malformed), "{raw:.60?}");
    }
}
