# 0066. Ruvi installs and starts a plugin's service

Accepted, 2026-12-27. Completes 0015: the harness daemon is such a service. 0067 changes who starts it. Amended by 0069 and 0071: a service runs in a sandbox, one for each project, has no stop command and no socket of its own, and Ruvi doesn't ask on the screen before it starts.

**Decision:**
- **Declared:** a plugin's `ruvi-plugin.toml` may name one service in `[service]`: its files, the command that starts it, the one that stops it, and its socket.
- **Installed with the plugin:** same release, SHA-256 check, lock and rollback. A missing or wrong file fails the whole install. Each version has its own directory, `<data>/plugin-services/<plugin>/<version>-<commit>/`, which is never replaced, because a running service still uses its files. The commit is in the name because a tag can move. No plugin can write there.
- **Two yeses:** the capability `service` in the user's `allow`, and an answer on the screen the first time on each computer. The answer is kept for that plugin and repository. Another repository asks again and an update doesn't. "Don't start" comes first, and no key says yes, because this yes is for good (0058).
- **Ruvi starts it,** when the plugin calls `service/start`, and not at login. The call has no parameters: only the manifest's command can run. It gets the plugins' short environment, with nothing from project overrides, no terminal, the directory `/`, and a log.
- **One service for all windows:** a lock makes them take turns, and a service that listens on its socket is not started again. One that ends or doesn't answer is reported in one line on the screen, and `:messages` has its last line and its log.
- **It ends by itself** when every Ruvi has closed and its work is done. The plugin and the service do that. For Ruvi, a service that is gone is normal: the next use starts it.
- **An update doesn't interrupt it.** `updatePending` tells the plugin that another version is installed, and the plugin chooses when to restart.
- **Removing the plugin** runs the stop command first. If that fails, nothing is deleted. The plugin's data stays. A rollback after that downloads the service's files again.

**Why:** agents must go on after Ruvi closes, and nobody should have to install or start a daemon by hand. The service has the user's rights, like a daemon started by hand, but now Ruvi puts it there, so the user must know and agree. The SHA-256 shows that a file is the release's, not who made the release.

**Rejected:**
- systemd and launchd: two mechanisms, and a third for a Linux without systemd. They put files outside Ruvi's directories, have a `PATH` without `~/.cargo/bin`, and run from login. They would restart a service that crashed; here the next use does.
- A service that stays until the computer is turned off: it uses memory with no Ruvi open.
- The daemon inside Ruvi: AI stays out of the core.
- The plugin starting it: it needs `exec`, and the service would end with the plugin's sandbox.
- Trusting the capability alone: `allow` is often copied from a README. (0071 takes this back: the service is no longer outside a sandbox.)
