# Configuration, Themes & Keymaps

## XDG Paths

- Config: `~/.config/ruvi/config.toml`
- Themes: `~/.config/ruvi/themes/<name>.toml`
- Data (undofile, state, trusted roots): `~/.local/share/ruvi/`
- State & Logs (recovery, `ruvi.log`): `~/.local/state/ruvi/`

## Layer-1 Defaults (`config.toml`)

```toml
leader = " "
localleader = " "
have_nerd_font = true
number = true
relativenumber = false
mouse = true
showmode = false
clipboard = "unnamedplus"
wrap = true
breakindent = true
tabstop = 8
undofile = true
ignorecase = true
smartcase = true
signcolumn = "yes"
updatetime = 250
timeoutlen = 300
splitright = true
splitbelow = true
list = true
inccommand = "split"
cursorline = true
scrolloff = 10
confirm = true
autoread = true
theme = "catppuccin-mocha"
transparent_background = true
```

## Themes & Hot-Reload

Ruvi ships with a built-in **Catppuccin Mocha** theme (`transparent_background = true` emits `Color::Reset` for terminal transparency).
Custom TOML themes in `~/.config/ruvi/themes/<name>.toml` support `inherits = "<parent>"` and hot-reload automatically when saved.

## Keymap Scopes

Keybindings resolve strictly in layered precedence:
`Popup(float_id)` > `BufferLocal(buf_id)` > `ModeFiletype(mode, ft)` > `Global(mode)` > Built-in modal grammar.
