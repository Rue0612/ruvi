#![forbid(unsafe_code)]
//! Integration tests for Wave 2B `T2.4`: regex search, `:s`, `inccommand=split`,
//! `:ex` parsing, `:confirm`, and `:cq`.

use ruvi_core::buffer::Buffer;
use ruvi_core::coords::{BufferPoint, BufferRow, CharIdx, VisualRow};
use ruvi_core::editor::EditorState;
use ruvi_modal::actions::{
    BoolOption, ExCommand, IncCommandMode, ModalError, NumberOption, SetOptionOp,
};
use ruvi_modal::ex::{
    ConfirmChoice, ConfirmPrompt, ConfirmSubStep, LineAddr, LineRange, SubstituteFlags,
    SubstituteOutcome, SubstituteSpec, compute_substitute_preview, compute_substitute_preview_at,
    execute_substitute, parse_ex_command, parse_live_substitute, parse_substitute,
    translate_vim_replacement,
};
use ruvi_modal::search::{
    SearchDirection, SearchEngine, SearchError, SearchOptions, compile_search_regex,
    find_all_matches, find_next, find_next_with_mode, project_matches_to_highlights,
    word_under_cursor,
};
use ruvi_modal::{KeyCode, KeyModifiers, KeyPress};

#[test]
fn regex_compilation_handles_ignorecase_smartcase_and_inline_flags() {
    let opts = SearchOptions::default();

    // Lowercase pattern -> case-insensitive via ignorecase + smartcase
    let re_lower = compile_search_regex("hello", opts, false).unwrap();
    assert!(re_lower.is_match("HELLO"));

    // Uppercase pattern -> case-sensitive via smartcase
    let re_upper = compile_search_regex("Hello", opts, false).unwrap();
    assert!(re_upper.is_match("Hello"));
    assert!(!re_upper.is_match("hello"));

    // Escaped regex classes (\W, \D) do NOT defeat smartcase
    let re_class = compile_search_regex(r"\W+foo", opts, false).unwrap();
    assert!(re_class.is_match(" FOO"));

    // Inline \c forces case-insensitive even with uppercase letters
    let re_inline_c = compile_search_regex(r"HeLLo\c", opts, false).unwrap();
    assert!(re_inline_c.is_match("hello"));

    // Inline \C forces case-sensitive even for lowercase pattern
    let re_inline_big_c = compile_search_regex(r"\Chello", opts, false).unwrap();
    assert!(!re_inline_big_c.is_match("HELLO"));
    assert!(re_inline_big_c.is_match("hello"));

    // Escaped backslash \\c stays literal "\c", not inline flag
    let re_escaped_bs = compile_search_regex(r"\\c", opts, false).unwrap();
    assert!(re_escaped_bs.is_match(r"\c"));
    assert!(re_escaped_bs.is_match(r"\C"));

    // force_ignorecase_only bypasses smartcase (for * / # on uppercase word)
    let re_star = compile_search_regex(r"\bHello\b", opts, true).unwrap();
    assert!(re_star.is_match("hello"));

    // Invalid regex and empty pattern return InvalidRegex
    assert!(matches!(
        compile_search_regex("[unclosed", opts, false),
        Err(ModalError::InvalidRegex(_))
    ));
    assert!(matches!(
        compile_search_regex("", opts, false),
        Err(ModalError::InvalidRegex(_))
    ));
    assert!(matches!(
        compile_search_regex(r"\c", opts, false),
        Err(ModalError::InvalidRegex(_))
    ));
}

