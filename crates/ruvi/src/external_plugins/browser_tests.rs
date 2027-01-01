//! Which addresses `browser/open` accepts, and what the user reads.

use serde_json::json;

use super::*;

#[test]
fn the_question_names_the_site_and_shows_the_whole_address() {
    let url = "https://claude.com/oauth?code=true&redirect_uri=http%3A%2F%2Flocalhost%3A1%2F";
    let question = question(json!({ "url": url })).unwrap();
    assert_eq!(question.message, format!("Site: claude.com\n{url}"));
    assert_eq!(question.cancel_id.as_deref(), Some(CANCEL));
    let labels: Vec<_> = question.choices.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["Open", "Copy the address", "Don't open"]);
}

#[test]
fn only_a_plain_https_address_passes() {
    for url in [
        "https://claude.ai",
        "https://a-b.example.com/x?y=z#w",
        "https://example.com?next=https://other.com/@a",
    ] {
        assert!(host_of(url).is_ok(), "{url}");
    }
    let long = format!("https://example.com/{}", "a".repeat(MAX_URL_CHARS));
    for url in [
        "",
        "http://example.com",
        "file:///etc/passwd",
        "HTTPS://example.com",
        "--version",
        "https://",
        "https:///x",
        "https://localhost/x",
        "https://claude.ai@evil.com/",
        "https://claude.ai:443@evil.com/",
        "https://example.com:8080/",
        "https://[::1]/",
        "https://example..com/",
        "https://ex\u{430}mple.com/",
        "https://example.com/\u{202E}x",
        "https://example.com\\@evil.com/",
        "https://example.com/a b",
        "https://example.com/\nx",
        "https://example.com/$(x)`y`",
        &long,
    ] {
        assert!(host_of(url).is_err(), "{url}");
    }
}
