# 0150. Ruvi says which site it blocked

Accepted, 2027-01-01.

**Decision:**
- **When a plugin asks for a site that isn't allowed, Ruvi says so** in the message line and `:messages`: `Plugin demo tried to reach example.com. Ruvi blocked it`. For a plugin's service, which may run with no window open, the line is in `services.log`.
- **It never says how to allow it.** A site of the plugin's manifest is another matter: the message at the plugin's start names it with the line to add ([0057](./0057-plugins-reach-only-listed-sites.md)), and then it isn't told a second time.
- **Once per target, and 32 at most** while Ruvi or the service runs, also when the plugin starts again. The last one says that no more are listed.
- **The message holds no free text of the plugin:** a valid site's name, with the port when it isn't the one of HTTPS. Anything else is called "an address that isn't a site's name".

**Why:** a blocked site was silent. The user couldn't tell a plugin that is broken from one that tries to send data somewhere.

**What keeps it safe:** the plugin picks what it asks for. So it could use the message to talk to the user, to get a site allowed, or to fill the screen and the log. The three rules above close these ways. What the filter lets through doesn't change.

**Limits:** a site's name can still be chosen to read like words. Only what goes through the filter is seen: a program that ignores `HTTPS_PROXY` has no network, and nothing is said about it.

**Rejected:**
- The line that allows the site, as the message at the start has: a plugin could ask for any site and have Ruvi recommend it.
- Showing the address as the plugin wrote it, without its control characters: it would still be the plugin's text in Ruvi's voice.
- A limit by time, such as one per 30 seconds: it never ends, and a plugin can wait.