#[test]
fn multiline_anchors_and_zero_width_matches_are_safe() {
    let buf = Buffer::from_text("alpha\nbeta\ngamma\n");
    let opts = SearchOptions::default();

    let re_start = compile_search_regex("^", opts, false).unwrap();
    let start_matches = find_all_matches(&buf, &re_start);
    assert_eq!(start_matches.len(), 4);
    assert_eq!(start_matches[0].row, BufferRow(0));
    assert_eq!(start_matches[1].row, BufferRow(1));
    assert_eq!(start_matches[2].row, BufferRow(2));

    let re_beta_line = compile_search_regex("^beta$", opts, false).unwrap();
    let beta_matches = find_all_matches(&buf, &re_beta_line);
    assert_eq!(beta_matches.len(), 1);
    assert_eq!(beta_matches[0].row, BufferRow(1));
    assert_eq!(beta_matches[0].line_byte_start, 0);
    assert_eq!(beta_matches[0].line_byte_end, 4);

    // Zero-width `a*` terminates cleanly without infinite looping
    let re_zw = compile_search_regex("a*", opts, false).unwrap();
    let zw_matches = find_all_matches(&buf, &re_zw);
    assert_ne!(zw_matches, [] as [_; 0]);

    // Empty buffer handles pattern not found cleanly
    let empty_buf = Buffer::new();
    let re_word = compile_search_regex("foo", opts, false).unwrap();
    assert!(matches!(
        find_next(&empty_buf, &re_word, 0, SearchDirection::Forward, 1, true),
        Err(SearchError::PatternNotFound(_))
    ));
}

#[test]
fn find_next_wrapscan_counts_and_incsearch_inclusive() {
    let buf = Buffer::from_text("foo one foo two foo");
    let re = compile_search_regex("foo", SearchOptions::default(), false).unwrap();

    // Strict search from byte 0 skips match at 0 and lands on byte 8
    let j1 = find_next(&buf, &re, 0, SearchDirection::Forward, 1, true).unwrap();
    assert_eq!(j1.match_info.start_byte, 8);
    assert!(!j1.wrapped);
    assert_eq!(j1.match_index, 1);
    assert_eq!(j1.total_matches, 3);

    // Inclusive search (incsearch) from byte 0 stays on byte 0
    let inc =
        find_next_with_mode(&buf, &re, "foo", 0, SearchDirection::Forward, 1, true, true).unwrap();
    assert_eq!(inc.match_info.start_byte, 0);

    // Count=2 from byte 0 jumps to byte 16
    let j2 = find_next(&buf, &re, 0, SearchDirection::Forward, 2, true).unwrap();
    assert_eq!(j2.match_info.start_byte, 16);
    assert!(!j2.wrapped);

    // Wrapping forward past EOF vs HitBottom when wrapscan=false
    let j_wrap = find_next(&buf, &re, 16, SearchDirection::Forward, 1, true).unwrap();
    assert_eq!(j_wrap.match_info.start_byte, 0);
    assert!(j_wrap.wrapped);
    assert!(matches!(
        find_next(&buf, &re, 16, SearchDirection::Forward, 1, false),
        Err(SearchError::HitBottom)
    ));

    // Wrapping backward past BOF vs HitTop when wrapscan=false
    let j_back_wrap = find_next(&buf, &re, 0, SearchDirection::Backward, 1, true).unwrap();
    assert_eq!(j_back_wrap.match_info.start_byte, 16);
    assert!(j_back_wrap.wrapped);
    assert!(matches!(
        find_next(&buf, &re, 0, SearchDirection::Backward, 1, false),
        Err(SearchError::HitTop)
    ));
}

