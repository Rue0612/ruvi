#![forbid(unsafe_code)]
//! Integration and Neovim headless oracle test suite for `ruvi-modal`.

#[path = "oracle/autopairs.rs"]
mod autopairs;
#[path = "oracle/editing_and_ex.rs"]
mod editing_and_ex;
#[path = "oracle/ex_commands.rs"]
mod ex_commands;
#[path = "oracle/folds.rs"]
mod folds;
#[path = "oracle/grammar_and_visual.rs"]
mod grammar_and_visual;
#[path = "oracle/harness.rs"]
mod harness;
#[path = "oracle/indent.rs"]
mod indent;
#[path = "oracle/last_line.rs"]
mod last_line;
#[path = "oracle/mini_nvim.rs"]
mod mini_nvim;
#[path = "oracle/more_keys.rs"]
mod more_keys;
#[path = "oracle/motion_edges.rs"]
mod motion_edges;
#[path = "oracle/motions.rs"]
mod motions;
#[path = "oracle/paste_cursor.rs"]
mod paste_cursor;
#[path = "oracle/scopes_and_bindings.rs"]
mod scopes_and_bindings;
#[path = "oracle/search_and_ex.rs"]
mod search_and_ex;
#[path = "oracle/splits_jumplist_diff.rs"]
mod splits_jumplist_diff;
#[path = "oracle/told.rs"]
mod told;
#[path = "oracle/undo_tree.rs"]
mod undo_tree;
#[path = "oracle/visual_objects.rs"]
mod visual_objects;
#[path = "oracle/wanted_column.rs"]
mod wanted_column;
