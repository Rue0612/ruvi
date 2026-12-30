use super::*;

#[test]
fn a_colon_in_the_panel_opens_the_command_line_and_gives_the_keys_back() {
    let mut rig = Rig::stopped();
    rig.command(FOCUS_PANEL);
    assert!(rig.screen().has_focus());
    let requests = rig.key(KeyCode::Char(':'));
    assert!(matches!(&requests[..], [HostRequest::CommandLine(text)] if text.is_empty()));
    assert!(rig.host.release_keys());
    assert!(!rig.screen().has_focus());
}
