# 0073. A service reaches only the listed sites, and Ruvi takes the answer of a sign-in

Accepted, 2026-12-27. Extends 0057 to services. Completes 0068, 0069 and 0071.

**Decision:**
- **Which sites:** the plugin's `sites` that its manifest names too, and the `sites` in the table of each of its sidecars, also of one the user installed (a table without `url`). The second ones are for the service alone, as the user wrote them. Without any, the service has no network.
- **The same filter as a plugin's,** one for each running service, in `ruvi --services`. Only that service's sandbox sees its socket, and the smaller sandboxes that it asks for never do.
- **It never gets a site it didn't start with.** `ruvi --services` looks at `config.toml` every second while a service has sites, reads it again when it changed and every 10 seconds, and closes what is gone, with its open tunnels. No window has to be open. A new site counts from the next start, like everything else that a service gets. One that was taken away and is back counts at once.
- **When it can't tell, it closes or asks again.** While a disk doesn't answer which sites are left, or Ruvi can't ask it, there are none. A `config.toml` that is wrong or can't be read changes nothing, as in a window, and is read again every second.
- **A client that is done doesn't keep a connection.** When the site then says nothing for 5 to 10 minutes, it closes. So does one whose site takes nothing of what it is sent for 5 minutes.
- **All closes with the service,** also for a connection that it handed to another program.
- **The port of a sign-in** (`sign-in/listen`): some sign-ins end with the browser going to a port of this computer, which a sandbox can't have. Ruvi opens it for the service, on the loopback address only, one at a time and for 10 minutes at most.
- **Ruvi reads the browser's request itself.** Only a `GET` of the one path that the service named, addressed to this computer by name, counts. The service gets its path and query as text, and nothing else.
- **Ruvi answers with a page of its own.** It doesn't say that the sign-in worked, because nobody knows yet.
- **Who may:** a service with at least one site, of a plugin with `open-links`. That word already lets the plugin send the user to a page. It must hold in every folder that the service reaches. The port closes when the last site is taken away.

**Why:**
- A service holds the work of agents and goes on alone, so the way out must be a list that the user reads, held from outside.
- A browser gives the cookies of `localhost` to any port of it, and trusts pages from there. A service with the connection itself could read the first and make the second.

**Limits:**
- The filter knows the service's list, not which agent asks. Keeping one agent off another's sites is the service's work.
- Any program or page on this computer can send something to the port, so the program that signs in must check the `state` of the answer.
- The service names the port, so it can take one that another program's sign-in uses, and read that answer. That program's `state` and PKCE keep the code useless.
- An answer that the service has no room for is dropped, and the browser gets no page.
- The provider's own last page isn't shown.
- Taking `open-links` away counts from the next start.

**Rejected:**
- Passing the browser's connection to the service: less code, and it opens the two doors above.
- A word of its own for the port: one more thing to write for what `open-links` already says.
- Events of the file system for `config.toml`: they miss a change behind a link or on a network, and a removed site must close.
- Applying new sites at once: the service would not know, since its settings are the ones of its start.
