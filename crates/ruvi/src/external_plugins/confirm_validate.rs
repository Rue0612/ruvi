//! Validation and anti-spoofing sanitization for external plugin `ui/confirm`
//! requests.

use std::collections::BTreeSet;

use ruvi_core::overlays::{DialogChoice, DialogKind, DialogSnapshot};
use ruvi_core::visible_text::is_invisible;
use ruvi_protocols::jsonrpc::ResponseError;
use ruvi_protocols::plugin::{ConfirmChoice, ConfirmKind, UiConfirmParams};
use ruvi_tui::ui::{is_unsafe_control, sanitize_text};

use super::{
    MAX_CONFIRM_CHOICES, MAX_ID_CHARS, MAX_LABEL_CHARS, MAX_MESSAGE_CHARS, MAX_TITLE_CHARS,
    MIN_CONFIRM_CHOICES, PLUGIN_ASKER_PREFIX, ValidatedConfirm, invalid,
};

const DEFAULT_CONFIRM_TITLE: &str = "Confirm";
const UNKNOWN_PLUGIN_NAME: &str = "unknown";
/// Keys hard-wired to navigation/cancel in every dialog (`j`, `k`, `q`).
const RESERVED_SHORTCUTS: [char; 3] = ['j', 'k', 'q'];

/// Validates and sanitizes a `ui/confirm` request into an anti-spoofed
/// [`DialogSnapshot`].
pub fn validate_confirm(
    plugin: &str,
    params: &UiConfirmParams,
) -> Result<ValidatedConfirm, ResponseError> {
    check_max_chars(&params.title, MAX_TITLE_CHARS, "title")?;
    check_max_chars(&params.message, MAX_MESSAGE_CHARS, "message")?;
    if !(MIN_CONFIRM_CHOICES..=MAX_CONFIRM_CHOICES).contains(&params.choices.len()) {
        return Err(invalid(format!(
            "`choices` must have {MIN_CONFIRM_CHOICES}..={MAX_CONFIRM_CHOICES} items"
        )));
    }
    let (mut choices, choice_ids) = validate_choices(&params.choices)?;
    let cancel_id = params
        .cancel_id
        .as_deref()
        .map(|id| validate_identifier(id, "cancel_id").map(|()| id.to_owned()))
        .transpose()?;
    let cancel_index = cancel_id
        .as_deref()
        .and_then(|id| choice_ids.iter().position(|cid| cid == id))
        .unwrap_or_else(|| choice_ids.len().saturating_sub(1));
    if let Some(approve_id) = params.approve_id.as_deref() {
        validate_identifier(approve_id, "approve_id")?;
        let at = choice_ids.iter().position(|cid| cid == approve_id);
        match at.and_then(|at| choices.get_mut(at).map(|choice| (at, choice))) {
            // Cancelling must never say yes.
            Some((at, choice)) if at != cancel_index => {
                *choice = DialogChoice::approve(std::mem::take(&mut choice.label));
            }
            _ => {
                return Err(invalid(format!(
                    "`approve_id` `{approve_id}` must name a choice other than the cancel one"
                )));
            }
        }
    }
    let mut snapshot = DialogSnapshot::new(
        clean_title(&params.title),
        sanitize_message(&params.message),
        choices,
        cancel_index,
    )
    .asked_by(asker(plugin))
    .of_kind(dialog_kind(params.kind));
    if let Some(default_id) = params.default_id.as_deref() {
        validate_identifier(default_id, "default_id")?;
        let Some(default_index) = choice_ids.iter().position(|cid| cid == default_id) else {
            return Err(invalid(format!(
                "`default_id` `{default_id}` does not match any choice"
            )));
        };
        snapshot = snapshot.select(default_index);
    }
    Ok(ValidatedConfirm::new(
        plugin.to_owned(),
        snapshot,
        choice_ids,
        cancel_id,
    ))
}

/// One line as the dialog shows it: control, `BiDi` and other invisible
/// characters become their code, and a tab becomes a space.
#[must_use]
pub fn sanitize_line(input: &str) -> String {
    sanitize_text(input).into_owned()
}

/// Sanitizes a multi-line message, preserving safe newlines (`\n`) as
/// paragraph breaks. Each line goes through [`sanitize_line`].
#[must_use]
pub fn sanitize_message(input: &str) -> Vec<String> {
    input
        .replace("\r\n", "\n")
        .split('\n')
        .map(sanitize_line)
        .filter(|line| !line.trim().is_empty())
        .collect()
}

/// Whether `text` has only blanks and invisible characters.
fn draws_nothing(text: &str) -> bool {
    text.chars()
        .all(|ch| ch.is_whitespace() || is_invisible(ch))
}

