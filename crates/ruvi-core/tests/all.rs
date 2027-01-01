//! Every integration test of this crate in one program: linking one for each
//! file, and running them one after the other, took most of their time.
//! `every_integration_test_runs` in `ruvi` checks that no file is missing.
#![forbid(unsafe_code)]

mod challenger_regressions;
mod config_reload;
mod display_map_invisible;
mod guess_indent_oracle;
mod indent_guides_oracle;
mod quickfix_list;
mod recovery_rope;
mod save_and_marks_regressions;
mod todo_comments_oracle;
mod watcher_links;
mod watcher_remade_folder;
mod wave2a_contracts;
mod wave2b_persistence;
mod wave2b_watcher_project;
