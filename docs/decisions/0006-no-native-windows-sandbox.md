# 0006. Sandbox on Linux and macOS only; Windows uses WSL

Accepted, 2026-12-12. Supersedes the Windows part of 0005.

**Decision:**
- Linux: Landlock, inside bubblewrap when installed (0009). A kernel without Landlock gets a warning.
- macOS: `sandbox-exec`, not built yet. Until then plugins run without a sandbox and Ruvi warns once per plugin.
- Windows: a plugin doesn't start unless its table sets `allow_unsandboxed = true`, and Ruvi then warns. WSL is the recommended way.

**Why:** a partial Windows sandbox would look safe without being safe. WSL gives the real Linux one.

**Rejected:**
- Windows Job Objects: no file or network isolation.
- A restricted token with ACLs: needs `unsafe` code and administrator setup.
