# 0010. Reusable, frontend-agnostic UI components

Accepted, 2026-12-13

**Decision:** a component's state, navigation and input handling live in frontend-agnostic code. Only drawing is specific to a frontend. Extend an existing component before writing a new one.

**Why:** one set of keys, one place to fix bugs, and a new frontend only writes the drawing.

**Rejected:**
- UI written per feature for the terminal: every new frontend would rewrite it, and similar dialogs would drift apart.
