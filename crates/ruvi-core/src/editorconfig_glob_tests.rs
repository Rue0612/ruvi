use std::path::Path;

use super::Target;

fn matches(pattern: &str, path: &str) -> bool {
    Target::new(Path::new(path)).matches(pattern)
}

#[test]
fn patterns_name_the_files_that_the_format_says() {
    for (pattern, yes, no) in [
        ("*", &["a.rs", "d/a.rs"][..], &[][..]),
        ("*.rs", &["a.rs", "d/e/a.rs"], &["a.r", "a.rss", "rs"]),
        ("a.rs", &["a.rs", "d/a.rs"], &["ba.rs", "a.rs/b"]),
        ("/a.rs", &["a.rs"], &["d/a.rs"]),
        ("d/*.rs", &["d/a.rs"], &["a.rs", "d/e/a.rs", "e/d/a.rs"]),
        ("d/**.rs", &["d/a.rs", "d/e/a.rs"], &["a.rs"]),
        (
            "d/**/a.rs",
            &["d/a.rs", "d/e/f/a.rs"],
            &["da.rs", "d/ba.rs"],
        ),
        ("**/d/**", &["d/a", "e/d/f/a"], &["a", "ed/a"]),
        ("a?.c", &["ab.c"], &["a.c", "abb.c", "a/.c"]),
        ("a/*/b", &["a/x/b"], &["a/b", "a/x/y/b"]),
        ("*.{js,ts}", &["a.js", "d/a.ts"], &["a.{js,ts}", "a.jsts"]),
        ("{a,b{c,d}}.x", &["a.x", "bc.x", "bd.x"], &["b.x", "ac.x"]),
        ("{a,}.x", &["a.x", ".x"], &["b.x"]),
        ("{a.x}", &["{a.x}"], &["a.x"]),
        ("{a,b", &["{a,b"], &["a", "b"]),
        ("a,b}", &["a,b}"], &["a"]),
        ("[ab].c", &["a.c", "b.c"], &["c.c", "ab.c"]),
        ("[!ab].c", &["c.c"], &["a.c", ".c"]),
        ("[a-c0].c", &["b.c", "0.c"], &["d.c", "-.c"]),
        ("[a-].c", &["a.c", "-.c"], &["b.c"]),
        ("a[/b].c", &["a[/b].c"], &["a/.c", "ab.c"]),
        ("[a.c", &["[a.c"], &["a.c"]),
        (
            "{3..12}.x",
            &["3.x", "7.x", "12.x"],
            &["2.x", "13.x", "07.x", "3..12.x"],
        ),
        ("{-2..2}.x", &["-2.x", "0.x", "2.x"], &["-3.x", "3.x"]),
        (r"\*.{a\,b,c\}}", &["*.a,b", "*.c}"], &["x.a,b", "*.b"]),
        ("d/", &["d/a"], &["d/e/a", "a"]),
        ("ç?.é", &["d/çã.é"], &["çé"]),
    ] {
        for path in yes {
            assert!(matches(pattern, path), "[{pattern}] names {path}");
        }
        for path in no {
            assert!(!matches(pattern, path), "[{pattern}] doesn't name {path}");
        }
    }
}

#[test]
fn groups_inside_too_many_others_match_nothing() {
    let deep = |depth: usize| format!("{}b{}", "{a,".repeat(depth), "}".repeat(depth));
    assert!(matches(&deep(30), "b"));
    assert!(!matches(&deep(100_000), "b"));
}
