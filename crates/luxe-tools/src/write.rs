//! `write` tool — write content to a file, creating parents as needed.
//!
//! Supports:
//! - Writing entire files (overwrite or create)
//! - Creating parent directories automatically
//! - Atomic writes (write to temp, then rename)

use async_trait::async_trait;
use luxe_core::read_tracker::{ReadStatus, ReadTracker};
use luxe_core::tool::guards::{CHANGED_ON_DISK, READ_BEFORE_WRITE};
use luxe_core::{ContentBlock, Tool, ToolContext, ToolResultData, ToolSchema};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;
use tracing::{debug, warn};

/// JSON-schema for the write tool arguments.
fn write_schema() -> ToolSchema {
    ToolSchema {
        name: "write".to_string(),
        description: "Write a whole file, creating parent directories as needed. Best for NEW \
                      files; for targeted changes to an existing file use `edit`. Overwriting an \
                      existing file requires having `read` it in this luxe run (and it not \
                      having changed since) so you don't clobber content you never saw."
            .to_string(),
        parameters: json!({
            "type": "object",
            "properties": {
                "path": {
                    "type": "string",
                    "description": "Path to the file to write (relative to cwd)"
                },
                "content": {
                    "type": "string",
                    "description": "Content to write to the file"
                }
            },
            "required": ["path", "content"]
        }),
    }
}

/// The `write` tool implementation.
#[derive(Default)]
pub struct WriteTool {
    /// Shared read tracker enforcing read-before-overwrite for existing files (skipped when absent).
    tracker: Option<Arc<ReadTracker>>,
}

impl WriteTool {
    /// Create a new write tool instance.
    pub fn new() -> Self {
        Self { tracker: None }
    }

    /// Attach the shared read tracker so overwriting an existing file requires a prior read.
    pub fn with_tracker(mut self, tracker: Arc<ReadTracker>) -> Self {
        self.tracker = Some(tracker);
        self
    }
}

/// The file a `write` call with `args` writes, or none when it names no path.
pub fn target_paths(args: &serde_json::Value) -> Vec<String> {
    args.get("path").and_then(|path| path.as_str()).map(String::from).into_iter().collect()
}

/// What the seam held at a path before this write.
struct Previous {
    /// Whether a file was there, even one that is not text
    existed: bool,
    /// Its text, when it is readable as text
    text: Option<String>,
}

impl Previous {
    /// Asks the seam once. A read that fails for any reason but `NotFound` means something is
    /// there (a binary file, a permission error): the overwrite guard must still apply to it.
    async fn read(files: &dyn luxe_core::text_files::TextFiles, path: &Path) -> Self {
        match files.read_text(path).await {
            Ok(text) => Self { existed: true, text: Some(text) },
            Err(error) => {
                Self { existed: error.kind() != std::io::ErrorKind::NotFound, text: None }
            }
        }
    }
}

impl WriteTool {
    /// The blind-overwrite guard, when a tracker is wired.
    ///
    /// Creating a NEW file is always fine, but overwriting an EXISTING file wholesale requires
    /// having read it first (and it not having changed since) so the model doesn't clobber content
    /// it never saw. `edit` is the right tool for targeted changes; this catches accidental
    /// full-file overwrites.
    fn check_blind_overwrite(
        &self,
        cx: &ToolContext,
        full_path: &Path,
        shown: &str,
        previous: &Previous,
    ) -> Result<(), ToolResultData> {
        let Some(tracker) = &self.tracker else { return Ok(()) };
        if !previous.existed {
            return Ok(());
        }
        match tracker.status_text(&cx.session_id, full_path, previous.text.as_deref()) {
            ReadStatus::Unseen => Err(ToolResultData::error(format!(
                "Error: '{shown}' exists and has no read on record for this luxe run \
                 ({READ_BEFORE_WRITE}), so overwriting it would be blind. \
                 The record is per process, so a resumed session starts empty \
                 even where the transcript shows an earlier read. Read it (or \
                 use `edit` for a targeted change), then retry — nothing was \
                 written."
            ))),
            ReadStatus::Stale => Err(ToolResultData::error(format!(
                "Error: '{shown}' {CHANGED_ON_DISK} you last read it (a formatter, \
                 another tool, or an external edit). Re-read it, then retry the \
                 write — nothing was written."
            ))),
            ReadStatus::Current => Ok(()),
        }
    }

