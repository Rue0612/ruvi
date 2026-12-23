# 0017. The `collective` crate, code maps without tokens, and Git-based versioning

Accepted, 2026-12-14. The memory engine part is superseded by [0027](./0027-memory-engine-trust-storage-and-l0.md).

**Decision:**
- **Crates in `ruvi-harness`:**
  - `collective`: memory, code maps and versioning, as a library and a CLI/MCP program. It doesn't depend on Ruvi, the daemon or a model SDK, so it can move to its own repository once its formats are stable.
  - `ruvi-harness-sandbox`: sandbox, network proxy, secret scanner and command policy.
  - `ruvi-harnessd`: the daemon.
  - `ruvi-harness`: the thin plugin.
- **Code maps:** graphs, impact, architecture diffs and review order come from Tree-sitter, Git and LSP, with no model. Explanations are made on demand, use pointers and are cached by symbol.
- **Checks before the model:** every edit goes through syntax, format, diagnostics and an offline `cargo check`. Reviews show test proofs (failing before, passing after) and rule badges.
- **Versioning:** each turn saves a Git tree under `refs/ruvi/ephemeral/<agent>/<seq>`, to go back or compare. Different symbols of one file merge between turns, never during a command. A clash on the same symbol warns both agents, or forks and joins them in one review.

**Why:** the compiler already enforces the separation inside one workspace, while formats still change together.

**Rejected:**
- A separate repository from day one: every format change would need several PRs and releases.
- A module inside the daemon: Ruvi's assumptions leak in, and nobody else can use it.
- A vector database that never forgets: old notes contradict the code.
- Forking without symbol coordination: wastes tokens on edits that can't merge.
