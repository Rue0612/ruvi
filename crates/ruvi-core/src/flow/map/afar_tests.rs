use super::*;
use crate::flow::map::MapBoxKind;
use crate::flow::{FlowNodeKind, FlowProgress};

fn text(text: &str, style: FlowStyle) -> Vec<FlowSpan> {
    vec![FlowSpan {
        text: text.to_owned(),
        style,
        ..FlowSpan::default()
    }]
}

fn seen(title: &str, border: FlowBorder, lines: Vec<Vec<FlowSpan>>) -> FlowCardState {
    let mut b = MapBox {
        id: "a".to_owned(),
        title: title.to_owned(),
        body: Vec::new(),
        kind: MapBoxKind::Node(FlowNodeKind::Explain),
        x: 0,
        y: 0,
        width: 18,
        height: 6,
        selected: false,
        dimmed: false,
        card: Some(FlowCardState {
            label: "KIND".to_owned(),
            border,
            lines,
            ..FlowCardState::default()
        }),
    };
    shorten(&mut b);
    b.card.unwrap()
}

#[test]
fn what_needs_the_user_is_never_the_line_left_out() {
    let lines = vec![
        text("7 goals", FlowStyle::Muted),
        text("Area: src/lsp", FlowStyle::Muted),
        text("2 need you", FlowStyle::Warn),
    ];
    let card = seen("Language server", FlowBorder::Rounded, lines.clone());
    assert_eq!(card.lines, [Vec::new(), lines[0].clone(), lines[2].clone()]);
}

#[test]
fn a_bar_has_its_line_alone() {
    let progress = Some(FlowProgress { done: 1, total: 8 });
    let bar = FlowSpan {
        progress,
        ..FlowSpan::default()
    };
    let mut line = vec![bar.clone()];
    line.extend(text("1 of 8", FlowStyle::Muted));
    let card = seen("Quick fixes", FlowBorder::Square, vec![line, Vec::new()]);
    assert_eq!(card.lines, [Vec::new(), vec![bar]]);
}

#[test]
fn a_card_with_one_line_keeps_it_while_the_title_fits() {
    let line = vec![text("no open goals", FlowStyle::Muted)];
    let card = seen("Core", FlowBorder::Rounded, line.clone());
    assert_eq!(card.lines, line);
}

#[test]
fn an_agent_shows_its_name_and_not_its_kind() {
    let lines = vec![text("Task: add-go", FlowStyle::Default)];
    let card = seen("claude-5", FlowBorder::None, lines.clone());
    assert_eq!((card.label.as_str(), card.lines), ("", lines));
}
