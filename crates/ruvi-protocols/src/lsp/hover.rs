//! `textDocument/hover` results as Markdown for the `K` float.

#[expect(deprecated, reason = "servers still answer with `MarkedString`")]
use lsp_types::MarkedString;
use lsp_types::{Contents, Hover, MarkupKind};

#[expect(deprecated, reason = "servers still answer with `MarkedString`")]
fn marked_to_markdown(marked: &MarkedString) -> String {
    match marked {
        MarkedString::String(text) => text.clone(),
        MarkedString::MarkedStringWithLanguage(code) => {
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
        Contents::MarkupContent(markup) => match markup.kind {
            MarkupKind::Markdown => markup.value.clone(),
            // A kind the protocol does not name is shown as plain text.
            MarkupKind::PlainText | MarkupKind::Custom(_) => {
                format!("```text\n{}\n```", markup.value)
            }
        },
        Contents::MarkedString(marked) => marked_to_markdown(marked),
        Contents::MarkedStringList(items) => items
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
#[expect(deprecated, reason = "servers still answer with `MarkedString`")]
mod tests {
    use lsp_types::{MarkedStringWithLanguage, MarkupContent};

    use super::*;

    fn hover(contents: Contents) -> Hover {
        Hover {
            contents,
            range: None,
        }
    }

    #[test]
    fn every_content_shape_becomes_markdown() {
        let md = hover(Contents::MarkupContent(MarkupContent {
            kind: MarkupKind::Markdown,
            value: "\n```rust\nfn main()\n```\n\n---\n\nDocs.\n".into(),
        }));
        assert_eq!(
            hover_markdown(&md).unwrap(),
            "```rust\nfn main()\n```\n\n---\n\nDocs."
        );

        let plain = hover(Contents::MarkupContent(MarkupContent {
            kind: MarkupKind::PlainText,
            value: "x: *int".into(),
        }));
        assert_eq!(hover_markdown(&plain).unwrap(), "```text\nx: *int\n```");

        let array = hover(Contents::MarkedStringList(vec![
            MarkedString::MarkedStringWithLanguage(MarkedStringWithLanguage {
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

        let empty = hover(Contents::MarkedString(MarkedString::String("  \n".into())));
        assert_eq!(hover_markdown(&empty), None);
    }
}
