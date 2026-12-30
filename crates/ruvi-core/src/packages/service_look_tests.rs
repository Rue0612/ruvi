//! Tests of a service that asks for the look of the user's terminal.

use super::*;
use crate::packages::plugins::ServiceSpec;

#[test]
fn it_starts_without_the_look_of_the_users_terminal() {
    let mut world = World::new("");
    world.requested.push(Capability::TerminalLook);
    let access = world.resolve("work/repo").unwrap();
    assert!(!access.granted.contains(&Capability::TerminalLook));

    // Nor does a line to write ask for it.
    world.requested.push(Capability::Exec);
    let refused = world.refusal("work/repo");
    assert!(refused.contains("needs `exec`,"), "{refused}");
    assert!(!refused.contains("terminal-look"), "{refused}");
    world.requested.pop();
    let allowed = world.spec.service.replace(ServiceSpec { allow: vec![] });
    let line = world.refusal("work/repo");
    assert!(!line.contains("terminal-look"), "{line}");

    let mut allowed = allowed.unwrap();
    allowed.allow.push(Capability::TerminalLook);
    world.spec.service = Some(allowed);
    let access = world.resolve("work/repo").unwrap();
    assert!(access.granted.contains(&Capability::TerminalLook));
}
