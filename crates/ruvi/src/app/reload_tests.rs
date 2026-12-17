//! Tests for the `config.toml` hot reload.

use super::*;
use ruvi_modal::{Action, KeyScope, KeySequence, Mode};

fn config(toml: &str) -> RuviConfig {
    toml::from_str(toml).unwrap()
}

/// Options that need a process or a plugin restart keep the running value and are named,
/// so the editor never ends up half-configured (a flag says one thing, the plugin another).
#[test]
fn restart_only_options_keep_their_running_value() {
    let old = config("lsp = true\nfile_tree = true\nscrolloff = 3\n");
    let mut new = config("lsp = false\nfile_tree = false\nscrolloff = 9\n");
    let pinned = pin_running(&mut new, &old);
    assert_eq!(pinned, ["file_tree", "lsp"]);
    assert!(new.lsp && new.file_tree, "pinned to the running values");
    assert_eq!(new.scrolloff, 9, "a live option is not pinned");
}

/// A reload that changes only live options reports nothing to restart.
#[test]
fn live_options_pin_nothing() {
    let old = config("number = true\n");
    let mut new = config("number = false\ntabstop = 2\n");
    assert_eq!(pin_running(&mut new, &old), [] as [&str; 0]);
    assert!(!new.number);
}

/// The message line names the problem when there is one, else says it worked,
/// and always lists what waits for a restart.
#[test]
fn message_prefers_a_problem_and_lists_pinned_options() {
    assert_eq!(message(None, None, &[]), RELOADED_MESSAGE);
    assert_eq!(
        message(
            Some("config.toml:1:1: bad".into()),
            Some("keys".into()),
            &[]
        ),
        "config.toml:1:1: bad"
    );
    assert_eq!(message(None, Some("keys".into()), &[]), "keys");
    assert_eq!(
        message(None, None, &["lsp", "plugin"]),
        "config.toml reloaded (restart to apply: lsp, plugin)"
    );
}

fn normal_key(modal: &ModalEngine, keys: &str) -> Option<Action> {
    let registry = modal.registry();
    let seq = KeySequence::parse_with(keys, registry.leaders()).unwrap();
    registry.resolve_exact(&[KeyScope::Global(Mode::Normal)], seq.as_slice())
}

/// A key removed from `[keymaps]` goes back to what it was before the user's keys, and a
/// key added by the new file works: the reload starts from the baseline, not from the
/// registry the previous config left behind.
#[test]
fn keymaps_are_rebuilt_from_the_baseline() {
    let mut modal = ModalEngine::new();
    let baseline = modal.registry().clone();
    let first = config("[keymaps.normal]\n\"<leader>zz\" = \"wrap.toggle\"\n");
    assert_eq!(
        reapply_keymaps(&first, &mut modal, &baseline, None, None),
        None
    );
    assert!(
        normal_key(&modal, "<leader>zz").is_some(),
        "the user's key is bound"
    );

    let second = config("[keymaps.normal]\n\"<leader>zy\" = \"wrap.toggle\"\n");
    assert_eq!(
        reapply_keymaps(&second, &mut modal, &baseline, None, None),
        None
    );
    assert!(
        normal_key(&modal, "<leader>zz").is_none(),
        "the removed key is gone"
    );
    assert!(
        normal_key(&modal, "<leader>zy").is_some(),
        "the new key is bound"
    );
}

/// A bad `[keymaps]` entry is reported (one line) and the other keys still apply.
#[test]
fn a_bad_key_is_reported_and_the_rest_apply() {
    let mut modal = ModalEngine::new();
    let baseline = modal.registry().clone();
    let cfg = config(
        "[keymaps.normal]\n\"<leader>zz\" = \"no.such.action\"\n\"<leader>zy\" = \"wrap.toggle\"\n",
    );
    let problem = reapply_keymaps(&cfg, &mut modal, &baseline, None, None).unwrap();
    assert!(problem.starts_with("config.toml: "), "{problem}");
    assert!(normal_key(&modal, "<leader>zy").is_some());
}
