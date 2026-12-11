//! File type icons shared by the file tree and the statusline.

use super::render::FileIconKind;

/// Nerd Font glyph and color kind for a file named `name` (special names first, then extension).
#[must_use]
pub fn file_icon(name: &str) -> (&'static str, FileIconKind) {
    const RUST: &str = "\u{e7a8}";
    const TOML: &str = "\u{e6b2}";
    let lower = name.to_ascii_lowercase();
    let special = match lower.as_str() {
        "cargo.toml" | "rust-toolchain" | "rust-toolchain.toml" => Some((RUST, FileIconKind::Rust)),
        "cargo.lock" => Some(("\u{f023}", FileIconKind::Lock)),
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitkeep" => {
            Some(("\u{f1d3}", FileIconKind::Git))
        }
        "license" | "license.md" | "license.txt" | "license-mit" | "license-apache" | "copying" => {
            Some(("\u{e60a}", FileIconKind::License))
        }
        "makefile" | "justfile" | "dockerfile" | ".editorconfig" | ".env" => {
            Some(("\u{e615}", FileIconKind::Config))
        }
        _ => None,
    };
    if let Some(icon) = special {
        return icon;
    }
    let ext = lower
        .rsplit_once('.')
        .map_or("", |(stem, ext)| if stem.is_empty() { "" } else { ext });
    match ext {
        "rs" => (RUST, FileIconKind::Rust),
        "toml" => (TOML, FileIconKind::Config),
        "yaml" | "yml" | "ini" | "conf" | "cfg" => ("\u{e615}", FileIconKind::Config),
        "md" | "markdown" | "mdx" | "rst" => ("\u{e73e}", FileIconKind::Markdown),
        "json" | "jsonc" | "json5" => ("\u{e60b}", FileIconKind::Json),
        "lock" => ("\u{f023}", FileIconKind::Lock),
        "sh" | "bash" | "zsh" | "fish" => ("\u{e795}", FileIconKind::Shell),
        "py" | "pyi" => ("\u{e606}", FileIconKind::Python),
        "lua" => ("\u{e620}", FileIconKind::Lua),
        "js" | "mjs" | "cjs" | "jsx" => ("\u{e74e}", FileIconKind::JavaScript),
        "ts" | "mts" | "cts" | "tsx" => ("\u{e628}", FileIconKind::TypeScript),
        "html" | "htm" => ("\u{e736}", FileIconKind::Html),
        "css" | "scss" | "sass" => ("\u{e749}", FileIconKind::Css),
        "c" | "h" => ("\u{e61e}", FileIconKind::C),
        "cpp" | "cc" | "cxx" | "hpp" | "hh" => ("\u{e61d}", FileIconKind::C),
        "go" => ("\u{e627}", FileIconKind::Go),
        "nix" => ("\u{f313}", FileIconKind::Nix),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "ico" | "bmp" => {
            ("\u{f1c5}", FileIconKind::Image)
        }
        "txt" | "log" => ("\u{f15c}", FileIconKind::Text),
        _ => ("\u{f15b}", FileIconKind::Default),
    }
}
