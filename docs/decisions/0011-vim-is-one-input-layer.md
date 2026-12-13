# 0011. The Vim grammar is one input layer

- Status: accepted
- Decided by: Rue, 2026-12-13

## Context
Much later, Ruvi may offer a "standard" mode, like VS Code: edit with the
mouse and common keys, with no Vim modes or bindings. Nothing is planned for
it yet, but it is cheap to keep possible now and expensive to retrofit if Vim
assumptions spread through the editor.

Today `ruvi-core` does not depend on `ruvi-modal`, which is right. The `ruvi`
binary crate uses `ruvi_modal` in many files, partly for real Vim behaviour
and partly only for the shared `Action`, `KeyPress` and `KeyCode` types.

## Decision
The Vim grammar (`ruvi-modal`) is one input layer that turns keys into editor
actions. Editor actions and the code that applies them must not assume Vim
modes, so that a second, non-modal input layer can later produce the same
actions. Mouse selection and editing go through those same actions, not
through Vim-specific paths. New code outside `ruvi-modal` adds no new
assumptions about Vim modes.

## Rationale
One set of actions keeps the two modes behaving the same (undo, LSP edits,
plugins, mouse) and means the standard mode is a new input layer, not a second
editor.

## Seams to revisit when the mode is built
- `Action` lives in `ruvi-modal/src/actions.rs`; its mode-neutral part could
  move to a crate or module both input layers share.
- Some actions encode Vim modes (`EnterInsert`, `EnterVisual`); a non-modal
  layer would map to plain insert and selection actions instead.
- `KeyPress`, `KeyCode` and `KeyModifiers` are general input types that UI
  components (for example the choice dialog) take from `ruvi-modal`; they could
  move next to the shared actions.

## Alternatives rejected
- **Build the standard mode as remapped Vim keys:** keeps modes underneath, so
  mouse and plain-key editing would still behave modally.
- **Decide later with no rule now:** each new feature could add Vim-only
  paths, making the mode much costlier to add.