fn validate_choices(
    raw_choices: &[ConfirmChoice],
) -> Result<(Vec<DialogChoice>, Vec<String>), ResponseError> {
    let mut seen_ids = BTreeSet::new();
    let mut used_shortcuts = BTreeSet::new();
    let mut dialog_choices = Vec::with_capacity(raw_choices.len());
    let mut choice_ids = Vec::with_capacity(raw_choices.len());

    for choice in raw_choices {
        validate_identifier(&choice.id, "choice.id")?;
        if !seen_ids.insert(choice.id.as_str()) {
            return Err(invalid(format!("duplicate choice id `{}`", choice.id)));
        }
        check_max_chars(&choice.label, MAX_LABEL_CHARS, "choice.label")?;
        let clean_label = sanitize_line(&choice.label).trim().to_owned();
        if draws_nothing(&choice.label) {
            return Err(invalid(format!("choice `{}` label is empty", choice.id)));
        }
        let shortcut = resolve_shortcut(choice.shortcut, &mut used_shortcuts)?;
        dialog_choices.push(DialogChoice::new(clean_label, shortcut));
        choice_ids.push(choice.id.clone());
    }
    Ok((dialog_choices, choice_ids))
}

/// The letter an answer asked for, unless it moves, cancels, is a number or
/// is another answer's.
fn resolve_shortcut(
    requested: Option<char>,
    used_shortcuts: &mut BTreeSet<char>,
) -> Result<Option<char>, ResponseError> {
    let Some(ch) = requested else {
        return Ok(None);
    };
    if is_unsafe_control(ch) || ch.is_whitespace() {
        return Err(invalid("choice shortcut must be printable non-whitespace"));
    }
    let lower = ch.to_ascii_lowercase();
    let blocked =
        RESERVED_SHORTCUTS.contains(&lower) || ch.is_ascii_digit() || !used_shortcuts.insert(lower);
    Ok((!blocked).then_some(ch))
}

fn check_max_chars(text: &str, max: usize, field: &str) -> Result<(), ResponseError> {
    if text.chars().count() > max {
        return Err(invalid(format!("`{field}` exceeds {max} chars")));
    }
    Ok(())
}

fn validate_identifier(id: &str, field: &str) -> Result<(), ResponseError> {
    if id.trim().is_empty() {
        return Err(invalid(format!("`{field}` must not be empty")));
    }
    check_max_chars(id, MAX_ID_CHARS, field)?;
    if id.chars().any(is_unsafe_control) {
        return Err(invalid(format!("`{field}` contains control characters")));
    }
    Ok(())
}

const fn dialog_kind(kind: ConfirmKind) -> DialogKind {
    match kind {
        ConfirmKind::Plain => DialogKind::Plain,
        ConfirmKind::Caution => DialogKind::Caution,
        ConfirmKind::Danger => DialogKind::Danger,
    }
}

/// The title as the dialog shows it. A start that reads as Ruvi's own words
/// for who asks (`Plugin <name>:`) is left out: only [`asker`] says that.
fn clean_title(raw_title: &str) -> String {
    let title = without_asker(raw_title);
    if draws_nothing(raw_title) || title.is_empty() {
        return DEFAULT_CONFIRM_TITLE.to_owned();
    }
    title
}

/// `raw_title` as Ruvi shows it, without a start that reads as its own words
/// for who asks.
pub(in crate::external_plugins) fn without_asker(raw_title: &str) -> String {
    let clean = sanitize_line(raw_title);
    let mut title = clean.trim();
    while let Some(rest) = after_asker(title) {
        title = rest;
    }
    title.to_owned()
}

/// What follows `Plugin <name>:` at the start of `title`, in any case and
/// with any blanks, if it starts so.
fn after_asker(title: &str) -> Option<&str> {
    let word = PLUGIN_ASKER_PREFIX.trim_end();
    let start = title.get(..word.len())?;
    let (name, rest) = title[word.len()..].split_once(':')?;
    let one_name = name.starts_with(char::is_whitespace) && name.split_whitespace().count() == 1;
    (start.eq_ignore_ascii_case(word) && one_name).then(|| rest.trim_start())
}

/// Who asks, as the dialog shows it apart from the title, so the user knows
/// which plugin it is.
pub(in crate::external_plugins) fn asker(plugin: &str) -> String {
    let safe_plugin = sanitize_line(plugin);
    let plugin_label = non_empty(safe_plugin.trim(), UNKNOWN_PLUGIN_NAME);
    format!("{PLUGIN_ASKER_PREFIX}{plugin_label}")
}

