//! Tests of the keymap scopes.

use super::*;

#[test]
fn shifted_char_normalization_handles_ascii_us_punctuation_and_unicode() {
    // ASCII letters (e.g. CSI 97;2u / CSI 97::97;2u -> Char('a') + SHIFT)
    assert_eq!(
        KeyPress::new(KeyCode::Char('a'), KeyModifiers::SHIFT).normalized(),
        KeyPress::char('A')
    );
    assert_eq!(
        KeyPress::new(KeyCode::Char('g'), KeyModifiers::SHIFT).normalized(),
        KeyPress::char('G')
    );
    assert_eq!(
        KeyPress::new(KeyCode::Char('A'), KeyModifiers::SHIFT).normalized(),
        KeyPress::char('A')
    );

    // US punctuation and digit fallback table
    let us_pairs = [
        ('1', '!'),
        ('2', '@'),
        ('3', '#'),
        ('4', '$'),
        ('5', '%'),
        ('6', '^'),
        ('7', '&'),
        ('8', '*'),
        ('9', '('),
        ('0', ')'),
        ('-', '_'),
        ('=', '+'),
        ('[', '{'),
        (']', '}'),
        ('\\', '|'),
        (';', ':'),
        ('\'', '"'),
        (',', '<'),
        ('.', '>'),
        ('/', '?'),
        ('`', '~'),
    ];
    for (unshifted, shifted) in us_pairs {
        assert_eq!(
            KeyPress::new(KeyCode::Char(unshifted), KeyModifiers::SHIFT).normalized(),
            KeyPress::char(shifted),
            "shift_char failed for {unshifted:?}"
        );
        assert_eq!(
            KeyPress::new(KeyCode::Char(shifted), KeyModifiers::SHIFT).normalized(),
            KeyPress::char(shifted),
            "already-shifted char changed for {shifted:?}"
        );
    }

    // Non-ASCII single-char lowercase uppercase conversion (e.g. CSI 233;2u)
    assert_eq!(
        KeyPress::new(KeyCode::Char('é'), KeyModifiers::SHIFT).normalized(),
        KeyPress::char('É')
    );
    assert_eq!(
        KeyPress::new(KeyCode::Char('ç'), KeyModifiers::SHIFT).normalized(),
        KeyPress::char('Ç')
    );
    // Multi-char uppercase expansion ('ß' -> "SS") remains unchanged
    assert_eq!(
        KeyPress::new(KeyCode::Char('ß'), KeyModifiers::SHIFT).normalized(),
        KeyPress::char('ß')
    );
    // Space with SHIFT clears SHIFT
    assert_eq!(
        KeyPress::new(KeyCode::Char(' '), KeyModifiers::SHIFT).normalized(),
        KeyPress::char(' ')
    );
}

#[test]
fn alt_shift_ctrl_shift_and_tab_normalization_unify_equivalents() {
    // Alt+Shift+a: legacy \x1bA (ALT|SHIFT), Kitty w/ alt key CSI 97:65;4u (ALT),
    // Kitty w/o alt key CSI 97;4u (a + ALT|SHIFT), and Vim notation <M-A> / <M-S-a>
    let legacy =
        KeyPress::new(KeyCode::Char('A'), KeyModifiers::new(true, false, true)).normalized();
    let kitty_alt_key = KeyPress::new(KeyCode::Char('A'), KeyModifiers::ALT).normalized();
    let kitty_no_alt_key =
        KeyPress::new(KeyCode::Char('a'), KeyModifiers::new(true, false, true)).normalized();
    let parsed_ma = KeySequence::parse("<M-A>").unwrap().as_slice()[0];
    let parsed_msa = KeySequence::parse("<M-S-a>").unwrap().as_slice()[0];
    let expected_alt = KeyPress::alt('A');
    assert_eq!(legacy, expected_alt);
    assert_eq!(kitty_alt_key, expected_alt);
    assert_eq!(kitty_no_alt_key, expected_alt);
    assert_eq!(parsed_ma, expected_alt);
    assert_eq!(parsed_msa, expected_alt);

    // Alt+Shift+; -> Alt+:
    assert_eq!(
        KeyPress::new(KeyCode::Char(';'), KeyModifiers::new(true, false, true)).normalized(),
        KeyPress::alt(':')
    );

    // Ctrl+a / Ctrl+A -> <C-a>, while Ctrl+Shift+a preserves SHIFT
    assert_eq!(KeyPress::ctrl('A'), KeyPress::ctrl('a'));
    assert_eq!(
        KeySequence::parse("<C-A>").unwrap().as_slice()[0],
        KeyPress::ctrl('a')
    );
    assert_eq!(
        KeyPress::new(KeyCode::Char('A'), KeyModifiers::new(true, true, false)).normalized(),
        KeyPress::new(KeyCode::Char('a'), KeyModifiers::new(true, true, false))
    );

    // <C-S-Tab> and CSI 9;6u (BackTab + CTRL | SHIFT) normalize identically
    let parsed_cs_tab = KeySequence::parse("<C-S-Tab>").unwrap().as_slice()[0];
    let kitty_cs_tab =
        KeyPress::new(KeyCode::BackTab, KeyModifiers::new(true, true, false)).normalized();
    let expected_cs_tab = KeyPress::new(KeyCode::BackTab, KeyModifiers::CTRL);
    assert_eq!(parsed_cs_tab, expected_cs_tab);
    assert_eq!(kitty_cs_tab, expected_cs_tab);

    // <A-S-Tab> and <C-A-S-Tab> normalize to BackTab preserving ctrl/alt
    assert_eq!(
        KeySequence::parse("<A-S-Tab>").unwrap().as_slice()[0],
        KeyPress::new(KeyCode::BackTab, KeyModifiers::ALT)
    );
    assert_eq!(
        KeyPress::new(KeyCode::Tab, KeyModifiers::new(true, true, true)).normalized(),
        KeyPress::new(KeyCode::BackTab, KeyModifiers::new(false, true, true))
    );
}

#[test]
fn parse_bracket_token_supports_gt_and_lt() {
    assert_eq!(
        KeySequence::parse("<gt>").unwrap().as_slice(),
        &[KeyPress::char('>')]
    );
    assert_eq!(
        KeySequence::parse("<lt><gt>").unwrap().as_slice(),
        &[KeyPress::char('<'), KeyPress::char('>')]
    );
    assert_eq!(
        KeySequence::parse("<C-gt>").unwrap().as_slice(),
        &[KeyPress::new(KeyCode::Char('>'), KeyModifiers::CTRL)]
    );
    assert_eq!(
        KeySequence::parse("<M-gt>").unwrap().as_slice(),
        &[KeyPress::alt('>')]
    );
}
