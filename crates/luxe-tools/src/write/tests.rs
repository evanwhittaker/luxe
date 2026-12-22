#![allow(clippy::unwrap_used)]

use super::*;
use std::sync::Arc;
use tokio::sync::{mpsc, watch};

fn test_context(tmp_dir: &std::path::Path) -> ToolContext {
    let (event_tx, _event_rx) = mpsc::channel(64);
    let (_cancel_tx, cancel_rx) = watch::channel(false);
    ToolContext {
        cwd: tmp_dir.to_path_buf(),
        session_id: "test-session".to_string(),
        cancelled: Arc::new(cancel_rx),
        event_tx,
        hook_ctx: None,
        question_broker: None,
        text_files: None,
    }
}

/// A written file that format-on-save then rewrote is shown as it now is.
#[tokio::test]
async fn a_reformatted_write_shows_the_file_as_it_is_now() {
    let dir = tempfile::tempdir().unwrap();
    let cx = crate::edit::tests::formatting_context(dir.path());
    let args = serde_json::json!({"path": "lib.rs", "content": "fn sub(a:i32) {}\n"});
    let result = WriteTool::new().run(args, &cx).await;
    let ContentBlock::Text(text) = &result.content[0] else { panic!("expected text") };
    assert!(text.starts_with("Created 'lib.rs'"), "named from the project: {text}");
    assert!(text.contains("Format-on-save then reformatted the file"), "{text}");
    assert!(text.contains("+1 fn sub(a: i32) {}") && !text.contains("a:i32"), "{text}");
}

/// Overwriting a script keeps it executable, as an editor's save does.
#[cfg(unix)]
#[tokio::test]
async fn an_overwritten_script_stays_executable() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("run.sh");
    std::fs::write(&script, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let args = serde_json::json!({"path": "run.sh", "content": "#!/bin/sh\necho hi\n"});
    let result = WriteTool::new().run(args, &test_context(dir.path())).await;
    assert!(!result.is_error, "{:?}", result.content);
    let mode = std::fs::metadata(&script).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o755, "still executable after the write");
}

#[tokio::test]
async fn write_tool_basic() {
    let tmp_dir_guard = tempfile::tempdir().expect("temp dir");
    let tmp_dir = tmp_dir_guard.path().to_path_buf();

    let tool = WriteTool::new();
    let cx = test_context(&tmp_dir);

    let args = json!({
        "path": "test.txt",
        "content": "Hello, World!"
    });
    let result = tool.run(args, &cx).await;

    assert!(!result.is_error);
    if let ContentBlock::Text(text) = &result.content[0] {
        assert!(text.contains("Created"));
        assert!(text.contains("test.txt"));
        assert!(text.contains("+1 Hello, World!"), "shows the numbered additions: {text}");
    } else {
        panic!("expected Text block");
    }

    // Verify file was written.
    let content = std::fs::read_to_string(tmp_dir.join("test.txt")).unwrap();
    assert_eq!(content, "Hello, World!");
}

#[tokio::test]
async fn write_tool_creates_parent_dirs() {
    let tmp_dir_guard = tempfile::tempdir().expect("temp dir");
    let tmp_dir = tmp_dir_guard.path().to_path_buf();

    let tool = WriteTool::new();
    let cx = test_context(&tmp_dir);

    let args = json!({
        "path": "subdir1/subdir2/test.txt",
        "content": "Nested content"
    });
    let result = tool.run(args, &cx).await;

    assert!(!result.is_error);

    // Verify file was written.
    let content = std::fs::read_to_string(tmp_dir.join("subdir1/subdir2/test.txt")).unwrap();
    assert_eq!(content, "Nested content");
}

#[tokio::test]
async fn write_tool_missing_path() {
    let tmp_dir_guard = tempfile::tempdir().expect("temp dir");
    let tmp_dir = tmp_dir_guard.path().to_path_buf();

    let tool = WriteTool::new();
    let cx = test_context(&tmp_dir);

    let args = json!({"content": "Hello"});
    let result = tool.run(args, &cx).await;

    assert!(result.is_error);
}

#[tokio::test]
async fn write_tool_missing_content() {
    let tmp_dir_guard = tempfile::tempdir().expect("temp dir");
    let tmp_dir = tmp_dir_guard.path().to_path_buf();

    let tool = WriteTool::new();
    let cx = test_context(&tmp_dir);

    let args = json!({"path": "test.txt"});
    let result = tool.run(args, &cx).await;

    assert!(result.is_error);
}

#[tokio::test]
async fn write_tool_overwrite() {
    let tmp_dir_guard = tempfile::tempdir().expect("temp dir");
    let tmp_dir = tmp_dir_guard.path().to_path_buf();

    let tool = WriteTool::new();
    let cx = test_context(&tmp_dir);

    // Write initial content.
    let args1 = json!({
        "path": "test.txt",
        "content": "Initial content"
    });
    let result1 = tool.run(args1, &cx).await;
    assert!(!result1.is_error);

    // Overwrite with new content.
    let args2 = json!({
        "path": "test.txt",
        "content": "Overwritten content"
    });
    let result2 = tool.run(args2, &cx).await;
    assert!(!result2.is_error);

    // Verify file was overwritten.
    let content = std::fs::read_to_string(tmp_dir.join("test.txt")).unwrap();
    assert_eq!(content, "Overwritten content");
}

/// `write` puts the file through the seam and nowhere else: the path exists only in the fake, the
/// guard sees it as an existing file, and nothing lands on disk.
///
/// Breaks if `write` goes back to `std::fs` or `fs_atomic` for the read of the old text, the
/// existence check or the write itself.
#[tokio::test]
async fn write_reads_and_writes_only_through_the_seam() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("buffer.rs");
    let fake = Arc::new(crate::fake_files::FakeFiles::with(&path, "old\r\ntext\r\n"));
    let mut cx = test_context(dir.path());
    cx.text_files = Some(fake.clone());
    let tracker = Arc::new(ReadTracker::new());
    let tool = WriteTool::new().with_tracker(tracker.clone());

    let blind = tool.run(serde_json::json!({"path": "buffer.rs", "content": "x"}), &cx).await;
    assert!(blind.is_error, "an existing seam file is guarded like a disk file");

    tracker.record_text("test-session", &path, "old\r\ntext\r\n");
    let args = serde_json::json!({"path": "buffer.rs", "content": "new\ntext\n"});
    let result = tool.run(args, &cx).await;
    assert!(!result.is_error, "{result:?}");

    assert_eq!(fake.get(&path).as_deref(), Some("new\r\ntext\r\n"), "line endings kept");
    assert!(!path.exists(), "nothing reached the disk");
    assert!(fake.calls().iter().any(|call| call.starts_with("write ")), "{:?}", fake.calls());
    let again = tool.run(serde_json::json!({"path": "buffer.rs", "content": "z"}), &cx).await;
    assert!(!again.is_error, "the write left a current record: {again:?}");
}

/// `target_paths` is the one `path` the tool writes, and none when it is missing.
///
/// Breaks if `write` starts to be read under a spelling it doesn't take.
#[test]
fn target_paths_are_the_one_path_write_takes() {
    assert_eq!(target_paths(&json!({ "path": "a.rs", "content": "x" })), vec!["a.rs".to_string()]);
    assert!(target_paths(&json!({ "file_path": "a.rs", "content": "x" })).is_empty());
}
