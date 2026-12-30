use super::*;

#[test]
fn a_border_reaches_out_to_the_link_on_every_side() {
    let joint = |side, rank| Joint {
        side,
        rank,
        color: Color::Reset,
        ends: false,
    };
    let sides = [Side::Above, Side::Below, Side::Left, Side::Right];
    let all = |borders: [&str; 4], rank| {
        let pairs = borders.into_iter().zip(sides);
        let glyphs = pairs.filter_map(|(border, side)| glyph(border, joint(side, rank)));
        glyphs.collect::<String>()
    };
    assert_eq!(all(["─", "─", "│", "│"], Rank::Plain), "┴┬┤├");
    assert_eq!(all(["─", "─", "│", "│"], Rank::Styled), "┸┰┥┝");
    assert_eq!(all(["═", "═", "║", "║"], Rank::Styled), "╧╤╢╟");
    assert_eq!(all(["▁", "▙", "▎", " "], Rank::Styled), "┃");
    assert_eq!(all(["G", " ", "▎", "▁"], Rank::Styled), "");
}
