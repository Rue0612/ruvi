use super::{Site, SiteError, blocked_sites_message, granted_sites};

#[test]
fn a_site_is_lowercased_and_loses_its_trailing_dot() {
    let site: Site = "API.Example.com.".parse().unwrap();
    assert_eq!(site.as_str(), "api.example.com");
    assert_eq!(site.to_string(), "api.example.com");
}

#[test]
fn anything_but_a_public_domain_name_is_refused() {
    let long_label = format!("{}.com", "a".repeat(64));
    let long_name = format!("{}com", "abcdefghi.".repeat(26));
    let cases = [
        ("", SiteError::Length),
        (long_name.as_str(), SiteError::Length),
        ("api.example.com\0.evil.com", SiteError::Character),
        ("api.example.com\r\nHost: evil.com", SiteError::Character),
        (" api.example.com", SiteError::Character),
        ("api.example.com@evil.com", SiteError::Character),
        ("api.example.com:443", SiteError::Character),
        ("https://api.example.com", SiteError::Character),
        ("*.example.com", SiteError::Character),
        ("exämple.com", SiteError::Character),
        ("-bad.example.com", SiteError::Label),
        ("bad-.example.com", SiteError::Label),
        ("a..example.com", SiteError::Label),
        (long_label.as_str(), SiteError::Label),
        ("127.0.0.1", SiteError::Address),
        ("127.1", SiteError::Address),
        ("example.0x7f", SiteError::Address),
        ("localhost", SiteError::Local),
        ("intranet", SiteError::Local),
        ("metadata.google.internal", SiteError::Local),
        ("printer.local", SiteError::Local),
        ("a.localhost", SiteError::Local),
    ];
    for (raw, expected) in cases {
        assert_eq!(raw.parse::<Site>(), Err(expected), "{raw:?}");
    }
}

#[test]
fn only_sites_both_requested_and_allowed_are_granted() {
    let site = |name: &str| name.parse::<Site>().unwrap();
    let requested = [site("a.example.com"), site("b.example.com")];
    let allowed = [site("b.example.com"), site("c.example.com")];
    let granted = granted_sites(&requested, &allowed);
    assert_eq!(granted, [site("b.example.com")].into());
    assert!(granted_sites(&requested, &[]).is_empty());
}

fn sites(names: &[&str]) -> Vec<Site> {
    names.iter().map(|n| n.parse().unwrap()).collect()
}

#[test]
fn a_blocked_site_is_named_with_the_line_that_allows_it() {
    let message = blocked_sites_message(
        "weather",
        &sites(&["api.example.com"]),
        &[],
        "[plugin.weather]",
    );
    assert_eq!(
        message.as_deref(),
        Some(
            "Plugin weather can't reach api.example.com.\nTo allow it, set this under \
             [plugin.weather] in config.toml and restart Ruvi:\nsites = [\"api.example.com\"]"
        )
    );
}

// Why: the line replaces the one already there, so it must not close a site.
#[test]
fn the_line_keeps_what_was_already_allowed_and_lists_each_site_once() {
    let message = blocked_sites_message(
        "w",
        &sites(&["a.com", "b.com", "c.com", "b.com"]),
        &sites(&["mine.org", "a.com"]),
        "[plugin.w]",
    )
    .unwrap();
    assert!(message.starts_with("Plugin w can't reach b.com, c.com.\nTo allow them,"));
    assert!(message.ends_with("\nsites = [\"mine.org\", \"a.com\", \"b.com\", \"c.com\"]"));
}

#[test]
fn nothing_is_said_when_no_site_is_blocked() {
    let allowed = sites(&["a.com"]);
    assert_eq!(
        blocked_sites_message("w", &allowed, &allowed, "[plugin.w]"),
        None
    );
    assert_eq!(blocked_sites_message("w", &[], &[], "[plugin.w]"), None);
}
