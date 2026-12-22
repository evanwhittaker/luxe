//! A fake [`TextFiles`] seam for tests: files live in memory and every call is logged.
//!
//! Used to show a tool reads and writes only through the seam: its paths need not exist on disk,
//! and a stray `std::fs` call would leave the map and the disk disagreeing.

use luxe_core::text_files::TextFiles;
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// In-memory files plus a log of what the tool asked for.
#[derive(Debug, Default)]
pub(crate) struct FakeFiles {
    files: Mutex<HashMap<PathBuf, String>>,
    log: Mutex<Vec<String>>,
}

impl FakeFiles {
    /// A fake holding one file.
    pub(crate) fn with(path: &Path, text: &str) -> Self {
        let fake = Self::default();
        fake.set(path, text);
        fake
    }

    /// Replace a file's text without logging, as an editor user typing would.
    pub(crate) fn set(&self, path: &Path, text: &str) {
        self.files.lock().unwrap().insert(path.to_path_buf(), text.to_string());
    }

    /// The text the fake holds for `path`.
    pub(crate) fn get(&self, path: &Path) -> Option<String> {
        self.files.lock().unwrap().get(path).cloned()
    }

    /// Every call made, as `read <path>` or `write <path>`.
    pub(crate) fn calls(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl TextFiles for FakeFiles {
    async fn read_text(&self, path: &Path) -> io::Result<String> {
        self.log.lock().unwrap().push(format!("read {}", path.display()));
        self.get(path).ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
    }

    async fn write_text(&self, path: &Path, text: &str) -> io::Result<()> {
        self.log.lock().unwrap().push(format!("write {}", path.display()));
        self.set(path, text);
        Ok(())
    }
}