#[test]
fn utf8_highlights_word_under_cursor_and_search_engine_lifecycle() {
    let mut editor = EditorState::new();
    editor.open_text("  a🦀b foo_1 bar\nfoo_1 baz foo_1", None);
    let buf = editor.active_buffer();

    // Word under cursor skips leading whitespace to find `a`? Wait: 'a' is keyword, '🦀' is not,
    // so cursor at byte 0 (leading space) scans right to "a" then stops at '🦀'
    assert_eq!(word_under_cursor(buf, CharIdx(0)), Some("a".to_owned()));
    // Cursor inside `foo_1`
    assert_eq!(word_under_cursor(buf, CharIdx(8)), Some("foo_1".to_owned()));

    let mut engine = SearchEngine::new();
    engine.set_incsearch_origin(Some((CharIdx(0), VisualRow(0))));
    assert_eq!(engine.incsearch_origin(), Some((CharIdx(0), VisualRow(0))));
    assert_eq!(
        engine.take_incsearch_origin(),
        Some((CharIdx(0), VisualRow(0)))
    );
    assert_eq!(engine.incsearch_origin(), None);

    // `*` from inside first `foo_1` jumps to second `foo_1` on line 1
    let j_star = engine
        .search_word_under_cursor(editor.active_buffer(), CharIdx(8), true, 1)
        .unwrap();
    assert_eq!(j_star.match_info.row, BufferRow(1));
    assert!(engine.highlight_active());
    assert_eq!(engine.history(), &[r"\bfoo_1\b".to_owned()]);

    // Project highlights onto EditorState -> RenderSnapshot
    let (hl, cur) = engine.project_highlights(editor.active_buffer(), Some(j_star.match_info));
    editor.set_search_highlights(hl, cur);
    let snap = editor.render_snapshot("NORMAL", None, None);
    assert_eq!(snap.windows[0].search_highlights[&BufferRow(0)].len(), 1);
    assert_eq!(snap.windows[0].search_highlights[&BufferRow(1)].len(), 2);
    assert_eq!(
        snap.windows[0].current_search_match,
        Some((BufferRow(1), 0, 5))
    );

    // Repeat backward (`N`) returns to line 0
    let j_rev = engine
        .repeat_last(
            editor.active_buffer(),
            j_star.match_info.start_byte,
            true,
            1,
        )
        .unwrap();
    assert_eq!(j_rev.match_info.row, BufferRow(0));

    // Clear highlight (`<Esc>` / `:noh`)
    engine.clear_highlight();
    assert!(!engine.highlight_active());
    let (hl_after, cur_after) = engine.project_highlights(editor.active_buffer(), None);
    assert!(hl_after.is_empty());
    assert!(cur_after.is_none());

    // Multi-line match projection across `\n`
    let ml_buf = Buffer::from_text("abc\ndef");
    let ml_re = compile_search_regex(r"bc\nde", SearchOptions::default(), false).unwrap();
    let ml_matches = find_all_matches(&ml_buf, &ml_re);
    let (ml_hl, _) = project_matches_to_highlights(&ml_buf, &ml_matches, None);
    assert_eq!(ml_hl[&BufferRow(0)], vec![(1, 3)]);
    assert_eq!(ml_hl[&BufferRow(1)], vec![(0, 2)]);
}

