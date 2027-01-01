# 0152. One program for the integration tests of a crate

Accepted, 2027-01-01.

**Decision:** `ruvi-core`, `ruvi-modal` and `ruvi-tui` have one program for all their integration tests, `tests/all.rs`, and `autotests = false`.
- **Why:** Cargo links a program for each file in `tests/` and runs them one after the other. These crates had 59 files, so their tests waited for each other, also on a computer with many cores. In one program they run side by side.
- **The files stay where they are.** A new one needs its `mod` line in `all.rs`. Without it, it would never run, so `every_integration_test_runs` in `crates/ruvi/tests/integration_programs.rs` fails and names it.
- **One file alone:** `cargo test -p ruvi-modal --test all -- oracle::`.

**Limits:**
- The tests of a crate now share a process. One that changes something of the whole process, such as its environment or its folder, needs a program of its own: a `[[test]]` in `Cargo.toml`.
- The crate `ruvi` keeps one program for each file. Its sandbox tests start their own program again and end the process, and CI runs two of its files by name.

**Rejected:**
- Move the files into a folder: every open branch with a change in them would have a conflict.
- Another test runner, such as `cargo-nextest`: one more tool to install and trust.
