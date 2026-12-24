# 0019. The home screen is a plugin, listed in a shipped config.toml

Accepted, 2026-12-15. First start changed 2026-12-16. A home you write in: [0041](./0041-a-home-tab-you-write-in.md).

**Decision:**
- `home` in `config.toml` names the plugin that draws the home screen. The default in code is none.
- Ruvi draws the first frame without waiting. If it started with no file, directory or stdin, it then sends the plugin `home/show`.
- The plugin draws one borderless `home` view that never takes the keyboard. It goes away for good when a file opens, the text changes or Insert starts.
- Spans can have a background style, and `brand` and `brand-dark` are theme styles, so plugins still never pick a color.
- Without a `config.toml`, Ruvi writes one that lists `ruvi-home`. It never adds the home to an existing file.
- On the first start, the home shows as soon as the background sync installs the plugin, if the user hasn't started working. A failed install shows a message and tries again next time.
- The animation stops, so idle CPU stays at 0%.

**Why:** the home is the user's choice. Turn it off if you don't like animations or want nothing extra running, make your own, or let another plugin be the home, as `ruvi-harness` could one day.

**Rejected:**
- Installing `ruvi-home` without a config entry: plugin config is always explicit.
- A splash in the core: can't be removed or replaced.
- Adding the lines to existing config files: Ruvi doesn't edit a user's file.
- `ruvi --init`: one more step to know.
- A float or panel: has borders and takes the keyboard.
- A cursor that blinks forever: uses CPU.
- Waiting for the download before the first frame: slow, and needs a network.
- Installing only after writing the shipped config, or a switch for it: special cases that nobody needs.

**Limits:** offline, the home waits for the next start with a network. A plugin updated while loaded keeps its old manifest until a restart.
