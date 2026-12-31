# 0137. A sandbox can step back

Accepted by Rue, 2026-12-31. Adds to [0068](./0068-a-service-asks-for-smaller-sandboxes.md).

**Decision:** a service may ask for a sandbox with `nice` in its limits, from 0 to 19. The program in it then steps back when others want the processor too: 19 gets the least. When nobody else wants it, nothing changes.

- **It can only step back.** No number puts a sandbox ahead of anything.
- **Ruvi sets it before the rules of the sandbox apply.** They close `/proc` to the program, as before, so it can't change this itself. No rule is loosened.
- **It is set twice.** For the process, as `nice` does. And for its session, in `/proc/self/autogroup`: on most desktops the kernel gives each session the same share, and `nice` only counts inside one. Each sandbox is a session of its own, so `nice` alone did nothing.
- **It is a courtesy, not a protection.** If the kernel refuses it, the sandbox starts anyway.

**Why:** when agents build, the reads and searches of the others wait for the processor, which the builds take whole. A search needs it for a moment, a build for minutes.

**Rejected:**
- Let the program set it: it would have to write in `/proc`.
- A control group for each sandbox: Ruvi would need rights over the user's groups, which not every system gives.
- A permission of the plugin: it only takes away from its own sandboxes.

**Limits:**
- Only the processor is shared out, not the disk or the memory.
- A program that opens a session of its own gets a normal share for it.
- The kernel takes one change of a session every 100 ms. When many sandboxes start at once, one tries for half a second and then starts with the normal share of a session.
- An older Ruvi refuses a request with `nice`, and accepts one without it.
