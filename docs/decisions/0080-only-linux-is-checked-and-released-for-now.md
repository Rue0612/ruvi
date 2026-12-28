# 0080. Only Linux is checked and released for now

Accepted, 2026-12-28

**Decision:** pull requests, version tags and schedules run only on Linux. Ruvi should work on macOS and Windows too, later.
- The macOS and Windows jobs stay in the workflow files and run by hand (Actions, Run workflow): CI for Windows, macOS Compile, and Release for the executables of both. That Release run publishes nothing (on tags made before this decision, the old rules apply), and stops if Windows doesn't compile.
- A release has the Linux executables. This replaces "only when every platform built" in 0030. 0.3.0 is the last one with the others.
- The harness and its Claude driver do the same.
- Checksums, provenance, the install script's test and `CI success` stay as they were.
- `#[cfg]` branches for other systems stay, and may stop building until somebody runs those jobs.

**Why:** Ruvi's only user is on Linux. GitHub often has no free macOS runner, which kept 0.3.1 from being published at all.

**Rejected:**
- Publish Linux first and attach the rest later: a run that stays red for executables nobody uses.
- Delete the jobs: they would have to be written again.

**Going back:** drop the `workflow_dispatch` conditions in `ci.yml` and `release.yml`, add `compile-windows` to `ci-success`, and put a schedule back in `macos.yml`.
