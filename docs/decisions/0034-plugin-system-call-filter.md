# 0034. Plugins are refused the system calls they do not need

Accepted, 2026-12-23

**Decision:** the `--sandbox-exec` trampoline adds a short seccomp deny list right after Landlock, with or without bubblewrap. If it can't, the plugin doesn't start.

| Refused | Answer |
| --- | --- |
| `io_uring`, kernel keyrings, `perf_event_open`, `userfaultfd`, `bpf`, `clone3` | not implemented |
| New user namespaces, `setns`, mounts, kernel TLS, another line discipline for a terminal ([0108](./0108-a-sandbox-can-open-its-own-terminals.md)) | not permitted |
| Socket families other than Unix, IPv4, IPv6 and netlink | not supported |

- The filter is built with `seccompiler` 0.5 (rust-vmm, `Apache-2.0 OR BSD-3-Clause`), whose only dependency is `libc`.
- It supports `x86_64`, `aarch64` and `riscv64`. No plugin runs on another Linux processor.
- `perf`, 32-bit programs and programs that insist on `io_uring` don't run in a plugin. `ptrace` stays, because debuggers need it.
- The harness uses the same list (its decision 0011).

**Why:** bubblewrap and Landlock (0009) decide what a plugin reaches, but it still talks to the whole kernel, and a bug in a rarely used part would undo both. The errors are those of a kernel without the feature, so programs fall back. `clone3` hides its flags from a filter; the C library then uses `clone`.

0009 rejected seccomp as a replacement for bubblewrap. This is an extra layer under it.

It doesn't replace kernel updates, and a deny list lets new calls through: check it when Linux gains a risky one. (2026-12-28: `open_tree_attr` of Linux 6.15 joined the mounts.)

**Rejected:**
- An allow list: stricter, but plugins run any program, and it breaks when a C library starts to use a new call.
- Our own bytecode, through `bwrap --seccomp`: no new crate, but nobody can review raw instructions per processor, and it does nothing without bubblewrap.
- No filter: leaves open parts of the kernel that no plugin needs.
