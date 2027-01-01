use super::*;
use HighlightGroup::{
    AttributeDerive, Comment, Constant, Constructor, EnumVariant, Function, FunctionBuiltin, Macro,
    Module, Type, Variable,
};

fn span(bytes: Range<usize>, group: HighlightGroup) -> ColorSpan {
    ColorSpan { bytes, group }
}

fn colors(spans: Vec<ColorSpan>) -> ServerColors {
    let mut colors = ServerColors::default();
    colors.replace_in(&(0..1000), spans);
    colors
}

/// The names left after `edits` to a text with `a` at 0..3 and `b` at 4..7.
fn after(edits: Vec<Edit>) -> Vec<(usize, usize)> {
    let mut colors = colors(vec![span(0..3, Type), span(4..7, Variable)]);
    colors.apply(&ChangeSet::from_sorted_edits(edits).unwrap());
    colors
        .spans()
        .iter()
        .map(|s| (s.bytes.start, s.bytes.end))
        .collect()
}

fn edit(start: usize, old_end: usize, text: &str) -> Edit {
    Edit::new(ByteIdx(start), ByteIdx(old_end), text)
}

#[test]
fn names_follow_the_text_around_them() {
    assert_eq!(after(vec![edit(0, 0, "  ")]), [(2, 5), (6, 9)]);
    assert_eq!(after(vec![edit(3, 4, ", ")]), [(0, 3), (5, 8)]);
    assert_eq!(after(vec![edit(7, 7, "()")]), [(0, 3), (4, 7)]);
    let both = vec![edit(0, 0, "(("), edit(3, 4, "")];
    assert_eq!(after(both), [(2, 5), (5, 8)]);
}

#[test]
fn a_name_whose_letters_change_loses_its_color() {
    assert_eq!(after(vec![edit(1, 2, "x")]), [(4, 7)], "inside");
    assert_eq!(after(vec![edit(3, 3, "x")]), [(5, 8)], "typed after it");
    assert_eq!(after(vec![edit(4, 4, "x")]), [(0, 3)], "typed before it");
    assert!(after(vec![edit(0, 7, "")]).is_empty(), "deleted");
    assert_eq!(
        after(vec![edit(5, 5, "\n")]),
        [(0, 3)],
        "split in two lines"
    );
}

#[test]
fn a_new_answer_replaces_only_its_range() {
    let mut names = colors(vec![
        span(0..3, Type),
        span(10..13, Type),
        span(20..23, Type),
    ]);
    assert!(names.replace_in(&(8..15), vec![span(9..12, Module)]));
    let wanted = [span(0..3, Type), span(9..12, Module), span(20..23, Type)];
    assert_eq!(names.spans(), wanted);
    assert!(!names.replace_in(&(8..15), vec![span(9..12, Module)]));
}

#[test]
fn a_bad_answer_cannot_overlap_or_leave_its_range() {
    let mut names = ServerColors::default();
    let bad = vec![
        span(6..9, Module),
        span(5..8, Type),
        span(9..9, Type),
        span(1..3, Type),
        span(14..30, Type),
    ];
    names.replace_in(&(4..20), bad);
    assert_eq!(names.spans(), [span(5..8, Type)]);
}

fn painted(names: Vec<ColorSpan>, grammar: &[(usize, usize, HighlightGroup)]) -> RowHighlights {
    let mut row = grammar.to_vec();
    colors(names).paint(&(100..120), &mut row);
    row
}

#[test]
fn a_name_is_painted_over_the_grammar_and_keeps_the_rest() {
    let names = vec![span(99..100, Type), span(104..106, Module)];
    assert_eq!(
        painted(names.clone(), &[(0, 2, Macro), (3, 9, Variable)]),
        [
            (0, 2, Macro),
            (3, 4, Variable),
            (4, 6, Module),
            (6, 9, Variable)
        ]
    );
    assert_eq!(painted(names, &[]), [(4, 6, Module)], "no grammar");
}

#[test]
fn the_grammar_keeps_what_it_says_better() {
    for (found, server) in [
        (Comment, Type),
        (FunctionBuiltin, Function),
        (Constant, Variable),
        (Constructor, Type),
        (AttributeDerive, Macro),
    ] {
        let row = [(4, 6, found)];
        assert_eq!(painted(vec![span(104..106, server)], &row), row);
    }
}

#[test]
fn a_variant_that_looks_like_something_else_becomes_one() {
    for found in [Constructor, Constant] {
        let names = vec![span(104..106, EnumVariant)];
        assert_eq!(painted(names, &[(4, 6, found)]), [(4, 6, EnumVariant)]);
    }
}
