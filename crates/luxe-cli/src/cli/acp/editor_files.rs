//! Editor files — the text-file seam for a session whose editor holds the files.
//!
//! When the editor declares `fs.readTextFile` and `fs.writeTextFile`, a session's `read`, `edit`
//! and `write` go through it: a read returns the buffer's text with unsaved edits, and a write is
//! applied to the buffer, so the editor's review and follow features see the work.
//!
//! The editor answers a read of a path it has no project for with `resource_not_found`. Those, and
//! only those, fall back to the disk, and the path's writes go to the disk from then on: Zed refuses
//! the write with an internal error rather than `resource_not_found`, and `edit` and `write` always
//! read first. Any other error is the tool's error.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use agent_client_protocol_schema::v1::{
    ErrorCode, ReadTextFileRequest, ReadTextFileResponse, WriteTextFileRequest, CLIENT_METHOD_NAMES,
};
use luxe_core::text_files::{DiskTextFiles, EditorChanges, EditorWrites, TextFiles};

use super::rpc::Peer;

/// What the editor said it can do for files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct FsSupport {
    pub(super) read: bool,
    pub(super) write: bool,
}

/// Reads and writes through the editor, and through the disk for what it can't map.
pub(super) struct EditorFiles {
    peer: Peer,
    /// Set once the engine has said what the session is called, before any tool can run
    session_id: Arc<OnceLock<String>>,
    support: FsSupport,
    /// The files the editor took a write for, so luxe doesn't format them again
    written: EditorWrites,
    /// What each editor write replaced and wrote, for the diff on its card
    changes: EditorChanges,
    /// The text the editor last returned for each file, which is what a write then replaces
    last_read: std::sync::Mutex<std::collections::HashMap<PathBuf, String>>,
    /// Paths the editor said are outside its project, whose reads and writes use the disk
    outside: std::sync::Mutex<std::collections::HashSet<PathBuf>>,
}

impl std::fmt::Debug for EditorFiles {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("EditorFiles").field("session_id", &self.session_id.get()).finish()
    }
}

impl EditorFiles {
    /// A seam whose session id is filled in later, and the slot that fills it.
    ///
    /// The engine is built before its session has a name, and the seam has to exist to be handed to
    /// that build, so the name arrives afterwards through the slot.
    pub(super) fn new(peer: Peer, support: FsSupport) -> (Self, Arc<OnceLock<String>>) {
        let session_id = Arc::new(OnceLock::new());
        let seam = Self {
            peer,
            session_id: session_id.clone(),
            support,
            written: EditorWrites::default(),
            changes: EditorChanges::default(),
            last_read: std::sync::Mutex::default(),
            outside: std::sync::Mutex::default(),
        };
        (seam, session_id)
    }

    fn outside(&self) -> std::sync::MutexGuard<'_, std::collections::HashSet<PathBuf>> {
        self.outside.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn remember_read(&self, path: &Path, text: &str) {
        let mut last = self.last_read.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        last.insert(path.to_path_buf(), text.to_string());
    }

    /// Records a write as a change from the last text read, or from nothing for an unread file.
    ///
    /// `edit` and `write` read a file before they write it, so a file with no read is one the call
    /// created. The write is also the file's new last read, for the next change to it.
    fn record_change(&self, path: &Path, text: &str) {
        let mut last = self.last_read.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = last.insert(path.to_path_buf(), text.to_string());
        self.changes.record(path, old, text.to_string());
    }

    /// The text the editor served for `path`, or `NotFound` for a file that isn't there yet.
    ///
    /// Zed opens a project file that doesn't exist as an empty buffer and answers a read with `""`,
    /// and v1 has no way to say "new". An empty buffer with nothing on disk is that case: luxe calls
    /// it missing so `write` may create it, where it would otherwise refuse a blind overwrite. An
    /// empty file on disk, or any text, is a file.
    async fn served_text(&self, path: &Path, reply: serde_json::Value) -> io::Result<String> {
        let text = reply_text(reply)?;
        if text.is_empty() && !tokio::fs::try_exists(path).await.unwrap_or(true) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!("'{}' does not exist yet", path.display()),
            ));
        }
        self.remember_read(path, &text);
        Ok(text)
    }

    /// The session this seam serves, or an error when no tool should have been able to call yet.
    fn session(&self) -> io::Result<String> {
        self.session_id.get().cloned().ok_or_else(|| {
            io::Error::other("the editor session has no id yet, so its files can't be asked for")
        })
    }
}

#[async_trait::async_trait]
impl TextFiles for EditorFiles {
    async fn read_text(&self, path: &Path) -> io::Result<String> {
        if !self.support.read {
            return DiskTextFiles.read_text(path).await;
        }
        let request = ReadTextFileRequest::new(self.session()?, path);
        match self.peer.request(CLIENT_METHOD_NAMES.fs_read_text_file, request).await {
            Ok(reply) => self.served_text(path, reply).await,
            Err(error) if is_outside_project(&error) => {
                self.outside().insert(path.to_path_buf());
                DiskTextFiles.read_text(path).await
            }
            Err(error) => Err(io_error(path, &error)),
        }
    }

    fn editor_writes(&self) -> Option<EditorWrites> {
        Some(self.written.clone())
    }

    fn editor_changes(&self) -> Option<EditorChanges> {
        Some(self.changes.clone())
    }

    async fn write_text(&self, path: &Path, text: &str) -> io::Result<()> {
        if !self.support.write || self.outside().contains(path) {
            return DiskTextFiles.write_text(path, text).await;
        }
        let request = WriteTextFileRequest::new(self.session()?, path, text);
        match self.peer.request(CLIENT_METHOD_NAMES.fs_write_text_file, request).await {
            Ok(_) => {
                self.written.note(path);
                self.record_change(path, text);
                Ok(())
            }
            Err(error) if is_outside_project(&error) => DiskTextFiles.write_text(path, text).await,
            Err(error) => Err(io_error(path, &error)),
        }
    }
}

/// Whether the editor is saying it has no project for the path.
fn is_outside_project(error: &agent_client_protocol_schema::v1::Error) -> bool {
    error.code == ErrorCode::ResourceNotFound
}

fn reply_text(reply: serde_json::Value) -> io::Result<String> {
    serde_json::from_value::<ReadTextFileResponse>(reply).map(|response| response.content).map_err(
        |error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("the editor's reply to fs/read_text_file was unreadable: {error}"),
            )
        },
    )
}

/// The editor's error as one the tools word for the model.
fn io_error(path: &Path, error: &agent_client_protocol_schema::v1::Error) -> io::Error {
    let detail = error.data.as_ref().map(|data| format!(": {data}")).unwrap_or_default();
    let message =
        format!("the editor could not serve '{}' ({}{detail})", path.display(), error.message);
    io::Error::other(message)
}

#[cfg(test)]
mod tests;
