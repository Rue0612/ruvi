# Ruvi AI Harness Architecture & Research Reference (`ruvi-harnessd` & `collective`)

This document is the canonical design specification and research foundation for Ruvi's official AI harness ecosystem, synthesizing [ADR 0007](./decisions/0007-ai-bridge-mcp-plugin.md), [ADR 0008](./decisions/0008-ai-harness-plugin.md), [ADR 0012](./decisions/0012-external-harness-drivers.md), [ADR 0013](./decisions/0013-plugin-api-v1-finalization.md), [ADR 0015](./decisions/0015-harness-daemon-and-zero-trust-zones.md), [ADR 0016](./decisions/0016-portable-task-capsule-and-shared-caches.md), [ADR 0017](./decisions/0017-bio-temporal-ast-memory-and-collective-crate.md), and [ADR 0018](./decisions/0018-interactive-flow-map-layers.md).

For the wire-level interactive review protocol inside Ruvi, see [`docs/harness-review-guide.md`](./harness-review-guide.md) and [`crates/ruvi/docs/plugin-api.md`](../crates/ruvi/docs/plugin-api.md).

---

## 1. Design Goals & Engineering Standards

The harness follows the exact same engineering invariants as `ruvi` itself:

- **Rust 2024 edition**, `#![forbid(unsafe_code)]`, dual-licensed **MIT OR Apache-2.0**, `clippy::pedantic`, zero known CVEs (`cargo deny`), zero npm, prebuilt release binaries with `SHA256SUMS` ([ADR 0014](./decisions/0014-plugins-ship-prebuilt-executables.md)).
- **Small auditable units:** `.rs` files ≤ 500 lines and functions ≤ 100 lines.
- **Zero impact on Ruvi cold start:** the Ruvi core binary remains AI-free and preserves its `< 15 ms` startup gate.
- **Zero telemetry:** 100% local by default, zero phone-home.

### Core Capabilities

1. **Maximum token efficiency for coding:** AST-first progressive reads, hash-based `UNCHANGED` skips, anchored surgical edits, deterministic pre-LLM verification, structured tool output compaction, strict KV-cache prefix discipline, and per-task token telemetry + budget circuit-breakers.
2. **Zero-token code cartography & minimal-token explanation:** local Rust indexing (`tree-sitter` + `gix` + LSP) generates call graphs, architectural diffs, blast radius, and 5-cohort walkthroughs in `ui/flow` at **0 LLM tokens**; on-demand LLM explanations are pointer-only and cached by AST hash.
3. **Real-time multi-tasking even under collision ("Collective"):** ephemeral Git tree snapshots, hybrid AST symbol coordination (auto-sync MVCC on disjoint symbols at turn boundaries + Soft Lease alerts on colliding symbols + optional Fork & Reconcile), and a graph-filtered shared Blackboard.
4. **Zero-trust ("virus model") sandboxing:** assume every agent, driver, repository script, and console command may be malicious; enforce unbypassable global quotas across projects/sessions, strict 3-zone OS isolation, offline zero-secret console execution, egress allowlist proxy, and secret/canary kill-switches.
5. **Multi-harness & provider-continuity portability:** unified `AgentBackend` supporting native ACP + out-of-tree `ruvi-harness-driver` drivers (`antigravity`, `claude`, `opencode`), plus portable `TaskCapsule` + embedded MCP sharing all local caches with external standalone tools (such as promotional single-vendor clients like Claude Duet) whenever an agent hits quota limits.

---

## 2. Four-Crate Acyclic Workspace (`ruvi-harness` Repository)

```mermaid
flowchart TD
    COLL["collective (lib + standalone CLI/MCP bin · ZERO Ruvi or LLM deps · extractable)"]
    SBX["ruvi-harness-sandbox (lib · top-level bwrap+Landlock · Egress Proxy · Canary/Secret Guard · Tier 0/1/2)"]
    DAEMON["ruvi-harnessd (bin + lib · User Supervisor · Global Quotas · N:N Task-Repo · ACP/Drivers · Remote Transport)"]
    PLUGIN["ruvi-harness (bin · Thin Ruvi Plugin · JSON-RPC to Ruvi <-> daemon.sock)"]

    DAEMON --> COLL
    DAEMON --> SBX
    PLUGIN --> DAEMON
```

