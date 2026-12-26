# 0056. Ruvi opens the browser for a plugin

Accepted, 2026-12-26.

**Decision:**
- **A plugin asks with `browser/open`,** and Ruvi opens the page with the `browser` command of `config.toml`. It needs a capability of its own, `open-links`: no other one gives it, and it gives no network.
- **The user says yes every time.** The question names the plugin and the site, and shows the whole address. "Don't open" is selected first.
- **Only `https`,** and only addresses whose site can't be mistaken for another: plain ASCII, a host name, no user and no port.
- **The browser doesn't start in the project's folder,** and no shell reads the address.

**Why:** signing in to a service happens in the user's browser, and a plugin can't start programs. An address can also carry data out of a plugin that has no network, so the user reads it first.

**Rejected:**
- Making it part of `ui`: an address can carry data out, so the user must allow it by itself.
- The name `browser`: it reads like control of the whole browser.
- Letting the plugin start programs (`exec`): far more than it needs.
- Showing the address to copy by hand: long addresses break over several lines.
- Remembering the answer for a site: more to explain and to undo, for something rare.
