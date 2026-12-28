//! `textDocument/signatureHelp` results as Markdown for the signature float.
//!
//! The float is the hover float: the active signature's label in a code
//! fence, then the documentation of the active parameter (marked with `▸`)
//! and of the signature itself.

use lsp_types::{
    ActiveParameter, Documentation, ParameterInformation, ParameterInformationLabel, SignatureHelp,
    SignatureInformation,
};

/// Marks the active parameter in the text below the label.
const ACTIVE_PARAMETER_MARK: &str = "▸";

fn documentation_text(doc: &Documentation) -> String {
    match doc {
        Documentation::String(text) => text.clone(),
        Documentation::MarkupContent(markup) => markup.value.clone(),
    }
}

/// The text of a parameter inside its signature label.
///
/// Offsets are UTF-16 code units into `label`, as the protocol says.
fn parameter_name(label: &str, parameter: &ParameterInformation) -> Option<String> {
    match &parameter.label {
        ParameterInformationLabel::String(name) => Some(name.clone()),
        ParameterInformationLabel::Tuple((start, end)) => {
            let units: Vec<u16> = label.encode_utf16().collect();
            let slice = units.get(usize::try_from(*start).ok()?..usize::try_from(*end).ok()?)?;
            String::from_utf16(slice).ok()
        }
    }
}

fn active_parameter<'a>(
    help: &SignatureHelp,
    signature: &'a SignatureInformation,
) -> Option<&'a ParameterInformation> {
    let number = |active: &Option<ActiveParameter>| match active {
        Some(ActiveParameter::Int(index)) => Some(*index),
        Some(ActiveParameter::Null) | None => None,
    };
    let index = number(&signature.active_parameter).or_else(|| number(&help.active_parameter))?;
    signature
        .parameters
        .as_ref()?
        .get(usize::try_from(index).ok()?)
}

/// The active signature as Markdown, or `None` if there is nothing to show.
#[must_use]
pub fn signature_markdown(help: &SignatureHelp) -> Option<String> {
    let index = usize::try_from(help.active_signature.unwrap_or(0)).ok()?;
    let signature = help
        .signatures
        .get(index)
        .or_else(|| help.signatures.first())?;
    if signature.label.trim().is_empty() {
        return None;
    }
    let mut out = format!("```\n{}\n```", signature.label.trim());
    if let Some(parameter) = active_parameter(help, signature)
        && let Some(name) = parameter_name(&signature.label, parameter)
    {
        out.push_str("\n\n");
        out.push_str(ACTIVE_PARAMETER_MARK);
        out.push(' ');
        out.push_str(&name);
        if let Some(doc) = &parameter.documentation {
            out.push_str(": ");
            out.push_str(documentation_text(doc).trim());
        }
    }
    if let Some(doc) = &signature.documentation {
        let text = documentation_text(doc);
        if !text.trim().is_empty() {
            out.push_str("\n\n---\n\n");
            out.push_str(text.trim());
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use lsp_types::MarkupContent;
    use lsp_types::MarkupKind;

    use super::*;

    fn signature(label: &str, params: Vec<ParameterInformation>) -> SignatureInformation {
        SignatureInformation {
            label: label.into(),
            documentation: None,
            parameters: Some(params),
            active_parameter: None,
        }
    }

    fn param(label: ParameterInformationLabel, doc: Option<&str>) -> ParameterInformation {
        ParameterInformation {
            label,
            documentation: doc.map(|d| Documentation::String(d.into())),
        }
    }

    #[test]
    fn marks_the_active_parameter_by_offsets_and_by_name() {
        // Verifies both label forms the protocol allows resolve to the same text.
        let label = "fn add(a: i32, b: i32)";
        for (first, second) in [
            (
                ParameterInformationLabel::Tuple((7, 13)),
                ParameterInformationLabel::Tuple((15, 21)),
            ),
            (
                ParameterInformationLabel::String("a: i32".into()),
                ParameterInformationLabel::String("b: i32".into()),
            ),
        ] {
            let help = SignatureHelp {
                signatures: vec![signature(
                    label,
                    vec![param(first, None), param(second, Some("The right side."))],
                )],
                active_signature: None,
                active_parameter: Some(ActiveParameter::Int(1)),
            };
            assert_eq!(
                signature_markdown(&help).unwrap(),
                "```\nfn add(a: i32, b: i32)\n```\n\n▸ b: i32: The right side."
            );
        }
    }

    #[test]
    fn picks_the_active_signature_and_appends_its_docs() {
        // Verifies `activeSignature` selects among overloads and that the
        // signature's own documentation follows a rule.
        let mut second = signature("f(x)", vec![]);
        second.documentation = Some(Documentation::MarkupContent(MarkupContent {
            kind: MarkupKind::Markdown,
            value: "Does f.".into(),
        }));
        let help = SignatureHelp {
            signatures: vec![signature("f()", vec![]), second],
            active_signature: Some(1),
            active_parameter: None,
        };
        assert_eq!(
            signature_markdown(&help).unwrap(),
            "```\nf(x)\n```\n\n---\n\nDoes f."
        );
    }

    #[test]
    fn nothing_to_show_is_none() {
        // Verifies an empty answer or an out-of-range parameter never panics.
        let empty = SignatureHelp {
            signatures: vec![],
            active_signature: None,
            active_parameter: None,
        };
        assert!(signature_markdown(&empty).is_none());
        let out_of_range = SignatureHelp {
            signatures: vec![signature("f()", vec![])],
            active_signature: Some(9),
            active_parameter: Some(ActiveParameter::Int(5)),
        };
        assert_eq!(signature_markdown(&out_of_range).unwrap(), "```\nf()\n```");
    }
}