| Crate | Responsibility | Independence Boundary |
| :--- | :--- | :--- |
| **`collective`** | Bio-Temporal AST Memory (L1 `TaskCapsule`, L2 Zettelkasten/FadeMem/FSFM/Zep), 0-token Code Cartography (`tree-sitter` + `gix`), Ephemeral Git Trees, Hybrid MVCC/Soft-Lease engine, Blackboard & test cache, Red→Green verification helpers, standalone CLI + MCP server. | **Zero dependency** on `ruvi`, `ruvi-harnessd`, or any LLM SDK. Configurable `--data-dir`. Compiles and tests standalone (`cargo test -p collective`); planned for clean repository extraction (`git subtree split`) once `v1`/`v2` formats stabilize ([ADR 0017](./decisions/0017-bio-temporal-ast-memory-and-collective-crate.md)). |
| **`ruvi-harness-sandbox`** | Top-level `bwrap --unshare-all` + `Landlock` policy builder/launcher (Zones A & C), single-parse strict ASCII Egress Allowlist Proxy, Secret Scanner & Canary Token Kill-Switch, symlink-safe path canonicalization, Tier 0/1/2 console policy, `rlimit`/timeout/kill-tree. | Pure security crate with dedicated red-team CI test suite; zero UI or LLM logic. |
| **`ruvi-harnessd`** | User-level supervisor daemon (`0700` Unix socket + `SO_PEERCRED`), global cross-project quotas, N:N `Task ↔ Repository` orchestrator, `RepoCollective` registry, unified `AgentBackend` (native ACP + `ruvi-harness-driver`), `QuotaExhausted` pause/handoff, persistent Autopilot outbox queue, Time-Travel Fork & A/B Duel, multi-tier cognitive router, embedded MCP server, opt-in authenticated remote transport. | Trusted Computing Base (TCB) reading `~/.config/ruvi/config.toml` directly; never trusts repo-local configs. |
| **`ruvi-harness`** | Thin external Ruvi plugin translating Ruvi's Plugin API v1 (`ui/flow`, `review/*`, `editor/*`, `ui/confirm`, `tab/open`) to/from `daemon.sock`. | Needs only `ui`, `review`, `editor-read`, `project-read`, and local socket access — **no `exec`, `network`, or `git-write` inside the Ruvi plugin**. |

Out-of-tree provider drivers (`ruvi-antigravity`, `ruvi-claude`, `ruvi-opencode`, and community drivers in any language) live in separate repositories speaking `ruvi-harness-driver` JSON-RPC over stdio ([ADR 0012](./decisions/0012-external-harness-drivers.md)).

---

## 3. Zero-Trust Three-Zone Architecture & Global Quotas

```mermaid
flowchart TD
    CFG["~/.config/ruvi/config.toml (Trusted User Policy)"]

    subgraph CLIENTS["Client Surfaces (Same Protocol · Zero Telemetry)"]
        RUVI["Ruvi TUI / future ruvi-gui (thin ruvi-harness plugin)"]
        CLI["Local CLI (ruvi-harness-cli)"]
        REMOTE["Remote Companion App (Opt-in: Tailscale / SSH / mTLS)"]
        EXT["External Tools (e.g., Claude Duet via MCP)"]
    end

    subgraph ZB["Zone B — ruvi-harnessd (User Supervisor · TCB · 0700 Unix Socket + SO_PEERCRED)"]
        QUOTA["Global Cross-Project Quotas + Autopilot Queue + Budget Circuit-Breaker"]
        MEM["collective: Bio-Temporal AST Memory + 0-Token Cartography + MVCC/Blackboard"]
        PROXY["Egress Allowlist Proxy (Single-parse ASCII host · Secret/Canary Kill-Switch · API Key Injection)"]
        POLICY["Console Policy Broker (Tier 0 / Tier 1 / Tier 2) + Pre-LLM Verification"]
    end

    subgraph ZA["Zone A — Agent / Driver (Top-level bwrap --unshare-all WITHOUT --share-net + Landlock)"]
        AG["ACP / ruvi-claude / ruvi-opencode / ruvi-antigravity + NetBridge 127.0.0.1 <-> proxy.sock"]
    end

    subgraph ZC["Zone C — Per-Command Console Sandbox (Top-level bwrap --unshare-all)"]
        CMD["ZERO NETWORK (no TCP/UDP/DNS) · ZERO SECRETS (canary .env) · Fresh PID/IPC · --die-with-parent · rlimit"]
    end

    CFG --> ZB
    RUVI <--> ZB
    CLI <--> ZB
    REMOTE <-->|"Authenticated opt-in tunnel"| ZB
    EXT <-->|"MCP stdio -> daemon.sock"| ZB
    ZB --> ZA
    ZA -->|"Allowlisted LLM domains only"| PROXY
    ZA -->|"Intercepted tool/console calls"| POLICY
    POLICY -->|"Tier 0: Native Rust"| MEM
    POLICY -->|"Tier 1: Offline sandbox"| ZC
    POLICY -->|"Tier 2 / QuotaExhausted"| RUVI
    POLICY -->|"Tier 2 / QuotaExhausted"| REMOTE
```

