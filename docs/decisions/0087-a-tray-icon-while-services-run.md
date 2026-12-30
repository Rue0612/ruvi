# 0087. A tray icon shows that the services run

Accepted, 2026-12-28. Adds to 0067.

**Decision:**
- **Where:** `ruvi --services` shows a `StatusNotifierItem` with a menu on the user's session bus, for as long as it runs. Linux only. `tray_icon = false` turns it off.
- **Library:** `zbus`, pinned from 6.10.0 (RUSTSEC-2026-0724, RUSTSEC-2026-0740), without its `tracing` and object-manager features. 13 more crates in the Linux build.
- **Menu:** one row for each project with a service, and `Quit`. While a service works or may work, quitting takes a second click.
- **At work:** `ruvi-services` can't see into a service, so the service says it: a connection to `RUVI_SERVICES` that starts with `service/work` and stays open for as long as there is work. It carries nothing else, and closing it, or ending, means idle. A service that never said it shows as `running`, never as idle.
- **Quit:** every service is asked to end as when Ruvi closes its windows, none starts, and the process ends even with windows open. Their next `service/start` begins a new one.

**Why:** the process outlives the windows, so nothing else shows that agents still work.

**Trust:** the process now talks to the session bus, where any program of the user outside a sandbox can read the menu and press `Quit`. Such a program could already kill the process. No sandbox reaches that bus. A project's folder name is shown in the menu, without control characters. A hostile service can only misstate its own row.

**Rejected:**
- Our own D-Bus code: no crate more, but the protocol and its parser would be ours to keep.
- `ksni`: its license is Unlicense. `tray-icon`: GTK3 on Linux, or `ksni`.
- `zbus` 5: it brings `zvariant`, which is marked unmaintained (RUSTSEC-2026-0370).
- A message for `idle` and `working` on a connection: a service that dies would stay `working`.
