use super::*;

#[test]
fn raw_preserve_trim_breaks_at_spaces_and_inside_long_words() {
    let opts = WrapOptions::default();
    assert_eq!(wrap_line("one two three", 7, opts), ["one two", "three"]);
    assert_eq!(wrap_line("", 10, opts), [""]);
    assert_eq!(wrap_line("abcdefgh", 3, opts), ["abc", "def", "gh"]);
    assert_eq!(
        wrap_line("see /a/very/long/path/to.rs", 16, opts),
        ["see", "/a/very/long/pat", "h/to.rs"]
    );
}

#[test]
fn preserve_keeps_leading_and_internal_spaces() {
    let opts = WrapOptions::default();
    assert_eq!(
        wrap_line("  1 %a   \"a.rs\"", 36, opts),
        ["  1 %a   \"a.rs\""]
    );
    // Leading spaces before the first word are not a break point.
    assert_eq!(
        wrap_line("    abcdefghijklmnop", 16, opts),
        ["    abcdefghijkl", "mnop"]
    );
    // Multiple spaces before a wrap break are trimmed cleanly.
    assert_eq!(wrap_line("a  b  c", 6, opts), ["a  b", "c"]);
}

#[test]
fn trailing_space_retain_keeps_spaces_on_wrapped_rows() {
    let opts = WrapOptions {
        trailing_spaces: TrailingSpacePolicy::Retain,
        ..WrapOptions::default()
    };
    assert_eq!(wrap_line("one two", 5, opts), ["one ", "two"]);
    assert_eq!(wrap_line("one two", 3, opts), ["one ", "two"]);
    assert_eq!(wrap_line("abcdefgh", 3, opts), ["abc", "def", "gh"]);
    assert_eq!(wrap_line("a   b", 3, opts), ["a   ", "b"]);
}

#[test]
fn collapse_whitespace_normalizes_runs_and_skips_blank_lines() {
    let opts = WrapOptions {
        whitespace: WhitespacePolicy::Collapse,
        ..WrapOptions::default()
    };
    assert_eq!(wrap_line("", 10, opts), Vec::<String>::new());
    assert_eq!(wrap_line("   \t  ", 10, opts), Vec::<String>::new());
    assert_eq!(
        wrap_line("  alpha   beta\tgamma  ", 20, opts),
        ["alpha beta gamma"]
    );
    assert_eq!(
        wrap_line("  alpha   beta\tgamma  ", 10, opts),
        ["alpha beta", "gamma"]
    );
    // Direct byte-range call with Collapse also skips blanks and trims edges.
    assert_eq!(
        wrap_line_ranges("   ", 10, opts),
        Vec::<(usize, usize)>::new()
    );
    let text = "  foo   bar  ";
    let ranges = wrap_line_ranges(text, 5, opts);
    let slices: Vec<&str> = ranges.into_iter().map(|(s, e)| &text[s..e]).collect();
    assert_eq!(slices, ["foo", "bar"]);
}

#[test]
fn long_word_keep_whole_never_breaks_mid_word() {
    let opts = WrapOptions {
        long_words: LongWordPolicy::KeepWhole,
        ..WrapOptions::default()
    };
    assert_eq!(
        wrap_line("superlongword next", 5, opts),
        ["superlongword", "next"]
    );
    assert_eq!(
        wrap_line("hi superlongword next", 5, opts),
        ["hi", "superlongword", "next"]
    );
    assert_eq!(wrap_line("superlongword", 5, opts), ["superlongword"]);
    assert_eq!(wrap_line("", 5, opts), [""]);
}

#[test]
fn width_modes_distinguish_raw_visible_and_visible_text() {
    // Tab width: Raw = 0, Visible = 8 (<U+0009>), VisibleText = 1 (" ").
    let raw = WrapOptions {
        width_mode: WidthMode::Raw,
        ..WrapOptions::default()
    };
    let visible = WrapOptions {
        width_mode: WidthMode::Visible,
        ..WrapOptions::default()
    };
    let visible_text_opts = WrapOptions {
        width_mode: WidthMode::VisibleText,
        ..WrapOptions::default()
    };

    assert_eq!(wrap_line("ab\tcd", 5, raw), ["ab\tcd"]);
    assert_eq!(wrap_line("ab\tcd", 10, visible), ["ab\t", "cd"]);
    assert_eq!(wrap_line("ab\tcd", 5, visible_text_opts), ["ab\tcd"]);
    assert_eq!(wrap_line("ab\tcd", 4, visible_text_opts), ["ab\tc", "d"]);

    // Invisible zero-width space <U+200B> counts as 8 columns in Visible and VisibleText.
    assert_eq!(wrap_line("ab\u{200B}cd", 10, raw), ["ab\u{200B}cd"]);
    assert_eq!(wrap_line("ab\u{200B}cd", 10, visible), ["ab\u{200B}", "cd"]);
    assert_eq!(
        wrap_line("ab\u{200B}cd", 10, visible_text_opts),
        ["ab\u{200B}", "cd"]
    );
}

#[test]
fn max_lines_stops_early_and_respects_existing_buffer() {
    let mut out = vec!["existing".to_owned()];
    let opts = WrapOptions {
        max_lines: Some(2),
        ..WrapOptions::default()
    };
    wrap_line_into("abcdefgh ij klmnop qrstuv", 3, opts, &mut out);
    assert_eq!(out, ["existing", "abc", "def"]);

    let zero_opts = WrapOptions {
        max_lines: Some(0),
        ..WrapOptions::default()
    };
    assert_eq!(
        wrap_line("anything here", 10, zero_opts),
        Vec::<String>::new()
    );

    let text = "one two three four five six seven eight";
    let capped = wrap_line(text, 8, opts);
    let full = wrap_line(text, 8, WrapOptions::default());
    assert_eq!(capped, full[..2]);
}

#[test]
fn wide_graphemes_and_combining_marks_never_split_or_loop() {
    let opts = WrapOptions::default();
    assert_eq!(wrap_line("日本語", 3, opts), ["日", "本", "語"]);
    assert_eq!(wrap_line("日", 1, opts), ["日"]);
    assert_eq!(wrap_line("日", 0, opts), ["日"]);
    assert_eq!(wrap_line("a 日", 1, opts), ["a", "日"]);
    // Combining acute accent stays attached to its base character.
    assert_eq!(wrap_line("e\u{0301}x", 1, opts), ["e\u{0301}", "x"]);
}

#[test]
fn byte_ranges_respect_base_offset_and_zero_copy_slices() {
    let text = "first\none two three";
    let second_start = 6;
    let mut ranges = Vec::new();
    wrap_line_ranges_into(
        &text[second_start..],
        7,
        WrapOptions::default(),
        second_start,
        &mut ranges,
    );
    let slices: Vec<&str> = ranges.into_iter().map(|(s, e)| &text[s..e]).collect();
    assert_eq!(slices, ["one two", "three"]);
}
