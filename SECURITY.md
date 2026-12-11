# Security Policy

## Reporting a vulnerability

Please do not open a public issue for security problems. Report them privately
through GitHub's "Report a vulnerability" button on the
[Security tab](https://github.com/Rue0612/ruvi/security/advisories/new) of this
repository. Include what you found, how to reproduce it and which version or
commit is affected. You can expect a first answer within a week.

## Supported versions

Ruvi is pre-1.0. Only the latest commit on `main` receives security fixes.

## Dependency security

- `cargo deny` runs on every pull request, merge group and weekly schedule. It
  denies known advisories (RustSec), unmaintained and yanked crates, unknown
  registries and git sources, wildcard versions and licenses outside the allow
  list. `[advisories] ignore` stays empty.
- `Cargo.lock` is committed and CI builds with `--locked`.
- Dependabot opens weekly update PRs for Cargo and GitHub Actions.
- GitHub Actions are pinned to full commit SHAs and workflows use read-only
  `contents` permissions by default.
- The workspace forbids `unsafe_code`.
- New dependencies must follow the dependency policy in `AGENTS.md`.