#[test]
fn substitute_parsing_translation_and_atomic_single_u_undo() {
    // Escaped delimiters, custom delimiters, escaped backslash before delimiter, flags
    let spec1 = parse_substitute(r":%s/foo\/bar/baz\/qux/gi").unwrap();
    assert_eq!(spec1.range, Some(LineRange::WholeBuffer));
    assert_eq!(spec1.pattern, "foo/bar");
    assert_eq!(spec1.replacement, "baz/qux");
    assert!(spec1.flags.global);
    assert!(spec1.flags.case_insensitive);

    let spec1_custom = parse_substitute(r":%s#foo/bar#baz/qux#gi").unwrap();
    assert_eq!(spec1_custom.pattern, "foo/bar");
    assert_eq!(spec1_custom.replacement, "baz/qux");

    let spec2 = parse_substitute(r":1,5s/a\\/b/g").unwrap();
    assert_eq!(
        spec2.range,
        Some(LineRange::Span(LineAddr::Line(1), LineAddr::Line(5)))
    );
    assert_eq!(spec2.pattern, r"a\\");
    assert_eq!(spec2.replacement, "b");

    let spec3 = parse_substitute(r":'<,'>s|old|new|cn").unwrap();
    assert_eq!(
        spec3.range,
        Some(LineRange::Span(LineAddr::Mark('<'), LineAddr::Mark('>')))
    );
    assert!(spec3.flags.confirm);
    assert!(spec3.flags.count_only);

    // Vim replacement translation (including escaped dollar cases)
    assert_eq!(
        translate_vim_replacement(r"\2:\1 (&) cost $5 \$1 \$0 \$& \\$ \\$1 \& \\ \t\n"),
        "${2}:${1} (${0}) cost $$5 $$1 $$0 $$${0} \\$$ \\$$1 & \\ \t\n"
    );

    // Execute `:%s/(foo)/\$1/g` -> literal "$1" rather than capture group 1
    let mut dollar_editor = EditorState::new();
    dollar_editor.open_text("foo", None);
    let dollar_spec = parse_substitute(r":%s/(foo)/\$1/g").unwrap();
    execute_substitute(
        &mut dollar_editor,
        &dollar_spec,
        None,
        SearchOptions::default(),
    )
    .unwrap();
    assert_eq!(dollar_editor.active_buffer().rope().to_string(), "$1");

    // Execute `:%s` with backreferences and verify SINGLE `u` undoes all edits atomically
    let mut editor = EditorState::new();
    editor.open_text("  id-10 and id-20\n  id-30\n  unchanged", None);
    let spec = parse_substitute(r":%s/id-(\d+)/item_\1/g").unwrap();

    let out = execute_substitute(&mut editor, &spec, None, SearchOptions::default()).unwrap();
    assert!(matches!(
        out,
        SubstituteOutcome::Applied {
            total_matches: 3,
            affected_lines: 2,
            ..
        }
    ));
    assert_eq!(
        editor.active_buffer().rope().to_string(),
        "  item_10 and item_20\n  item_30\n  unchanged"
    );
    assert_eq!(editor.active_buffer().undo_depth(), 1);
    assert_eq!(editor.cursor_row_byte_col(), (BufferRow(1), 2));

    // Single `u` reverts the entire `:%s`
    editor.undo_active().unwrap();
    assert_eq!(
        editor.active_buffer().rope().to_string(),
        "  id-10 and id-20\n  id-30\n  unchanged"
    );
    assert_eq!(editor.cursor(), CharIdx(0));

    // Redo brings all 3 substitutions back
    editor.redo_active().unwrap();
    assert_eq!(
        editor.active_buffer().rope().to_string(),
        "  item_10 and item_20\n  item_30\n  unchanged"
    );
}

#[test]
fn substitute_flags_n_i_case_marks_and_last_search_reuse() {
    let mut editor = EditorState::new();
    editor.open_text("Foo foo\nFOO bar\nfoo baz", None);
    editor
        .buffer_mut(editor.active_buffer_id())
        .unwrap()
        .set_mark('a', BufferPoint::new(BufferRow(1), 0));
    editor
        .buffer_mut(editor.active_buffer_id())
        .unwrap()
        .set_mark('b', BufferPoint::new(BufferRow(2), 0));

    let ver_before = editor.active_buffer().version();
    // `n` flag counts matches without mutating buffer or bumping version
    let count_spec = parse_substitute(":%s/foo/x/gn").unwrap();
    let count_out =
        execute_substitute(&mut editor, &count_spec, None, SearchOptions::default()).unwrap();
    assert!(matches!(
        count_out,
        SubstituteOutcome::CountOnly {
            total_matches: 4,
            affected_lines: 3,
            ..
        }
    ));
    assert_eq!(editor.active_buffer().version(), ver_before);

    // `I` forces case-sensitive over `'a,'b` range, reusing last_search when pattern is empty
    let spec_range = SubstituteSpec {
        range: Some(LineRange::Span(LineAddr::Mark('a'), LineAddr::Mark('b'))),
        pattern: String::new(),
        replacement: "qux".to_owned(),
        flags: SubstituteFlags {
            global: true,
            case_sensitive: true,
            ..SubstituteFlags::default()
        },
    };
    let out = execute_substitute(
        &mut editor,
        &spec_range,
        Some("foo"),
        SearchOptions::default(),
    )
    .unwrap();
    assert!(matches!(
        out,
        SubstituteOutcome::Applied {
            total_matches: 1,
            affected_lines: 1,
            ..
        }
    ));
    assert_eq!(
        editor.active_buffer().rope().to_string(),
        "Foo foo\nFOO bar\nqux baz"
    );
}

