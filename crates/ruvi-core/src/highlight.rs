//! Theme-facing syntax highlight groups.
//!
//! Tree-sitter queries use open-ended capture names (`function.method`,
//! `text.title`, ...). The renderer only needs a small, fixed palette, so
//! captures are folded into [`HighlightGroup`]s here. This module does not
//! depend on Tree-sitter, so `ruvi-tui` can use it in every build.

/// Highlight spans of one buffer row: `(start_byte, end_byte, group)` with
/// byte offsets relative to the start of the row.
pub type RowHighlights = Vec<(usize, usize, HighlightGroup)>;

/// A syntax color slot that themes assign a style to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HighlightGroup {
    /// Comments and doc comments.
    Comment,
    /// Keywords, conditionals, loops, storage modifiers.
    Keyword,
    /// Operators such as `+`, `=>`, `&&`.
    Operator,
    /// Brackets and delimiters.
    Punctuation,
    /// Special punctuation (interpolation markers, attribute `#`).
    PunctuationSpecial,
    /// String and character literals.
    String,
    /// Escape sequences inside strings.
    Escape,
    /// Special strings (regexes, keys, symbols).
    StringSpecial,
    /// Numeric literals.
    Number,
    /// Constants and booleans.
    Constant,
    /// Built-in constants (`true`, `None`, `nil`).
    ConstantBuiltin,
    /// Function and method names.
    Function,
    /// Built-in functions.
    FunctionBuiltin,
    /// Macros and preprocessor directives.
    Macro,
    /// Type names.
    Type,
    /// Built-in types (`u8`, `int`).
    TypeBuiltin,
    /// Constructors.
    Constructor,
    /// Enum variants (`None`, `Kind::Small`).
    EnumVariant,
    /// Plain variables (usually left in the default color).
    Variable,
    /// Built-in variables (`self`, `this`).
    VariableBuiltin,
    /// Function parameters.
    Parameter,
    /// Struct fields and object properties.
    Property,
    /// Attributes and annotations.
    Attribute,
    /// The word `derive` in an attribute.
    AttributeDerive,
    /// Labels and lifetimes.
    Label,
    /// Modules and namespaces.
    Module,
    /// Markup tags (HTML).
    Tag,
    /// Invalid or unmatched markup tags.
    TagError,
    /// Markup headings.
    Heading,
    /// Bold markup.
    Strong,
    /// Italic markup.
    Emphasis,
    /// Links and URLs.
    Link,
    /// Inline code and code blocks in markup.
    Raw,
    /// Added lines in diffs.
    DiffPlus,
    /// Removed lines in diffs.
    DiffMinus,
}

impl HighlightGroup {
    /// Every group, in declaration order.
    pub const ALL: [Self; 35] = [
        Self::Comment,
        Self::Keyword,
        Self::Operator,
        Self::Punctuation,
        Self::PunctuationSpecial,
        Self::String,
        Self::Escape,
        Self::StringSpecial,
        Self::Number,
        Self::Constant,
        Self::ConstantBuiltin,
        Self::Function,
        Self::FunctionBuiltin,
        Self::Macro,
        Self::Type,
        Self::TypeBuiltin,
        Self::Constructor,
        Self::EnumVariant,
        Self::Variable,
        Self::VariableBuiltin,
        Self::Parameter,
        Self::Property,
        Self::Attribute,
        Self::AttributeDerive,
        Self::Label,
        Self::Module,
        Self::Tag,
        Self::TagError,
        Self::Heading,
        Self::Strong,
        Self::Emphasis,
        Self::Link,
        Self::Raw,
        Self::DiffPlus,
        Self::DiffMinus,
    ];

