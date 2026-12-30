//! What a Rust file has at its top and in its modules: its tests, and the
//! modules it keeps in other files. It reads only as much of the language as
//! that takes, so it also works in a file that doesn't compile yet.

/// A test function.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TestFn {
    /// The modules of this file it is in, then its name.
    pub(super) path: Vec<String>,
    /// 0-based rows, from its first attribute to its last line.
    pub(super) first: usize,
    pub(super) last: usize,
}

/// A `mod name;`, whose code is in another file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct FileModule {
    /// The modules of this file it is in, then its name.
    pub(super) path: Vec<String>,
    /// What `#[path = "…"]` says.
    pub(super) file: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct RustCode {
    pub(super) tests: Vec<TestFn>,
    pub(super) modules: Vec<FileModule>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token<'a> {
    Word(&'a str),
    Text(&'a str),
    Sign(char),
}

/// Splits code into words, texts and signs. Comments and spaces are left out.
struct Tokens<'a> {
    rest: &'a str,
    row: usize,
}

fn is_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

impl<'a> Tokens<'a> {
    /// Takes the next `len` bytes.
    fn cut(&mut self, len: usize) -> &'a str {
        let (taken, rest) = self.rest.split_at(len);
        self.row += taken.matches('\n').count();
        self.rest = rest;
        taken
    }

    fn skip_block_comment(&mut self) {
        let mut depth = 0_usize;
        loop {
            let next = match (self.rest.find("/*"), self.rest.find("*/")) {
                (Some(open), Some(close)) if open < close => {
                    depth += 1;
                    open
                }
                (_, Some(close)) => {
                    depth -= 1;
                    close
                }
                _ => self.rest.len(),
            };
            self.cut((next + 2).min(self.rest.len()));
            if depth == 0 || self.rest.is_empty() {
                return;
            }
        }
    }

    /// The text after its opening quote, up to the closing one.
    fn quoted(&mut self, quote: char) -> &'a str {
        let mut escaped = false;
        let end = self.rest.char_indices().find(|&(_, ch)| {
            let ends = ch == quote && !escaped;
            escaped = ch == '\\' && !escaped;
            ends
        });
        let end = end.map_or(self.rest.len(), |(at, _)| at);
        let text = self.cut(end);
        self.cut(quote.len_utf8().min(self.rest.len()));
        text
    }

    /// A text as in `r#"…"#`, if one starts here.
    fn raw(&mut self) -> Option<&'a str> {
        let marks = self.rest.len() - self.rest.trim_start_matches('#').len();
        if !self.rest[marks..].starts_with('"') {
            return None;
        }
        self.cut(marks + 1);
        let close = format!("\"{}", "#".repeat(marks));
        let end = self.rest.find(&close).unwrap_or(self.rest.len());
        let text = self.cut(end);
        self.cut(close.len().min(self.rest.len()));
        Some(text)
    }

    /// What follows a `'`: a character, or the name of a lifetime.
    fn skip_character(&mut self) {
        let mut chars = self.rest.chars();
        let (first, second) = (chars.next(), chars.next());
        if first == Some('\\') || second == Some('\'') {
            self.quoted('\'');
        }
    }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = (usize, Token<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let spaces = self.rest.len() - self.rest.trim_start().len();
            self.cut(spaces);
            if self.rest.starts_with("//") {
                self.cut(self.rest.find('\n').unwrap_or(self.rest.len()));
            } else if self.rest.starts_with("/*") {
                self.skip_block_comment();
            } else {
                break;
            }
        }
        let row = self.row;
        let first = self.rest.chars().next()?;
        if is_word(first) {
            let end = self.rest.find(|ch| !is_word(ch));
            let word = self.cut(end.unwrap_or(self.rest.len()));
            let raw = matches!(word, "r" | "br" | "cr");
            if raw && let Some(text) = self.raw() {
                return Some((row, Token::Text(text)));
            }
            return Some((row, Token::Word(word)));
        }
        self.cut(first.len_utf8());
        let token = match first {
            '"' => Token::Text(self.quoted('"')),
            '\'' => {
                self.skip_character();
                Token::Sign('\'')
            }
            sign => Token::Sign(sign),
        };
        Some((row, token))
    }
}

/// What came before an item.
#[derive(Default)]
struct Attributes {
    first: Option<usize>,
    test: bool,
    file: Option<String>,
}

impl Attributes {
    /// Reads one, after its `#[`: `test`, `tokio::test(…)` or `path = "…"`.
    fn read(&mut self, row: usize, tokens: &mut Tokens<'_>) {
        self.first.get_or_insert(row);
        let mut depth = 1_usize;
        let mut name = "";
        let mut in_name = true;
        for (_, token) in tokens {
            match token {
                Token::Sign('[' | '(' | '{') => depth += 1,
                Token::Sign(']' | ')' | '}') => depth -= 1,
                Token::Word(word) if in_name => name = word,
                Token::Text(text) if name == "path" && depth == 1 => {
                    self.file = Some(text.to_owned());
                }
                _ => {}
            }
            in_name &= matches!(token, Token::Word(_) | Token::Sign(':'));
            if depth == 0 {
                break;
            }
        }
        self.test |= name == "test";
    }
}

