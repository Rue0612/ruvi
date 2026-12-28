use lsp_types::{InlayHintLabelPart, Position};

use super::*;

fn hint(label: InlayHintLabel, character: u32, padding: (bool, bool)) -> InlayHint {
    InlayHint {
        position: Position::new(0, character),
        label,
        kind: None,
        text_edits: None,
        tooltip: None,
        padding_left: Some(padding.0),
        padding_right: Some(padding.1),
        data: None,
    }
}

#[test]
fn hints_become_bytes_and_padded_one_line_labels() {
    // Verifies UTF-16 columns map to bytes, parts join and padding is kept.
    let text = Rope::from_str("é(1)\n");
    let parts = InlayHintLabel::LabelParts(vec![
        InlayHintLabelPart {
            value: ": ".into(),
            ..InlayHintLabelPart::default()
        },
        InlayHintLabelPart {
            value: "u8".into(),
            ..InlayHintLabelPart::default()
        },
    ]);
    let found = vec![
        hint(parts, 1, (false, false)),
        hint(InlayHintLabel::String("n:".into()), 2, (false, true)),
    ];
    let out = convert(found, &text, PositionEncoding::Utf16);
    assert_eq!(
        out,
        vec![
            Hint {
                byte: 2,
                text: ": u8".into()
            },
            Hint {
                byte: 3,
                text: "n: ".into()
            },
        ]
    );
}

#[test]
fn hostile_labels_are_cleaned_and_cut() {
    // Verifies control characters never reach the screen and length is bounded.
    let escape = hint(InlayHintLabel::String("\u{1b}\n\t".into()), 0, (true, true));
    assert_eq!(shown(&escape), None);
    let long = hint(InlayHintLabel::String("x".repeat(500)), 0, (false, false));
    assert_eq!(shown(&long).unwrap().chars().count(), MAX_HINT_CHARS + 1);
}
