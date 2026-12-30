# 0089. The LSP types come from `gen-lsp-types`

Accepted, 2026-12-28.

**Decision:** `lsp-types` is replaced by `gen-lsp-types`, under the same crate name in the code, with no feature on. A `Uri` is the text the server sent; `ruvi-protocols/src/lsp/uri.rs` reads it and refuses anything that isn't plain ASCII without spaces or control characters.

**Why:** `lsp-types` had no release since June 2024 and brought two old packages. `gen-lsp-types` is generated from the protocol's own description, has no `unsafe` code, and rust-analyzer and Ruff use it.

**Limits:** It is young and has one maintainer. A number or name it doesn't know is kept, not refused.

**Rejected:**
- Keep `lsp-types`: unmaintained.
- The `fluent-uri` feature: four more packages to check what `uri.rs` checks.
- The `url` feature: `url` and the Unicode packages under it.
