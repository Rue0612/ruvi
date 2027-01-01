//! The parts of the event loop that live outside `main.rs`: services
//! started after the first frame, carrying out actions, per-buffer
//! services, terminal input, the mouse, the choice dialog and the plugin
//! dialogs, flows, reviews and recovery copies.

pub(crate) mod actions;
pub(crate) mod auto_close;
pub(crate) mod auto_save;
pub(crate) mod buffers;
mod change_dir;
pub(crate) mod context_menu;
pub(crate) mod copy;
pub(crate) mod cursor_float;
pub(crate) mod dialog;
pub(crate) mod end_request;
pub(crate) mod git_changes;
pub(crate) mod history;
pub(crate) mod input;
pub(crate) mod input_permits;
pub(crate) mod late_plugins;
pub(crate) mod lifecycle;
pub(crate) mod messages;
pub(crate) mod missing_language;
pub(crate) mod mouse;
pub(crate) mod open_list;
pub(crate) mod overwrite;
pub(crate) mod package_events;
pub(crate) mod path_rename;
pub(crate) mod pending;
pub(crate) mod pending_save;
pub(crate) mod plugin_ui;
pub(crate) mod programs;
pub(crate) mod pull_comment;
mod pull_list;
pub(crate) mod pull_read;
pub(crate) mod pull_text;
pub(crate) mod questions;
pub(crate) mod read_only_view;
pub(crate) mod recent;
pub(crate) mod recovery;
mod recovery_writer;
pub(crate) mod reload;
pub(crate) mod render;
pub(crate) mod review;
pub(crate) mod review_direct;
pub(crate) mod review_pull;
pub(crate) mod save_question;
pub(crate) mod search_lists;
pub(crate) mod services;
pub(crate) mod side_panel;
pub(crate) mod theme_choice;
pub(crate) mod tree;
pub(crate) mod unsandboxed_home;
mod web_page;