const fn non_empty<'a>(s: &'a str, fallback: &'static str) -> &'a str {
    if s.is_empty() { fallback } else { s }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ruvi_protocols::jsonrpc::error_codes;

    fn choice(id: &str, label: &str) -> ConfirmChoice {
        ConfirmChoice {
            id: id.to_owned(),
            label: label.to_owned(),
            shortcut: None,
        }
    }

    #[test]
    fn default_selection_uses_cancel_index_unless_default_id_is_given() {
        let params = UiConfirmParams {
            title: "Approve?".to_owned(),
            message: "Allow action?".to_owned(),
            choices: vec![choice("allow", "Allow"), choice("deny", "Deny")],
            cancel_id: Some("deny".to_owned()),
            ..UiConfirmParams::default()
        };
        let validated = validate_confirm("demo", &params).unwrap();
        assert_eq!(validated.snapshot().selected, 1);

        let explicit = UiConfirmParams {
            default_id: Some("allow".to_owned()),
            approve_id: None,
            ..params.clone()
        };
        let validated = validate_confirm("demo", &explicit).unwrap();
        assert_eq!(validated.snapshot().selected, 0);

        let unknown = UiConfirmParams {
            default_id: Some("missing".to_owned()),
            approve_id: None,
            ..params.clone()
        };
        assert_eq!(
            validate_confirm("demo", &unknown).unwrap_err().code,
            error_codes::INVALID_PARAMS
        );

        let bad = UiConfirmParams {
            default_id: Some("bad\x1b".to_owned()),
            approve_id: None,
            ..params
        };
        assert_eq!(
            validate_confirm("demo", &bad).unwrap_err().code,
            error_codes::INVALID_PARAMS
        );
    }

    #[test]
    fn a_question_shows_the_code_of_an_invisible_character() {
        assert_eq!(sanitize_line("rm\u{200B} a\tb"), "rm<U+200B> a b");
        assert_eq!(
            sanitize_message("a\r\nb\u{202E}c"),
            ["a", "b<U+202E>c"].map(str::to_owned)
        );
    }

    #[test]
    fn the_approve_choice_gets_the_key_and_is_never_the_cancel_one() {
        let choice = |id: &str, shortcut| ConfirmChoice {
            id: id.to_owned(),
            label: id.to_owned(),
            shortcut,
        };
        let params = |approve: &str| UiConfirmParams {
            title: "T".to_owned(),
            message: "M".to_owned(),
            choices: vec![choice("no", Some('y')), choice("yes", None)],
            cancel_id: Some("no".to_owned()),
            approve_id: Some(approve.to_owned()),
            ..UiConfirmParams::default()
        };
        let validated = validate_confirm("demo", &params("yes")).unwrap();
        let mut snapshot = validated.snapshot().clone();
        snapshot.bind_approve('Y');
        let keys: Vec<_> = snapshot.choices.iter().map(|c| c.shortcut).collect();
        assert_eq!(keys, [None, Some('Y')]);
        for bad in ["no", "missing"] {
            let err = validate_confirm("demo", &params(bad)).unwrap_err();
            assert_eq!(err.code, error_codes::INVALID_PARAMS, "{bad}");
        }
    }

    #[test]
    fn a_question_of_any_kind_still_names_its_plugin() {
        for (kind, shown) in [
            (ConfirmKind::Plain, DialogKind::Plain),
            (ConfirmKind::Caution, DialogKind::Caution),
            (ConfirmKind::Danger, DialogKind::Danger),
        ] {
            let params = UiConfirmParams {
                title: "Delete the chat?".to_owned(),
                choices: vec![choice("yes", "Delete"), choice("no", "Keep it")],
                kind,
                ..UiConfirmParams::default()
            };
            let valid = validate_confirm("demo", &params).unwrap();
            assert_eq!(valid.snapshot().kind, shown);
            assert_eq!(valid.snapshot().asker.as_deref(), Some("Plugin demo"));
        }
    }

    #[test]
    fn a_title_cannot_start_with_the_name_of_an_asker() {
        for (raw, shown) in [
            ("Plugin ruvi-harness: Delete it?", "Delete it?"),
            ("  plugin \t other : PLUGIN more:Go on?", "Go on?"),
            ("Plugin other:", DEFAULT_CONFIRM_TITLE),
            (
                "Plugin update ready: install?",
                "Plugin update ready: install?",
            ),
            ("Plugins: update all?", "Plugins: update all?"),
            ("Plugin", "Plugin"),
            ("Ação: continuar?", "Ação: continuar?"),
        ] {
            assert_eq!(clean_title(raw), shown, "{raw:?}");
        }
    }
}
