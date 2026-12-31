//! The counts after the file's name on the modern statusline: its problems and
//! the lines that changed since the index.

use ruvi_core::diagnostics::DiagnosticSeverity;
use ruvi_core::git_signs::GitCounts;

use super::{GitCount, Piece, Role};

/// The counts of errors and warnings as blocks, and those of infos and hints
/// as text (`I1 H2`), without the zeros. `letters` says the severity in the
/// blocks too. What comes before ends in a blank, and so does this.
pub(super) fn problem_pieces(counts: [usize; 4], letters: bool) -> Vec<Piece> {
    let [errors, warnings, infos, hints] = counts;
    let mut pieces = Vec::new();
    for (count, letter, severity) in [
        (errors, "E", DiagnosticSeverity::Error),
        (warnings, "W", DiagnosticSeverity::Warn),
    ] {
        if count > 0 {
            let letter = if letters { letter } else { "" };
            pieces.push(Piece {
                text: format!(" {letter}{count} "),
                role: Role::Problems(severity),
            });
            pieces.push(blank());
        }
    }
    for (count, letter) in [(infos, "I"), (hints, "H")] {
        if count > 0 {
            pieces.push(Piece {
                text: format!("{letter}{count} "),
                role: Role::Filename,
            });
        }
    }
    pieces
}

/// `+1 ~2 -3`, without the zeros, as `mini.statusline` shows what gitsigns
/// counts.
pub(super) fn git_pieces(counts: GitCounts) -> Vec<Piece> {
    let mut pieces = Vec::new();
    for (sign, count, kind) in [
        ("+", counts.added, GitCount::Added),
        ("~", counts.changed, GitCount::Changed),
        ("-", counts.removed, GitCount::Removed),
    ] {
        if count > 0 {
            pieces.push(blank());
            pieces.push(Piece {
                text: format!("{sign}{count}"),
                role: Role::Git(kind),
            });
        }
    }
    if !pieces.is_empty() {
        pieces.push(blank());
    }
    pieces
}

fn blank() -> Piece {
    Piece {
        text: " ".to_owned(),
        role: Role::Filename,
    }
}
