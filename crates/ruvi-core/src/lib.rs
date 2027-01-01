#![forbid(unsafe_code)]
//! Headless synchronous core for the Ruvi text editor.
//!
//! This crate provides buffer storage, atomic transactions, coordinate
//! conversions, extmarks, display mapping, editor state, and safe file I/O
//! without any terminal or async-runtime dependencies.

pub mod breakpoints;
pub mod buffer;
pub mod chat;
pub mod coords;
pub mod debug_view;
pub mod diagnostics;
pub mod diff;
pub mod disk_base;
pub mod disk_stamp;
pub mod display_map;
pub mod editor;
mod editorconfig;
mod editorconfig_glob;
pub use editorconfig_glob::glob_matches;
pub mod extmarks;
pub mod file_lines;
pub mod flow;
pub mod foldtext;
pub mod git_ignored;
pub mod git_internals;
pub mod git_signs;
pub mod guess_indent;
pub mod highlight;
#[cfg(all(test, target_os = "linux"))]
mod hostile_files_tests;
pub mod indent_guides;
pub mod inlay;
#[cfg(test)]
mod inlay_tests;
pub mod io;
pub mod layout;
mod layout_neighbor;
pub mod list_panel;
pub mod list_scroll;
pub mod message_pager;
mod moved_lines;
pub(crate) mod no_links;
pub mod overlays;
#[cfg(feature = "treesitter")]
pub mod packages;
pub mod path_util;
pub mod persistence;
pub mod placement;
pub mod plugin_api;
pub mod plugin_env;
pub mod project;
pub mod pull_request;
pub mod quickfix;
pub mod registers;
pub mod review;
pub mod sandbox;
mod save_edits;
pub mod server_colors;
#[cfg(test)]
mod server_colors_editor_tests;
pub mod side_panel;
pub mod site;
pub mod statusline;
#[cfg(feature = "treesitter")]
pub mod syntax_map;
pub mod tab_context;
pub mod text_input;
pub mod timed;
pub mod todo_comments;
pub mod trash;
#[cfg(feature = "treesitter")]
pub mod treesitter;
pub mod truncate;
pub mod tx;
mod undo_block;
mod undo_cursor;
pub mod view_look;
pub mod visible_text;
pub mod watcher;
pub mod window_mru;
pub mod word_wrap;

#[cfg(test)]
#[path = "../../test-support/needs.rs"]
mod needs;
