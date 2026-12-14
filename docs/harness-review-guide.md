# Interactive Code Review Guide for AI Harness Plugins

This guide specifies how `ruvi-harness` (and any other AI plugin) should combine
Ruvi's `review/*` and `ui/flow/*` primitives to build token-efficient,
high-signal interactive code reviews. For exact wire schemas and capability
rules, see `crates/ruvi/docs/plugin-api.md` and `docs/decisions/0013-plugin-api-v1-finalization.md`.

## 1. Pointer-Only RPC: Never Paste Code Into Commentary

Ruvi already renders buffers and review diffs natively (with syntax
highlighting, side-by-side or inline diff views, and per-hunk accept/reject).
An AI plugin must **never** paste code snippets, diffs, or file contents into
`ui/flow` node bodies or chat replies.

Instead, send **pointers** (`target` pointing to a review hunk or buffer line
range) plus short semantic commentary:

- **Lower token cost:** model output contains intent and risk analysis, not
  duplicated source code.
- **Zero drift:** the reviewer reads live editor buffers and diffs rather than
  stale markdown fences.
- **Direct action:** clicking or moving the cursor onto an anchored range jumps
  straight to the relevant node and lets the user accept, reject, or ask about
  that exact hunk.

## 2. Structure Walkthroughs in Layered Cohorts

Never walk a multi-file change in alphabetical file order. Reading `a.rs`
before `types.rs` forces the reviewer to decode callers before seeing the data
model and tests before seeing the contract.

Group review nodes into **layered cohorts**, ordered from foundation to edge:

1. **Data / Types & Schema:** structs, enums, wire payloads, state shapes, and
   invariants.
2. **Core Logic & Security Boundaries:** domain rules, state transitions,
   sandbox checks, and error handling.
3. **API / Contracts:** RPC handlers, trait boundaries, public methods, and
   config keys.
4. **UI / Presentation:** frontend-agnostic state, renderers, keymaps, and
   theme keys.
5. **Tests & Docs:** unit/integration tests, regression coverage, and `:help`
   or reference docs.

Within a cohort, link prerequisites to dependents with directed `edges`. Across
cohorts, add labeled edges (`"enforces"`, `"consumes"`, `"verifies"`) so the
reviewer can trace *why* a downstream change exists.

## 3. Prompting Rules for the AI

Instruct the model generating the walkthrough to follow strict signal-to-noise
rules:

- **1–2 sentences per node body:** explain *why* the change exists and *what to
  verify*. Never narrate syntax the diff already makes obvious (e.g., avoid
  "adds parameter `x` to function `foo`").
- **No fenced code blocks in `body`:** reference exact lines through `target`
  instead.
- **Choose `kind` deliberately:**
  - `"explain"` — architectural intent, invariants, or control/data flow.
  - `"risk"` — real security, concurrency, data-loss, compatibility, or
    edge-case hazards. Use sparingly so every `risk` badge commands attention.
  - `"question"` — open trade-offs or assumptions that require a human choice.
  - `"tip"` — low-risk reading hints (e.g., mechanical refactor safe to skim).
- **Right granularity:** one node per logical concern (typically one hunk or a
  tightly related range), not one node per line and not one catch-all node per
  file.

## 4. Wiring Map Mode, Code Anchors, and Diff Layouts

### Bird's-Eye Flowchart (`edges` + `mode: "map"`)
- Provide directed `edges` (`{ "from", "to", "label"? }`) connecting cohorts
  and branching paths (for example, happy path vs. error path, or root cause
  vs. affected callers).
- The user toggles between focused step-by-step navigation (`mode: "step"`) and
  the bird's-eye flowchart overview (`mode: "map"`) by pressing `m`.
- For large changes (many files or multiple branches), open with
  `mode: "map"` so the reviewer sees cohorts, risk badges, and branches before
  diving into a step.

### Code-as-Button Anchors (`target`)
- Attach a `target` to every code-bound node:
  - Review hunk: `{ "type": "review", "review": 1, "file": "...", "hunk": 0 }`
  - Buffer range: `{ "type": "buffer", "path": "...", "line": 40, "end_line": 58 }`
  - Plugin view: `{ "type": "view", "view": 3, "line": 12 }`
  - Non-anchored summary/branch node: `{ "type": "none" }`
- Ruvi highlights anchored ranges inline (Google-Docs comment style). Moving
  the cursor onto or clicking an anchored range activates that node and exposes
  its outgoing branches and actions directly from the code.

