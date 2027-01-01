use lsp_types::SemanticToken;

use super::*;

const LEGEND: [&str; 4] = ["comment", "namespace", "type", "variable"];

fn request(text: &str, lines: StdRange<usize>) -> LinesRequest {
    LinesRequest {
        path: PathBuf::from("/work/main.rs"),
        version: BufferVersion(1),
        text: Rope::from_str(text),
        lines,
    }
}

/// The texts of the names in `lines` of `text`, and their groups.
fn names(
    text: &str,
    lines: StdRange<usize>,
    encoding: PositionEncoding,
    tokens: &[[u32; 5]],
) -> Vec<(String, HighlightGroup)> {
    let tokens: Vec<SemanticToken> = tokens.iter().map(|t| (*t).into()).collect();
    let request = request(text, lines);
    convert(&tokens, &LEGEND.map(String::from), &request, encoding)
        .into_iter()
        .map(|s| (text[s.bytes].to_owned(), s.group))
        .collect()
}

#[test]
fn names_are_found_in_every_encoding() {
    let text = "// c\r\nlet \u{e9}\u{1d11e}: io::Kind;\r\n";
    for (encoding, name_len) in [
        (PositionEncoding::Utf8, 6),
        (PositionEncoding::Utf16, 3),
        (PositionEncoding::Utf32, 2),
    ] {
        let tokens = [
            [0, 0, 4, 0, 0],
            [1, 4, name_len, 3, 0],
            [0, name_len + 2, 2, 1, 0],
            [0, 4, 4, 2, 0],
        ];
        assert_eq!(
            names(text, 0..2, encoding, &tokens),
            [
                ("\u{e9}\u{1d11e}".to_owned(), HighlightGroup::Variable),
                ("io".to_owned(), HighlightGroup::Module),
                ("Kind".to_owned(), HighlightGroup::Type),
            ],
            "{encoding:?}"
        );
    }
}

#[test]
fn only_the_lines_asked_about_count() {
    let tokens = [[0, 0, 1, 2, 0], [1, 0, 1, 2, 0], [1, 0, 1, 2, 0]];
    let found = names("a\nb\nc\n", 1..2, PositionEncoding::Utf8, &tokens);
    assert_eq!(found, [("b".to_owned(), HighlightGroup::Type)]);
}

#[test]
fn a_hostile_answer_stays_in_the_text() {
    let most = u32::MAX;
    let tokens = [
        [0, 1, most, 2, 0],
        [0, most, most, 2, 0],
        [0, 0, 1, most, 0],
        [most, 0, 1, 2, 0],
        [most, 0, 1, 2, 0],
    ];
    let found = names("abc\nd\n", 0..9, PositionEncoding::Utf16, &tokens);
    assert_eq!(found, [("bc".to_owned(), HighlightGroup::Type)]);
}
