# 0016. Portable `TaskCapsule`, quota handling and shared caches

Accepted, 2026-12-14

**Decision:**
- **`TaskCapsule`:** every task keeps a file, updated without a model, with its goal, limits, Git tree, changed symbols, progress, test results, known pitfalls and provider sessions. Any provider can continue from it.
- **Provider cache:** it can't move between providers. The harness keeps prompt prefixes unchanged and remembers each provider's session, so the same provider can reuse its cache.
- **`QuotaExhausted`** is a normal state. The work is saved, and `on_quota_exhausted` decides: `"ask"` (default), `"wait"` or `"fallback"`.
- **Shared caches:** code graph, explanations, test results and notes are served to every agent and outside tool over MCP. `harness_resume_capsule(task_id)` picks up a task.

**Why:** a new provider continues without exploring the code again, and no file, symbol or error gets lost in a summary.

**Rejected:**
- Replaying the chat to a new provider: costs many tokens, carries noise, and tool formats differ.
- A model-written summary every turn: costs tokens and loses exact details.
- Silent fallback to another paid provider: spends money without asking.
