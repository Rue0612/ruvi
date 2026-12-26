# 0009. Plugins run inside bubblewrap, on top of Landlock

Accepted, 2026-12-12. The `network` grant is superseded by 0057.

**Decision:**
- When `bwrap` is installed, Ruvi starts `ruvi --sandbox-exec` inside it. Landlock still applies inside.
- It shows only the allowed paths, has its own `/dev`, `/proc` and namespaces, and dies with Ruvi. The host network needs the `network` grant.
- With `project-write`, the project's `.git` stays read-only.
- Without bubblewrap, plugins run under Landlock alone and Ruvi warns what stays open. Ruvi never installs it.
- If bubblewrap is installed but fails, the plugin doesn't start.
- With `network`, the target of `/etc/resolv.conf` is readable, so DNS works.

**Why:** Landlock alone leaves three holes: Unix sockets (D-Bus, ssh agent), UDP and DNS without `network`, and hooks planted in `.git`. bubblewrap closes them with no `unsafe` code and no new crate, and escaping needs a bug in both layers.

**Rejected:**
- A seccomp crate: can't tell sockets apart by path, and doesn't protect `.git`.
- Only documenting the holes: leaves an easy escape.
- Namespaces made by Ruvi: need `unsafe`.
- Falling back to Landlock when bubblewrap fails: a downgrade nobody would notice.
