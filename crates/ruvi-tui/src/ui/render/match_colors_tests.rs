use super::*;

const CREAM: Color = Color::Rgb(0xF1, 0xED, 0xE2);
const YELLOW: Color = Color::Rgb(0xFE, 0xB1, 0x00);
const GROUND: Color = Color::Rgb(0x15, 0x15, 0x15);

/// A dark theme with light blocks, that leaves the letters to the code.
fn dark() -> UiTheme {
    let mut theme = UiTheme::default();
    (theme.fg, theme.bg, theme.statusline_mode_fg) = (CREAM, GROUND, GROUND);
    (theme.search_fg, theme.search_bg) = (None, CREAM);
    (theme.cursearch_fg, theme.cursearch_bg) = (None, YELLOW);
    theme
}

fn near(a: Color, b: Color) -> bool {
    const STEPS: u8 = 3;
    let (Color::Rgb(ar, ag, ab), Color::Rgb(br, bg, bb)) = (a, b) else {
        return false;
    };
    [(ar, br), (ag, bg), (ab, bb)]
        .iter()
        .all(|(a, b)| a.abs_diff(*b) <= STEPS)
}

/// The colors picked from a picture of the real screen (decision 0126).
#[test]
fn letters_keep_their_hue_and_read_on_the_block() {
    let theme = dark();
    let mut colors = MatchColors::new(&theme);
    let picked = [
        // Code, on cream, on yellow.
        (0x00E2_85FE, 0x0086_01A4, 0x0058_006D),
        (0x002F_D4FF, 0x0001_566B, 0x0001_3745),
        (0x00FE_B100, 0x006B_4800, 0x0045_2D00),
        (0x0000_D878, 0x0002_5B30, 0x0000_3B1C),
        (0x00AB_A8ED, 0x004E_409E, 0x0034_1F7C),
        (0x00FF_ABA4, 0x0095_2326, 0x006C_000C),
        (0x00AE_A798, 0x0054_4E41, 0x0037_3125),
    ]
    .map(|(code, cream, yellow): (u32, u32, u32)| [code, cream, yellow].map(rgb));
    for [code, on_cream, on_yellow] in picked {
        for (current, block, want) in [(false, CREAM, on_cream), (true, YELLOW, on_yellow)] {
            let (letter, fill, modifiers) = colors.of(current, code);
            assert_eq!(fill, block);
            assert!(near(letter, want), "{code:?}: {letter:?}, not {want:?}");
            assert!(contrast(letter, block).unwrap() >= LETTER_CONTRAST);
            assert!(modifiers.contains(CellModifiers::BOLD));
        }
    }
    assert_eq!(colors.of(false, theme.fg).0, GROUND, "it has no hue");
}

fn rgb(hex: u32) -> Color {
    let [_, red, green, blue] = hex.to_be_bytes();
    Color::Rgb(red, green, blue)
}

#[test]
fn letters_get_lighter_on_a_dark_block_and_stay_when_they_read() {
    let mut theme = dark();
    theme.search_bg = Color::Rgb(0, 54, 52);
    let mut colors = MatchColors::new(&theme);
    let (code, pale) = (Color::Rgb(180, 60, 69), Color::Rgb(255, 171, 164));
    let letter = colors.of(false, code).0;
    let lightness = |color| Oklab::of(color).unwrap().lightness;
    assert!(lightness(letter) > lightness(code), "{letter:?}");
    assert!(contrast(letter, theme.search_bg).unwrap() >= LETTER_CONTRAST);
    assert_eq!(colors.of(false, pale).0, pale);
}

/// Nothing reads 7:1 on a middle gray: the letters are as readable as they get.
#[test]
fn letters_read_on_any_block() {
    let mut theme = dark();
    let code = Color::Rgb(47, 212, 255);
    for gray in (0..=u8::MAX).step_by(5) {
        let block = Color::Rgb(gray, gray, gray);
        theme.search_bg = block;
        let (letter, ..) = MatchColors::new(&theme).of(false, code);
        let on_block = |shade: u8| contrast(block, Color::Rgb(shade, shade, shade)).unwrap();
        let most = on_block(u8::MIN).max(on_block(u8::MAX));
        let found = contrast(letter, block).unwrap();
        assert!(found >= most.min(LETTER_CONTRAST), "{gray}: {found}");
    }
}

#[test]
fn a_color_of_the_terminal_is_no_reason_to_be_unreadable() {
    let mut theme = dark();
    assert_eq!(MatchColors::new(&theme).of(false, Color::Reset).0, GROUND);
    theme.search_bg = Color::Reset;
    let code = Color::Rgb(47, 212, 255);
    assert_eq!(MatchColors::new(&theme).of(false, code).0, code);
}

#[test]
fn a_theme_that_sets_the_text_keeps_it_plain() {
    let theme = UiTheme::default();
    let mut colors = MatchColors::new(&theme);
    let (letter, block, modifiers) = colors.of(false, Color::Rgb(1, 2, 3));
    assert_eq!((Some(letter), block), (theme.search_fg, theme.search_bg));
    assert_eq!(modifiers, CellModifiers::MARKED_SUBTLE);
    let (letter, block, modifiers) = colors.of(true, Color::Rgb(1, 2, 3));
    assert_eq!(
        (Some(letter), block),
        (theme.cursearch_fg, theme.cursearch_bg)
    );
    assert_eq!(
        modifiers,
        CellModifiers::MARKED | CellModifiers::MARKED_SUBTLE
    );
}