### Switching Review Layouts (`side_by_side` vs `inline`)
- `review/propose`, `review/focus`, and review `target`s accept
  `layout: "side_by_side" | "inline"`.
- Both layouts share one frontend-agnostic review state in core, so switching
  layouts via `review/focus` (or by user toggle) never remounts the review or
  discards hunk accept/reject decisions.
- Recommended defaults: start with `"side_by_side"` for multi-line structural
  changes; switch to `"inline"` on `review/focus` for small single-line guards
  or narrow panes.

## 5. Real-Time Q&A and Small Edit Requests (`ui/flow/action`)

Attach inline text-input actions (`"input": true`) to nodes so the reviewer can
interrogate or amend changes without leaving the walkthrough:

- `"reply"` (`key: "r"`, `input: true`) — ask a clarifying question about the
  active node.
- `"edit"` (`key: "e"`, `input: true`) — request a targeted follow-up patch.

When the user submits input, Ruvi sends a `ui/flow/action` notification with
`{ "flow", "node", "action", "text" }`.

### Minimal-Context Model Round-Trip
Do **not** replay the full repo or full chat transcript. Send the model only:
1. The active `node` (`id`, `title`, `body`, `kind`).
2. The resolved `target` (only the anchored hunk or buffer line range).
3. The user's `text` (plus any direct parent clarification nodes on this
   branch).

### Updating the Live Flow Without Closing It
- **Clarification (`reply`):** call `ui/flow/update` with `upsert_nodes` (the
  concise answer node), `upsert_edges` linking `active_node -> answer_node`,
  and `active` set to the new node.
- **Small edit request (`edit`):** generate the focused edits, call
  `review/propose` to create a follow-up review (receiving e.g. `review: 2`),
  and call `ui/flow/update` with `upsert_nodes` + `upsert_edges` targeting
  `review: 2`. The user inspects and accepts or rejects the revision inside the
  same open flow.
- **Lifecycle cleanup:** listen for `review/resolved` (to annotate resolved
  nodes or trigger follow-up steps) and `ui/flow/closed` (to drop plugin-side
  flow state).

## 6. Concrete JSON-RPC Sequence

All messages below are sent with standard `Content-Length: <bytes>\r\n\r\n`
framing (omitted here for readability).

### Step 1: Propose a multi-file review (`Plugin -> Ruvi`)
```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "review/propose",
  "params": {
    "title": "Harden git-write sandbox",
    "description": "Allow .git writes while keeping hooks and config read-only",
    "layout": "side_by_side",
    "changes": [
      {
        "path": "crates/ruvi-core/src/sandbox/policy.rs",
        "edits": [
          {
            "start": { "line": 42, "col": 0 },
            "end": { "line": 42, "col": 0 },
            "text": "    pub git_write: bool,\n"
          }
        ]
      },
      {
        "path": "crates/ruvi-core/src/sandbox/bwrap.rs",
        "edits": [
          {
            "start": { "line": 88, "col": 0 },
            "end": { "line": 94, "col": 0 },
            "text": "    mount_ro_git_guards(&mut args, project_root);\n"
          }
        ]
      }
    ]
  }
}
```
Response (`Ruvi -> Plugin`):
```json
{ "jsonrpc": "2.0", "id": 1, "result": { "review": 1 } }
```

### Step 2: Open a layered cohort walkthrough (`Plugin -> Ruvi`)
```json
{
  "jsonrpc": "2.0",
  "id": 2,
  "method": "ui/flow/open",
  "params": {
    "title": "Review: Harden git-write sandbox",
    "mode": "map",
    "active": "policy-field",
    "nodes": [
      {
        "id": "policy-field",
        "title": "1. Data: SandboxPolicy.git_write",
        "body": "Separates .git write access from general project_write so worktree plugins cannot edit source files.",
        "kind": "explain",
        "target": {
          "type": "review",
          "review": 1,
          "file": "crates/ruvi-core/src/sandbox/policy.rs",
          "hunk": 0,
          "layout": "side_by_side"
        },
        "actions": [
          { "id": "reply", "label": "Ask", "key": "r", "input": true, "placeholder": "Question about this node..." }
        ]
      },
      {
        "id": "bwrap-guards",
        "title": "2. Core: Keep .git/hooks and .git/config read-only",
        "body": "Verify both paths stay ro-mounted under git-write so a compromised plugin cannot plant hooks or fsmonitor.",
        "kind": "risk",
        "target": {
          "type": "review",
          "review": 1,
          "file": "crates/ruvi-core/src/sandbox/bwrap.rs",
          "hunk": 0,
          "layout": "inline"
        },
        "actions": [
          { "id": "reply", "label": "Ask", "key": "r", "input": true, "placeholder": "Question about this risk..." },
          { "id": "edit", "label": "Request edit", "key": "e", "input": true, "placeholder": "Describe small change..." }
        ]
      }
    ],
    "edges": [
      { "from": "policy-field", "to": "bwrap-guards", "label": "enforced by" }
    ]
  }
}
```
Response (`Ruvi -> Plugin`):
```json
{ "jsonrpc": "2.0", "id": 2, "result": { "flow": 1 } }
```

