# 0071. `ruvi --services` starts each service in its sandbox

Accepted, 2026-12-27. Completes 0067 and 0069. Amends 0015 and 0066.

**Decision:**
- **Always in a sandbox:** a service starts only through bubblewrap and Landlock, and no key turns that off. Ruvi uses a `bwrap` that nobody but root can replace, and tries it before each start. The trial finds versions with CVE-2026-87766.
- **One yes:** the plugin's `[plugin.<name>.service]` section in `config.toml`. With it the service starts, with only what its `allow` gives. Without it nothing starts, and the user reads what to write. Nothing asks on the screen, and Ruvi saves no answer.
- **Who decides:** the window finds out what a service may do, to say what is missing. The process reads `config.toml` and the manifest again, and believes no message about them. A request says only which plugin, which folder as the window opened it, and the short environment.
- **One connection for each request** (`service/start`, `service/hold`), with one answer. Each has a thread, and a project's disk that hangs is given up after 10 seconds.
- **One thread for each service.** It starts bubblewrap, which ends with that thread, and serves the service until everything of it is gone. Only then can the next one start, so two never work in one folder.
- **Two sockets for each service,** each in a folder of its own where only Ruvi writes. The plugin sees the folder of `client.sock`, and the service the one of `ruvi.sock`. Ruvi takes the windows and hands the connections over. At the end it closes the socket first, so a crowd can't delay it.
- **Who connects:** Landlock doesn't stop a connection, so a plugin of a window without bubblewrap could reach the sockets of any service. Ruvi looks at where the other end runs: `client.sock` takes only programs of this user in a sandbox of bubblewrap, and `ruvi.sock` only those of that service's sandbox (their PID namespace). Plugins can't make such a namespace, because the system call filter refuses it.
- **The windows are given once** for each start (`connections/take`). A program that the service runs has the same socket, and must not take them in its place.
- **The end:** the service says that it takes no more windows, gets those that already connected, and has 90 seconds. A removal asks for the same, also when the newest version has no service any more, and keeps the plugin's services off until its files are gone. Without a process, the remover holds its lock instead.
- **A copy of Ruvi's program** makes the sandboxes, in a folder no plugin changes. An update or a build of Ruvi doesn't change what a running service starts.
- **No sandbox outlives Ruvi.** The process alone holds a lock on that copy, and in a service's sandbox `ruvi --sandbox-exec` starts nothing when the lock is free. A sandbox that Ruvi can't watch ends before its program starts. bubblewrap's `--die-with-parent` alone leaves a sandbox running when Ruvi is killed just as it starts.
- **Files left open:** a sandbox can't take back a file that is open already. So the process closes all but its three standard files, before it opens any of its own, and refuses to start if one stays open. Every sandbox of a service refuses to start with an open file that it doesn't know. (Changed 2026-12-28: at first the process only refused, and Alacritty 0.17 leaves files of the graphics card open in every program it starts.)
- **A window without bubblewrap** starts no service: its plugins couldn't connect to it.

**Why:** a service works when nobody looks, so the part outside the sandboxes must be small, hear little, and leave nothing behind. The question of 0066 was for a service with all of the user's rights. In a sandbox, the user already wrote what it can do, and asking again adds nothing.

**Limits:**
- When Ruvi is killed in the first moments of a sandbox, a `bwrap` process can stay that waits for ever. It has mounted nothing and runs nothing.
- A permission taken away in `config.toml` counts from the service's next start. `updatePending` says so, and when a service can't start without it, the refusal says that the old one still runs.
- A plugin in a window without bubblewrap can hand the open folder of any service's `client.sock` to a partner in a sandbox, which then connects to that service. Such a plugin already reaches the sockets of the user's desktop (0009), which can do more.
- A sandbox can wait for the lock on Ruvi's copy and get it once Ruvi is killed. Another sandbox that was just starting then goes on, still confined.
- A service's log has no size limit until its next start.
- A `config.toml` copied from somebody else, or a plugin whose `url` changes under its section, starts that service with no question.
- A home folder on a network file system without `flock` has no services.

**Rejected:**
- The service listening on its own socket: another program in its sandbox could replace it.
- Closing the files with `unsafe` of our own, or through `rustix`, whose `close` is `unsafe`: the rule has no exception. `nix`, a new library for Linux alone, closes a file by its number in safe code. `filedescriptor` does too, but it is a small library that only `crossterm` brings, so it would leave with it.
- Closing them through a shell: only some shells close files with a number above 9.
- Starting through the path of the installed `ruvi`: a build puts another program there, and it can be inside the project that the service works on.
- Killing a service at once at a removal: an agent's work would be lost.
