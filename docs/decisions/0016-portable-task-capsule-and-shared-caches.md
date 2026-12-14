# 0016. Portable `TaskCapsule`, quota-exhaustion continuity, and shared local caches

- Status: accepted
- Decided by: Rue, 2026-12-14

## Context
Multi-agent coding sessions frequently hit provider rate limits or token quotas mid-task. Developers also switch between providers and promotional first-party tools (for example, continuing a task in a standalone client such as Claude Duet that grants promotional tokens only through its own interface). Most harnesses trap task state inside a provider-specific opaque chat transcript, forcing a new provider to re-explore the codebase from scratch and burn tens of thousands of tokens.

At the same time, server-side LLM prompt KV-caches are physically bound to one provider's model weights and prefix bytes and cannot be exported across vendors.

## Decision
- **Separate non-transferable provider KV-caches from 100% portable local state and semantic caches:**
  - *Provider KV-cache discipline:* `ruvi-harnessd` keeps static prompt prefixes strictly immutable (no dynamic timestamps, no mid-session tool shuffling) and persists per-provider session handles (`provider_sessions[provider_id]`) so resuming on the **same** provider after a rate-limit reset preserves prompt cache eligibility.
  - *Portable `TaskCapsule` (maintained deterministically at 0 LLM tokens):* every task maintains a structured on-disk capsule updated automatically on each turn containing: original goal and constraints, `base_tree` and current ephemeral Git tree hash, structured AST symbol diff summary (not raw multi-hundred-line diffs), progress checklist, verified build/test results and discovered pitfalls from the Blackboard, active symbol pointers, and the `provider_sessions` map.
- **First-class `QuotaExhausted` lifecycle state:**
  - Drivers and ACP adapters emit structured quota/rate-limit events (`retry_after`, budget reached, HTTP 429).
  - On exhaustion, `ruvi-harnessd` freezes the worktree snapshot and `TaskCapsule` without losing work and prompts the user (in Ruvi or the remote app) according to `on_quota_exhausted = "ask" | "wait" | "fallback"` (default `"ask"`, never silently spending tokens on another paid provider): wait for reset, switch to another configured driver/model, or hand off externally.
- **Shared local caches exposed over embedded MCP:**
  - All providers, drivers, and external standalone tools (such as Claude Duet) share the same local **Code Graph**, **AST Explanation Cache**, **Verification/Test Cache** `(tree_hash, cmd) -> compact_result`, and **Blackboard** through `ruvi-harnessd`'s embedded MCP server (`ruvi-harness mcp connect`).
  - An external tool calls `harness_resume_capsule(task_id)` to pick up mid-task in ~1,000–2,500 tokens, uses the same surgical read/map/test-cache tools, and writes its resulting Git tree delta back into the capsule so any subsequent provider (including returning to the original one) resumes cleanly.

## Rationale
Honest separation between vendor-side KV-cache and harness-side deterministic state avoids impossible promises while capturing the real 90%+ token savings on handoffs. Deterministic artifact tracking in `TaskCapsule` also avoids the well-documented artifact-loss failure mode of free-form LLM compaction summaries.

## Alternatives rejected
- **Replaying raw chat transcripts into a new provider:** burns massive input tokens immediately, carries over noise/context rot, and still breaks across incompatible tool-call schemas.
- **LLM-generated handoff summaries on every turn:** spends extra tokens continuously and loses exact file/symbol/error artifact tracking.
- **Silent automatic fallback to another paid provider:** violates least-surprise budgeting; explicit opt-in (`"ask"` default) keeps spending under user control.
