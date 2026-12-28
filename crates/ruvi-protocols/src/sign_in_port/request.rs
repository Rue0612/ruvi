//! The one request the port takes: `GET <path>` from a browser of this
//! computer.

use ruvi_plugin_sdk::services::SignInListen;

use crate::http_head::parse_header;

/// Lower ports belong to the system.
const FIRST_USER_PORT: u16 = 1024;
const MAX_PATH_LEN: usize = 256;
const MAX_TARGET_LEN: usize = 8 * 1024;
/// The names of this computer that a sign-in page sends the browser to.
const LOCAL_NAMES: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

/// Why a service can't have the port it asks for.
pub(super) fn check(asked: &SignInListen) -> Result<(), String> {
    if asked.port < FIRST_USER_PORT {
        return Err(format!("the port must be {FIRST_USER_PORT} or higher"));
    }
    let path = &asked.path;
    let plain = path.bytes().all(|b| b.is_ascii_graphic()) && !path.contains(['?', '#']);
    if !path.starts_with('/') || path.len() > MAX_PATH_LEN || !plain {
        return Err("the path must start with `/` and have no query".to_owned());
    }
    Ok(())
}

/// The path and query of the request with this `head`, when it is the answer
/// that `asked` waits for.
pub(super) fn answer(head: &[u8], asked: &SignInListen) -> Option<String> {
    // The cookies of other programs may hold any byte. A name or an address
    // with a replaced one is refused below.
    let head = String::from_utf8_lossy(head);
    let mut lines = head.split("\r\n");
    let target = lines
        .next()?
        .strip_prefix("GET ")?
        .strip_suffix(" HTTP/1.1")?;
    let path = target.split_once('?').map_or(target, |(path, _)| path);
    let plain = target.bytes().all(|b| b.is_ascii_graphic() && b != b'#');
    if !plain || target.len() > MAX_TARGET_LEN || path != asked.path {
        return None;
    }
    let mut named = false;
    for line in lines {
        let (name, value) = parse_header(line)?;
        if name.eq_ignore_ascii_case("host") {
            // Another name means that a site made the browser take this
            // computer for its own server.
            if named || !is_this_port(value, asked.port) {
                return None;
            }
            named = true;
        }
    }
    named.then(|| target.to_owned())
}

fn is_this_port(host: &str, port: u16) -> bool {
    let Some(name) = host.strip_suffix(&format!(":{port}")) else {
        return false;
    };
    LOCAL_NAMES.iter().any(|own| name.eq_ignore_ascii_case(own))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked() -> SignInListen {
        SignInListen {
            port: 45123,
            path: "/callback".to_owned(),
        }
    }

    fn get(target: &str, host: &str) -> Option<String> {
        let head = format!("GET {target} HTTP/1.1\r\nHost: {host}\r\nCookie: a=b");
        answer(head.as_bytes(), &asked())
    }

    #[test]
    fn the_browsers_answer_gives_its_path_and_query_alone() {
        for host in [
            "localhost:45123",
            "LOCALHOST:45123",
            "127.0.0.1:45123",
            "[::1]:45123",
        ] {
            let target = "/callback?code=a%20b&state=c";
            assert_eq!(get(target, host).as_deref(), Some(target), "{host}");
        }
        assert_eq!(
            get("/callback", "localhost:45123").as_deref(),
            Some("/callback")
        );
    }

    #[test]
    fn another_path_is_not_the_answer() {
        for target in [
            "/",
            "/favicon.ico",
            "/callback/",
            "/callback2?code=1",
            "//callback",
            "/%63allback",
            "/x/../callback",
            "http://localhost:45123/callback",
            "/callback#a",
            "/callback?a b",
            "/callback?\u{e9}",
            "/callback?\x07",
            "",
        ] {
            assert_eq!(get(target, "localhost:45123"), None, "{target}");
        }
    }

    // Why: a site can point its own name at 127.0.0.1 (DNS rebinding).
    #[test]
    fn another_host_is_not_this_computer() {
        for host in [
            "evil.example.com:45123",
            "localhost",
            "localhost:45124",
            "localhost:80",
            "localhost.evil.example.com:45123",
            "evil@localhost:45123",
            "",
            ":45123",
        ] {
            assert_eq!(get("/callback?code=1", host), None, "{host}");
        }
    }

    #[test]
    fn only_a_well_formed_get_counts() {
        for head in [
            "POST /callback HTTP/1.1\r\nHost: localhost:45123",
            "HEAD /callback HTTP/1.1\r\nHost: localhost:45123",
            "GET /callback HTTP/1.0\r\nHost: localhost:45123",
            "GET /callback HTTP/2\r\nHost: localhost:45123",
            "GET  /callback HTTP/1.1\r\nHost: localhost:45123",
            "GET /callback HTTP/1.1",
            "GET /callback HTTP/1.1\r\nHost: localhost:45123\r\nHost: localhost:45123",
            "GET /callback HTTP/1.1\r\nHost: localhost:45123\r\n folded: x",
            "GET /callback HTTP/1.1\r\nHost: localhost:45123\r\nno colon",
            "GET /callback HTTP/1.1\nHost: localhost:45123",
            "",
        ] {
            assert_eq!(answer(head.as_bytes(), &asked()), None, "{head}");
        }
        for head in [
            &b"GET /callback?\xff HTTP/1.1\r\nHost: localhost:45123"[..],
            b"GET /callback HTTP/1.1\r\nHost: localhost\xff:45123",
        ] {
            assert_eq!(answer(head, &asked()), None);
        }
        let long = format!("/callback?{}", "a".repeat(MAX_TARGET_LEN));
        assert_eq!(get(&long, "localhost:45123"), None);
    }

    /// Why: a browser sends the cookies of every program on `localhost`.
    #[test]
    fn a_strange_cookie_doesnt_hide_the_answer() {
        let head = b"GET /callback HTTP/1.1\r\nHost: localhost:45123\r\nCookie: a=\xff";
        assert_eq!(answer(head, &asked()).as_deref(), Some("/callback"));
    }

    #[test]
    fn a_service_gets_only_a_plain_path_and_a_user_port() {
        assert_eq!(check(&asked()), Ok(()));
        let with = |port, path: &str| {
            check(&SignInListen {
                port,
                path: path.to_owned(),
            })
        };
        assert!(with(1023, "/callback").is_err());
        assert!(with(0, "/callback").is_err());
        for path in [
            "",
            "callback",
            "/a?b",
            "/a#b",
            "/a b",
            "/\n",
            "/\u{e9}",
            &"/a".repeat(200),
        ] {
            assert!(with(45123, path).is_err(), "{path}");
        }
    }
}
