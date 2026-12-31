use super::*;

#[test]
fn a_name_is_found_at_the_cursor_or_after_it() {
    let line = "see src/main.rs:12:5, then (lib.rs) or ./a-b.txt. Done";
    for (at, name, number) in [
        ("src", "src/main.rs", Some(12)),
        ("ain.rs", "src/main.rs", Some(12)),
        (" src", "src/main.rs", Some(12)),
        ("(lib", "lib.rs", None),
        ("./a-b", "./a-b.txt", None),
        (". Done", "./a-b.txt", None),
    ] {
        let named = named_file(line, line.find(at).unwrap()).unwrap();
        assert_eq!((named.name.as_str(), named.line), (name, number), "{at}");
    }
    assert_eq!(named_file("(  )", 0), None);
    assert_eq!(named_file("", 0), None);
}

#[test]
fn a_line_number_has_many_forms() {
    for text in [":12", "(12)", " line 12", " @ 12", ": 12:3"] {
        assert_eq!(number_after(text), Some(12), "{text}");
    }
    for text in ["", " and 12", ": x", ":99999999999999999999999"] {
        assert_eq!(number_after(text), None, "{text}");
    }
}
