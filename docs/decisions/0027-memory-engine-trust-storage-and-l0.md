# 0027. Memory engine: trust, storage, anchors and L0 under external agents

- Status: accepted
- Decided by: Rue, 2026-12-17
- Supersedes: the "Three-layer Bio-Temporal AST Memory Engine" item of 0017.
  The rest of 0017 (the `collective` crate, zero-token cartography, versioning
  on top of Git) stays in force.

## Context
0017 said what the memory is (L0 volatile window, L1 `TaskCapsule` and
Blackboard, L2 AST-anchored notes) and why, but not how. An archived attempt
at harness Wave 1.3 showed the cost: the client declared its own trust level
(an injected "ignore previous instructions" note marked as trusted was
accepted), the client chose the promotion and forgetting thresholds,
"surprise" was a fixed table per event type, the "AST" was strings sent by
the caller, validity intervals came out with start equal to end, compaction
pointers could not be resolved, and nothing used the result.

New facts since 0017:

1. **Agents are external and own their context window.** The harness runs
   Claude Code through a driver and ACP agents as they are (decisions 0012,
   0015; harness decisions 0003–0006). It sends prompts and serves tools but
   never sees or edits an agent's message history; with Claude
   subscriptions it may not even see the API traffic. 0017's L0 "MicroCompact
   replacing old tool outputs" cannot be applied to them.
2. **MicroCompact breaks the prompt cache.** Anthropic's prompt-caching
   documentation states that changing any block at or before a cache
   breakpoint changes the prefix hash; clearing an old tool result is such a
   change. "Immutable prefix" and "MicroCompact" pull in opposite directions.
3. **The cited evidence is weaker than 0017 states.** Checked against the
   full texts on 2026-12-16: Titans is a neural architecture (an analogy, not
   evidence for note stores); FadeMem and FSFM were tuned on chat and
   business data, and FadeMem's ICASSP venue is unconfirmed; "ObsDrop" is a
   Research Square preprint, not an arXiv paper; "ReCAP" names two papers,
   neither backing the cited claims. No source measured coding agents.
4. **0017 has no trust model**, which is the root of the archived attempt's
   main flaw.

The full design, with the source check and the research on how other tools
store memory, is in
[`ruvi-harness/docs/memory-design.md`](https://github.com/Rue0612/ruvi-harness/blob/main/docs/memory-design.md).

## Decision
- **Trust is observed, never declared.** `ruvi-harnessd` assigns provenance
  from the channel a write arrives on: `user` (an action in Ruvi), `derived`
  (something the daemon ran or computed), `agent` (the agent's own MCP
  socket), `repo` (content read from the repository, including memory
  committed to it), `local_tool`. No request carries a trust, provenance or
  threshold field. Agent notes reach other tasks only after promotion and the
  user's confirmation. Memory never grants more authority than reading the
  repository would.
- **Safety-triggered forgetting is triggered by the daemon only:** the secret
  scanner rejects a write; a canary alert quarantines then physically purges
  an agent session's notes; detaching a repository or the user's `forget`
  command purges.
- **Storage:** source of truth on plain files under
  `<data-dir>/repos/<repo_id>/memory/`, never in a repository, worktree or
  sandbox mount: one immutable Markdown file per note (TOML frontmatter),
  plus an append-only JSONL event log carrying ids and hashes only. Note
  state is derived from events. One writer. A versioned `format.toml` with one
  migrator per step (as in 0026); derived indexes are rebuilt, never
  migrated. SQLite may be added later as a disposable index, never as the
  truth, while there is one writer. Sharing is an explicit export; memory
  read from a repository has `repo` provenance.
- **Validity is per git tree.** Notes are anchored to `file { path, blob }`
  now and `symbol { path, qualname, kind, hash }` once harness Wave 1.1
  provides symbol hashes. A note is valid in a tree if its anchor hashes
  match; invalidation is recorded as an event, not as a time interval.
- **Surprise, promotion and decay are computed by the daemon:** surprise is
  the information content of an observed outcome given its recent history;
  promotion needs a surprise threshold, resolving anchors and, for agent
  notes, user confirmation; decay follows FadeMem's curve over active days.
  Thresholds are named constants; only memory on/off, injection budget and
  disk cap are configuration, in the trusted user config.
- **Agents read memory over MCP** on a per-agent socket, mostly by pulling,
  with one bounded, deterministic block at task start.
- **L0 under external agents** means keeping what the harness injects
  byte-stable and compacting the harness's own tool output at the source,
  behind handles the agent can resolve. Real MicroCompact waits for the
  native agent mode (`v3`) and must account for the cache it invalidates.
- **Memory ships only behind the benchmark gates**, in Rue's order of
  priority: security invariants are absolute (no invalid or cross-task agent
  note served, no trace of purged content, no trust escalation); the full
  harness must cut cost-weighted input tokens per solved task by 50% with no
  drop in solve rate, and L2 must add its own saving or stay off; tool calls
  must answer within 50 ms at p99 with 100 agents on one daemon.

## Rationale
Trust taken from the channel cannot be forged by the content of a request,
which closes the archived attempt's main hole. Files as the source of truth
keep notes readable, backups and forks plain copies, and purges a file
deletion; the volume that pushed other tools to SQLite (full transcripts) is
not stored here. Git-tree validity uses hashes the harness already computes
instead of an LLM deciding what is stale. Splitting L0 is the only form of it
that works with agents the harness does not run. The gates turn 0017's
expected savings into something measured.

## Alternatives rejected
- **Keep 0017's memory item and add the design next to it:** the two would
  contradict each other on L0, and an agent reading 0017 would implement the
  version that cannot work.
- **Edit 0017 in place:** would change what Rue is recorded as deciding on
  2026-12-14.
- **Client-declared trust or thresholds:** the archived attempt's failure.
- **Memory inside the repository** (as Serena or a Cline memory bank do):
  anyone who can push writes the agent's memory; memory poisoning is a
  demonstrated attack (AgentPoison, MINJA).
- **SQLite as the source of truth:** C code, opaque files, and deleted
  content left in free pages and full-text indexes unless vacuumed, for a
  volume this memory does not have.