#[test]
fn inccommand_split_live_preview_is_pure_read_only() {
    let buf = Buffer::from_text("one foo\ntwo foo foo\nthree bar\nfour foo");
    let ver_before = buf.version();
    let undo_before = buf.undo_depth();

    // Incomplete pattern without 2nd delimiter returns None
    assert!(parse_live_substitute(":%s/foo").is_none());

    // Incomplete replacement without trailing `/` returns Some
    let live = parse_live_substitute(":%s/foo/BAR").unwrap();
    assert_eq!(live.range, Some(LineRange::WholeBuffer));
    assert_eq!(live.pattern, "foo");
    assert_eq!(live.replacement, "BAR");

    // Empty replacement after 2nd delimiter previews deletion
    let live_empty = parse_live_substitute(":%s/foo/").unwrap();
    assert_eq!(live_empty.replacement, "");

    let preview =
        compute_substitute_preview(&buf, &live, None, SearchOptions::default(), 2).unwrap();
    assert_eq!(preview.total_matches, 3); // 1 per line without `g`
    assert_eq!(preview.affected_lines, 3);
    assert_eq!(preview.lines.len(), 2); // capped at max_preview_lines = 2
    assert_eq!(preview.lines[0].row, BufferRow(0));
    assert_eq!(preview.lines[0].before, "one foo");
    assert_eq!(preview.lines[0].after, "one BAR");
    assert_eq!(preview.lines[1].row, BufferRow(1));
    assert_eq!(preview.lines[1].after, "two BAR foo");

    // Snapshot conversion works cleanly and Buffer is untouched
    let snap = preview.to_snapshot();
    assert_eq!(snap.total_matches, 3);
    assert_eq!(buf.version(), ver_before);
    assert_eq!(buf.undo_depth(), undo_before);
    assert_eq!(
        buf.rope().to_string(),
        "one foo\ntwo foo foo\nthree bar\nfour foo"
    );

    // Cursor-aware single-line preview
    let cur_spec = parse_live_substitute(":s/foo/Z/g").unwrap();
    let cur_preview =
        compute_substitute_preview_at(&buf, 1, &cur_spec, None, SearchOptions::default(), 10)
            .unwrap();
    assert_eq!(cur_preview.total_matches, 2);
    assert_eq!(cur_preview.affected_lines, 1);
    assert_eq!(cur_preview.lines[0].after, "two Z Z");
}

#[test]
fn confirm_substitute_session_steps_y_n_a_l_q_and_commits_atomically() {
    let mut editor = EditorState::new();
    editor.open_text("cat one\ncat two\ncat three\ncat four", None);
    let spec = parse_substitute(":%s/cat/dog/gc").unwrap();

    let SubstituteOutcome::NeedsConfirm(mut session) =
        execute_substitute(&mut editor, &spec, None, SearchOptions::default()).unwrap()
    else {
        panic!("expected NeedsConfirm");
    };

    assert_eq!(session.candidates().len(), 4);
    assert_eq!(session.current_highlight(), Some((BufferRow(0), 0, 3)));
    assert!(session.prompt_message().contains("replace with \"dog\""));

    // 1: y (accept)
    assert_eq!(
        session.handle_key(KeyPress::char('y')),
        ConfirmSubStep::Continue
    );
    // 2: n (skip)
    assert_eq!(
        session.handle_key(KeyPress::char('n')),
        ConfirmSubStep::Continue
    );
    // 3: l (accept current and finish)
    assert_eq!(
        session.handle_key(KeyPress::char('l')),
        ConfirmSubStep::Done
    );
    assert!(session.is_finished());

    let applied = session.commit(&mut editor).unwrap();
    assert!(matches!(
        applied,
        SubstituteOutcome::Applied {
            total_matches: 2,
            affected_lines: 2,
            ..
        }
    ));
    assert_eq!(
        editor.active_buffer().rope().to_string(),
        "dog one\ncat two\ndog three\ncat four"
    );
    assert_eq!(editor.active_buffer().undo_depth(), 1);

    // Test `a` (accept all remaining) & `q` (quit after partial accept)
    let mut editor2 = EditorState::new();
    editor2.open_text("x 1\nx 2\nx 3", None);
    let spec2 = parse_substitute(":%s/x/y/gc").unwrap();
    let SubstituteOutcome::NeedsConfirm(mut s2) =
        execute_substitute(&mut editor2, &spec2, None, SearchOptions::default()).unwrap()
    else {
        panic!("expected NeedsConfirm");
    };
    assert_eq!(s2.handle_key(KeyPress::char('y')), ConfirmSubStep::Continue);
    assert_eq!(s2.handle_key(KeyPress::char('q')), ConfirmSubStep::Quit);
    s2.commit(&mut editor2).unwrap();
    assert_eq!(editor2.active_buffer().rope().to_string(), "y 1\nx 2\nx 3");

    let mut editor3 = EditorState::new();
    editor3.open_text("x 1\nx 2\nx 3", None);
    let SubstituteOutcome::NeedsConfirm(mut s3) =
        execute_substitute(&mut editor3, &spec2, None, SearchOptions::default()).unwrap()
    else {
        panic!("expected NeedsConfirm");
    };
    assert_eq!(s3.handle_key(KeyPress::char('n')), ConfirmSubStep::Continue);
    assert_eq!(s3.handle_key(KeyPress::char('a')), ConfirmSubStep::Done);
    s3.commit(&mut editor3).unwrap();
    assert_eq!(editor3.active_buffer().rope().to_string(), "x 1\ny 2\ny 3");
}

