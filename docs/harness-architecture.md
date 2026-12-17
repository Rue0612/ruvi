# Ruvi AI Harness Architecture

The harness (`ruvi-harnessd`, `collective`, `ruvi-harness-sandbox` and the thin
`ruvi-harness` plugin) is specified in its own repository:

- Architecture, zero-trust zones, research foundation and threat model:
  [`ruvi-harness/ARCHITECTURE.md`](https://github.com/Rue0612/ruvi-harness/blob/main/ARCHITECTURE.md)
- Roadmap `v0` → `v3`:
  [`ruvi-harness/TASKS.md`](https://github.com/Rue0612/ruvi-harness/blob/main/TASKS.md)

The decisions it rests on live here: ADRs
[0007](./decisions/0007-ai-bridge-mcp-plugin.md),
[0008](./decisions/0008-ai-harness-plugin.md),
[0012](./decisions/0012-external-harness-drivers.md),
[0013](./decisions/0013-plugin-api-v1-finalization.md),
[0015](./decisions/0015-harness-daemon-and-zero-trust-zones.md),
[0016](./decisions/0016-portable-task-capsule-and-shared-caches.md),
[0017](./decisions/0017-bio-temporal-ast-memory-and-collective-crate.md),
[0018](./decisions/0018-interactive-flow-map-layers.md) and
[0027](./decisions/0027-memory-engine-trust-storage-and-l0.md). The wire-level review
protocol inside Ruvi is in [`harness-review-guide.md`](./harness-review-guide.md)
and [`:help plugin-api`](../crates/ruvi/docs/plugin-api.md).
