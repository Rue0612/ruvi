//! `textDocument/hover` results as Markdown for the `K` float.

use lsp_types::{Hover, HoverContents, MarkedString, MarkupKind};

fn marked_to_markdown(marked: &MarkedString) -> String {
    match marked {
        MarkedString::String(text) => text.clone(),
        MarkedString::LanguageString(code) => {
            format!("```{}\n{}\n```", code.language, code.value)
        }
    }
}

/// The hover contents as Markdown, or `None` if there is nothing to show.
///
/// Plain-text markup is fenced so the float shows it verbatim; deprecated
/// `MarkedString` arrays are joined with rules (`---`), as Neovim does.
#[must_use]
pub fn hover_markdown(hover: &Hover) -> Option<String> {
    let text = match &hover.contents {
        HoverContents::Markup(markup) => match markup.kind {
            MarkupKind::Markdown => markup.value.clone(),
            MarkupKind::PlainText => format!("```text\n{}\n```", markup.value),
        },
        HoverContents::Scalar(marked) => marked_to_markdown(marked),
        HoverContents::Array(items) => items
            .iter()
            .map(marked_to_markdown)
            .filter(|s| !s.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n---\n"),
    };
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

#[cfg(test)]
mod tests {
    use lsp_types::{LanguageString, MarkupContent};

    use super::*;

    fn hover(contents: HoverContents) -> Hover {
        Hover {
            contents,
            range: None,
        }
    }

    #[test]
    fn every_content_shape_becomes_markdown() {
        let md = hover(HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value: "\n```rust\nfn main()\n```\n\n---\n\nDocs.\n".into(),
        }));
        assert_eq!(
            hover_markdown(&md).unwrap(),
            "```rust\nfn main()\n```\n\n---\n\nDocs."
        );

        let plain = hover(HoverContents::Markup(MarkupContent {
            kind: MarkupKind::PlainText,
            value: "x: *int".into(),
        }));
        assert_eq!(hover_markdown(&plain).unwrap(), "```text\nx: *int\n```");

        let array = hover(HoverContents::Array(vec![
            MarkedString::LanguageString(LanguageString {
                language: "lua".into(),
                value: "local x: integer".into(),
            }),
            MarkedString::String(String::new()),
            MarkedString::String("A number.".into()),
        ]));
        assert_eq!(
            hover_markdown(&array).unwrap(),
            "```lua\nlocal x: integer\n```\n---\nA number."
        );

        let empty = hover(HoverContents::Scalar(MarkedString::String("  \n".into())));
        assert_eq!(hover_markdown(&empty), None);
    }
}
