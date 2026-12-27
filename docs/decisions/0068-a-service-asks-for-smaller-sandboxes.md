# 0068. A service asks for smaller sandboxes

Accepted, 2026-12-27. Adds to 0009 and 0065.

A plugin's service runs in a sandbox, and a sandboxed program can't make another sandbox. One that runs agents needs a smaller one for each. So it asks Ruvi, outside, over its own socket.

**Decision:**
- **Never more than the service has.** Each path of a request is resolved, compared with the service's own policy, right by right, opened without following links, and mounted by that open file. What the service changes later doesn't matter. One path that isn't granted refuses the whole request.
- **A right over a folder covers what is mounted in it.** So a mount where programs may run, or sockets be created, needs a source with that right. A loose one needs it wherever it seems to go.
- **The answer tells nothing.** A path is compared by name before the disk is read, and a refusal is the same whether the path exists or not.
- **Protected stays protected.** What is read-only inside a writable folder of the service is so in its sandboxes too. When it is deeper than the folder's first level, the folder is refused, because the service could move what is in between. So is one at a loose place (below). Ruvi's program checks inside that each protected path is there and read-only.
- **The service's socket is never passed on,** or a program in a sandbox could ask in the service's name.
- **Loose places:** a mount point inside another mount is loose when a link is on the way to it there, or when the service can change something on that way, so it may end up elsewhere. Loose mounts are made after all others: until then every mount is where its name says.
- **Order of the mounts:** first everything the service asked for, then the system's folders, `/proc` and `/dev`, then Ruvi's own program in a folder of its own. A link in a writable folder can lead a mount elsewhere inside the new sandbox, so it may not come later. The one exception is a read-only cover of a program or a folder of the system, which goes last: never over what Ruvi's program loads, behind a link or inside another cover, so its way there is only through the system's own folders.
- **The same rules inside:** the program starts through `ruvi --sandbox-exec`, with Landlock always on, the same system call filter, and no network, or one that leads nowhere (`loopback`). Its variables go through the arguments, because `LD_PRELOAD` would otherwise run in Ruvi's program.
- **Only pipes and plain files** are passed on as standard input, output and error. Ruvi hands them over without reading: what an agent says never reaches the process with the user's rights.
- **No file left open:** what Ruvi opens for one sandbox reaches no other. A file that was open before the process started would reach all of them, and safe Rust can't close it, so that process must refuse to start with one (`refuse_open_files`, 0071).
- **The connection is the sandbox.** When one ends, so does the other, and the end is told only when every process is gone.
- **A program that never ran has no exit code.** The service is told `sandbox/failed` with the reason instead, because a program can end with any code. Ruvi's program in the sandbox writes to a pipe just before the program starts, and again if that fails. Only it ever has the pipe, and the system closes it at the start, so the program can neither write there nor stop it. An empty pipe means that the program never ran. In the short moment between the first write and the start, a kill from outside counts as the end of the program. So does the kernel's own kill when it began to load the program and couldn't finish, such as with a tiny `addressSpaceBytes`.
- **bubblewrap gets none of the program's files** but the standard output, on which it prints nothing. Its standard input is a socket that brings the others to Ruvi's program, and what it prints is only used as the reason. So nothing is said in the program's name.
- **bubblewrap 0.12 or newer,** not setuid. An older one can be led out of the sandbox it makes (CVE-2026-87766), and a service can change its folders at that very moment. Ruvi tries it instead of reading its version, since distributions carry fixes back. If it fails, no service starts, and no key changes that.
- **Limits:** 64 sandboxes for a service, 256 paths and 1 MiB for a request.

**Why:** this is the only place where a program inside a sandbox makes the process outside do something, so the rule is one anyone can check: a subset of what it has.

**Limits of this:** a service that is taken over still has everything that was granted to it. A sandbox keeps the service's agents apart from each other and from the service, not the service from its own grants.

**Rejected:**
- User namespaces inside the service's sandbox: opens a large part of the kernel to it.
- Letting the service send bubblewrap arguments: there would be a language to check, not a list.
- Mounts by path (`--bind`): leaves the time between the check and the mount.
- Descriptors passed through `unsafe` code: a lock around each start does the same without it.
- A warning instead of a refusal with an affected bubblewrap: the user can't judge it.
