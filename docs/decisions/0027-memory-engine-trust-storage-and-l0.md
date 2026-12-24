# 0027. Memory engine: trust, storage, anchors and context

Accepted, 2026-12-17. Supersedes the memory engine part of 0017. Full design: [`memory-design.md`](https://github.com/Rue0612/ruvi-harness/blob/main/docs/memory-design.md) in `ruvi-harness`.

**Decision:**
- **Trust comes from the channel, never from the request.** The daemon marks each write as `user`, `derived`, `agent`, `repo` or `local_tool`. An agent's note reaches other tasks only after promotion and the user's confirmation. Memory never gives more authority than reading the repository.
- **Only the daemon triggers safety purges.** The secret scanner rejects a write. A canary alert quarantines and then deletes that session's notes. Detaching a repository or `forget` deletes too.
- **Storage:** plain files under `<data-dir>/repos/<repo_id>/memory/`, never in a repository, worktree or sandbox. One unchangeable Markdown file per note, and an append-only event log with ids and hashes only. One writer, a format version and one migrator per step. Indexes are rebuilt, never migrated. Sharing is an explicit export, and imported memory counts as `repo`.
- **A note is valid while its anchors match:** the file's hash now, the symbol's hash later. Invalidation is an event, not a date.
- **The daemon computes surprise, promotion and decay.** Thresholds are constants. Only on/off, the injection budget and the disk limit are options, in the user's config.
- **Agents read memory over MCP,** each on its own socket, plus one limited, fixed block at the start of a task.
- **Context:** the harness keeps what it injects unchanged and shortens its own tool output behind handles. It can't edit an external agent's history; that waits for a native agent mode (`v3`).
- **It ships only if benchmarks pass:** no invalid, foreign or purged note is served and trust never rises; 50% fewer weighted input tokens per solved task with no fewer solved; long-term notes add their own saving or stay off; answers in 50 ms at p99 with 100 agents.

**Why:** an earlier attempt let the client declare its own trust and thresholds, so an injected note was accepted. External agents own their context, and editing old tool results breaks the prompt cache. The research cited in 0017 is weaker than it said, and none of it measured coding agents.

**Rejected:**
- Keeping the item of 0017, or editing it in place: two versions that contradict each other, or a rewritten record.
- Trust or thresholds set by the client: the hole of the earlier attempt.
- Memory inside the repository: anyone who can push could poison it.
- SQLite as the source: C code, unreadable files, and deleted text left behind. It may become a disposable index.
