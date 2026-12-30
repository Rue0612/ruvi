//! `textDocument/signatureHelp` results as the signature float shows them: the
//! active signature on one line, and where its current parameter is in it.

use std::ops::Range;

use lsp_types::{
    ActiveParameter, ParameterInformation, ParameterInformationLabel, SignatureHelp,
    SignatureInformation,
};

/// A signature on one line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureLine {
    /// The signature.
    pub label: String,
    /// Bytes of [`Self::label`] that are the current parameter.
    pub current: Option<Range<usize>>,
}

/// The bytes of a parameter inside its signature's label.
///
/// Offsets are UTF-16 code units into `label`, as the protocol says.
fn parameter_bytes(label: &str, parameter: &ParameterInformation) -> Option<Range<usize>> {
    match &parameter.label {
        ParameterInformationLabel::String(name) => {
            // After the `(`, so that the function's own name doesn't match.
            let from = label.find('(').unwrap_or(0);
            let start = from + label[from..].find(name.as_str())?;
            Some(start..start + name.len())
        }
        ParameterInformationLabel::Tuple((start, end)) => {
            let byte_at = |units: u32| {
                let mut seen = 0;
                for (at, ch) in label.char_indices() {
                    if seen >= units {
                        return Some(at);
                    }
                    seen += u32::try_from(ch.len_utf16()).ok()?;
                }
                (seen >= units).then_some(label.len())
            };
            let (start, end) = (byte_at(*start)?, byte_at(*end)?);
            (start < end).then_some(start..end)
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

/// The active signature, or `None` if there is nothing to show.
#[must_use]
pub fn signature_line(help: &SignatureHelp) -> Option<SignatureLine> {
    let index = usize::try_from(help.active_signature.unwrap_or(0)).ok()?;
    let signature = help
        .signatures
        .get(index)
        .or_else(|| help.signatures.first())?;
    if signature.label.trim().is_empty() {
        return None;
    }
    let current = active_parameter(help, signature)
        .and_then(|parameter| parameter_bytes(&signature.label, parameter));
    // Servers may break a long signature; each break is one byte, so the
    // parameter stays where it was.
    let label = signature.label.replace(['\n', '\r', '\t'], " ");
    let lead = label.len() - label.trim_start().len();
    Some(SignatureLine {
        label: label.trim().to_owned(),
        current: current.map(|c| c.start.saturating_sub(lead)..c.end.saturating_sub(lead)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn help(label: &str, parameter: Option<ParameterInformationLabel>) -> SignatureHelp {
        let parameters = parameter.map(|label| {
            vec![ParameterInformation {
                label,
                documentation: None,
            }]
        });
        SignatureHelp {
            signatures: vec![SignatureInformation {
                label: label.into(),
                documentation: None,
                parameters,
                active_parameter: None,
            }],
            active_signature: Some(9),
            active_parameter: Some(ActiveParameter::Int(0)),
        }
    }

    #[test]
    fn finds_the_current_parameter_by_offsets_and_by_name() {
        // Both label forms the protocol allows; offsets count UTF-16 units.
        for (label, parameter, found) in [
            (
                "fn add(a: i32)",
                ParameterInformationLabel::Tuple((7, 13)),
                "a: i32",
            ),
            (
                "fn f(é: u8, b: u8)",
                ParameterInformationLabel::Tuple((12, 17)),
                "b: u8",
            ),
            (
                "fn a(a: u8)",
                ParameterInformationLabel::String("a".into()),
                "a",
            ),
        ] {
            let line = signature_line(&help(label, Some(parameter))).unwrap();
            let current = line.current.unwrap();
            assert_eq!(&line.label[current.clone()], found);
            assert!(current.start > 3, "not the function's name: {current:?}");
        }
    }

    #[test]
    fn a_broken_signature_is_one_line() {
        let parameter = ParameterInformationLabel::String("b: u8".into());
        let line = signature_line(&help("f(\n\ta: u8,\n\tb: u8)", Some(parameter))).unwrap();
        assert_eq!(line.label, "f(  a: u8,  b: u8)");
        assert_eq!(&line.label[line.current.unwrap()], "b: u8");
    }

    #[test]
    fn nothing_to_show_is_none() {
        // An empty answer or a parameter out of range never panics.
        let mut empty = help("f()", None);
        assert_eq!(signature_line(&empty).unwrap().current, None);
        empty.signatures.clear();
        assert!(signature_line(&empty).is_none());
        let outside = help("f()", Some(ParameterInformationLabel::Tuple((7, 9))));
        assert_eq!(signature_line(&outside).unwrap().current, None);
    }
}
