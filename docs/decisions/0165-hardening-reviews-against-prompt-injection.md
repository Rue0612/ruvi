# 0165. Hardening reviews against prompt injection and spoofing

Accepted, 2027-01-01. Amends [0038](./0038-ask-before-applying-what-runs.md), [0093](./0093-explanations-follow-the-path-of-the-code.md), [0130](./0130-ruvi-marks-the-changes-of-a-review.md), and [0155](./0155-a-pull-request-before-you-read-it.md).

**Decision:**
- **Multi-ecosystem auto-run coverage (`review_runs`):** extend the files that Ruvi flags as `▲ can run` (and blocks from unread `direct_pull_requests`) beyond Rust and CI providers to cover build/install configs (`Makefile`, `Justfile`, `CMakeLists.txt`, `package.json`, `pyproject.toml`, `setup.py`, `conftest.py`, `Gemfile`, `Rakefile`, `build.gradle`, `build.gradle.kts`, `pom.xml`, `.envrc`, `.mise.toml`, `.gitmodules`), editor/container configs (`.devcontainer/`), and additional AI agent instruction/config files (`.cursor/`, `.cursorrules`, `.windsurfrules`, `copilot-instructions.md`).
- **Reject trivial names in `ruvi-review` link verification (`pull_steps`):** a cross-step link whose name is shorter than 3 characters or is a common language keyword/boilerplate token (`fn`, `let`, `pub`, `if`, `Ok`, `Err`, `self`, `return`, etc.) never counts as found in code.
- **Stricter Git branch ref validation (`is_plain`):** reject empty names, `..`, `@{`, leading `-`, leading or trailing `/`, and `//` before interpolating a branch name into `refs/heads/{base}`.

**Why:**
- An untrusted PR or agent-generated review can place executable code in non-Rust build files or agent instruction files outside the Rust-only list, bypassing `▲ can run`, the `<leader>hf` prompt, and the unread-PR guard of 0155.
- A fabricated `ruvi-review` block could cite common keywords such as `fn` or `Ok` to earn Ruvi's `"Every link between steps is in the code"` summary for a fake control flow.
- Rejecting malformed ref syntax at `is_plain` prevents unexpected ref expressions from entering Git commands from a plugin-supplied `base` field.

**Security impact:** Stricter across all three checks; no capability is added and no warning is relaxed.

**Rejected:**
- Relying on the plugin or PR author to declare which non-Rust files can run: violates 0038 (Ruvi must check for itself).
- Removing cross-step link verification entirely: real symbol names remain useful signals when trivial tokens are filtered out.
