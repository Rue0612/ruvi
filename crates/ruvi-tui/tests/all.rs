//! Every integration test of this crate in one program: linking one for each
//! file, and running them one after the other, took most of their time.
//! `every_integration_test_runs` in `ruvi` checks that no file is missing.
#![forbid(unsafe_code)]

mod breakpoint_signs;
mod cmdline_wrap;
mod debug_view;
mod diagnostic_blocks;
mod diagnostics_without_color;
mod events_and_serializer;
mod gutter_git;
mod inlay_hints;
mod message_area;
mod pane_render_bounds;
mod sanitization;
mod search_letters;
mod search_statusline;
mod side_panel;
mod snapshots_grid;
mod tabline_close;
mod tabline_tabs;
mod virtual_lines;
mod wave2a_rendering;
mod word_uses;
