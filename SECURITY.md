# Security Policy

## Report a vulnerability

Don't open a public issue. Use "Report a vulnerability" on the [Security tab](https://github.com/Rue0612/ruvi/security/advisories/new), with the steps to reproduce it and the affected version. Expect a first answer within a week.

## Supported versions

Ruvi is pre-1.0. Only the latest commit on `main` gets security fixes.

## Dependencies

- `cargo deny` runs on every PR and every week. It refuses known advisories, unmaintained or yanked crates, unknown registries, Git sources, wildcard versions and other licenses. `[advisories] ignore` stays empty.
- `Cargo.lock` is committed, and CI builds with `--locked`.
- Dependabot opens weekly update PRs for Cargo and GitHub Actions.
- GitHub Actions are pinned to full commit hashes and are read-only by default.
- `unsafe` code is forbidden.
- New dependencies follow `AGENTS.md` rules 2, 3 and 6.
