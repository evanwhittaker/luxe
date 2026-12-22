//! ACP prompt — the editor's content blocks as the message luxe's other front-ends would send.
//!
//! A file mention becomes the words the TUI and the phone write for one (`` `path` lines 3–9 ``), so
//! the engine sees no new kind of input. luxe reads files with its own tools, so a file's text the
//! editor embeds is dropped rather than sent twice. What luxe can't read itself (a terminal
//! selection, diagnostics, an unsaved buffer) keeps a short name in place and its text after the
//! message.

use std::path::Path;

use agent_client_protocol_schema::v1::{ContentBlock, EmbeddedResourceResource};
use luxe_core::engine::ImageAttachment;

/// A prompt, ready for `Action::SubmitUserMessage`.
#[derive(Debug, Default, PartialEq)]
pub(super) struct UserMessage {
    pub(super) text: String,
    pub(super) images: Vec<ImageAttachment>,
}

/// The message `blocks` add up to, with paths under `root` written relative to it.
pub(super) fn to_message(blocks: &[ContentBlock], root: &Path) -> UserMessage {
    let mut message = UserMessage::default();
    let mut attached = Vec::new();
    for block in blocks {
        add_block(&mut message, &mut attached, block, root);
    }
    for body in attached {
        message.text.push_str("\n\n");
        message.text.push_str(&body);
    }
    message
}

/// Adds one block's words to `message`, and any text it carries to `attached`.
fn add_block(
    message: &mut UserMessage,
    attached: &mut Vec<String>,
    block: &ContentBlock,
    root: &Path,
) {
    match block {
        ContentBlock::Text(text) => message.text.push_str(&text.text),
        ContentBlock::Image(image) => message.images.push(ImageAttachment {
            data: image.data.clone(),
            mime: image.mime_type.clone(),
            name: None,
        }),
        ContentBlock::ResourceLink(link) => {
            message.text.push_str(&mention_words(&link.uri, &link.name, root));
        }
        ContentBlock::Resource(embedded) => {
            let (words, body) = embedded_mention(&embedded.resource, root);
            message.text.push_str(&words);
            attached.extend(body);
        }
        // Audio, and kinds newer than this schema: never offered in `initialize`
        _ => tracing::warn!("acp: ignoring a content block luxe didn't offer to take"),
    }
}

/// The words for an embedded mention, and its text as a fenced block when luxe can't read it
/// itself.
fn embedded_mention(resource: &EmbeddedResourceResource, root: &Path) -> (String, Option<String>) {
    let EmbeddedResourceResource::TextResourceContents(contents) = resource else {
        let uri = match resource {
            EmbeddedResourceResource::BlobResourceContents(contents) => contents.uri.as_str(),
            _ => "",
        };
        return (mention_words(uri, &editor_label(uri), root), None);
    };
    let words = mention_words(&contents.uri, &editor_label(&contents.uri), root);
    if contents.uri.starts_with("file:") {
        return (words, None);
    }
    let body = format!("{words}:\n{}", fenced(&contents.text));
    (words, Some(body))
}

/// How a mention reads in the message: a file as `` `path` ``, with its lines when the link names
/// them; a web address as itself; anything else (the editor's own kinds) by `name`.
fn mention_words(uri: &str, name: &str, root: &Path) -> String {
    if uri.starts_with("http://") || uri.starts_with("https://") {
        return uri.to_string();
    }
    if !uri.starts_with("file:") {
        return format!("`{name}`");
    }
    let (location, fragment) = uri.split_once('#').unwrap_or((uri, ""));
    let location = location.split_once('?').map_or(location, |(path, _)| path);
    let path = luxe_lsp::file_uri_to_path(location);
    let shown = path.strip_prefix(root).unwrap_or(&path);
    let shown = luxe_core::paths::display(shown);
    match line_range(fragment) {
        Some((first, last)) if first == last => format!("`{shown}` line {first}"),
        Some((first, last)) => format!("`{shown}` lines {first}–{last}"),
        None => format!("`{shown}`"),
    }
}

/// A short name for one of Zed's own mention kinds, from its address:
/// `zed:///agent/terminal-selection?lines=4` reads as `terminal selection`.
fn editor_label(uri: &str) -> String {
    let path = uri.split(['?', '#']).next().unwrap_or(uri);
    let kind = path.rsplit_once("/agent/").map_or(path, |(_, kind)| kind);
    let kind = kind.split('/').next().unwrap_or(kind);
    match kind {
        "" => "attachment".to_string(),
        kind => kind.replace('-', " "),
    }
}

/// The 1-based lines a Zed link fragment names: `L23:27` or `L23-27` for a range, `L23` for one.
fn line_range(fragment: &str) -> Option<(u32, u32)> {
    let lines = fragment.strip_prefix('L')?;
    let (first, last) = lines.split_once([':', '-']).unwrap_or((lines, lines));
    let last = last.strip_prefix('L').unwrap_or(last);
    let (first, last) = (first.parse().ok()?, last.parse().ok()?);
    Some(if first <= last { (first, last) } else { (last, first) })
}

/// `text` in a code fence longer than any backtick run inside it, so nothing in it can close it.
fn fenced(text: &str) -> String {
    let longest = text.split(|c| c != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat(longest.max(2) + 1);
    let newline = if text.ends_with('\n') { "" } else { "\n" };
    format!("{fence}\n{text}{newline}{fence}")
}

// Unix only: the cases are written with Unix `file://` paths
#[cfg(all(test, unix))]
mod tests;
