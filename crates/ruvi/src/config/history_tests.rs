use super::*;

fn readable(text: &str) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    fs::write(&path, text).unwrap();
    is_readable(&path)
}

#[test]
fn every_history_is_off_and_has_an_expiry() {
    let history = RuviConfig::default().history;
    assert_eq!(history.keep(), Keep::default());
    let on: HistoryConfig = toml::from_str("[undo]\nenabled = true\n").unwrap();
    assert_eq!(
        on.keep().undo,
        Some(Duration::from_secs(DEFAULT_KEEP_DAYS * SECS_PER_DAY))
    );
}

#[test]
fn a_config_that_cannot_be_understood_erases_nothing() {
    assert!(readable("config_version = 4\nnumber = true\n"));
    assert!(readable("[history.marks]\nenabled = true\n"));
    assert!(!readable("number = [oops\n"));
    assert!(!readable("config_version = 99\n"));
    assert!(!readable("[history.marks]\nenable = true\n"));
    assert!(!readable("config_version = 2\nundofile = true\n"));
}