/// What a `{` opened.
enum Block {
    Module,
    /// The index of a test in the found ones.
    Test(usize),
    Other,
}

/// Reads the code of a file.
pub(super) fn read(code: &str) -> RustCode {
    let mut found = RustCode::default();
    let mut tokens = Tokens { rest: code, row: 0 };
    let mut attributes = Attributes::default();
    let mut names: Vec<String> = Vec::new();
    let mut blocks = Vec::new();
    // The kind and the name of the item whose `{` or `;` is to come.
    let mut item: Option<(&str, &str)> = None;
    let mut before = "";
    let path = |names: &[String], name: &str| {
        let mut path = names.to_vec();
        path.push(name.to_owned());
        path
    };
    while let Some((row, token)) = tokens.next() {
        match token {
            Token::Sign('#') => {
                // `#![…]` is about what it is in.
                if tokens.rest.starts_with('[') {
                    tokens.cut(1);
                    attributes.read(row, &mut tokens);
                }
            }
            Token::Word(word) => {
                if matches!(before, "mod" | "fn") && item.is_none() {
                    item = Some((before, word));
                }
                before = word;
                continue;
            }
            Token::Sign('{') => {
                let about = std::mem::take(&mut attributes);
                blocks.push(match item.take() {
                    Some(("mod", name)) => {
                        names.push(name.to_owned());
                        Block::Module
                    }
                    Some((_, name)) if about.test => {
                        found.tests.push(TestFn {
                            path: path(&names, name),
                            first: about.first.unwrap_or(row),
                            last: usize::MAX,
                        });
                        Block::Test(found.tests.len() - 1)
                    }
                    _ => Block::Other,
                });
            }
            Token::Sign('}') => {
                match blocks.pop() {
                    Some(Block::Module) => drop(names.pop()),
                    Some(Block::Test(at)) => found.tests[at].last = row,
                    _ => {}
                }
                (attributes, item) = (Attributes::default(), None);
            }
            Token::Sign(';') => {
                let about = std::mem::take(&mut attributes);
                if let Some(("mod", name)) = item.take() {
                    found.modules.push(FileModule {
                        path: path(&names, name),
                        file: about.file,
                    });
                }
            }
            Token::Text(_) | Token::Sign(_) => {}
        }
        before = "";
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: &str = r##"//! fn no() { "{"
#![allow(dead_code)]
mod other;
#[path = "far/away.rs"]
mod named;

/* a /* nested */ { */
fn open(c: char) -> bool { c == '{' || c == '\'' || "\"{" == r#"{"# }

struct Life<'a>(&'a str);

#[cfg(test)]
mod tests {
    use super::*;
    mod deep;

    #[test]
    #[should_panic(expected = "}")]
    fn first() {
        let f = |fn_: u8| { fn_ };
    }

    /// Text.
    #[tokio::test(flavor = "multi_thread")]
    async fn second() -> Result<(), ()> {
        fn helper() {}
        Ok(())
    }

    fn helper(a: [u8; 2]) {}
}

#[test]
fn last() {}
"##;

    #[test]
    fn finds_the_tests_and_where_they_are() {
        let tests = read(CODE).tests;
        let found: Vec<_> = tests.iter().map(|test| test.path.join("::")).collect();
        assert_eq!(found, ["tests::first", "tests::second", "last"]);
        let rows: Vec<_> = tests.iter().map(|test| (test.first, test.last)).collect();
        let row = |text: &str| CODE.lines().position(|line| line.contains(text)).unwrap();
        assert_eq!(rows[0], (row("#[test]"), row("fn first") + 2));
        assert_eq!(rows[1], (row("#[tokio"), row("fn second") + 3));
        assert_eq!(rows[2], (row("fn last") - 1, row("fn last")));
    }

    #[test]
    fn finds_the_modules_of_other_files() {
        let modules = read(CODE).modules;
        let module = |path: &[&str], file: Option<&str>| FileModule {
            path: path.iter().map(|&name| name.to_owned()).collect(),
            file: file.map(str::to_owned),
        };
        let expected = [
            module(&["other"], None),
            module(&["named"], Some("far/away.rs")),
            module(&["tests", "deep"], None),
        ];
        assert_eq!(modules, expected);
    }

    #[test]
    fn code_that_ends_too_soon_is_read_to_its_end() {
        for code in [
            "#[test]\nfn a() { \"",
            "/* ",
            "r#\"",
            "'\\",
            "#[test",
            "}}",
            "fn",
        ] {
            let _ = read(code);
        }
        let open = read("#[test]\nfn a() { let x = (");
        assert_eq!(open.tests[0].last, usize::MAX);
    }
}