#[test]
#[expect(clippy::too_many_lines, reason = "legacy, see AGENTS.md rule 9")]
fn ex_command_parser_covers_wave2b_commands_set_confirm_and_cq() {
    assert_eq!(parse_ex_command(":cq").unwrap(), ExCommand::CQuit);
    assert_eq!(parse_ex_command(":cquit").unwrap(), ExCommand::CQuit);
    assert_eq!(parse_ex_command(":bn").unwrap(), ExCommand::BufNext);
    assert_eq!(parse_ex_command(":bp").unwrap(), ExCommand::BufPrev);
    assert_eq!(
        parse_ex_command(":bd").unwrap(),
        ExCommand::BufDelete { force: false }
    );
    assert_eq!(
        parse_ex_command(":bd!").unwrap(),
        ExCommand::BufDelete { force: true }
    );
    assert_eq!(parse_ex_command(":ls").unwrap(), ExCommand::BufList);
    assert_eq!(parse_ex_command(":qa").unwrap(), ExCommand::QuitAll);
    assert_eq!(parse_ex_command(":qa!").unwrap(), ExCommand::ForceQuitAll);
    assert_eq!(parse_ex_command(":wqa").unwrap(), ExCommand::WriteQuitAll);
    assert_eq!(parse_ex_command(":wa").unwrap(), ExCommand::WriteAll);
    assert_eq!(parse_ex_command(":wall").unwrap(), ExCommand::WriteAll);
    assert_eq!(
        parse_ex_command(":LspRename new_name").unwrap(),
        ExCommand::LspRename("new_name".to_owned())
    );
    assert!(parse_ex_command(":LspRename").is_err());
    assert_eq!(parse_ex_command(":e!").unwrap(), ExCommand::EditForce(None));
    assert_eq!(
        parse_ex_command(":e! main.rs").unwrap(),
        ExCommand::EditForce(Some("main.rs".to_owned()))
    );
    assert_eq!(parse_ex_command(":h").unwrap(), ExCommand::Help(None));
    assert_eq!(parse_ex_command(":Packages").unwrap(), ExCommand::Packages);
    assert!(parse_ex_command(":Packages now").is_err());
    assert_eq!(
        parse_ex_command(":Agent new  claude ").unwrap(),
        ExCommand::Agent("new  claude".to_owned()),
        "the agents feature parses the subcommand"
    );
    assert_eq!(
        parse_ex_command(":Agent").unwrap(),
        ExCommand::Agent(String::new())
    );
    assert_eq!(
        parse_ex_command(":help search").unwrap(),
        ExCommand::Help(Some("search".to_owned()))
    );
    assert_eq!(
        parse_ex_command(":confirm q").unwrap(),
        ExCommand::Confirm(Box::new(ExCommand::Quit))
    );
    assert_eq!(
        parse_ex_command(":confirm bd").unwrap(),
        ExCommand::Confirm(Box::new(ExCommand::BufDelete { force: false }))
    );

    // `:set` options
    assert_eq!(
        parse_ex_command(":set nu").unwrap(),
        ExCommand::SetOption(SetOptionOp::Bool {
            option: BoolOption::Number,
            value: Some(true)
        })
    );
    assert_eq!(
        parse_ex_command(":set nonu").unwrap(),
        ExCommand::SetOption(SetOptionOp::Bool {
            option: BoolOption::Number,
            value: Some(false)
        })
    );
    assert_eq!(
        parse_ex_command(":set ic!").unwrap(),
        ExCommand::SetOption(SetOptionOp::Bool {
            option: BoolOption::IgnoreCase,
            value: None
        })
    );
    assert_eq!(
        parse_ex_command(":set confirm").unwrap(),
        ExCommand::SetOption(SetOptionOp::Bool {
            option: BoolOption::Confirm,
            value: Some(true)
        })
    );
    assert_eq!(
        parse_ex_command(":set autoread").unwrap(),
        ExCommand::SetOption(SetOptionOp::Bool {
            option: BoolOption::AutoRead,
            value: Some(true)
        })
    );
    assert_eq!(
        parse_ex_command(":set ts=4").unwrap(),
        ExCommand::SetOption(SetOptionOp::Number {
            option: NumberOption::TabStop,
            value: 4
        })
    );
    assert_eq!(
        parse_ex_command(":set inccommand=split").unwrap(),
        ExCommand::SetOption(SetOptionOp::IncCommand(IncCommandMode::Split))
    );
    assert_eq!(
        parse_ex_command(":set inccommand=nosplit").unwrap(),
        ExCommand::SetOption(SetOptionOp::IncCommand(IncCommandMode::NoSplit))
    );

    // Ensure `:sp` / `:split` / `:set` are NOT misparsed as `:s`
    assert_eq!(parse_ex_command(":sp").unwrap(), ExCommand::Split(None));
    assert_eq!(
        parse_ex_command(":split foo.txt").unwrap(),
        ExCommand::Split(Some("foo.txt".to_owned()))
    );

    // ConfirmPrompt key handling & discard variant
    let prompt = ConfirmPrompt::for_dirty_command(ExCommand::Quit, Some("notes.txt"));
    assert!(prompt.message.contains("notes.txt"));
    assert!(prompt.message.contains("[S]ave / [D]iscard / [C]ancel"));
    assert_eq!(
        ConfirmPrompt::handle_key(KeyPress::char('s')),
        Some(ConfirmChoice::Save)
    );
    assert_eq!(
        ConfirmPrompt::handle_key(KeyPress::char('y')),
        Some(ConfirmChoice::Save)
    );
    assert_eq!(
        ConfirmPrompt::handle_key(KeyPress::char('d')),
        Some(ConfirmChoice::Discard)
    );
    assert_eq!(
        ConfirmPrompt::handle_key(KeyPress::char('n')),
        Some(ConfirmChoice::Discard)
    );
    assert_eq!(
        ConfirmPrompt::handle_key(KeyPress::new(KeyCode::Esc, KeyModifiers::NONE)),
        Some(ConfirmChoice::Cancel)
    );
    assert_eq!(
        ConfirmPrompt::handle_key(KeyPress::new(KeyCode::Char('c'), KeyModifiers::CTRL)),
        Some(ConfirmChoice::Cancel)
    );
    assert_eq!(
        ConfirmPrompt::discard_variant(&ExCommand::Quit),
        ExCommand::ForceQuit
    );
    assert_eq!(
        ConfirmPrompt::discard_variant(&ExCommand::QuitAll),
        ExCommand::ForceQuitAll
    );
    assert_eq!(
        ConfirmPrompt::discard_variant(&ExCommand::BufDelete { force: false }),
        ExCommand::BufDelete { force: true }
    );
    assert_eq!(
        ConfirmPrompt::discard_variant(&ExCommand::Edit(Some("a.rs".to_owned()))),
        ExCommand::EditForce(Some("a.rs".to_owned()))
    );
}
