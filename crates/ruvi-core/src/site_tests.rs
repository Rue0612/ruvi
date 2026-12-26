use super::{Site, SiteError, granted_sites};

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
