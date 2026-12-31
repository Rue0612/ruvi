use super::*;

fn shown(text: &str) -> String {
    let mut names = LinkNames::default();
    assert!(names.take("[Hash Map]: https://example.org/map"));
    assert!(names.take("[`default`]: https://example.org/default \"title\""));
    without_addresses(text, &names)
}

#[test]
fn a_link_is_its_text() {
    for (markdown, want) in [
        (
            "the [`Eq`](https://a.org/Eq.html) and [`Hash`](b) traits",
            "the `Eq` and `Hash` traits",
        ),
        ("[a](https://a.org/x_(y)) b", "a b"),
        ("[a](<x y> 'a title)') b", "a b"),
        ("[a](x \"a title\") b", "a b"),
        ("see [the\nmodule](https://a.org).", "see the\nmodule."),
        ("![logo](a.png)", "logo"),
        ("[![logo](a.png)](https://a.org) b", "logo b"),
        ("[a[0]](x)", "a[0]"),
        ("[é](ü)é", "éé"),
    ] {
        assert_eq!(shown(markdown), want, "{markdown}");
    }
}

#[test]
fn a_link_by_name_is_its_text_when_the_name_has_an_address() {
    for (markdown, want) in [
        ("A [hash  map] of", "A hash  map of"),
        ("A [table][hash map] of", "A table of"),
        ("[`default`][] and [`default`]", "`default` and `default`"),
        ("[`get`] and [a][b]", "[`get`] and [a][b]"),
    ] {
        assert_eq!(shown(markdown), want, "{markdown}");
    }
}

#[test]
fn what_is_no_link_stays() {
    for text in [
        "`a[0](x)` and ``b`[c](d)``",
        "a[0] (x), [x] done, [ ] to do",
        "\\[a](b)",
        "[a](b c)",
        "[](https://a.org)",
        "<https://a.org> https://b.org",
        "[a](never closed",
        "an [open one",
        "` [a",
    ] {
        assert_eq!(shown(text), text);
    }
}

#[test]
fn only_a_name_with_an_address_is_taken() {
    let mut names = LinkNames::default();
    for line in ["[a]:", "[^1]: a note", "[a] b", "text [a]: b", "[]: b"] {
        assert!(!names.take(line), "{line}");
    }
}

#[test]
fn a_hostile_text_takes_no_long_time() {
    let start = std::time::Instant::now();
    for part in ["[", "[](", "[a](", "`[a]", "[a][", "]"] {
        let _ = shown(&part.repeat(50_000));
    }
    let _ = shown(&("[a".repeat(50_000) + &"]".repeat(50_000)));
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}
