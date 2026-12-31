# 0035. Language servers and worktrees

Accepted, 2026-12-23. Replaces the language server rule of [0013](./0013-plugin-api-v1-finalization.md). Changed for library files by [0136](./0136-a-server-answers-in-the-libraries-it-names.md).

**Decision:**
- No language server starts for a file in a plugin's folder (`plugin-data`), whatever way it was opened and whatever is trusted. Agents' worktrees are there. Ruvi says so once per folder.
- Trusting a repository doesn't cover its other worktrees. Each one is asked about, like a clone.
- A server's root never leaves the Git repository of the file, and a running server isn't shared with another repository inside its root.

**Why:** a language server runs code of the project as you, outside the sandbox. It should only see code that you wrote, reviewed or chose to trust. Agents of other tools use worktrees too, so only you can say which ones are yours.

The cost is one question per worktree of yours, and no errors or completion in an agent's worktree. The agent still runs `cargo check` in its sandbox.

**Rejected:**
- Ask in an agent's worktree too: a yes out of habit would run its code.
- Keep the main repository's trust outside `plugin-data`: covers the worktrees of agents that Ruvi doesn't know.
- Run the servers in the sandbox now: the best answer, but large. This rule can be relaxed when it exists.
