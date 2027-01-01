//! Parsing `:b`, `:reg`, `:marks`, `:jumps`, `:saveas`, `:enew`, `:undo`,
//! `:redo`, `:earlier` and `:later`.

use ruvi_core::buffer::StateDistance;

use super::{ExCommand, ModalError, file_name};

const SECONDS_PER_MINUTE: u64 = 60;
const SECONDS_PER_HOUR: u64 = 60 * SECONDS_PER_MINUTE;
const SECONDS_PER_DAY: u64 = 24 * SECONDS_PER_HOUR;

/// Parses the command `cmd` with its arguments `rest`, if it is one of these.
pub(super) fn try_parse(cmd: &str, rest: &str) -> Option<Result<ExCommand, ModalError>> {
    let argument = || (!rest.is_empty()).then(|| rest.to_owned());
    Some(match cmd {
        "b" | "buffer" | "b!" | "buffer!" => Ok(ExCommand::Buffer(argument())),
        "reg" | "registers" | "di" | "display" => Ok(ExCommand::Registers(rest.to_owned())),
        "marks" => Ok(ExCommand::Marks(rest.to_owned())),
        "ju" | "jumps" => alone(rest, ExCommand::Jumps),
        "sav" | "saveas" | "sav!" | "saveas!" => argument()
            .map(|path| ExCommand::SaveAs {
                path: file_name(&path),
                force: cmd.ends_with('!'),
            })
            .ok_or_else(|| ModalError::InvalidCommandArgs("E471: Argument required".to_owned())),
        "ene" | "enew" | "ene!" | "enew!" => alone(rest, ExCommand::NewEmpty),
        "u" | "un" | "undo" => undo(rest),
        "red" | "redo" => alone(rest, ExCommand::Redo),
        "ea" | "earlier" => text_state(cmd, rest, true),
        "lat" | "later" => text_state(cmd, rest, false),
        // `:b2` and `:b#`, without a space.
        _ => {
            let which = cmd
                .strip_prefix("buffer")
                .or_else(|| cmd.strip_prefix('b'))?;
            let joined = matches!(which, "#" | "%") || is_number(which);
            if !joined || !rest.is_empty() {
                return None;
            }
            Ok(ExCommand::Buffer(Some(which.to_owned())))
        }
    })
}

/// `command`, which takes no arguments.
fn alone(rest: &str, command: ExCommand) -> Result<ExCommand, ModalError> {
    if rest.is_empty() {
        return Ok(command);
    }
    Err(ModalError::InvalidCommandArgs(format!(
        "E488: Trailing characters: {rest}"
    )))
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn undo(rest: &str) -> Result<ExCommand, ModalError> {
    if rest.is_empty() {
        return Ok(ExCommand::Undo(None));
    }
    let number = rest.parse().ok().filter(|_| is_number(rest));
    number
        .map(|n| ExCommand::Undo(Some(n)))
        .ok_or_else(|| ModalError::InvalidCommandArgs(format!("E488: Trailing characters: {rest}")))
}

fn text_state(cmd: &str, rest: &str, back: bool) -> Result<ExCommand, ModalError> {
    let distance = parse_distance(rest).ok_or_else(|| {
        ModalError::InvalidCommandArgs(format!(
            ":{cmd} takes a number of changes, or a number with s, m, h, d (time) or f (saves)"
        ))
    })?;
    Ok(ExCommand::TextState { back, distance })
}

/// `3`, `10m`, `2f`. Nothing is one change.
fn parse_distance(text: &str) -> Option<StateDistance> {
    if text.is_empty() {
        return Some(StateDistance::Changes(1));
    }
    let digits = text.trim_end_matches(|ch: char| ch.is_ascii_alphabetic());
    if !is_number(digits) {
        return None;
    }
    let count: u64 = digits.parse().ok()?;
    let times = |unit| Some(StateDistance::Seconds(count.saturating_mul(unit)));
    let steps = usize::try_from(count).ok()?;
    match &text[digits.len()..] {
        "" => Some(StateDistance::Changes(steps)),
        "s" => times(1),
        "m" => times(SECONDS_PER_MINUTE),
        "h" => times(SECONDS_PER_HOUR),
        "d" => times(SECONDS_PER_DAY),
        "f" => Some(StateDistance::Saves(steps)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::parse_ex_command;
    use super::*;

    #[test]
    fn a_distance_is_changes_time_or_saves() {
        use StateDistance::{Changes, Saves, Seconds};
        for (text, distance) in [
            ("earlier", Changes(1)),
            ("ea 3", Changes(3)),
            ("earlier 10s", Seconds(10)),
            ("earlier 10m", Seconds(600)),
            ("earlier 2h", Seconds(7200)),
            ("earlier 1d", Seconds(86_400)),
            ("earlier 2f", Saves(2)),
        ] {
            let command = ExCommand::TextState {
                back: true,
                distance,
            };
            assert_eq!(parse_ex_command(text).unwrap(), command, "{text}");
        }
        for text in ["later x", "later 2x", "later -1", "later 1 s", "later é"] {
            assert!(parse_ex_command(text).is_err(), "{text}");
        }
    }

    #[test]
    fn commands_refuse_arguments_they_do_not_take() {
        for (text, code) in [
            ("jumps x", "E488"),
            ("enew x", "E488"),
            ("saveas", "E471"),
            ("undo x", "E488"),
            ("undo -1", "E488"),
            ("redo 2", "E488"),
            ("retab x", "E475"),
            ("retab -4", "E475"),
            ("retab 65", "E475"),
        ] {
            let error = parse_ex_command(text).unwrap_err().to_string();
            assert!(error.contains(code), "{text}: {error}");
        }
        let kept = parse_ex_command("retab").unwrap();
        assert_eq!(parse_ex_command("RET 0").unwrap(), kept);
    }

    #[test]
    fn a_buffer_number_needs_no_space() {
        for text in ["b2", "b 2", "buffer2", ":b! 2"] {
            let command = ExCommand::Buffer(Some("2".to_owned()));
            assert_eq!(parse_ex_command(text).unwrap(), command, "{text}");
        }
        assert_eq!(parse_ex_command("b").unwrap(), ExCommand::Buffer(None));
        assert!(parse_ex_command("bx").is_err());
    }
}
