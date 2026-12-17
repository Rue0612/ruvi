# 0017. Bio-temporal AST memory, zero-token cartography, collective versioning, and standalone `collective` crate

- Status: accepted; the "Three-layer Bio-Temporal AST Memory Engine" item is superseded by [0027](./0027-memory-engine-trust-storage-and-l0.md)
- Decided by: Rue, 2026-12-14

## Context
Coding harnesses waste tokens on repeated full-file reads, stale long-term memory that hallucinates about refactored code, and blind merge conflicts when parallel agents edit overlapping files. Meanwhile, explaining and teaching a codebase to a human developer should rely on deterministic static analysis first (0 LLM tokens) and invoke models only for targeted semantic intent.

Rue also wants the collective memory, code cartography, and dynamic versioning engine to be reusable by other harnesses — and eventually usable or extractable as a standalone AI memory application (comparable to how `git` is an independent tool) — without paying premature multi-repository maintenance overhead while schemas evolve during `v0–v2`.

## Decision
- **Separate editor-agnostic crate (`collective`) inside the `ruvi-harness` Cargo workspace, ready for future repo extraction:**
  - The `ruvi-harness` repository uses a 4-crate acyclic Rust 2024 workspace matching Ruvi's engineering standards (`#![forbid(unsafe_code)]`, `clippy::pedantic`, ≤500 lines/file, ≤100 lines/fn, zero CVEs, MIT/Apache-2.0, zero npm):
    1. `collective` (lib + standalone CLI/MCP binary): **zero dependency on `ruvi`, `ruvi-harnessd`, or LLM SDKs**, configurable `--data-dir`, standalone CI tests (`cargo test -p collective`). Once `v1`/`v2` on-disk formats and CLI/MCP interfaces stabilize, it can be extracted into its own repository (`git subtree split`) and published independently without rewriting code.
    2. `ruvi-harness-sandbox` (lib): auditable OS sandbox, egress proxy, secret/canary scanner, and console policy crate.
    3. `ruvi-harnessd` (bin + lib): user supervisor daemon, global quotas, N:N task-repo orchestrator, ACP + `ruvi-harness-driver` backends, Autopilot queue, remote transport.
    4. `ruvi-harness` (bin): thin Ruvi external plugin speaking JSON-RPC to Ruvi and `daemon.sock`.
- **Three-layer Bio-Temporal AST Memory Engine (grounded in 2024–2026 research):**
  - *L0 (Volatile LLM window):* immutable KV-cache prefix + surgical *MicroCompact* replacing old bulky tool outputs with 1-line cached pointers.
  - *L1 (Portable episodic memory):* deterministic `TaskCapsule` + per-repository `Blackboard` with `(tree_hash, cmd)` build/test verification cache and relevance-filtered injection via the Code Graph.
  - *L2 (Long-term AST-anchored Zettelkasten graph):* atomic notes linked to AST symbols (A-MEM, arXiv:2502.12110), promoted only on **high-surprise** signals (Titans, arXiv:2501.00663), bitemporally versioned by `(git_tree_hash, ast_symbol_hash)` so AST edits immediately invalidate stale facts (Zep/Graphiti, arXiv:2501.13956), decayed by Ebbinghaus forgetting curves based on access and relevance (FadeMem, arXiv:2601.18642), with provenance quarantine and **safety-triggered forgetting** on secret/canary or untrusted-repo alerts (FSFM, arXiv:2604.20300).
- **Zero-token code cartography and deterministic pre-LLM verification:**
  - Local Rust indexing (`tree-sitter` reusing Ruvi's installed grammars + `gix` + LSP signals) builds call/type graphs, blast radius, architectural diffs, and layered 5-cohort review walkthroughs at **0 LLM tokens**. On-demand LLM explanations are pointer-only and cached by AST hash.
  - Every edit batch passes a deterministic 0-token verification pipeline (`tree-sitter` syntax check, formatter, LSP quickfix diagnostics, background offline `cargo check`) and reviews carry deterministic **Red→Green test proofs** and repository rule-gate badges.
- **Hybrid real-time multi-agent versioning on top of Git:**
  - Each edit turn records an ephemeral Git tree object (`refs/ruvi/ephemeral/<agent>/<seq>`) enabling time-travel fork and A/B model duels without polluting commit history.
  - Disjoint AST symbols in the same file auto-sync via 3-way structural MVCC merge at **quiescent turn boundaries** (never mid-command), emitting a compact delta; colliding symbols trigger immediate **Soft Lease** delta propagation (or optional speculative Fork & Reconcile into one unified `review/propose`).

## Rationale
A compiler-enforced standalone crate inside one Cargo workspace gives 100% of the decoupling guarantee (impossible to import Ruvi types) and immediate standalone CLI/MCP usability while keeping `v0–v2` schema evolution and end-to-end tests atomic. Grounding memory in AST invalidation plus biological selective forgetting eliminates context rot and stale hallucinations while cutting token usage dramatically.

## Alternatives rejected
- **Separate Git repository for `collective` on day 1:** imposes cross-repo PR/release/lockfile churn on every early schema change (compounded by the workspace rule forbidding external path/git dependencies) before the format is battle-tested.
- **Monolithic internal module inside `ruvi-harnessd`:** lets daemon/Ruvi assumptions leak in and prevents third-party harnesses or standalone AI memory apps from adopting the engine directly.
- **Unbounded vector-DB RAG memory without forgetting or AST invalidation:** accumulates contradictory stale notes as code refactors, causing context rot and prompt poisoning.
- **Pure speculative fork without symbol-level coordination:** wastes tokens when two agents make incompatible edits to the same symbol before noticing at merge time.
