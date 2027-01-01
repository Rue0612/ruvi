//! Every integration test of this crate in one program: linking one for each
//! file, and running them one after the other, took most of their time.
//! `every_integration_test_runs` in `ruvi` checks that no file is missing.
#![forbid(unsafe_code)]

mod breakpoints_follow_keys;
mod challenger_regressions;
mod changed_on_disk;
mod closing_files;
mod command_case;
mod diagnostic_jumps;
mod ex_line_commands;
mod ex_program_lines;
mod ex_programs;
mod lifecycle_ex;
mod messages;
mod named_files;
mod oracle;
mod places_and_pages;
mod save_quit_and_edit_reload;
mod saving_as;
mod search_after_edit;
mod search_cache;
mod search_current_match;
mod substitute_highlight;
mod surround_search;
mod switch_recent_window;
mod syntax_indent;
mod tab_counts;
mod wave2b_search_ex;
mod window_placement;
mod yank_highlight;
