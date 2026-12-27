use proptest::prelude::*;

use super::*;

#[test]
fn ordinary_text_is_borrowed() {
    for text in [
        "",
        "let x = 1;",
        "café 日本語 한국어",
        "שלום مرحبا",
        "e\u{301}",
        "हिन्दी",
    ] {
        assert!(matches!(visible_text(text), Cow::Borrowed(t) if t == text));
    }
}

#[test]
fn invisible_characters_show_their_code() {
    for (text, shown) in [
        ("a\u{202E}b", "a<U+202E>b"),
        ("a\u{2066}b\u{2069}", "a<U+2066>b<U+2069>"),
        ("a\u{200B}b", "a<U+200B>b"),
        ("a\u{200C}b", "a<U+200C>b"),
        ("a\u{200D}b", "a<U+200D>b"),
        ("\u{FEFF}a", "<U+FEFF>a"),
        ("a\u{AD}b", "a<U+00AD>b"),
        ("a\u{E0041}", "a<U+E0041>"),
        ("a\u{3164}", "a<U+3164>"),
        ("a\u{2028}b", "a<U+2028>b"),
        ("a\u{1B}[31m", "a<U+001B>[31m"),
        ("a\u{9B}b\u{7F}", "a<U+009B>b<U+007F>"),
    ] {
        assert_eq!(visible_text(text), shown);
    }
}

#[test]
fn a_tab_is_a_space() {
    assert_eq!(visible_text("a\tb"), "a b");
}

#[test]
fn emoji_stay_whole() {
    for emoji in [
        "👨\u{200D}👩\u{200D}👧",
        "🧑🏽\u{200D}💻",
        "🏳\u{FE0F}\u{200D}🌈",
        "❤\u{FE0F}",
        "ℹ\u{FE0F}",
        "✓\u{FE0E}",
        "1\u{FE0F}\u{20E3}",
        "🇧🇷",
    ] {
        assert_eq!(visible_text(emoji), emoji);
    }
}

/// What makes an emoji hides nothing next to a letter, twice in a row, or at
/// the end.
#[test]
fn emoji_characters_out_of_place_show_their_code() {
    for (text, shown) in [
        ("a\u{FE0F}", "a<U+FE0F>"),
        ("=\u{FE0F}", "=<U+FE0F>"),
        ("1\u{FE0F}", "1<U+FE0F>"),
        ("中\u{FE0F}", "中<U+FE0F>"),
        ("❤\u{FE0F}\u{FE0F}", "❤\u{FE0F}<U+FE0F>"),
        ("❤\u{FE01}", "❤<U+FE01>"),
        ("🦀\u{200D}", "🦀<U+200D>"),
        ("🦀\u{200D}\u{200D}🦀", "🦀<U+200D><U+200D>🦀"),
        ("🦀\u{E0061}", "🦀<U+E0061>"),
    ] {
        assert_eq!(visible_text(text), shown);
    }
}

/// An accent with no letter under it takes no column.
#[test]
fn a_cluster_without_width_shows_its_code() {
    assert_eq!(visible_text("\u{301}a"), "<U+0301>a");
}

#[test]
fn every_invisible_character_next_to_letters_shows_its_code() {
    for ch in INVISIBLE_CHARS
        .iter()
        .flat_map(|&(first, last)| first..=last)
    {
        let text = format!("a{ch}b");
        let shown = format!("a<U+{:04X}>b", u32::from(ch));
        assert_eq!(visible_text(&text), shown);
    }
}

proptest! {
    #[test]
    fn shown_text_never_changes_again(text in any::<String>()) {
        let once = visible_text(&text).into_owned();
        prop_assert_eq!(visible_text(&once), once.as_str());
    }

    #[test]
    fn every_cluster_takes_a_column(text in any::<String>()) {
        for g in text.graphemes(true) {
            prop_assert!(visible_grapheme(g).width() > 0);
        }
    }
}

/// Nothing is lost when a line is cut, and no row is wider than asked, with
/// wide characters, tabs and invisible ones too.
#[test]
fn a_cut_line_keeps_all_its_text() {
    assert_eq!(cut_text("", 4, 4), [""]);
    assert_eq!(cut_text("abcdef", 4, 4), ["abcd", "ef"]);
    assert_eq!(cut_text("\tab", 4, 4), ["\t", "ab"]);
    assert_eq!(cut_text("日本語", 5, 4), ["日本", "語"]);
    let hidden = "ab\u{200b}cd";
    assert_eq!(cut_text(hidden, 3, 4).concat(), hidden);
    assert!(cut_text(hidden, 3, 4).len() > 2);
}
