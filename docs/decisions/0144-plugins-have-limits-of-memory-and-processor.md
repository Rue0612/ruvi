# 0144. Plugins have limits of memory and processor

Accepted by Rue, 2026-12-31. Adds to [0009](./0009-bubblewrap-over-landlock.md) and [0069](./0069-the-sandbox-of-a-plugins-service.md).

**Decision:** a plugin may use 256 MB of memory and 1 core, and its service 1024 MB and 2 cores. `memory_mb` and `cpu_cores` in the user's `config.toml` change that for each plugin. A plugin can't change it, nor ask for more in its manifest.

- **All of its processes count together,** in a control group that the user's systemd makes. `systemd-run --scope` joins the group and then becomes bubblewrap, so nothing of a plugin runs outside it.
- **Over the memory, all of it ends,** and Ruvi says why. It starts again on its next use, and too many ends turn it off, as after any crash. It never goes to swap, which would slow the whole computer down.
- **Over the processor, it gets slower.** A total of processor time would end a plugin that is only open for long.
- **The plugin gets no way to systemd,** which could run anything as the user. The variable that `systemd-run` needs is taken away before bubblewrap starts, and no sandbox shows the control groups.
- **Ruvi tries it once,** and reads the limits back from the kernel, because systemd only warns about one that it can't set. In CI, that try and a first plugin took less than 50 ms together.
- **Without a systemd that can do it, plugins still run,** and Ruvi says that they have no limits. They have their sandbox, which is what keeps the user's files safe.
- **A service's sandboxes are outside its group.** Ruvi makes them, not the service, so an agent's build doesn't end the harness.

**Why:** a plugin with a defect could take all the memory of the computer. The official plugins used 2 to 16 MB when measured, and the harness's service 119 MB with an answer of 20 MB.

**Rejected:**
- Limits of the kernel for each process (`setrlimit`), as in a service's sandboxes: many processes together pass them, and so does shared memory. The one for addresses would have to be over 670 MB, which the harness reserves and doesn't use.
- Making the control group by hand: only systemd may change the groups of a session.
- Refusing plugins without systemd: Ruvi would lose its home screen for a limit that isn't about the user's files.

[0137](./0137-a-sandbox-can-step-back.md) rejected control groups for the order in which sandboxes get the processor, because not every system gives them. That stays: what is a courtesy there doesn't need one.
