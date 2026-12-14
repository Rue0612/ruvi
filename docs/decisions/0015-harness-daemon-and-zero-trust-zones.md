# 0015. User-level harness daemon (`ruvi-harnessd`), zero-trust three-zone sandbox, and N:N task-repo model

- Status: accepted (amends 0008)
- Decided by: Rue, 2026-12-14

## Context
Decision 0008 placed worktree ownership, agent orchestration, and agent sandboxing inside the `ruvi-harness` external plugin. Designing the full zero-trust threat model ("treat every AI agent, driver, repository script, and console command as a potentially malicious virus") exposed three limitations of keeping orchestration purely inside one per-editor sandboxed plugin process:

1. **Nested network/PID isolation:** Inside Ruvi's `bwrap --share-net` + Landlock plugin sandbox, child console commands (`cargo test`, `build.rs`, linters) restricted only with stacked Landlock still inherit the shared network namespace (leaving UDP/DNS exfiltration open, see decision 0009) and share a PID namespace across agents.
2. **Unbypassable global quotas across projects and sessions:** User limits such as `max_global_agents`, `max_global_commands`, disk budgets, and token/cost caps must hold across all Ruvi windows, projects, CLI invocations, and future remote companion clients.
3. **Multi-surface and multi-repo workflows:** A single topic chat may span multiple repositories (for example, developing a plugin alongside `ruvi`), two separate topic chats may concurrently touch a shared repository, and the user wants an opt-in remote companion app (mobile/desktop) to monitor tasks, approve escalated commands, and switch providers.

## Decision
- **Split the harness into a user-level supervisor daemon (`ruvi-harnessd`) and a thin Ruvi plugin (`ruvi-harness`):**
  - `ruvi-harnessd` runs as the user's single-instance supervisor daemon (socket-activated or started on demand, `0.0%` idle CPU), reading `~/.config/ruvi/config.toml` directly as trusted policy that no repository file can override (0013).
  - By default `ruvi-harnessd` binds **only** a local Unix socket (`0700`, `SO_PEERCRED` same-UID verified) with **zero TCP listeners** and **zero telemetry**. Opt-in remote companion access requires an authenticated transport (Tailscale/SSH tunnel or mutual TLS) and can never escalate permissions beyond `config.toml`.
  - The Ruvi plugin `ruvi-harness` becomes a thin, minimally privileged UI bridge (`ui`, `review`, `editor-read`, `project-read`, and local socket access to `daemon.sock`), requiring neither `exec`, `network`, nor `git-write` inside the Ruvi plugin sandbox.
- **Three-zone zero-trust ("virus model") execution:**
  - **Zone B (`ruvi-harnessd`, TCB):** enforces global cross-project quotas, owns worktrees and the collective engine, runs the egress allowlist proxy and secret/canary scanner, and brokers all console commands.
  - **Zone A (Agents & drivers — ACP and `ruvi-harness-driver`):** every agent/driver runs inside a **top-level** `bwrap --unshare-all` (**without** `--share-net`) + Landlock sandbox, receiving only a per-agent Unix socket (`proxy.sock`) bridged to an isolated loopback forwarder (`HTTP_PROXY`/`HTTPS_PROXY`). The egress proxy enforces a strict single-parse ASCII domain allowlist (rejecting null bytes, control chars, IP literals, and loopback/RFC1918 targets), scans outbound payloads for secrets/canary tokens with an instant kill-switch, and injects native API keys on the proxy side.
  - **Zone C (Per-command console sandbox):** console execution is tiered:
    - *Tier 0 (Native Rust, zero shell):* surgical reads, AST search, `git status/diff`, repo maps, LSP diagnostics.
    - *Tier 1 (Offline isolated console):* allowlisted build/test/lint commands run in top-level `bwrap --unshare-all` (**zero network — no TCP, no UDP, no DNS**, zero secrets, honeypot canary `.env`, fresh PID/IPC namespaces, `--die-with-parent`, RW only on that agent's worktree + isolated `TMPDIR`/`CARGO_TARGET_DIR`, read-only `.git` and pre-mounted read-only guards over missing config/hook paths, `rlimit`/timeout + full tree kill).
    - *Tier 2 (Escalated):* any command outside the allowlist or requesting network pauses until explicit human approval via `ui/confirm` (in Ruvi or the remote app) showing exact argv, cwd, network flag, writable paths, and worst-case blast radius.
  - Plan vs. Build modes enforce read-only behavior by omitting write tools from the active tool schema (not via prompt instructions alone).
- **Many-to-many `Task ↔ Repository` model and adaptive UI:**
  - Conversations/orchestrators (`Task`) are decoupled from repositories: one task may attach one or more explicitly user-approved repositories, and multiple independent tasks touching the same repository share that repository's `RepoCollective` without mixing their chats or KV-caches.
  - UI exposes one frontend-agnostic tree model (0010) rendered as a single focused chat with inline worker drill-down by default in TUI, and an on-demand orchestrator drawer in TUI or persistent sidebar/inbox in future GUI and remote apps.

## Rationale
Moving sandbox launching to `ruvi-harnessd` closes the UDP/DNS and PID-namespace holes cleanly with top-level `bwrap --unshare-all` without requiring nested `bwrap` hacks inside Ruvi core, enforces global quotas across all projects and clients, defends in depth even when wrapping third-party CLIs that claim to ship their own sandboxes, and unlocks multi-repo tasks and remote companion apps over one protocol.

## Alternatives rejected
- **Nested `bwrap` inside Ruvi's plugin sandbox:** requires widening Ruvi's trampoline `/proc` rules and complicates Linux userns nesting across distros while still leaving cross-session CLI/remote orchestration unsolved.
- **Stacked Landlock alone for child commands:** cannot block UDP/DNS exfiltration or isolate PID namespaces once the parent has `network` (0009).
- **Relying on third-party agent sandboxes alone (host-privilege orchestrator):** exposes the entire host OS whenever an upstream CLI sandbox has an escape bug (such as path-traversal or proxy parser bypasses).
- **Rigid 1:N `Project → Task` hierarchy:** prevents cross-repo tasks (e.g., plugin + `ruvi` core together) and prevents separate topic chats from coordinating edits on a shared repository.