    /// What happens once the bytes are down: format-on-save and diagnostics, the fingerprint, and
    /// the reply.
    async fn after_write(
        &self,
        cx: &ToolContext,
        full_path: &Path,
        content: &str,
        existed: bool,
    ) -> ToolResultData {
        // format-on-save and diagnostics run here, before the fingerprint below
        let injected = cx.file_changed(full_path, "write").await;

        // Format-on-save may have rewritten it; show what is there now
        let now = cx.files().read_text(full_path).await.ok();
        let formatted = now.clone().filter(|now| *now != *content);

        // Record what the seam serves now so a subsequent edit/write isn't blocked. A file the
        // seam cannot serve back falls to the disk stat, as before.
        if let Some(tracker) = &self.tracker {
            match &now {
                Some(text) => tracker.record_text(&cx.session_id, full_path, text),
                None => tracker.record(&cx.session_id, full_path),
            }
        }

        // Show the written content as an all-additions block (the TUI colorizes it) so a
        // write reads like the edit diff rather than an opaque byte count.
        let verb = if existed { "Overwrote" } else { "Created" };
        let preview = crate::diff_preview::added_lines(formatted.as_deref().unwrap_or(content));
        let note = if formatted.is_some() {
            "\n  Format-on-save then reformatted the file; the lines below are as it is now."
        } else {
            ""
        };
        let mut result = vec![ContentBlock::Text(format!(
            "{verb} '{}' ({} bytes){note}\n\n{preview}",
            luxe_core::paths::display(full_path.strip_prefix(&cx.cwd).unwrap_or(full_path)),
            content.len()
        ))];
        if let Some(context) = injected {
            result.push(ContentBlock::Text(format!("\n--- Diagnostics ---\n{context}")));
        }
        ToolResultData { content: result, is_error: false }
    }
}

#[async_trait]
impl Tool for WriteTool {
    fn name(&self) -> &str {
        "write"
    }

    fn schema(&self) -> ToolSchema {
        write_schema()
    }

    async fn run(&self, args: serde_json::Value, cx: &ToolContext) -> ToolResultData {
        let path_str = match args.get("path").and_then(|v| v.as_str()) {
            Some(s) => s,
            None => {
                return ToolResultData::error("Error: 'path' argument is required");
            }
        };

        let content = match args.get("content").and_then(|v| v.as_str()) {
            Some(s) => s,
            None => {
                return ToolResultData::error("Error: 'content' argument is required");
            }
        };

        let full_path = cx.cwd.join(&*luxe_core::paths::native(path_str));
        let files = cx.files();

        // One read answers three questions: did the file exist, what are its line endings, and is
        // the record of it still current
        let previous = Previous::read(&*files, &full_path).await;
        if let Err(refusal) = self.check_blind_overwrite(cx, &full_path, path_str, &previous) {
            return refusal;
        }
        let existed = previous.existed;
        debug!(path = %full_path.display(), "writing file");

        // Keep the file's own line endings. A Windows checkout is CRLF and the model writes LF, so
        // a straight overwrite would silently convert every line in the file.
        let content = match &previous.text {
            Some(previous) => std::borrow::Cow::Owned(crate::line_endings::normalize(
                content,
                crate::line_endings::detect(previous),
            )),
            None => std::borrow::Cow::Borrowed(content),
        };

        match files.write_text(&full_path, &content).await {
            Ok(()) => {
                debug!(path = %full_path.display(), "file written successfully");
                self.after_write(cx, &full_path, &content, existed).await
            }
            Err(e) => {
                warn!(path = %full_path.display(), error = %e, "failed to write file");
                ToolResultData::error(format!(
                    "Error writing file '{}': {}",
                    luxe_core::paths::display(&full_path),
                    e
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests;
