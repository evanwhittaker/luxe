use super::*;
use serde_json::json;

const ROOT: &str = "/work/app";

/// Blocks as JSON, in the shape the editor sends them (`session/prompt` → `prompt`).
fn message(blocks: serde_json::Value) -> UserMessage {
    let blocks: Vec<ContentBlock> = serde_json::from_value(blocks).expect("valid content blocks");
    to_message(&blocks, Path::new(ROOT))
}

#[test]
fn text_blocks_join_into_one_message() {
    let said = message(json!([
        { "type": "text", "text": "fix " },
        { "type": "text", "text": "the build" },
    ]));
    assert_eq!(said, UserMessage { text: "fix the build".into(), images: vec![] });
}

/// Zed's selection link: `file://` plus `#L<first>:<last>`, 1-based (`MentionUri::to_uri`).
#[test]
fn a_selection_link_reads_as_the_tui_writes_it() {
    let said = message(json!([
        { "type": "text", "text": "why does " },
        { "type": "resource_link", "uri": "file:///work/app/src/main.rs#L12:18", "name": "main.rs (12:18)" },
        { "type": "text", "text": " panic?" },
    ]));
    assert_eq!(said.text, "why does `src/main.rs` lines 12–18 panic?");
}

#[test]
fn a_one_line_selection_names_one_line() {
    let said = message(json!([
        { "type": "resource_link", "uri": "file:///work/app/src/main.rs#L7:7", "name": "main.rs" },
        { "type": "resource_link", "uri": "file:///work/app/src/lib.rs#L9", "name": "lib.rs" },
    ]));
    assert_eq!(said.text, "`src/main.rs` line 7`src/lib.rs` line 9");
}

/// A symbol mention carries `?symbol=`, which isn't part of the path.
#[test]
fn a_symbol_link_drops_its_query() {
    let said = message(json!([
        { "type": "resource_link", "uri": "file:///work/app/src/lib.rs?symbol=run#L3:9", "name": "run" },
    ]));
    assert_eq!(said.text, "`src/lib.rs` lines 3–9");
}

#[test]
fn a_file_outside_the_project_keeps_its_full_path() {
    let said = message(json!([
        { "type": "resource_link", "uri": "file:///etc/hosts", "name": "hosts" },
    ]));
    assert_eq!(said.text, "`/etc/hosts`");
}

#[test]
fn an_escaped_path_reads_unescaped() {
    let said = message(json!([
        { "type": "resource_link", "uri": "file:///work/app/my%20notes.md", "name": "my notes.md" },
    ]));
    assert_eq!(said.text, "`my notes.md`");
}

/// luxe reads files itself, so the text Zed embeds for one isn't sent a second time.
#[test]
fn an_embedded_file_is_its_path_without_its_text() {
    let said = message(json!([
        { "type": "text", "text": "see " },
        { "type": "resource", "resource": {
            "uri": "file:///work/app/src/main.rs#L2:3", "mimeType": "text/x-rust", "text": "fn main() {}\n" } },
    ]));
    assert_eq!(said.text, "see `src/main.rs` lines 2–3");
}

/// A terminal selection exists nowhere luxe can read, so its text comes along.
#[test]
fn an_embedded_terminal_selection_is_attached_after_the_message() {
    let said = message(json!([
        { "type": "text", "text": "what failed in " },
        { "type": "resource", "resource": {
            "uri": "zed:///agent/terminal-selection?lines=2", "text": "error: boom\nexit 1" } },
        { "type": "text", "text": "?" },
    ]));
    let expected = "what failed in `terminal selection`?\n\n`terminal selection`:\n```\nerror: boom\nexit 1\n```";
    assert_eq!(said.text, expected);
}

#[test]
fn an_attachment_with_backticks_gets_a_longer_fence() {
    assert_eq!(fenced("a ``` b"), "````\na ``` b\n````");
    assert_eq!(fenced("plain\n"), "```\nplain\n```");
}

#[test]
fn a_web_link_reads_as_its_address() {
    let said = message(json!([
        { "type": "resource_link", "uri": "https://example.com/a", "name": "example.com" },
    ]));
    assert_eq!(said.text, "https://example.com/a");
}

#[test]
fn an_image_becomes_an_attachment() {
    let said = message(json!([
        { "type": "text", "text": "this" },
        { "type": "image", "data": "iVBORw0KGgo=", "mimeType": "image/png" },
    ]));
    let image =
        ImageAttachment { data: "iVBORw0KGgo=".into(), mime: "image/png".into(), name: None };
    assert_eq!(said, UserMessage { text: "this".into(), images: vec![image] });
}

#[test]
fn line_fragments_in_every_spelling_zed_reads() {
    assert_eq!(line_range("L4:9"), Some((4, 9)));
    assert_eq!(line_range("L4-9"), Some((4, 9)));
    assert_eq!(line_range("L4-L9"), Some((4, 9)));
    assert_eq!(line_range("L9:4"), Some((4, 9)));
    assert_eq!(line_range("L4"), Some((4, 4)));
    assert_eq!(line_range(""), None);
    assert_eq!(line_range("section-2"), None);
    assert_eq!(line_range("Lx:3"), None);
}

#[test]
fn editor_kinds_read_by_name() {
    assert_eq!(editor_label("zed:///agent/diagnostics?include_warnings=true"), "diagnostics");
    assert_eq!(editor_label("zed:///agent/untitled-buffer#L1:10"), "untitled buffer");
    assert_eq!(editor_label("zed:///agent/thread/abc?name=Old"), "thread");
}
