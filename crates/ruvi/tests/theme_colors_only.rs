//! Rule (Rue, 2026-12-11): every color comes from the active theme.
//!
//! UI code never writes a color literal. Default values live only in the
//! built-in Catppuccin Mocha theme, and every `UiTheme` field can be set from a
//! theme file.

use std::fs;
use std::path::{Path, PathBuf};

fn workspace_crates() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// `Color::Rgb(<number>` or `Color::Indexed(<number>`: a color written in code.
fn has_color_literal(line: &str) -> bool {
    for marker in ["Color::Rgb(", "Color::Indexed("] {
        let mut rest = line;
        while let Some(pos) = rest.find(marker) {
            let after = rest[pos + marker.len()..].trim_start();
            if after.starts_with(|c: char| c.is_ascii_digit()) {
                return true;
            }
            rest = &rest[pos + marker.len()..];
        }
    }
    false
}

#[test]
fn colors_are_only_written_in_the_default_theme() {
    let mut files = Vec::new();
    for krate in [
        "ruvi",
        "ruvi-core",
        "ruvi-modal",
        "ruvi-tui",
        "ruvi-protocols",
    ] {
        rust_sources(&workspace_crates().join(krate).join("src"), &mut files);
    }
    assert_ne!(files, [] as [std::path::PathBuf; 0]);

    let mut offenders = Vec::new();
    for file in &files {
        // Unit tests kept in their own file may build any color, like
        // the inline `#[cfg(test)]` modules below.
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if name == "tests.rs" || name.ends_with("_tests.rs") {
            continue;
        }
        let text = fs::read_to_string(file).unwrap();
        let mut in_default_theme = false;
        for (i, line) in text.lines().enumerate() {
            if line.starts_with("#[cfg(test)]") {
                break; // unit tests may build any color
            }
            if line.contains("const fn catppuccin_mocha") || line.contains("const fn high_contrast")
            {
                in_default_theme = true;
            } else if in_default_theme && line == "    }" {
                in_default_theme = false;
            }
            let allowed = in_default_theme
                || line.starts_with("const CATPPUCCIN_MOCHA_")
                || line.starts_with("const HIGH_CONTRAST_");
            if !allowed && has_color_literal(line) {
                offenders.push(format!("{}:{}: {}", file.display(), i + 1, line.trim()));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "color literals outside the default theme (add a UiTheme key instead):\n{}",
        offenders.join("\n")
    );
}

#[test]
fn every_ui_theme_color_can_be_set_from_a_theme_file() {
    let ui_theme =
        fs::read_to_string(workspace_crates().join("ruvi-tui/src/ui/render/theme.rs")).unwrap();
    let theme_loader = [
        "ruvi/src/theme.rs",
        "ruvi/src/theme_boxes.rs",
        "ruvi/src/theme_color.rs",
        "ruvi/src/theme_debug.rs",
        "ruvi/src/theme_diagnostic.rs",
        "ruvi/src/theme_diff.rs",
        "ruvi/src/theme_git.rs",
        "ruvi/src/theme_inlay.rs",
        "ruvi/src/theme_file.rs",
        "ruvi/src/theme_plugin.rs",
        "ruvi/src/theme_load.rs",
        "ruvi/src/theme_search.rs",
        "ruvi/src/theme_tabline.rs",
    ]
    .map(|file| fs::read_to_string(workspace_crates().join(file)).unwrap())
    .concat();
    let start = ui_theme.find("pub struct UiTheme {").unwrap();
    let body = &ui_theme[start..start + ui_theme[start..].find("\n}").unwrap()];
    let fields: Vec<&str> = body
        .lines()
        .filter_map(|l| l.trim().strip_prefix("pub "))
        .filter_map(|l| l.split_once(':').map(|(name, _)| name))
        .filter(|name| !name.contains(' '))
        .collect();
    assert!(fields.len() > 40, "{fields:?}");
    let missing: Vec<&&str> = fields
        .iter()
        .filter(|f| {
            !theme_loader.contains(&format!("\"{f}\""))
                && !theme_loader.contains(&format!("theme.{f}"))
        })
        .collect();
    assert!(missing.is_empty(), "theme files cannot set: {missing:?}");
}
