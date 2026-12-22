use super::*;
use serde_json::{json, Value};

fn parsed(text: &str) -> Result<Value, String> {
    serde_json::from_str(&plain(text)?).map_err(|error| error.to_string())
}

/// Line and block comments are read as nothing, as Zed reads them.
#[test]
fn comments_are_ignored() {
    let text = "{\n  // a line\n  \"a\": 1, /* a block */ \"b\": 2\n}";
    assert_eq!(parsed(text).expect("parses"), json!({ "a": 1, "b": 2 }));
}

/// A comma after the last item is allowed, in objects and arrays alike, however it's spaced.
#[test]
fn trailing_commas_are_allowed() {
    assert_eq!(parsed("{ \"a\": [1, 2,\n ], }").expect("parses"), json!({ "a": [1, 2] }));
}

/// What looks like a comment or a trailing comma inside a string is the string's own: a URL's
/// `//`, a `/*` in a glob, and a `,}` typed in text. Breaks if the reader ignores string bounds.
#[test]
fn a_string_is_left_alone() {
    let text = r#"{ "url": "https://x.dev/a", "glob": "a/*.rs", "odd": ",}", "q": "say \"//\"" }"#;
    let value = parsed(text).expect("parses");
    assert_eq!(value["url"], "https://x.dev/a");
    assert_eq!(value["glob"], "a/*.rs");
    assert_eq!(value["odd"], ",}");
    assert_eq!(value["q"], "say \"//\"");
}

/// What strict JSON refuses stays refused: a missing comma, a bare key, a comma with nothing
/// either side. The reader widens JSON by two things only.
#[test]
fn only_comments_and_trailing_commas_are_widened() {
    assert!(parsed("{ \"a\": 1 \"b\": 2 }").is_err());
    assert!(parsed("{ a: 1 }").is_err());
    assert!(parsed("{ , }").is_err());
    assert!(parsed("[,]").is_err());
}

/// A comment that never ends, or a string that never ends, is an error naming the problem, not a
/// silent pass that hides the rest of the file.
#[test]
fn an_unclosed_comment_or_string_is_reported() {
    assert!(plain("{ /* never closed }").expect_err("unclosed").contains("never closed"));
    assert!(plain("{ \"never closed }").expect_err("unclosed").contains("never closed"));
}

/// Blanking keeps every line where it was, so an error's line number points at the example.
#[test]
fn lines_stay_where_they_were() {
    let text = "{\n  // one\n  /* two\n  three */\n  \"a\": oops\n}";
    let error = parsed(text).expect_err("not json");
    assert!(error.contains("line 5"), "{error}");
}
