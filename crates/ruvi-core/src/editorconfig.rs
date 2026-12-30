//! The lines of an `.editorconfig`: comments, `[pattern]` sections and
//! `key = value` settings. `editorconfig_glob.rs` matches the patterns.
//!
//! The file comes with the project: each line is read once, and only the
//! settings that Ruvi knows are kept.

use crate::editorconfig_glob::Target;

const BOM: char = '\u{feff}';
const COMMENT: [char; 2] = [';', '#'];

#[derive(Debug, PartialEq, Eq)]
enum Line<'a> {
    /// Empty, or a comment.
    Blank,
    Section(&'a str),
    /// A key and its value, neither of them empty.
    Setting(&'a str, &'a str),
    Invalid,
}

fn read_line(line: &str) -> Line<'_> {
    let mut line = line.trim_start();
    if line.starts_with(COMMENT) {
        return Line::Blank;
    }
    // A comment may follow a `]`.
    if let (Some(end), Some(comment)) = (line.rfind(']'), line.rfind(COMMENT))
        && comment > end
    {
        line = &line[..comment];
    }
    let line = line.trim_end();
    if line.is_empty() {
        return Line::Blank;
    }
    if let Some(pattern) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
        return if pattern.is_empty() {
            Line::Invalid
        } else {
            Line::Section(pattern)
        };
    }
    match line.split_once('=') {
        Some((key, value)) => {
            let (key, value) = (key.trim_end(), value.trim_start());
            if key.is_empty() || value.is_empty() {
                Line::Invalid
            } else {
                Line::Setting(key, value)
            }
        }
        None => Line::Invalid,
    }
}

fn lines(text: &str) -> impl Iterator<Item = Line<'_>> {
    let text = text.strip_prefix(BOM).unwrap_or(text);
    text.split_inclusive('\n').map(read_line)
}

/// Whether the file with `text` says it is the last one to look at, in the
/// lines before its first section. `None` when one of them is invalid: the
/// file then counts as none.
pub(crate) fn is_root(text: &str) -> Option<bool> {
    let mut root = false;
    for line in lines(text) {
        match line {
            Line::Blank => {}
            Line::Section(_) => break,
            Line::Setting(key, value) => {
                if key.eq_ignore_ascii_case("root")
                    && let Ok(said) = value.to_ascii_lowercase().parse()
                {
                    root = said;
                }
            }
            Line::Invalid => return None,
        }
    }
    Some(root)
}

/// The values of the settings that Ruvi knows, as they are written.
#[derive(Default)]
pub(crate) struct Settings<'a> {
    pub(crate) indent_style: Option<&'a str>,
    pub(crate) indent_size: Option<&'a str>,
    pub(crate) tab_width: Option<&'a str>,
    pub(crate) end_of_line: Option<&'a str>,
    pub(crate) charset: Option<&'a str>,
    pub(crate) trim_trailing_whitespace: Option<&'a str>,
    pub(crate) insert_final_newline: Option<&'a str>,
}

impl<'a> Settings<'a> {
    /// Adds what the sections of `text` that name `target` say. A later value
    /// takes the place of an earlier one.
    ///
    /// # Errors
    ///
    /// The number of the first invalid line.
    pub(crate) fn add(&mut self, text: &'a str, target: &Target) -> Result<(), usize> {
        let mut applies = false;
        for (index, line) in lines(text).enumerate() {
            match line {
                Line::Blank => {}
                Line::Section(pattern) => applies = target.matches(pattern),
                Line::Setting(key, value) if applies => self.set(key, value),
                Line::Setting(..) => {}
                Line::Invalid => return Err(index + 1),
            }
        }
        Ok(())
    }

    fn set(&mut self, key: &str, value: &'a str) {
        let slot = match key.to_lowercase().as_str() {
            "indent_style" => &mut self.indent_style,
            "indent_size" => &mut self.indent_size,
            "tab_width" => &mut self.tab_width,
            "end_of_line" => &mut self.end_of_line,
            "charset" => &mut self.charset,
            "trim_trailing_whitespace" => &mut self.trim_trailing_whitespace,
            "insert_final_newline" => &mut self.insert_final_newline,
            _ => return,
        };
        *slot = Some(value);
    }
}

#[cfg(test)]
#[path = "editorconfig_tests.rs"]
mod tests;
