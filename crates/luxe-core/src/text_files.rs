//! text_files — the seam through which tools read and write a project's text files.
//!
//! `read`, `edit` and `write` go through [`TextFiles`] instead of `std::fs`, so a front-end that
//! owns the files (an editor holding unsaved buffers) can serve and receive them. [`DiskTextFiles`]
//! is the default and does exactly what the tools did before the seam existed.
//!
//! The seam is text only. An image read and a directory listing stay on disk: neither has an
//! editor-side equivalent, and routing bytes through a text interface would lose them.

use std::io;
use std::path::Path;

/// Reads and writes whole text files for the tools.
///
/// The tools await these inline inside a cancelable call, so an implementation that talks to
/// another process can simply await its reply: dropping the future is how a cancel reaches it.
#[async_trait::async_trait]
pub trait TextFiles: Send + Sync + std::fmt::Debug {
    /// The file's text.
    ///
    /// Errors keep their [`io::ErrorKind`]: `NotFound` for a missing file and `InvalidData` for
    /// bytes that are not UTF-8, because the tools word those two differently.
    async fn read_text(&self, path: &Path) -> io::Result<String>;

    /// Replace the file with `text`, creating it and any missing parent directories.
    ///
    /// The disk version keeps the file's permission bits and never lets a reader see half a file.
    async fn write_text(&self, path: &Path, text: &str) -> io::Result<()>;

    /// The writes this seam hands to an editor that formats them itself, for the hook that formats
    /// on save to leave alone. `None` (the default) is a seam that formats nothing.
    fn editor_writes(&self) -> Option<EditorWrites> {
        None
    }

    /// The before and after of each write this seam took, for a front-end that shows diffs. `None`
    /// (the default) is a seam that keeps none.
    fn editor_changes(&self) -> Option<EditorChanges> {
        None
    }
}

/// The files on disk, read and replaced the way the tools always have.
#[derive(Debug, Default, Clone, Copy)]
pub struct DiskTextFiles;

#[async_trait::async_trait]
impl TextFiles for DiskTextFiles {
    async fn read_text(&self, path: &Path) -> io::Result<String> {
        std::fs::read_to_string(path)
    }

    async fn write_text(&self, path: &Path, text: &str) -> io::Result<()> {
        crate::fs_atomic::replace_keeping_mode(path, text.as_bytes())
    }
}

/// The files an editor has written and formatted itself, noted by the seam and read by the hook
/// that formats on save.
///
/// A file lands here when the editor took the write, since the editor formats on save per its own
/// settings and luxe formatting it again would fight those. One note covers one change.
#[derive(Debug, Clone, Default)]
pub struct EditorWrites {
    paths: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<std::path::PathBuf>>>,
}

impl EditorWrites {
    /// Records that the editor has just written `path`.
    pub fn note(&self, path: &Path) {
        self.lock().insert(path.to_path_buf());
    }

    /// Whether the editor wrote `path` since the last call, forgetting it either way.
    pub fn take(&self, path: &Path) -> bool {
        self.lock().remove(path)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, std::collections::HashSet<std::path::PathBuf>> {
        // Every operation is one insert or remove, so a panic elsewhere left the set whole
        self.paths.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// What a seam last changed in each file: the text before and after, for a front-end that shows a
/// change as a diff.
///
/// Keyed by path, not by call: luxe runs one tool call at a time, so the latest change to a path is
/// the one the card being finished made.
#[derive(Debug, Clone, Default)]
pub struct EditorChanges {
    changes:
        std::sync::Arc<std::sync::Mutex<std::collections::HashMap<std::path::PathBuf, Change>>>,
}

/// One file's text before and after a write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The text before, or `None` for a file the write created.
    pub old: Option<String>,
    /// The text written.
    pub new: String,
}

impl EditorChanges {
    /// Records that `path` went from `old` to `new`, replacing any earlier change to it.
    pub fn record(&self, path: &Path, old: Option<String>, new: String) {
        self.lock().insert(path.to_path_buf(), Change { old, new });
    }

    /// The latest change to `path`, forgetting it.
    pub fn take(&self, path: &Path) -> Option<Change> {
        self.lock().remove(path)
    }

    fn lock(
        &self,
    ) -> std::sync::MutexGuard<'_, std::collections::HashMap<std::path::PathBuf, Change>> {
        // Every operation is one insert or remove, so a panic elsewhere left the map whole
        self.changes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The disk seam reads what is on disk and surfaces `NotFound` and `InvalidData` unchanged, so
    /// the tools' two special error messages keep firing.
    #[tokio::test]
    async fn disk_reads_text_and_keeps_error_kinds() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("a.txt");
        std::fs::write(&file, "héllo").expect("seed");
        assert_eq!(DiskTextFiles.read_text(&file).await.expect("read"), "héllo");

        let missing = DiskTextFiles.read_text(&dir.path().join("none")).await;
        assert_eq!(missing.expect_err("missing").kind(), io::ErrorKind::NotFound);

        std::fs::write(dir.path().join("bin"), [0xff, 0xfe, 0x00]).expect("seed binary");
        let binary = DiskTextFiles.read_text(&dir.path().join("bin")).await;
        assert_eq!(binary.expect_err("binary").kind(), io::ErrorKind::InvalidData);
    }

    /// A write replaces the file's text and keeps its permission bits.
    #[cfg(unix)]
    #[tokio::test]
    async fn disk_write_replaces_text_and_keeps_mode() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("run.sh");
        std::fs::write(&file, "old").expect("seed");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o750)).expect("chmod");

        DiskTextFiles.write_text(&file, "new").await.expect("write");
        assert_eq!(std::fs::read_to_string(&file).expect("read back"), "new");
        let mode = std::fs::metadata(&file).expect("meta").permissions().mode() & 0o777;
        assert_eq!(mode, 0o750);
    }

    /// The latest change to a path is the one taken, and taking it forgets it.
    #[test]
    fn a_change_is_the_latest_and_taken_once() {
        let changes = EditorChanges::default();
        let path = Path::new("/p/a.rs");
        changes.record(path, Some("1".into()), "2".into());
        changes.record(path, Some("2".into()), "3".into());
        let taken = changes.take(path).expect("recorded");
        assert_eq!(taken, Change { old: Some("2".into()), new: "3".into() });
        assert!(changes.take(path).is_none());
    }
}
