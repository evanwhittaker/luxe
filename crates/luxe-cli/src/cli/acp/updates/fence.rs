//! Fence — the language tag a card's output is fenced with, so the editor highlights it.
//!
//! Chosen the way the TUI's cards choose a highlighter: from what the tool is and what it was
//! asked, never from the output alone, except for a unified diff, which any tool can print.

use std::path::Path;

/// The fenced block for `text`, tagged for a call to `tool` with `path` as the file it read.
pub(super) fn fenced(tool: &str, path: Option<&str>, text: &str) -> String {
    let tag =
        if looks_like_diff(text.trim_end()) { "diff".to_string() } else { tag_for(tool, path) };
    fenced_as(&tag, text)
}

/// The fenced block for `text` under a language tag of the caller's choosing.
pub(super) fn fenced_as(tag: &str, text: &str) -> String {
    let text = text.trim_end();
    let fence = fence_for(text);
    format!("{fence}{tag}\n{text}\n{fence}")
}

/// Backticks enough that nothing in `text` can close the block: one more than its longest run, and
/// never fewer than three.
///
/// The text is a file or a command's output, so it can hold fences of its own (a README, a diff of
/// one). A fixed three would be ended by the first of them and the rest would render as prose.
fn fence_for(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    "`".repeat((longest + 1).max(3))
}

fn tag_for(tool: &str, path: Option<&str>) -> String {
    match tool {
        "bash" | "test" => "sh".into(),
        "read" => path.and_then(language_for).unwrap_or_default(),
        _ => String::new(),
    }
}

/// A file's language token: its extension, or its name when it has none (a `Makefile`), which is
/// what the TUI hands its highlighter.
fn language_for(path: &str) -> Option<String> {
    let path = Path::new(path.trim());
    path.extension()
        .or_else(|| path.file_name())
        .map(|token| token.to_string_lossy().to_lowercase())
        .filter(|token| !token.is_empty() && token.chars().all(is_tag_char))
}

/// A character a language tag can hold: a backtick fence's info string can't have a backtick, and
/// a space or newline would end the tag early.
fn is_tag_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '+' | '-' | '_' | '.' | '#')
}

/// Whether `text` opens like a patch: git's header, or a hunk, not just a line that starts with a
/// dash.
fn looks_like_diff(text: &str) -> bool {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default();
    first.starts_with("diff --git ")
        || first.starts_with("@@ ")
        || (first.starts_with("--- ") && lines.next().is_some_and(|l| l.starts_with("+++ ")))
}
