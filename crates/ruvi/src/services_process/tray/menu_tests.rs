use super::*;

fn project(name: &str, state: ProjectState) -> Project {
    Project {
        name: name.to_owned(),
        state,
    }
}

fn labels(item: &Item) -> Vec<&str> {
    item.all()
        .iter()
        .skip(1)
        .map(|i| i.label.as_str())
        .collect()
}

#[test]
fn each_project_is_a_row_and_quitting_at_work_asks() {
    let menu = menu(&[
        project("ruvi", ProjectState::Working),
        project("notes", ProjectState::Idle),
    ]);
    assert_eq!(
        labels(&menu),
        [
            "Running in the background",
            "",
            "ruvi: working",
            "notes: idle",
            "",
            "Quit…",
            "Stop the agents and quit",
        ]
    );
}

#[test]
fn quitting_with_nothing_to_lose_is_one_click() {
    let menu = menu(&[project("notes", ProjectState::Idle)]);
    assert!(menu.find(QUIT).is_some_and(|quit| quit.label == "Quit"));
    assert!(menu.find(ASK).is_none());
}

#[test]
fn a_service_that_never_says_is_not_taken_for_idle() {
    let menu = menu(&[project("notes", ProjectState::Running)]);
    assert!(menu.find(ASK).is_some());
}

/// Why: a repository chooses the name of its folder.
#[test]
fn a_hostile_name_stays_one_plain_row() {
    let name = format!("a_b\n\u{202e}{}", "x".repeat(200));
    let menu = menu(&[project(&name, ProjectState::Idle)]);
    let row = &menu.find(FIRST_ROW).unwrap().label;
    assert!(row.starts_with("a__bxx"), "{row}");
    assert!(row.chars().count() < MAX_NAME + 12);
}
