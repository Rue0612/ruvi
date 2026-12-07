#![forbid(unsafe_code)]
//! Integration and Neovim headless oracle test suite for `ruvi-modal`.

#[path = "oracle/editing_and_ex.rs"]
mod editing_and_ex;
#[path = "oracle/harness.rs"]
mod harness;
#[path = "oracle/motions.rs"]
mod motions;
#[path = "oracle/scopes_and_bindings.rs"]
mod scopes_and_bindings;
