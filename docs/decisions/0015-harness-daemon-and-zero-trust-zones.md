# 0015. Harness daemon, three sandbox zones, and tasks across repositories

Accepted, 2026-12-14. Amends 0008. Amended by 0071: the daemon is one for each project, in a sandbox, and Ruvi makes the sandboxes of zones A and C for it.

**Decision:**
- **Daemon and plugin:** `ruvi-harnessd` is one supervisor per user, started on demand. The `ruvi-harness` plugin is only its UI and needs no `exec`, `network` or `git-write`.
- **Access:** the daemon listens on a local Unix socket (`0700`, same user checked), with no TCP and no telemetry. Remote access is opt-in, authenticated (Tailscale, SSH or mutual TLS) and never goes beyond `config.toml`, which no repository file can override.
- **Zone B, daemon (trusted):** global limits, worktrees, network proxy, secret scanner, and every command that runs.
- **Zone A, agents and drivers:** a top-level `bwrap --unshare-all` with Landlock and no network, only a socket to the proxy. The proxy allows listed domains, refuses IP addresses, local targets, null bytes and control characters, stops on leaked secrets or canary tokens in the requests it can read, and adds the API keys itself.
- **Zone C, commands:**
  - Tier 0: reads, search, Git status and diagnostics, in Rust with no shell.
  - Tier 1: allowed build, test and lint commands, with no network and no secrets. They write only the agent's worktree and their own temp and target directories. `.git` is read-only, missing config and hook paths are blocked, processes are isolated and killed together, and there are limits, a timeout and a canary `.env`.
  - Tier 2: anything else waits for approval, showing the exact command, directory, network use, writable paths and worst case.
- **Plan mode** removes the write tools; it doesn't only ask the model not to write.
- **Tasks and repositories are many to many.** A task can use several approved repositories. Tasks in one repository share its knowledge, never their chats.
- **UI:** one tree of tasks and agents, drawn as a focused chat in the terminal.

**Why:** treat every agent, driver, script and command as hostile. A sandbox inside the plugin's sandbox leaves UDP, DNS and other agents' processes open, and limits must hold across windows, projects and remote clients.

**Rejected:**
- `bwrap` nested in the plugin sandbox: needs wider rules, breaks on some distributions, and doesn't cover other sessions.
- Landlock alone for commands: can't block UDP and DNS, or separate processes.
- Trusting each agent's own sandbox: one bug there exposes the whole system.
- One repository per task: blocks work that spans two repositories.
