# 0018. Interactive layered maps and focus-neighborhood dimming in `ui/flow`

- Status: accepted
- Decided by: Rue, 2026-12-14

## Context
Decision 0013 introduced `ui/flow` with `mode: "step"` and `mode: "map"`, code-as-button anchors, and inline input actions. As `ruvi-harness` generates multi-zone architecture maps, before-vs-after architectural diffs, and layered code walkthroughs at 0 LLM tokens, dense flat graphs become hard to scan unless the user can group nodes by subsystem, filter by semantic layer (for example `All | Network | Tier 0 | Tier 1 | Tier 2` or `All | Added | Changed | Risks`), and immediately see a focused node's direct neighborhood.

## Decision
- **Extend `ui/flow` with backward-compatible optional fields (`#[serde(default)]`):**
  - `FlowNode`: optional `group?: string` (visual zone/subgraph label) and `tags?: string[]` (layer filter memberships).
  - `FlowEdge`: optional `tags?: string[]` and `style?: "default" | "accent" | "ok" | "info" | "warn" | "risk"` (mapped strictly to named `UiTheme` keys; hardcoded colors remain rejected per rule 4).
  - `UiFlowOpenParams` and `UiFlowUpdateParams`: optional `filters?: [{ id, label, style? }]` (layer filter pills rendered at the top of `mode: "map"`) and `activeFilter?: string | null` (`null` means show all).
- **Frontend-agnostic interaction model in `ruvi-core::flow` (0010):**
  - **Layer filtering:** selecting a filter pill (keyboard toggle in TUI, click in future `ruvi-gui` or remote app) highlights matching nodes and edges and dims non-matching ones.
  - **Focus-neighborhood dimming:** in `mode: "map"`, focusing or hovering a node highlights `{active node} ∪ {incident edges} ∪ {direct neighbors}` and dims unrelated nodes/edges so control and data flow stand out immediately.
  - **Color-coded legend:** when `filters` or styled edges are present, the map renders a theme-colored legend along the bottom border.

## Rationale
Adding a few small optional fields to the existing `ui/flow` state keeps Plugin API v1 100% backward compatible, preserves strict theme-key coloring, works cleanly in `ruvi-tui` today, and naturally scales to rich interactive Mermaid-style diagrams with zoom and hover highlights in future `ruvi-gui` and remote companion frontends without duplicating logic.

## Alternatives rejected
- **Embedding a separate Mermaid/SVG renderer inside Ruvi core:** bloats core, breaks terminal rendering, and duplicates navigation/code-anchor state already owned by `ui/flow` (against 0010).
- **Hardcoding hex colors on nodes/edges in the plugin protocol:** violates the "every color comes from the theme" invariant (`theme_colors_only.rs`).
- **Encoding filter layers as separate `ui/flow/open` calls:** forces plugins to recreate the flow and lose cursor/history state whenever the user switches a layer filter.
