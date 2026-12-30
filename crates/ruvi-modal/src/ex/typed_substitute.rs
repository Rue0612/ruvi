//! A `:s` command that isn't finished, as the preview needs it.

use ruvi_core::editor::TypedSubstitute;

use super::range::parse_leading_range;
use super::{
    LineRange, SubstituteSpec, is_valid_sub_delimiter, parse_substitute_flags,
    scan_delimited_segment, substitute_args,
};

/// What was typed of a `:s` command, from its first delimiter on.
pub(crate) struct Typing {
    pub(crate) spec: SubstituteSpec,
    /// Whether the pattern is closed, so that a replacement follows.
    pub(crate) pattern_closed: bool,
    /// Whether the replacement is closed too.
    pub(crate) replacement_closed: bool,
}

impl Typing {
    /// Whether to show the new text. Before the first letter of it the lines
    /// still show what was found, unless it was closed as empty.
    pub(crate) fn replaces(&self) -> bool {
        self.replacement_closed || !self.spec.replacement.is_empty()
    }

    /// Only for the preview: a pattern that is being typed finds every match,
    /// and puts each back as it is.
    pub(crate) fn previewed(&self) -> SubstituteSpec {
        let mut spec = self.spec.clone();
        if !self.replaces() {
            "&".clone_into(&mut spec.replacement);
        }
        if !self.pattern_closed {
            spec.flags.global = true;
        }
        spec
    }

    /// The command as the screen shows it. An empty pattern is the last one
    /// looked for.
    pub(crate) fn shown(&self, last_search: Option<&str>, hints: bool) -> TypedSubstitute {
        let Self { spec, .. } = self;
        let last = last_search.filter(|_| self.pattern_closed && spec.pattern.is_empty());
        TypedSubstitute {
            find: last.unwrap_or(&spec.pattern).to_owned(),
            with: self.pattern_closed.then(|| spec.replacement.clone()),
            replaces: self.replaces(),
            counted: false,
            whole_file: spec.range == Some(LineRange::WholeBuffer),
            every_match: spec.flags.global,
            ask_first: spec.flags.confirm,
            any_case: spec.flags.case_insensitive,
            hints,
        }
    }
}

/// Reads an unfinished `:s` command (`%s/fo`, `%s/foo/ba`). `None` before its
/// first delimiter, and for flags that don't exist.
pub(crate) fn typing_substitute(cmdline: &str) -> Option<Typing> {
    let body = cmdline.trim_start();
    let body = body.strip_prefix(':').unwrap_or(body).trim_start();
    let (range, after_range) = parse_leading_range(body).ok()?;
    let args = substitute_args(after_range.trim_start())?.trim_start();
    let delim = args.chars().next().filter(|&c| is_valid_sub_delimiter(c))?;
    let after = &args[delim.len_utf8()..];
    let (pattern, after, pattern_closed) = scan_delimited_segment(after, delim);
    let (replacement, after, replacement_closed) = scan_delimited_segment(after, delim);
    let flags = after.split_once('|').map_or(after, |(flags, _)| flags);
    let spec = SubstituteSpec {
        range,
        pattern,
        replacement,
        flags: parse_substitute_flags(flags.trim()).ok()?,
    };
    Some(Typing {
        spec,
        pattern_closed,
        replacement_closed,
    })
}

/// Parses an incomplete `:substitute` command line for `inccommand=split` live preview
/// (e.g. `:%s/foo/bar` without a closing `/`).
///
/// Returns `None` until at least the pattern delimiter and separator before replacement
/// are present (e.g. `%s/foo/` or `%s/foo/bar`).
#[must_use]
pub fn parse_live_substitute(cmdline: &str) -> Option<SubstituteSpec> {
    let typing = typing_substitute(cmdline)?;
    typing.pattern_closed.then_some(typing.spec)
}
