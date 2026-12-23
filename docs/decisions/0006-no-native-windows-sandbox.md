# 0006. Agent sandbox on Linux and macOS only; Windows users use WSL

- Status: accepted (supersedes the Windows part of 0005); partly implemented, see "Implementation status"
- Decided by: Rue, 2026-12-12

## Context
Decision 0005 planned Job Object limits (`win32job`) for agents on native
Windows. Job Objects cap processes and memory but do not confine files or
network, so they protect little. Real isolation on Windows needs `unsafe`
FFI (restricted tokens, ACLs) and admin setup for firewall rules.

## Decision
- The agent sandbox exists on Linux (Landlock) and macOS (`sandbox-exec`)
  only. `win32job` is not added.
- On native Windows, an agent that needs write access does not start unless
  the user explicitly allows it, with a warning that recommends running
  Ruvi under WSL, where it is Linux and uses the Landlock sandbox.
- If the kernel has no Landlock (an old kernel, or a WSL kernel built
  without it), Ruvi warns in the same way.

## Rationale
Rue's platform is Linux. A partial Windows sandbox would look safe without
being safe. WSL gives Windows users the real Linux sandbox for free.

## Alternatives rejected
- Job Object limits only (`win32job`): no file or network isolation.
- An isolated `unsafe` crate with a restricted token and ACLs (the Codex
  approach): a lot of code and an admin setup step for one platform Rue
  does not use. It can be reopened later with new facts.

## Implementation status
- Linux: plugins run in the Landlock sandbox, inside bubblewrap when it is
  installed (0009). With neither Landlock nor bubblewrap, a plugin needs the
  same explicit allow as on Windows.
- Native Windows: the explicit allow is the per-plugin `allow_unsandboxed`
  key of `[[plugin]]` (default `false`). It applies to every external
  plugin, not only agents with write access, because any plugin with
  `project-write` or `exec` can change files. Without it the plugin does
  not start and Ruvi says why, naming WSL and the key. With it the plugin
  starts and Ruvi warns once that it runs without a sandbox.
- macOS: the `sandbox-exec` sandbox is not built yet. Until it is, a plugin
  needs the same explicit allow (since 2026-12-23; before, it started with a
  warning only).
