# 0013. External Plugin API v1 security boundaries, review, flow overlay, and per-project config

- Status: accepted
- Decided by: Rue, 2026-12-13

## Context
Decisions 0007 and 0008 introduced the generic core primitives needed by
`ruvi-mcp` and `ruvi-harness`, and 0008 explicitly left `tab/open`'s LSP trust
policy open for the implementation PR. Finalizing External Plugin API v1 also
requires closing security gaps found during the API audit (path confinement on
`editor/open`, Landlock enforcement of `listen-local`, `.git` hardening under
`git-write`, anti-spoofing on `ui/confirm`, and trust boundaries for
per-project plugin configuration) and specifying the frontend-agnostic review
and guided-walkthrough primitives (`review/*` and `ui/flow/*`, following
decision 0010).

## Decision
- **`tab/open {root}` and LSP trust (settles 0008):**
  Gated on `ui`. `root` is bounded to the plugin's `dataDir`, the project
  root, or a git worktree of the project. Language servers auto-start **only**
  if `root`, an ancestor directory, or (for a git worktree) its main git
  repository root is already in `trusted_roots.toml` ("don't ask again");
  otherwise Ruvi always prompts through the trust dialog before starting LSP.
- **`editor/open` capability and path boundary:**
  Gated on **both** `ui` and `project-read`, so purely visual or theme plugins
  cannot open project files. The target path must lie inside the project root,
  the plugin's `dataDir`, an active tab root, or match an already-open buffer.
  This prevents a plugin with `ui` and `editor-read` from bypassing Landlock
  by asking core to open arbitrary host files and then reading them with
  `editor/text`.
- **Interactive multi-file review (`review/propose`, `review/focus`,
  `review/resolved`):**
  Gated on a dedicated `review` capability (distinct from silent
  `editor-write`). `review/propose` starts an asynchronous multi-file review
  and returns a handle; `review/focus` navigates to a file/hunk, updates an
  optional note, or switches layout; core sends `review/resolved` when the
  user completes the review. Two view layouts — `side_by_side` and `inline` —
  share one frontend-agnostic review state (0010), so users or plugins can
  switch layouts without remounting or losing hunk decisions. Each accepted
  file applies as a single undoable transaction guarded by a stale-version
  check.
- **Composable `ui/flow` overlay (`ui/flow/{open,update,focus,close}`,
  notifications `ui/flow/{action,closed}`):**
  Gated on `ui`. One unified, frontend-agnostic primitive covers both linear
  tutorials (sequential edges) and branching code-explanation, review, or
  bug-hunting flowcharts. A flow can overlay ordinary buffers, reviews
  (including jumping across multiple reviews), or plugin views. It supports
  step-by-step mode, bird's-eye flowchart map mode (`m`), Google-Docs-style
  clickable and cursor-activated anchored code ranges ("code as button") that
  jump straight to the associated node and its branches, and inline text-input
  actions (`input: true`) so users can reply, ask for clarification, or
  request edits in real time without leaving the flow.
- **`ui/confirm`:**
  Gated on `ui` (with long request timeout). Reuses the frontend-agnostic
  `DialogSnapshot` component (0010) with `1..=9` choices (covering prompts
  such as `once` / `always` / `no`). To prevent spoofing core security prompts,
  Ruvi always prefixes the dialog title with `Plugin <name>: ` and sanitizes
  control characters.
- **`listen-local`:**
  Landlock strips `AccessFs::MakeSock` from default `dataDir` write rules and
  grants `MakeSock` on `dataDir` only when `listen-local` is allowed. On Unix,
  `dataDir` is created with mode `0700` (and tightened if pre-existing).
- **`git-write` and per-project plugin configuration:**
  `git-write` allows writes to `<root>/.git` for worktree creation and
  checkpoint commits while keeping `<root>/.git/hooks` and `<root>/.git/config`
  read-only under `bubblewrap` (mounting an empty read-only directory when
  `.git/hooks` does not yet exist so the plugin cannot create it). Global
  `config` tables and per-project overrides (`[[plugin.projects]]`, overriding
  `allow`, `env` and `config` by longest matching path prefix) live
  exclusively in the user's trusted `~/.config/ruvi/config.toml` and can never
  be escalated by a repository-local `ruvi.toml`.
- **CLI auth / BYOS mounts under `bubblewrap`:**
  v1 restricts credential forwarding to explicit `env = [...]` entries in
  `config.toml`. Mounting host CLI auth directories into `bubblewrap` is
  deferred to a dedicated decision when `ruvi-harness` is built.

## Rationale
- Enforcing dual capabilities (`ui` + `project-read`) and path boundaries on
  `editor/open`, stripping `MakeSock` unless `listen-local` is granted,
  protecting `.git/hooks` and `.git/config` under `git-write`, prefixing
  `ui/confirm` titles, and keeping `[[plugin.projects]]` strictly in
  `~/.config/ruvi/config.toml` preserve defense in depth without weakening
  the sandbox of 0006 and 0009.
- Inheriting `trusted_roots.toml` (including the main repository root for git
  worktrees) and prompting otherwise avoids running untrusted `build.rs` or
  proc-macros via LSP while keeping trusted repositories friction-free.
- One shared review state for `side_by_side`/`inline`, one `ui/flow` overlay
  primitive, and reusing `DialogSnapshot` keep UI behavior consistent across
  terminal and future GUI frontends (0010) while keeping core AI-free.

## Alternatives rejected
- **Core socket relay or loopback TCP for `listen-local`:** loopback TCP
  weakens local isolation compared to a `0700` Unix socket directory; a core
  relay adds protocol surface and confused-deputy risk in core. Code sharing
  between `ruvi-mcp` and `ruvi-harness` happens at compile time via a shared
  Rust crate instead (0012).
- **Auto-starting LSP on every `tab/open`, or blocking LSP on all plugin
  worktrees:** auto-starting executes agent-written build scripts outside the
  sandbox; unconditional blocking degrades trusted worktrees unnecessarily.
- **Gating `editor/open` on `ui` alone without path confinement:** allows a
  plugin with `ui` + `editor-read` to bypass Landlock by opening arbitrary
  files through core.
- **Separate primitives for linear walkthroughs vs branching flowcharts, or
  remounting separate UI states for side-by-side vs inline review:** duplicates
  state, key handling and frontend rendering work (against 0010).
- **Allowing repo-local `ruvi.toml` to override plugin `allow`, `env` or
  `config`:** lets an untrusted repository escalate plugin permissions or
  exfiltrate secrets.
- **Adding host CLI auth directory mounts in v1:** widens the `bubblewrap`
  sandbox prematurely before `ruvi-harness` defines concrete auth flows.

Settles the open `tab/open` LSP trust question in 0008-ai-harness-plugin.md
and finalizes the v1 primitives introduced in 0007 and 0008.