### Step 3: Focus a hunk and switch layout live (`Plugin -> Ruvi`)
```json
{
  "jsonrpc": "2.0",
  "id": 3,
  "method": "review/focus",
  "params": {
    "review": 1,
    "file": "crates/ruvi-core/src/sandbox/bwrap.rs",
    "hunk": 0,
    "layout": "inline",
    "note": "Check missing .git/hooks handling"
  }
}
```

### Step 4: User asks a question inline (`Ruvi -> Plugin` notification)
```json
{
  "jsonrpc": "2.0",
  "method": "ui/flow/action",
  "params": {
    "flow": 1,
    "node": "bwrap-guards",
    "action": "reply",
    "text": "What happens if .git/hooks does not exist yet?"
  }
}
```

### Step 5: Plugin appends clarification without closing the flow (`Plugin -> Ruvi`)
The plugin calls the model with only `{ node: bwrap-guards, target hunk, text }`
and updates the live graph:
```json
{
  "jsonrpc": "2.0",
  "id": 4,
  "method": "ui/flow/update",
  "params": {
    "flow": 1,
    "active": "bwrap-guards-q1",
    "upsert_nodes": [
      {
        "id": "bwrap-guards-q1",
        "title": "Answer: Missing .git/hooks",
        "body": "When .git/hooks is absent, bwrap mounts an empty read-only directory at that path so the plugin cannot create hooks.",
        "kind": "explain",
        "target": {
          "type": "review",
          "review": 1,
          "file": "crates/ruvi-core/src/sandbox/bwrap.rs",
          "hunk": 0,
          "layout": "inline"
        },
        "actions": [
          { "id": "edit", "label": "Request edit", "key": "e", "input": true, "placeholder": "Describe small change..." }
        ]
      }
    ],
    "upsert_edges": [
      { "from": "bwrap-guards", "to": "bwrap-guards-q1", "label": "clarifies" }
    ]
  }
}
```

### Step 6: User requests a follow-up test (`Ruvi -> Plugin` notification)
```json
{
  "jsonrpc": "2.0",
  "method": "ui/flow/action",
  "params": {
    "flow": 1,
    "node": "bwrap-guards-q1",
    "action": "edit",
    "text": "Add a unit test covering missing .git/hooks"
  }
}
```

### Step 7: Plugin proposes follow-up patch and links it in the same flow (`Plugin -> Ruvi`)
First call `review/propose` for the new test hunk (receiving `{ "review": 2 }`),
then link it into the active flow:
```json
{
  "jsonrpc": "2.0",
  "id": 6,
  "method": "ui/flow/update",
  "params": {
    "flow": 1,
    "active": "missing-hooks-test",
    "upsert_nodes": [
      {
        "id": "missing-hooks-test",
        "title": "5. Tests: Missing .git/hooks ro-mount",
        "body": "Verifies bwrap receives an empty ro bind when .git/hooks is absent.",
        "kind": "explain",
        "target": {
          "type": "review",
          "review": 2,
          "file": "crates/ruvi-core/src/sandbox_tests.rs",
          "hunk": 0,
          "layout": "side_by_side"
        },
        "actions": []
      }
    ],
    "upsert_edges": [
      { "from": "bwrap-guards-q1", "to": "missing-hooks-test", "label": "verified by" }
    ]
  }
}
```

### Step 8: Review resolved and flow closed (`Ruvi -> Plugin` notifications)
```json
{
  "jsonrpc": "2.0",
  "method": "review/resolved",
  "params": {
    "review": 1,
    "decision": "accepted",
    "applied": [
      { "path": "crates/ruvi-core/src/sandbox/policy.rs", "accepted_hunks": 1, "rejected_hunks": 0 },
      { "path": "crates/ruvi-core/src/sandbox/bwrap.rs", "accepted_hunks": 1, "rejected_hunks": 0 }
    ]
  }
}
```
```json
{
  "jsonrpc": "2.0",
  "method": "ui/flow/closed",
  "params": { "flow": 1 }
}
```
