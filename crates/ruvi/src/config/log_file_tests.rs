use std::time::Duration;

use log::Level;

use super::*;

#[test]
fn nothing_in_a_record_breaks_or_hides_in_the_line() {
    let written = line(
        &Record::builder()
            .level(Level::Warn)
            .target("ruvi::a\nb")
            .args(format_args!(
                "theme={} x\r\ny\t\u{1b}[31m\u{9b}\u{2028}\u{202e} ação",
                "evil\nname"
            ))
            .build(),
        UNIX_EPOCH + Duration::from_micros(1_000_000_000_123_456),
    );
    assert_eq!(
        written,
        "2001-09-09T01:46:40.123456Z  WARN ruvi::a<U+000A>b: theme=evil<U+000A>name \
         x<U+000D><U+000A>y<U+0009><U+001B>[31m<U+009B><U+2028><U+202E> ação\n"
    );
}

#[test]
fn dates_follow_the_calendar() {
    for (days, expected) in [
        (0, (1970, 1, 1)),
        (11_016, (2000, 2, 29)),
        (11_017, (2000, 3, 1)),
        (20_453, (2025, 12, 31)),
        (47_540, (2100, 2, 28)),
        (47_541, (2100, 3, 1)),
    ] {
        assert_eq!(date(days), expected, "day {days}");
    }
}

#[test]
fn the_longest_target_wins() {
    let filter = Filter::parse("error, ruvi::lsp=debug,ruvi::lsp::sync=off").unwrap();
    assert_eq!(filter.level_of("ruvi::app"), LevelFilter::Error);
    assert_eq!(filter.level_of("ruvi::lsp"), LevelFilter::Debug);
    assert_eq!(filter.level_of("ruvi::lsp::sync"), LevelFilter::Off);
    assert_eq!(filter.max_level(), LevelFilter::Debug);
}

#[test]
fn a_level_or_a_target_alone() {
    let level = Filter::parse("DEBUG").unwrap();
    assert_eq!(level.level_of("ruvi_core::buffer"), LevelFilter::Debug);
    // Naming only a target writes all of it, and nothing else.
    let target = Filter::parse("ruvi::plugin").unwrap();
    assert_eq!(target.level_of("ruvi::plugin"), LevelFilter::Trace);
    assert_eq!(target.level_of("ruvi::app"), LevelFilter::Off);
}

#[test]
fn a_wrong_list_is_refused() {
    for wrong in ["", " , ", "ruvi=loud", "ruvi[span]=debug", "a b"] {
        assert_eq!(Filter::parse(wrong), None, "{wrong:?}");
    }
}

#[test]
fn a_librarys_records_are_not_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ruvi.log");
    let logger = FileLog {
        file: open_private(&path).unwrap(),
        filter: Filter::parse("trace").unwrap(),
    };
    for target in ["arboard", "ruvi::app"] {
        logger.log(
            &Record::builder()
                .level(Level::Error)
                .target(target)
                .args(format_args!("from {target}"))
                .build(),
        );
    }
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        text.ends_with("ERROR ruvi::app: from ruvi::app\n"),
        "{text}"
    );
    assert_eq!(text.lines().count(), 1, "{text}");
}
