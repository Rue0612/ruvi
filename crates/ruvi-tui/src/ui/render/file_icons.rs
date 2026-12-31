//! The file icon palette: one color per file category.

use super::*;

/// File categories that get their own icon color in file explorers (like `nvim-web-devicons`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileIconKind {
    /// Any file without a more specific kind.
    Default,
    /// Rust sources and Cargo manifests.
    Rust,
    /// TOML, YAML, INI and similar config files.
    Config,
    /// Markdown and other prose documents.
    Markdown,
    /// JSON files.
    Json,
    /// Lockfiles.
    Lock,
    /// Shell scripts.
    Shell,
    /// Python sources.
    Python,
    /// Lua sources.
    Lua,
    /// JavaScript sources.
    JavaScript,
    /// TypeScript sources.
    TypeScript,
    /// HTML documents.
    Html,
    /// CSS/SCSS stylesheets.
    Css,
    /// C/C++ sources and headers.
    C,
    /// Go sources.
    Go,
    /// Nix expressions.
    Nix,
    /// Git metadata (`.gitignore`, `.gitattributes`, ...).
    Git,
    /// Raster and vector images.
    Image,
    /// Plain text and logs.
    Text,
    /// License files.
    License,
}

impl FileIconKind {
    /// Every kind, in declaration order.
    pub const ALL: [Self; 20] = [
        Self::Default,
        Self::Rust,
        Self::Config,
        Self::Markdown,
        Self::Json,
        Self::Lock,
        Self::Shell,
        Self::Python,
        Self::Lua,
        Self::JavaScript,
        Self::TypeScript,
        Self::Html,
        Self::Css,
        Self::C,
        Self::Go,
        Self::Nix,
        Self::Git,
        Self::Image,
        Self::Text,
        Self::License,
    ];

    /// Key used in a theme's `[file_icons]` table.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Rust => "rust",
            Self::Config => "config",
            Self::Markdown => "markdown",
            Self::Json => "json",
            Self::Lock => "lock",
            Self::Shell => "shell",
            Self::Python => "python",
            Self::Lua => "lua",
            Self::JavaScript => "javascript",
            Self::TypeScript => "typescript",
            Self::Html => "html",
            Self::Css => "css",
            Self::C => "c",
            Self::Go => "go",
            Self::Nix => "nix",
            Self::Git => "git",
            Self::Image => "image",
            Self::Text => "text",
            Self::License => "license",
        }
    }

    /// Parses a `[file_icons]` key.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }
}

/// Icon colors for every [`FileIconKind`], and for folders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileIconPalette {
    /// Colors indexed by the kind.
    kinds: [Color; FileIconKind::ALL.len()],
    /// Color of a folder's icon. `None` is the color of Normal mode.
    pub folder: Option<Color>,
}

impl FileIconPalette {
    /// Icon color for `kind`.
    #[must_use]
    pub const fn get(&self, kind: FileIconKind) -> Color {
        self.kinds[kind as usize]
    }

    /// Sets the icon color for `kind`.
    pub const fn set(&mut self, kind: FileIconKind, color: Color) {
        self.kinds[kind as usize] = color;
    }

    /// Catppuccin Mocha icon colors (as the `catppuccin/nvim` devicons integration uses them).
    #[must_use]
    pub const fn catppuccin_mocha() -> Self {
        const RED: Color = Color::Rgb(243, 139, 168);
        const MAROON: Color = Color::Rgb(235, 160, 172);
        const PEACH: Color = Color::Rgb(250, 179, 135);
        const YELLOW: Color = Color::Rgb(249, 226, 175);
        const GREEN: Color = Color::Rgb(166, 227, 161);
        const SKY: Color = Color::Rgb(137, 220, 235);
        const SAPPHIRE: Color = Color::Rgb(116, 199, 236);
        const BLUE: Color = Color::Rgb(137, 180, 250);
        const MAUVE: Color = Color::Rgb(203, 166, 247);
        const SUBTEXT0: Color = Color::Rgb(166, 173, 200);
        const OVERLAY1: Color = Color::Rgb(127, 132, 156);

        let mut p = Self {
            kinds: [SUBTEXT0; FileIconKind::ALL.len()],
            folder: None,
        };
        p.set(FileIconKind::Rust, PEACH);
        p.set(FileIconKind::Config, MAROON);
        p.set(FileIconKind::Markdown, SKY);
        p.set(FileIconKind::Json, YELLOW);
        p.set(FileIconKind::Lock, OVERLAY1);
        p.set(FileIconKind::Shell, GREEN);
        p.set(FileIconKind::Python, YELLOW);
        p.set(FileIconKind::Lua, BLUE);
        p.set(FileIconKind::JavaScript, YELLOW);
        p.set(FileIconKind::TypeScript, BLUE);
        p.set(FileIconKind::Html, PEACH);
        p.set(FileIconKind::Css, BLUE);
        p.set(FileIconKind::C, BLUE);
        p.set(FileIconKind::Go, SAPPHIRE);
        p.set(FileIconKind::Nix, SKY);
        p.set(FileIconKind::Git, RED);
        p.set(FileIconKind::Image, MAUVE);
        p.set(FileIconKind::Text, OVERLAY1);
        p.set(FileIconKind::License, YELLOW);
        p
    }

    /// High-contrast file explorer icon colors.
    #[must_use]
    pub const fn high_contrast() -> Self {
        const WHITE: Color = Color::Rgb(255, 255, 255);
        const YELLOW: Color = Color::Rgb(255, 240, 128);
        const GREEN: Color = Color::Rgb(166, 255, 178);
        const CYAN: Color = Color::Rgb(166, 248, 255);
        const BLUE: Color = Color::Rgb(204, 226, 255);
        const MAGENTA: Color = Color::Rgb(245, 212, 255);
        const ORANGE: Color = Color::Rgb(255, 220, 176);
        const CORAL: Color = Color::Rgb(255, 206, 214);

        let mut p = Self {
            kinds: [WHITE; FileIconKind::ALL.len()],
            folder: None,
        };
        p.set(FileIconKind::Rust, ORANGE);
        p.set(FileIconKind::Config, CORAL);
        p.set(FileIconKind::Markdown, CYAN);
        p.set(FileIconKind::Json, YELLOW);
        p.set(FileIconKind::Lock, WHITE);
        p.set(FileIconKind::Shell, GREEN);
        p.set(FileIconKind::Python, YELLOW);
        p.set(FileIconKind::Lua, BLUE);
        p.set(FileIconKind::JavaScript, YELLOW);
        p.set(FileIconKind::TypeScript, BLUE);
        p.set(FileIconKind::Html, ORANGE);
        p.set(FileIconKind::Css, BLUE);
        p.set(FileIconKind::C, BLUE);
        p.set(FileIconKind::Go, CYAN);
        p.set(FileIconKind::Nix, CYAN);
        p.set(FileIconKind::Git, CORAL);
        p.set(FileIconKind::Image, MAGENTA);
        p.set(FileIconKind::Text, WHITE);
        p.set(FileIconKind::License, YELLOW);
        p
    }
}
