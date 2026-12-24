#![forbid(unsafe_code)]
//! Terminal UI renderer and frontend abstraction for Ruvi.
//!
//! This crate intentionally carries zero `tokio` dependency and separates
//! pure cell-grid rendering (`ui`) from `crossterm` terminal I/O (`tui`).

pub mod tui;
pub mod ui;