### Console Execution Policy (3 Tiers)
- **Tier 0 — Native Rust (Zero Shell):** `repo_map`, `read_symbol`, `read_slice`, AST/regex search, `git status/diff`, LSP diagnostics. Executed directly in Rust inside `collective` without spawning any shell.
- **Tier 1 — Offline Isolated Console (Zone C):** allowlisted build/test/format commands (`cargo check/test/clippy --offline`, `rustfmt`, `pytest`, etc.). Runs in top-level `bwrap --unshare-all` with **zero network (no TCP, no UDP, no DNS)**, **zero secrets** (sensitive `.env` keys replaced with honeypot canary tokens), fresh PID/IPC namespaces, `--die-with-parent`, read-write access strictly limited to that agent's worktree + isolated `TMPDIR`/`CARGO_TARGET_DIR`, read-only `.git` and pre-mounted read-only guards over missing config/hook paths, `rlimit` caps, and hard wall-clock timeout with full process-tree kill.
- **Tier 2 — Human-Approved Escalation:** any command outside the allowlist or needing network (such as `cargo fetch`) pauses and triggers `ui/confirm` (in Ruvi or the remote app) showing exact argv (never opaque `sh -c`), cwd, network flag, writable paths, and worst-case blast radius.

### Many-to-Many `Task ↔ Repository` Model & Adaptive UI
- **Decoupled Conversations & Repos:** A `Task` (topic chat + orchestrator + `TaskCapsule` + worker threads) attaches one or more explicitly user-approved repositories (creating one isolated worktree per `(task, repo)` pair). An agent can never discover or access an unattached repository.
- **Per-Repository Collective (`RepoCollective`):** Code Graph, Soft Leases, MVCC structural merge, test verification cache, and Blackboard are keyed by canonical repository identity inside `ruvi-harnessd`. Two separate topic chats (e.g., *Harness Plugin* attaching `[ruvi-harness, ruvi]` and *Store Plugin* attaching `[ruvi-store, ruvi]`) keep isolated chat histories and KV-caches while automatically coordinating edits and sharing test caches on `ruvi`.
- **Adaptive UI ([ADR 0010](./decisions/0010-reusable-ui-components.md)):**
  - *TUI default (Focus Mode):* one clean active task chat with compact inline worker status lines and `<CR>` drill-down into worker threads.
  - *Orchestrator Drawer / Sidebar:* on-demand switcher in TUI (or persistent sidebar/inbox in future `ruvi-gui` and remote companion apps), showing active tasks with attached repo badges, shared-repo indicators (`⇄`), attention badges (`Tier 2`, `QuotaExhausted`, `Review Ready`), and grouping by task or by repository.

---

## 4. Scientific Foundation: Bio-Temporal AST Memory & Selective Forgetting

Recent research (2024–2026) demonstrates that unbounded memory accumulation degrades reasoning accuracy (*Context Rot*, contradictions, token bloat), whereas naive truncation causes catastrophic loss of critical artifacts. `collective`'s three-layer **Bio-Temporal AST Memory Engine** directly incorporates findings from:

