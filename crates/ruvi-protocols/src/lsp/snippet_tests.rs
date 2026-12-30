//! How LSP snippets are read.

use super::*;

/// The text, and for each stop its number, its text and `*` when the cursor
/// goes there.
fn read(source: &str) -> (String, Vec<String>) {
    let snippet = Snippet::parse(source);
    let stops = snippet.stops.iter().map(|stop| {
        let mark = if stop.main { "*" } else { "" };
        format!(
            "{}{mark}={}",
            stop.number,
            &snippet.text[stop.range.clone()]
        )
    });
    (snippet.text.clone(), stops.collect())
}

fn check(source: &str, text: &str, stops: &[&str]) {
    let (found, found_stops) = read(source);
    assert_eq!(found, text, "text of {source:?}");
    assert_eq!(found_stops, stops, "stops of {source:?}");
}

#[test]
fn stops_keep_their_default_text() {
    check("println!(\"$1\")$0", "println!(\"\")", &["1*=", "0*="]);
    check(
        "for ${1:i} in ${2:iter} {\n\t$0\n}",
        "for i in iter {\n\t\n}",
        &["1*=i", "2*=iter", "0*="],
    );
    check("${1|pub,pub(crate)|} fn", "pub fn", &["1*=pub", "0*="]);
    check("${1|a\\,b,c|}", "a,b", &["1*=a,b", "0*="]);
}

#[test]
fn the_end_is_the_last_stop_when_there_is_none() {
    check("plain", "plain", &["0*="]);
    assert_eq!(Snippet::parse("plain").stops[0].range, 5..5);
}

#[test]
fn digits_end_where_a_word_goes_on() {
    // Why: `$1abc` is field 1 and then `abc`, not a variable `1abc`.
    check("$1abc", "abc", &["1*=", "0*="]);
}

#[test]
fn escapes_variables_and_broken_snippets_stay_readable() {
    check(
        "a \\$1 \\} ${TM_FILENAME:x} $TM_LINE.",
        "a $1 } x .",
        &["0*="],
    );
    check("${unclosed", "${unclosed", &["0*="]);
    check("$99999999999 cost $", " cost $", &["0*="]);
    check("fn() { ${1:a} }", "fn() { a }", &["1*=a", "0*="]);
}

#[test]
fn a_stop_inside_another_knows_its_parent() {
    let snippet = Snippet::parse("${1:outer ${2:inner}}");
    assert_eq!(snippet.text, "outer inner");
    let parents: Vec<_> = snippet.stops.iter().map(|stop| stop.parent).collect();
    assert_eq!(parents, [None, Some(0), None]);
    assert_eq!(snippet.stops[0].range, 0..11);
    assert_eq!(snippet.stops[1].range, 6..11);
}

#[test]
fn a_repeated_field_starts_with_the_same_text() {
    check(
        "for $1 = 0; ${1:i} < $2; $1++",
        "for i = 0; i < ; i++",
        &["1=i", "1*=i", "2*=", "1=i", "0*="],
    );
    // A field inside itself repeats nothing.
    check("${1:$1}", "", &["1*=", "1=", "0*="]);
}

#[test]
fn a_hostile_snippet_stays_small_and_quick() {
    // Why: snippets come from a program Ruvi doesn't control. Without limits
    // these overflow the stack, take minutes or fill the memory.
    let deep = "${1:".repeat(100_000) + &"}".repeat(100_000);
    let _ = Snippet::parse(&deep);
    let unclosed = "${1:".repeat(100_000);
    assert_eq!(Snippet::parse(&unclosed).text, unclosed);
    let bomb = format!("${{1:{}}}{}", "a".repeat(10_000), "$1".repeat(100_000));
    let read = Snippet::parse(&bomb);
    assert!(read.text.len() <= 10_000 + MAX_REPEATED_BYTES);
    assert!(read.stops.len() <= MAX_STOPS + 1);
}
