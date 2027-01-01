//! The text of a box on the map of a pull request, in the room that a node
//! has. The author's words make way for what Ruvi found.

use ruvi_core::flow::MAX_NODE_BODY_CHARS;

/// Fewer characters of a cut line than this say nothing.
const LEAST_CHARS: usize = 40;

/// Whose a line is, the ones that stay first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum From {
    Ruvi,
    Author,
    /// Where a step comes from and goes to: the map shows it too.
    Links,
}

/// `lines` as one text of at most [`MAX_NODE_BODY_CHARS`]. A line that has
/// not enough room is cut, or left out.
pub(super) fn in_body(lines: &[(From, String)]) -> String {
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by_key(|at| lines[*at].0);
    let mut fit = vec![None; lines.len()];
    let mut left = MAX_NODE_BODY_CHARS;
    for at in order {
        let line = &lines[at].1;
        // Its line end.
        let room = left.saturating_sub(1);
        let count = line.chars().count();
        if count <= room {
            fit[at] = Some(line.clone());
            left = room - count;
        } else if room >= LEAST_CHARS {
            let start = line.chars().take(room - 1).chain(['…']);
            fit[at] = Some(start.collect());
            left = 0;
        }
    }
    let fit: Vec<String> = fit.into_iter().flatten().collect();
    // The links may have been left out, but not the empty line before them.
    fit.join("\n").trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_ruvi_found_stays_when_the_author_says_too_much() {
        let long = "é".repeat(MAX_NODE_BODY_CHARS);
        let link = "l".repeat(LEAST_CHARS);
        let lines = [
            (From::Links, link.clone()),
            (From::Author, long),
            (From::Ruvi, "Found.".to_owned()),
        ];
        let body = in_body(&lines);
        assert!(body.ends_with("é…\nFound."), "{body}");
        assert!(body.starts_with('é'), "{body}");
        assert!(body.chars().count() <= MAX_NODE_BODY_CHARS);
        let short = [
            (From::Links, link.clone()),
            (From::Ruvi, "Found.".to_owned()),
        ];
        assert_eq!(in_body(&short), format!("{link}\nFound."));
    }
}
