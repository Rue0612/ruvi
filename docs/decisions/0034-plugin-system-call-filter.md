# 0034. Plugins are refused the system calls they do not need

- Status: accepted
- Decided: 2026-12-23

## Context
bubblewrap and Landlock (0009) decide what a plugin can reach. The plugin still
talks to the whole kernel, and a bug in a rarely used part of it would undo
both.

## Decision
The `--sandbox-exec` trampoline adds a seccomp filter right after Landlock, with
or without bubblewrap. If it cannot, the plugin does not start. It is a short
deny list, the same as the harness's (its decision 0011):

| Refused | Answer |
| --- | --- |
| `io_uring`, kernel keyrings, `perf_event_open`, `userfaultfd`, `bpf`, `clone3` | not implemented |
| New user namespaces, `setns`, mounts, kernel TLS | not permitted |
| Socket families other than Unix, IPv4, IPv6 and netlink | not supported |

The errors are those of a kernel without the feature, so programs fall back.
`clone3` hides its flags from a filter; the C library then uses `clone`.
`ptrace` stays, because debuggers need it.

The filter is built with `seccompiler` 0.5 (rust-vmm, `Apache-2.0 OR
BSD-3-Clause`), whose only dependency is `libc`. We use `libc` for the names of
the calls.

## Consequences
- `perf`, programs that insist on `io_uring`, and 32-bit programs do not run in
  a plugin. The filter supports `x86_64`, `aarch64` and `riscv64`; no plugin
  runs on another Linux processor.
- Look at the list again when Linux gains a risky call: a deny list lets new
  ones through.
- It does not replace kernel updates. Many bugs are in calls every program uses.

## Alternatives rejected
- **An allow list:** stricter, but plugins run any program, and it breaks
  whenever a C library starts to use a new call.
- **Our own filter bytecode, through `bwrap --seccomp`:** no new crate, but raw
  instructions per processor that nobody can review, and nothing without
  bubblewrap.
- **No filter:** leaves parts of the kernel open that no plugin needs.
