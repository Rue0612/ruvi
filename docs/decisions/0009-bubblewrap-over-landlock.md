# 0009. Plugins run inside bubblewrap, on top of Landlock, when it is installed

- Status: accepted
- Decided by: Rue, 2026-12-12

## Context
Checkpoint 2 found three holes in the Landlock-only plugin sandbox:

- A sandboxed process could connect to any Unix socket outside its paths
  (Landlock up to ABI 7 does not cover them): the D-Bus session bus (run
  anything outside the sandbox through `systemd-run --user`) and the ssh
  agent (sign with the user's keys).
- UDP was not blocked without `network`, so data could leave through DNS.
- `project-write` included `.git`, so a plugin could plant hooks or
  `core.fsmonitor` that git runs later, outside the sandbox.

Landlock cannot exclude a subdirectory from a writable tree, and closing the
socket and UDP holes needs namespaces. Creating them in Ruvi itself
(`unshare`) needs `unsafe` code, which `#![forbid(unsafe_code)]` rules out.

## Decision
- When `bwrap` is on `$PATH`, Ruvi starts the `ruvi --sandbox-exec`
  trampoline inside bubblewrap, and Landlock still applies inside it.
- bubblewrap builds a world with only the policy's paths (read and execute
  paths read-only, write paths read-write), its own `/dev` and `/proc`, new
  user, PID, IPC, UTS, cgroup and network namespaces (the host network only
  with the `network` grant), a new session, and death with Ruvi. With
  `project-write`, the project's `.git` is mounted read-only on top.
- Without bubblewrap, plugins run under Landlock alone and Ruvi warns once
  per plugin about what stays open. Ruvi never installs bubblewrap; the
  docs tell the user to use the system package manager.
- If bubblewrap is installed but fails (no unprivileged user namespaces),
  the plugin does not start and the user sees bubblewrap's error. Ruvi
  does not fall back to Landlock alone.
- With `network`, the target of `/etc/resolv.conf` (often in `/run`) is
  readable, so DNS works under both layers.

## Rationale
bubblewrap is small, widely packaged and audited (Flatpak uses it), and
already installed on most desktops. It closes all three holes with no
`unsafe` code and no new crate, and keeping Landlock inside means a bug in
either layer is not enough to escape. Building the mount view from the same
policy keeps one source of truth for what a plugin may touch.

## Alternatives rejected
- A seccomp crate to block `connect` on Unix sockets and UDP: filters
  syscalls by number, not by path, so it cannot tell the plugin's own
  sockets from the session bus, and it does not fix `.git`.
- Document the holes only: leaves an easy escape through D-Bus.
- Namespaces in Ruvi through `rustix`: needs `unsafe`.
- Falling back to Landlock alone when an installed bubblewrap fails: a
  silent downgrade the user would not notice.