1. **Titans: Learning to Memorize at Test Time** — Behrouz, Zhong, Mirrokni (Google Research, NeurIPS, [arXiv:2501.00663](https://arxiv.org/abs/2501.00663)).
   - *Key finding:* effective long-horizon memory combines a **surprise metric** (memorizing unexpected/high-signal events rather than routine inputs) with an adaptive **forgetting gate / weight decay** to prevent saturation.
   - *Application:* L2 promotes only high-surprise events (unexpected test failures, subtle invariants, human corrections), never routine file reads.
2. **FadeMem: Biologically-Inspired Forgetting for Efficient Agent Memory** — Alibaba & Peking Univ. (ICASSP 2026, [arXiv:2601.18642](https://arxiv.org/abs/2601.18642)).
   - *Key finding:* Ebbinghaus-curve differential exponential decay modulated by semantic relevance, access frequency, and time reduces storage by **45%** while *improving* multi-hop reasoning accuracy over non-forgetting baselines.
   - *Application:* unused low-relevance L2 notes decay smoothly in ranking/retention while reinforced invariants gain stability.
3. **FSFM: A Biologically-Inspired Framework for Selective Forgetting of Agent Memory** ([arXiv:2604.20300](https://arxiv.org/abs/2604.20300)).
   - *Key finding:* formalizes a 4-way forgetting taxonomy (passive decay, active deletion, **safety-triggered forgetting**, adaptive reinforcement), showing selective pruning strengthens security and privacy.
   - *Application:* any memory tainted by a canary/secret alert or untrusted-repository prompt injection is instantaneously quarantined/purged; trusted user rules remain strictly separated from untrusted agent notes.
4. **Zep: A Temporal Knowledge Graph Architecture for Agent Memory (Graphiti)** ([arXiv:2501.13956](https://arxiv.org/abs/2501.13956)).
   - *Key finding:* **bi-temporal validity intervals** (`valid_from`, `valid_until`, `ingested_at`) resolve contradictions by invalidating superseded facts rather than mixing stale and current claims.
   - *Application:* every note and cached explanation is anchored to `(git_tree_hash, ast_symbol_hash)`. Modifying an AST symbol immediately marks anchored facts invalid (`valid_until = old_hash`), eliminating stale hallucinations.
5. **A-MEM: Agentic Memory for LLM Agents** (NeurIPS, [arXiv:2502.12110](https://arxiv.org/abs/2502.12110)).
   - *Key finding:* **Zettelkasten-inspired** structured atomic notes with tags and relational links outperform flat vector dumps.
   - *Application:* L2 notes attach directly to Code Graph nodes/symbols; context injection retrieves only notes within the immediate graph neighborhood of touched files (~40–100 tokens, including surgical rules extracted from `AGENTS.md` and `docs/decisions/`).
6. **Context Rot, MicroCompact & Compaction Studies** (Anthropic Context Engineering, Chroma Context Rot, Factory Compaction Evaluation, *ObsDrop* / *ReCAP* 2025–2026).
   - *Key finding:* free-form LLM compaction summaries lose exact **artifact tracking** (modified file paths, exact error codes), and mutating prompt prefixes destroys prompt-cache savings (~90% input discount).
   - *Application:* L0 maintains an immutable static prefix + surgical *MicroCompact* (replacing stale bulky tool outputs with 1-line cached pointers); L1 (`TaskCapsule`) tracks files, AST symbols, Git trees, and verification outcomes **deterministically at 0 LLM tokens**.

---

## 5. Comparative Lessons from Real-World Harnesses

`ruvi-harnessd` combines the multi-provider/worktree/remote control plane of **T3 Code**, the client-server/LSP/Plan-vs-Build discipline of **OpenCode**, the KV-cache/MicroCompact rigor of **Claude Code**, and the Rust/Landlock determinism of **OpenAI Codex CLI**, while explicitly closing documented real-world vulnerabilities:

| Reference Harness | Adopted Strengths | Documented Flaws / CVEs Explicitly Prevented |
| :--- | :--- | :--- |
| **Claude Code** | Strict prompt-cache prefix engineering; 3-tier compaction (*MicroCompact* before Full Compact); worktree checkpoints. | • **SOCKS5 null-byte hostname allowlist bypass (v2.0.24–2.1.89, Apr 2026):** prevented by a single-parse strict ASCII domain validator in our Egress Proxy (rejecting `\0`, control chars, IP literals, userinfo).<br>• **CVE-2026-25725 (missing `.claude/settings.json` creation inside `bwrap`):** prevented by pre-mounting empty read-only overlays over absent hook/config paths and forbidding repo-local permission escalation.<br>• **CVE-2025-59536 / CVE-2026-21852 (repo hooks/MCP RCE & auto-memory poisoning):** prevented by provenance quarantine and FSFM safety-triggered forgetting. |
| **OpenAI Codex CLI** | Pure Rust core (`arg0` multi-tool); OS-enforced offline sandbox (Landlock/Seatbelt); deterministic structured patching (`apply_patch`); `AGENTS.md`. | • **"Overpatch" (fixed in v0.149.0):** patch path/symlink validation widened write scope to `/`. Prevented by strict component-wise canonicalization, symlink-escape rejection, and relying on kernel `bwrap + Landlock` as the hard boundary.<br>• **"Heapjack" (V8 shared heap token leak):** prevented by pure Rust `#![forbid(unsafe_code)]` with process separation across Zones A/B/C (zero JS runtime). |
| **OpenCode** | Decoupled client-server daemon (TUI/Web/Desktop/IDE/SDK); native LSP integration; Plan vs. Build enforced by omitting write tools from schema; ACP + local Ollama support. | • Weak default out-of-the-box OS containment (`--auto` exposes host unless externally containerized) → mandatory top-level `bwrap + Landlock`.<br>• Provider-cache fragmentation and release bloat → thin out-of-tree drivers ([ADR 0012](./decisions/0012-external-harness-drivers.md)) and small-file limits. |
| **T3 Code** | Multi-provider control plane over user's existing CLIs/subscriptions; parallel Git worktrees; resilient persistent outbox queue; multi-surface & Tailscale remote access. | • No independent OS sandbox (`SECURITY.md`: runs with full host user privileges, leaving host exposed if an upstream CLI sandbox breaks) → `ruvi-harnessd` wraps **every** agent/driver in its own `bwrap + Landlock`.<br>• Default telemetry backlash → **zero telemetry**. <br>• No shared semantic cache or portable capsule across providers → `TaskCapsule` + shared local caches via MCP. |

---

## 6. Phased Roadmap (`Pre-v0` → `v3`)

| Milestone | Scope | Key Deliverables |
| :--- | :--- | :--- |
| **Pre-`v0`** *(in `ruvi`)* | Docs alignment, ADRs, layered `ui/flow` | Wire-format fixes + contract test for `docs/harness-review-guide.md`; ADRs `0015–0018`; backward-compatible `ui/flow` layers (`group`, `tags`, `filters`, focus-neighborhood dimming). |
| **`v0`** | Zero-trust daemon foundation & base backends | `ruvi-harnessd` (`0700` socket + `SO_PEERCRED`, global cross-project quotas); thin `ruvi-harness` plugin; `ruvi-harness-sandbox` (Zone A + Zone C top-level `bwrap + Landlock`, anti-null-byte Egress Proxy, Secret Scanner & Canary Kill-Switch, Console Tier 0/1/2, Plan/Build schema enforcement); worktrees + `.worktreeinclude` + crash locks; unified `AgentBackend` (native ACP + `ruvi-harness-driver` covering Antigravity, Claude `stream-json`, OpenCode); `TaskCapsule` v0 + `QuotaExhausted` pause/handoff. |
| **`v1`** | Token efficiency, 0-token cartography & MCP handoff | `collective` 0-token Code Graph + layered Architectural Diff in `ui/flow`; deterministic Pre-LLM Verification Loop (`tree-sitter`, formatter, LSP quickfix, background offline check); Red→Green Proof & repo rule-gate badges on `review/propose`; surgical coding tools (`repo_map`, `read_symbol`, `read_slice UNCHANGED`, anchored edits, `cargo`/test compactors); Bio-Temporal AST Memory L0/L1/L2 + surgical `AGENTS.md`/ADR rule injection; `:HarnessStats` token flight recorder; embedded MCP (`harness_resume_capsule` + shared caches for standalone tools like Claude Duet). |
| **`v2`** | Real-time collective multi-tasking & time-travel | Ephemeral Git tree snapshots (`refs/ruvi/ephemeral/<agent>/<seq>`); hybrid AST symbol coordination (MVCC auto-sync on disjoint symbols at turn boundaries + Soft Lease alerts + Fork & Reconcile); graph-filtered Blackboard + global `(tree_hash, cmd)` test cache; Time-Travel Fork & A/B Duel Mode; private `:HarnessTeach` mastery map (skips concepts the user already knows). |
| **`v3`** | Remote companion, cognitive routing & CI proofs | Opt-in authenticated remote transport (Tailscale/SSH/mTLS) + persistent Autopilot queue; multi-tier cognitive routing including local offline LLM Tier 0.5 (Ollama/`llama.cpp` on `127.0.0.1`) + optional direct-API native mode; rich external drivers (`ruvi-antigravity`, `ruvi-claude`, `ruvi-opencode`); automated CI red-team "virus tests" (null-byte proxy, Overpatch symlink, missing-config `bwrap`, DNS exfil, canary trigger, cross-project quota breach) and CI token-efficiency benchmarks. |
