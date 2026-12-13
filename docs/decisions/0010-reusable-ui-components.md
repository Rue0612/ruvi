# 0010. Reusable, frontend-agnostic UI components

- Status: accepted
- Decided by: Rue, 2026-12-13

## Context
Ruvi draws to a terminal today, but it will likely get desktop and mobile
frontends later (the `Frontend` trait in `crates/ruvi-tui/src/ui/frontend.rs`
already anticipates a `ruvi-gui`). UI code that mixes a component's behaviour
with terminal drawing would have to be rewritten for each new frontend, and
one-off dialogs and lists drift apart in keys and behaviour.

## Decision
Build UI elements as reusable components. A component's state, navigation and
key/mouse handling live in frontend-agnostic code; only the drawing step, which
turns that state into terminal cells (or, later, pixels), is frontend-specific.
Before adding a new list, dialog, popup or prompt, reuse or extend an existing
component, as the file tree and the picker already share one engine.

## Rationale
One implementation per kind of element means one set of keys and mouse
behaviour for the user, one place to fix bugs, and a new frontend only has to
write the drawing step.

## Alternatives rejected
- **Per-feature UI written directly against the terminal:** fastest for one
  feature, but every new frontend would need a rewrite of each feature's UI,
  and similar dialogs would keep diverging.
