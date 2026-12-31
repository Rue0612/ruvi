# 0139. Ruvi has its own themes, a dark one and a light one

Accepted, 2026-12-31.

**Decision:** two more built-in themes, `ruvi-dark` and `ruvi-light`. `ruvi-dark` is the default. `catppuccin-mocha` and `high-contrast` stay.
- **They are theme files** in `crates/ruvi/assets/themes/`, in the format a user writes, and are part of the executable. They set every color, so nothing of another theme shows through, and a test checks that.
- **Flat and strong:** no color is a shade of the one beside it. No background has a tint: `#151515` in the dark theme, pure white in the light one, and plain grays on both. Color means something: green writes, purple is a command, yellow is what to look at.
- **They paint their background.** `transparent_background` has no default any more: unset, the theme decides, and `catppuccin-mocha` and `high-contrast` keep the terminal's.

**What a user already has stays:**
- A `config.toml` with `theme` keeps that theme, and one with `transparent_background` keeps that too.
- A theme file wins over a built-in theme of the same name, and one without `inherits` still starts from `catppuccin-mocha`.
- Only someone who never chose a theme sees the new one. `theme = "catppuccin-mocha"` brings the old look back.

**Why:** with `true` as the default, the light theme would write dark text on a dark terminal, and nobody could tell a user who asked for a transparent background from one who never set it.

**Rejected:**
- The themes as Rust code, like the two older ones: a user could not copy one and change it.
- Starting a file without `inherits` from `ruvi-dark`: it would change the themes people already have.
- A `[theme]` table that follows the desktop's dark or light mode: nobody asked for it yet.
