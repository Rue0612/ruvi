# Code review guide for AI plugins

How a plugin builds a review with `review/*` and `ui/flow/*`. Fields and limits: [`:help plugin-api`](../crates/ruvi/docs/plugin-api.md).

## Rules

- **Never paste code.** Point to it with `target`. Ruvi draws the live code, and the model writes fewer tokens.
- **Order by layer, not by file name:** types, core logic and security, API, UI, then tests and docs. Link them with `edges`, labeled `"enforces"`, `"consumes"` or `"verifies"`.
- **One node per concern,** usually one hunk. Not one per line or per file.
- **One or two sentences per node:** why it changed and what to check. Don't describe the syntax.
- **`kind`:** `explain` for intent, `risk` for real hazards only, `question` for a choice the user must make, `tip` for what is safe to skim.
- **Large changes** open with `mode: "map"`.
- **Layout:** `side_by_side` for structural changes, `inline` for small ones or narrow windows. Switching never loses decisions.

## Questions and edits

Give nodes actions with `input: true`: `reply` to ask, `edit` to request a change. On `ui/flow/action`:

1. Send the model only the node, the code of its target, the user's text and the earlier questions of that branch. Never the whole repository or chat.
2. For a question, add the answer as a child node with `ui/flow/update`, and make it active.
3. For an edit, call `review/propose` again and link a node to the new review in the same flow.
4. When the user's files change under an open review, call `review/update` with the edits against the files as they are now. Never close it and open another: the user would answer everything again.
5. On `review/resolved` and `ui/flow/closed`, clean up the plugin's state.

## Example

Every message goes with `Content-Length` framing. A test checks these examples against the protocol.

### 1. Propose a multi-file review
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
Ruvi answers:
```json
{ "jsonrpc": "2.0", "id": 1, "result": { "review": 1 } }
```

### 2. Open a layered cohort walkthrough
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
          "kind": "review",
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
          "kind": "review",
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
Ruvi answers:
```json
{ "jsonrpc": "2.0", "id": 2, "result": { "flow": 1 } }
```

### 3. Focus a hunk and switch layout live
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

### 4. User asks a question inline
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

### 5. Plugin appends clarification without closing the flow
```json
{
  "jsonrpc": "2.0",
  "id": 4,
  "method": "ui/flow/update",
  "params": {
    "flow": 1,
    "active": "bwrap-guards-q1",
    "upsertNodes": [
      {
        "id": "bwrap-guards-q1",
        "title": "Answer: Missing .git/hooks",
        "body": "When .git/hooks is absent, bwrap mounts an empty read-only directory at that path so the plugin cannot create hooks.",
        "kind": "explain",
        "target": {
          "kind": "review",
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
    "upsertEdges": [
      { "from": "bwrap-guards", "to": "bwrap-guards-q1", "label": "clarifies" }
    ]
  }
}
```

### 6. User requests a follow-up test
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

### 7. Plugin proposes follow-up patch and links it in the same flow
After `review/propose` answered `{ "review": 2 }`:
```json
{
  "jsonrpc": "2.0",
  "id": 6,
  "method": "ui/flow/update",
  "params": {
    "flow": 1,
    "active": "missing-hooks-test",
    "upsertNodes": [
      {
        "id": "missing-hooks-test",
        "title": "5. Tests: Missing .git/hooks ro-mount",
        "body": "Verifies bwrap receives an empty ro bind when .git/hooks is absent.",
        "kind": "explain",
        "target": {
          "kind": "review",
          "review": 2,
          "file": "crates/ruvi-core/src/sandbox_tests.rs",
          "hunk": 0,
          "layout": "side_by_side"
        },
        "actions": []
      }
    ],
    "upsertEdges": [
      { "from": "bwrap-guards-q1", "to": "missing-hooks-test", "label": "verified by" }
    ]
  }
}
```

### 8. Review resolved and flow closed
```json
{
  "jsonrpc": "2.0",
  "method": "review/resolved",
  "params": {
    "review": 1,
    "decision": "accepted",
    "applied": [
      { "path": "crates/ruvi-core/src/sandbox/policy.rs", "acceptedHunks": 1, "rejectedHunks": 0 },
      { "path": "crates/ruvi-core/src/sandbox/bwrap.rs", "acceptedHunks": 1, "rejectedHunks": 0 }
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
