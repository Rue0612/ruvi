//! What a file of the base branch holds with an accepted change in it.

use super::Change;

/// What happens to a file on the base branch.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    /// It holds the change already.
    Same,
    Text(String),
    /// The change with other code that its review didn't show.
    Joined(String),
    Delete,
}

const OTHER_CODE: &str = "doesn't fit on the newest code there";
const MIXED: &str = "has mixed line endings there";

/// Joins `change` into `theirs`, the file on the base branch, if any.
/// `merge` joins three texts that differ: ours, the common one and the other.
///
/// # Errors
/// Why it doesn't fit.
pub(super) fn join(
    theirs: Option<&str>,
    change: &Change,
    merge: impl FnOnce(&str, &str, &str) -> Result<Option<String>, String>,
) -> Result<Outcome, String> {
    // The reviewed texts end their lines with `\n`, whatever the file does.
    let crlf = theirs.is_some_and(|text| text.contains("\r\n"));
    let plain = theirs.map(|text| text.replace("\r\n", "\n"));
    if crlf
        && plain
            .as_deref()
            .map(|text| text.replace('\n', "\r\n"))
            .as_deref()
            != theirs
    {
        return Err(MIXED.to_owned());
    }
    let before = change.before.as_str();
    match (plain.as_deref(), change.after.as_deref()) {
        (None, None) => Ok(Outcome::Same),
        (Some(text), None) if text == before => Ok(Outcome::Delete),
        (Some(_), None) => Err(OTHER_CODE.to_owned()),
        (None, Some(after)) if before.is_empty() => Ok(Outcome::Text(after.to_owned())),
        (None, Some(_)) => Err("is not there yet: commit and merge it first".to_owned()),
        (Some(text), Some(after)) if text == after => Ok(Outcome::Same),
        (Some(text), Some(after)) => {
            let ends = |text: String| {
                if crlf {
                    text.replace('\n', "\r\n")
                } else {
                    text
                }
            };
            if text == before {
                return Ok(Outcome::Text(ends(after.to_owned())));
            }
            let joined = merge(text, before, after)?.ok_or(OTHER_CODE)?;
            Ok(Outcome::Joined(ends(joined)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(before: &str, after: Option<&str>) -> Change {
        Change {
            path: "a".into(),
            before: before.to_owned(),
            after: after.map(str::to_owned),
            on_pull: false,
        }
    }

    fn quick(theirs: Option<&str>, before: &str, after: Option<&str>) -> Result<Outcome, String> {
        join(theirs, &change(before, after), |_, _, _| Ok(None))
    }

    #[test]
    fn each_case_without_a_merge() {
        let text = |text: &str| Ok(Outcome::Text(text.to_owned()));
        assert_eq!(quick(Some("a\n"), "a\n", Some("b\n")), text("b\n"));
        assert_eq!(quick(None, "", Some("new\n")), text("new\n"));
        assert_eq!(quick(Some("a\n"), "a\n", None), Ok(Outcome::Delete));
        assert_eq!(quick(None, "a\n", None), Ok(Outcome::Same));
        assert_eq!(quick(Some("b\n"), "a\n", Some("b\n")), Ok(Outcome::Same));
        for (theirs, before, after) in [
            // Written by somebody else in between.
            (Some("other\n"), "a\n", None),
            (Some("other\n"), "", Some("new\n")),
            (Some("other\n"), "a\n", Some("b\n")),
            // Only on the user's own branch.
            (None, "a\n", Some("b\n")),
        ] {
            assert!(
                quick(theirs, before, after).is_err(),
                "{theirs:?} {after:?}"
            );
        }
    }

    #[test]
    fn the_line_endings_of_the_branch_stay() {
        let done = quick(Some("a\r\nb\r\n"), "a\nb\n", Some("a\nc\n"));
        assert_eq!(done, Ok(Outcome::Text("a\r\nc\r\n".to_owned())));
        assert!(quick(Some("a\r\nb\n"), "a\nb\n", Some("a\nc\n")).is_err());
    }
}