    /// Stable `snake_case` name used as the key in theme files.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Comment => "comment",
            Self::Keyword => "keyword",
            Self::Operator => "operator",
            Self::Punctuation => "punctuation",
            Self::PunctuationSpecial => "punctuation_special",
            Self::String => "string",
            Self::Escape => "escape",
            Self::StringSpecial => "string_special",
            Self::Number => "number",
            Self::Constant => "constant",
            Self::ConstantBuiltin => "constant_builtin",
            Self::Function => "function",
            Self::FunctionBuiltin => "function_builtin",
            Self::Macro => "macro",
            Self::Type => "type",
            Self::TypeBuiltin => "type_builtin",
            Self::Constructor => "constructor",
            Self::EnumVariant => "enum_variant",
            Self::Variable => "variable",
            Self::VariableBuiltin => "variable_builtin",
            Self::Parameter => "parameter",
            Self::Property => "property",
            Self::Attribute => "attribute",
            Self::AttributeDerive => "attribute_derive",
            Self::Label => "label",
            Self::Module => "module",
            Self::Tag => "tag",
            Self::TagError => "tag_error",
            Self::Heading => "heading",
            Self::Strong => "strong",
            Self::Emphasis => "emphasis",
            Self::Link => "link",
            Self::Raw => "raw",
            Self::DiffPlus => "diff_plus",
            Self::DiffMinus => "diff_minus",
        }
    }

    /// Looks a group up by its [`HighlightGroup::name`].
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.name() == name)
    }

    /// The group whose color this one has in a theme that doesn't set it.
    #[must_use]
    pub const fn fallback(self) -> Option<Self> {
        match self {
            Self::EnumVariant => Some(Self::Constructor),
            Self::AttributeDerive => Some(Self::Attribute),
            _ => None,
        }
    }

    /// Whether a name the grammar gave this group takes `server`, what the
    /// language server says it is. Comments and attributes keep their own
    /// colors, and so does a built-in name or a constant that the server
    /// calls by the plainer word. What looks like a constructor can only turn
    /// out to be a variant (decisions 0125 and 0159).
    pub(crate) const fn yields_to(self, server: Self) -> bool {
        if matches!(self, Self::Constructor) {
            return matches!(server, Self::EnumVariant);
        }
        !matches!(
            (self, server),
            (Self::Comment | Self::Attribute | Self::AttributeDerive, _)
                | (Self::FunctionBuiltin, Self::Function)
                | (Self::TypeBuiltin, Self::Type)
                | (
                    Self::VariableBuiltin | Self::Constant | Self::ConstantBuiltin,
                    Self::Variable
                )
        )
    }

    /// Maps a Tree-sitter capture name (e.g. `function.method.call`) to a group.
    ///
    /// The most specific known prefix wins. Returns `None` for captures that
    /// keep the default text color (such as `@none` or `@embedded`) and for
    /// those that say nothing about color (such as `@spell`).
    #[must_use]
    pub fn from_capture(capture: &str) -> Option<Self> {
        Self::known_capture(capture).flatten()
    }

    /// Whether a capture decides a color, even if it is the default text color.
    #[cfg(feature = "treesitter")]
    pub(crate) fn is_known(capture: &str) -> bool {
        Self::known_capture(capture).is_some()
    }

    /// `Some(None)` means "known capture, no color"; `None` means "says nothing about color".
    #[expect(
        clippy::option_option,
        reason = "the two levels mean different things, see above"
    )]
    fn known_capture(capture: &str) -> Option<Option<Self>> {
        let mut prefix = capture;
        loop {
            if let Some(group) = Self::exact_capture(prefix) {
                return Some(group);
            }
            prefix = &prefix[..prefix.rfind('.')?];
        }
    }

    /// `Some(None)` means "known capture, no color"; `None` means "unknown, try a shorter prefix".
    #[expect(
        clippy::option_option,
        reason = "the two levels mean different things, see above"
    )]
    fn exact_capture(capture: &str) -> Option<Option<Self>> {
        let group = match capture {
            "none" | "embedded" => return Some(None),
            "comment" => Self::Comment,
            "keyword" | "conditional" | "repeat" | "include" | "exception" | "storageclass"
            | "keyword.function" | "keyword.return" | "keyword.operator" => Self::Keyword,
            "operator" => Self::Operator,
            "punctuation" | "delimiter" => Self::Punctuation,
            "punctuation.special" => Self::PunctuationSpecial,
            "string" | "character" => Self::String,
            "escape" | "string.escape" => Self::Escape,
            "string.special" | "string.regex" | "string.regexp" | "symbol" => Self::StringSpecial,
            "number" | "float" | "constant.numeric" => Self::Number,
            "constant" | "boolean" => Self::Constant,
            "constant.builtin" => Self::ConstantBuiltin,
            "function" | "method" => Self::Function,
            "function.builtin" => Self::FunctionBuiltin,
            "function.macro" | "macro" | "preproc" | "function.special" => Self::Macro,
            "type" => Self::Type,
            "type.builtin" => Self::TypeBuiltin,
            "constructor" => Self::Constructor,
            "type.enum.variant" => Self::EnumVariant,
            "variable" => Self::Variable,
            "variable.builtin" => Self::VariableBuiltin,
            "parameter" | "variable.parameter" => Self::Parameter,
            "property" | "field" | "variable.member" => Self::Property,
            "attribute" | "tag.attribute" => Self::Attribute,
            "attribute.derive" => Self::AttributeDerive,
            "label" => Self::Label,
            "module" | "namespace" => Self::Module,
            "tag" => Self::Tag,
            "tag.error" => Self::TagError,
            "text.title" | "markup.heading" => Self::Heading,
            "text.strong" | "markup.strong" => Self::Strong,
            "text.emphasis" | "markup.italic" => Self::Emphasis,
            "text.uri" | "text.reference" | "markup.link" => Self::Link,
            "text.literal" | "markup.raw" => Self::Raw,
            "diff.plus" => Self::DiffPlus,
            "diff.minus" => Self::DiffMinus,
            _ => return None,
        };
        Some(Some(group))
    }
}

#[cfg(test)]
mod tests {
    use super::HighlightGroup;

    #[test]
    fn names_round_trip_and_are_unique() {
        for group in HighlightGroup::ALL {
            assert_eq!(HighlightGroup::from_name(group.name()), Some(group));
        }
    }

    #[test]
    fn maps_captures_by_most_specific_prefix() {
        let cases = [
            ("keyword", Some(HighlightGroup::Keyword)),
            ("keyword.return", Some(HighlightGroup::Keyword)),
            ("function.method.call", Some(HighlightGroup::Function)),
            ("function.macro", Some(HighlightGroup::Macro)),
            ("function.builtin", Some(HighlightGroup::FunctionBuiltin)),
            ("string.escape", Some(HighlightGroup::Escape)),
            ("string.special.key", Some(HighlightGroup::StringSpecial)),
            ("comment.documentation", Some(HighlightGroup::Comment)),
            ("punctuation.bracket", Some(HighlightGroup::Punctuation)),
            ("text.title", Some(HighlightGroup::Heading)),
            ("none", None),
            ("embedded", None),
            ("totally.unknown", None),
            ("spell", None),
        ];
        for (capture, expected) in cases {
            assert_eq!(HighlightGroup::from_capture(capture), expected, "{capture}");
        }
    }
}
