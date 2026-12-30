# 0125. Enum variants and `derive` have their own colors

Accepted, 2026-12-30. Adds to [0124](./0124-the-last-pattern-colors-a-word.md).

**Decision:** a theme's `[syntax]` table has two more groups, which only Rust uses for now.
- **`enum_variant`:** `None`, `Kind::Small`, and the names inside an `enum`. It follows `constructor`.
- **`attribute_derive`:** the word `derive`. It follows `attribute`.

A theme that leaves one out has the color of the group it follows. A theme that sets only the followed group also drops its parent theme's color for the other one, as `word_bg` already does with `visual_bg`.

The `#` and an attribute's name need no group of their own: both are `attribute`. The brackets are `punctuation`, and the traits that `derive` names stay `constructor`.

**Why:** Rue chose a theme where a variant, a type, a constant and a text never look alike, and where `derive` stands apart from other attributes.

**Limits:** a grammar's tree only has names, so Ruvi goes by uppercase letters and by what comes before the name.
- An associated constant with a single capital letter, or a type inside a trait's type (`Outer::Inner`, used as a value), looks like a variant.
- A variant in capitals (`Kind::IO`) looks like a constant where it is used.
- A variant brought in with `use Kind::*` and used alone looks like a constructor, except `Some`, `None`, `Ok` and `Err`.
- `derive` inside `cfg_attr` looks like any other attribute.

**Rejected:**
- Ask the language server for each name's kind: exact, but the colors would come late and change while the file loads.
- Shorter names, `variant` and `derive`: they say less to who reads the theme's file.
