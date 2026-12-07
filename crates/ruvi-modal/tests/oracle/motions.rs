use super::harness::assert_matches_oracle;

#[test]
fn oracle_basic_hjkl_and_counts() {
    let doc = "abcdef\nxy\n1234567890";

    assert_matches_oracle("3l", doc, "3l", doc, 0, 3, "NORMAL");
    assert_matches_oracle("3l_2h", doc, "3l2h", doc, 0, 1, "NORMAL");
    assert_matches_oracle("clamp_eol", doc, "99l", doc, 0, 5, "NORMAL");
    assert_matches_oracle("clamp_bol", doc, "3l99h", doc, 0, 0, "NORMAL");
    assert_matches_oracle("2j", doc, "2j", doc, 2, 0, "NORMAL");
    assert_matches_oracle("2j_k", doc, "2jk", doc, 1, 0, "NORMAL");
    assert_matches_oracle("clamp_eof_bof", doc, "99j99k", doc, 0, 0, "NORMAL");
}

#[test]
fn oracle_curswant_across_short_long_and_empty_lines() {
    let doc = "abcdef\n\nx\n123456789";

    assert_matches_oracle("curswant_over_empty", doc, "4lj", doc, 1, 0, "NORMAL");
    assert_matches_oracle("curswant_over_short", doc, "4l2j", doc, 2, 0, "NORMAL");
    assert_matches_oracle(
        "curswant_restores_on_long",
        doc,
        "4l3j",
        doc,
        3,
        4,
        "NORMAL",
    );
    assert_matches_oracle("curswant_back_up", doc, "4l3j2k", doc, 1, 0, "NORMAL");
    assert_matches_oracle("curswant_back_to_top", doc, "4l3j3k", doc, 0, 4, "NORMAL");

    // `$` sets curswant to EOL across j/k; `[count]$` moves down count-1 lines
    assert_matches_oracle("dollar_curswant", doc, "$3j", doc, 3, 8, "NORMAL");
    assert_matches_oracle("2_dollar", doc, "2$", doc, 1, 0, "NORMAL");
    assert_matches_oracle("4_dollar", doc, "4$", doc, 3, 8, "NORMAL");
}

#[test]
fn oracle_word_motions_w_b_e_and_counts() {
    let doc = "foo.bar_baz + qux\n\n   end_word";

    assert_matches_oracle("w_1", doc, "w", doc, 0, 3, "NORMAL");
    assert_matches_oracle("2w", doc, "2w", doc, 0, 4, "NORMAL");
    assert_matches_oracle("4w", doc, "4w", doc, 0, 14, "NORMAL");
    assert_matches_oracle("5w_empty_line", doc, "5w", doc, 1, 0, "NORMAL");
    assert_matches_oracle("6w_next_line_word", doc, "6w", doc, 2, 3, "NORMAL");

    assert_matches_oracle("w_then_b", doc, "6wb", doc, 1, 0, "NORMAL");
    assert_matches_oracle("w_then_2b", doc, "6w2b", doc, 0, 14, "NORMAL");
    assert_matches_oracle("e_1", doc, "e", doc, 0, 2, "NORMAL");
    assert_matches_oracle("2e", doc, "2e", doc, 0, 3, "NORMAL");
    assert_matches_oracle("3e", doc, "3e", doc, 0, 10, "NORMAL");
    assert_matches_oracle("6e_cross_empty_line", doc, "6e", doc, 2, 10, "NORMAL");
}

#[test]
fn oracle_line_and_buffer_anchors_0_caret_dollar_gg_g() {
    let doc = "   hello world\nx\n  third line";

    assert_matches_oracle("caret", doc, "^", doc, 0, 3, "NORMAL");
    assert_matches_oracle("caret_then_0", doc, "^0", doc, 0, 0, "NORMAL");
    assert_matches_oracle("0_after_count", doc, "10l0", doc, 0, 0, "NORMAL");
    assert_matches_oracle("dollar", doc, "$", doc, 0, 13, "NORMAL");

    // `gg` / `G` with counts preserve curswant (`startofline = false` in Neovim defaults)
    assert_matches_oracle("G_preserves_curswant", doc, "6lG", doc, 2, 6, "NORMAL");
    assert_matches_oracle("2gg_clamps_short", doc, "6lG2gg", doc, 1, 0, "NORMAL");
    assert_matches_oracle("gg_restores_curswant", doc, "6lG2gggg", doc, 0, 6, "NORMAL");
    assert_matches_oracle("3G", doc, "4l3G", doc, 2, 4, "NORMAL");
}

#[test]
fn oracle_utf8_multibyte_motions() {
    let doc = "a🦀b café\n日本語 test";

    // 'a' (byte 0), '🦀' (bytes 1..5), 'b' (byte 5), ' ' (byte 6), 'c' (byte 7)
    assert_matches_oracle("utf8_l", doc, "l", doc, 0, 1, "NORMAL");
    assert_matches_oracle("utf8_2l", doc, "2l", doc, 0, 5, "NORMAL");
    assert_matches_oracle("utf8_w", doc, "w", doc, 0, 1, "NORMAL");
    assert_matches_oracle("utf8_2w", doc, "2w", doc, 0, 5, "NORMAL");
    assert_matches_oracle("utf8_3w", doc, "3w", doc, 0, 7, "NORMAL");
    assert_matches_oracle("utf8_e", doc, "e", doc, 0, 1, "NORMAL");
    assert_matches_oracle("utf8_2e", doc, "2e", doc, 0, 5, "NORMAL");
    assert_matches_oracle("utf8_line2_w", doc, "jw", doc, 1, 10, "NORMAL");
    assert_matches_oracle("utf8_line2_b", doc, "jwb", doc, 1, 0, "NORMAL");
    assert_matches_oracle("utf8_dollar", doc, "$", doc, 0, 10, "NORMAL"); // 'é' starts at byte 10
}
