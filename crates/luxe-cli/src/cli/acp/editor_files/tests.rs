use super::*;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, BufReader, DuplexStream, Lines};
use tokio::sync::mpsc;

use super::super::rpc::{read_input, Incoming};

type Output = Lines<BufReader<DuplexStream>>;

const BOTH: FsSupport = FsSupport { read: true, write: true };

/// A seam on a peer, and the editor's end of what the peer writes.
fn connect(support: FsSupport) -> (Arc<EditorFiles>, Peer, Output) {
    let (agent, editor) = tokio::io::duplex(1 << 16);
    let (peer, _writer) = Peer::spawn(agent);
    let (files, session) = EditorFiles::new(peer.clone(), support);
    session.set("s1".to_string()).expect("set once");
    let files = Arc::new(files);
    (files, peer, BufReader::new(editor).lines())
}

async fn sent(output: &mut Output) -> Value {
    let line = output.next_line().await.expect("readable").expect("a line");
    serde_json::from_str(&line).expect("one JSON message per line")
}

/// Feeds the editor's reply to `request`, as the reader would.
async fn answer(peer: &Peer, request: &Value, outcome: Value) {
    let mut frame = json!({ "jsonrpc": "2.0", "id": request["id"] });
    frame.as_object_mut().expect("object").extend(outcome.as_object().expect("object").clone());
    let (incoming, _server): (mpsc::Sender<Incoming>, _) = mpsc::channel(1);
    read_input(format!("{frame}\n").as_bytes(), peer, incoming).await;
}

/// A read goes out as `fs/read_text_file` in the shape Zed reads, and the text that comes back is
/// the file's, unsaved edits included.
///
/// Breaks if the method name, `sessionId` or the absolute `path` is spelled differently.
#[tokio::test]
async fn a_read_is_an_fs_read_text_file_request_and_returns_the_editors_text() {
    let (files, peer, mut output) = connect(BOTH);
    let reading = tokio::spawn(async move { files.read_text(Path::new("/work/app/a.rs")).await });
    let request = sent(&mut output).await;
    assert_eq!(request["method"], "fs/read_text_file");
    assert_eq!(request["params"], json!({ "sessionId": "s1", "path": "/work/app/a.rs" }));
    answer(&peer, &request, json!({ "result": { "content": "fn unsaved() {}\n" } })).await;
    assert_eq!(reading.await.expect("joined").expect("text"), "fn unsaved() {}\n");
}

/// A write goes out as `fs/write_text_file` carrying the full new text.
///
/// Breaks if the content is sent as a diff or the method is spelled differently.
#[tokio::test]
async fn a_write_is_an_fs_write_text_file_request_with_the_full_text() {
    let (files, peer, mut output) = connect(BOTH);
    let writing = tokio::spawn(async move {
        files.write_text(Path::new("/work/app/a.rs"), "fn new() {}\n").await
    });
    let request = sent(&mut output).await;
    assert_eq!(request["method"], "fs/write_text_file");
    let expected =
        json!({ "sessionId": "s1", "path": "/work/app/a.rs", "content": "fn new() {}\n" });
    assert_eq!(request["params"], expected);
    answer(&peer, &request, json!({ "result": null })).await;
    writing.await.expect("joined").expect("written");
}

/// `resource_not_found`, which Zed answers for a path outside its projects, falls back to the disk
/// for a read and for a write, and nothing else does.
///
/// Breaks if the fallback is on every error (a real failure would be hidden) or on none (a file
/// outside the project could not be read).
#[tokio::test]
async fn only_resource_not_found_falls_back_to_the_disk() {
    let dir = tempfile::tempdir().expect("temp dir");
    let outside = dir.path().join("outside.txt");
    std::fs::write(&outside, "on disk").expect("seed");
    let (files, peer, mut output) = connect(BOTH);

    let reading = tokio::spawn({
        let (files, outside) = (files.clone(), outside.clone());
        async move { files.read_text(&outside).await }
    });
    let request = sent(&mut output).await;
    let not_found = json!({ "error": { "code": -32002, "message": "Resource not found" } });
    answer(&peer, &request, not_found.clone()).await;
    assert_eq!(reading.await.expect("joined").expect("disk text"), "on disk");

    // A path not read first, so the write is still put to the editor
    let unread = dir.path().join("unread.txt");
    let writing = tokio::spawn({
        let (files, unread) = (files.clone(), unread.clone());
        async move { files.write_text(&unread, "written to disk").await }
    });
    let request = sent(&mut output).await;
    assert_eq!(request["method"], "fs/write_text_file");
    answer(&peer, &request, not_found).await;
    writing.await.expect("joined").expect("disk write");
    assert_eq!(std::fs::read_to_string(&unread).expect("read back"), "written to disk");

    let failing = tokio::spawn(async move { files.read_text(&outside).await });
    let request = sent(&mut output).await;
    let internal = json!({ "error": { "code": -32603, "message": "Internal error" } });
    answer(&peer, &request, internal).await;
    let error = failing.await.expect("joined").expect_err("a real failure is the tool's error");
    assert!(error.to_string().contains("could not serve"), "{error}");
}

/// A path the editor said is outside its project on the read is written to the disk without asking
/// it. Zed refuses that write with an internal error (`anyhow!("invalid path")` in
/// `acp_thread::write_text_file`), not `resource_not_found`, so asking would fail the write.
///
/// Breaks if the write goes to the editor anyway: nobody answers here, so it times out.
#[tokio::test]
async fn a_path_read_from_the_disk_is_written_to_the_disk_without_asking() {
    let dir = tempfile::tempdir().expect("temp dir");
    let outside = dir.path().join("outside.txt");
    std::fs::write(&outside, "on disk").expect("seed");
    let (files, peer, mut output) = connect(BOTH);

    let reading = tokio::spawn({
        let (files, outside) = (files.clone(), outside.clone());
        async move { files.read_text(&outside).await }
    });
    let request = sent(&mut output).await;
    let not_found = json!({ "error": { "code": -32002, "message": "Resource not found" } });
    answer(&peer, &request, not_found).await;
    assert_eq!(reading.await.expect("joined").expect("disk text"), "on disk");

    let writing = files.write_text(&outside, "written to disk");
    let written = tokio::time::timeout(std::time::Duration::from_secs(2), writing).await;
    written.expect("the editor wasn't asked").expect("disk write");
    assert_eq!(std::fs::read_to_string(&outside).expect("read back"), "written to disk");
}

/// A capability the editor didn't declare is never asked for: that direction uses the disk.
///
/// Breaks if the seam asks the editor for what it said it can't do.
#[tokio::test]
async fn an_undeclared_direction_uses_the_disk_without_asking() {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("a.txt");
    std::fs::write(&file, "disk").expect("seed");
    let (files, peer, mut output) = connect(FsSupport { read: false, write: true });
    assert_eq!(files.read_text(&file).await.expect("disk read"), "disk");
    drop((files, peer));
    // Every sender gone, so the writer ends and the stream closes: nothing was queued before it
    assert!(output.next_line().await.expect("readable").is_none(), "nothing was sent");
}

/// A call before the session has its id is an error, not a request with an empty `sessionId`.
///
/// Breaks if the seam sends a request it cannot name the session for.
#[tokio::test]
async fn a_call_before_the_session_has_an_id_is_an_error_and_sends_nothing() {
    let (agent, editor) = tokio::io::duplex(1 << 16);
    let (peer, _writer) = Peer::spawn(agent);
    let (files, _slot) = EditorFiles::new(peer.clone(), BOTH);
    let error = files.read_text(Path::new("/work/app/a.rs")).await.expect_err("no id yet");
    assert!(error.to_string().contains("no id yet"), "{error}");
    drop((files, peer));
    assert!(BufReader::new(editor).lines().next_line().await.expect("readable").is_none());
}

/// A write the editor took is noted for the hook that formats on save, so luxe doesn't format over
/// the editor's own formatting; a write that fell back to the disk is not, since luxe must format
/// that one.
///
/// Breaks if every write is noted (disk writes would go unformatted) or none (the editor's files
/// would be formatted twice).
#[tokio::test]
async fn only_a_write_the_editor_took_is_noted_as_the_editors() {
    let dir = tempfile::tempdir().expect("temp dir");
    let outside = dir.path().join("outside.txt");
    let inside = Path::new("/work/app/a.rs");
    let (files, peer, mut output) = connect(BOTH);
    let notes = files.editor_writes().expect("the editor's seam exposes its ledger");

    let writing = tokio::spawn({
        let files = files.clone();
        async move { files.write_text(inside, "x").await }
    });
    let request = sent(&mut output).await;
    answer(&peer, &request, json!({ "result": null })).await;
    writing.await.expect("joined").expect("written");
    assert!(notes.take(inside), "the editor took this write");

    let writing = tokio::spawn({
        let (files, outside) = (files.clone(), outside.clone());
        async move { files.write_text(&outside, "y").await }
    });
    let request = sent(&mut output).await;
    let not_found = json!({ "error": { "code": -32002, "message": "Resource not found" } });
    answer(&peer, &request, not_found).await;
    writing.await.expect("joined").expect("disk write");
    assert!(!notes.take(&outside), "the disk took this one, so luxe formats it");
}

/// A write the editor took is recorded with the text the seam last returned for the file as its old
/// text and the text written as its new one; a file never read has no old text (a new file); a
/// write that fell back to the disk is not recorded, since the editor never held it.
///
/// Breaks if the old text is taken from anywhere but the last read (the disk may differ from the
/// buffer), or a disk write is recorded as the editor's change.
#[tokio::test]
async fn a_write_the_editor_took_is_recorded_with_the_text_it_replaced() {
    let dir = tempfile::tempdir().expect("temp dir");
    let outside = dir.path().join("outside.txt");
    let (read_then_written, created) = (Path::new("/work/app/a.rs"), Path::new("/work/app/new.rs"));
    let (files, peer, mut output) = connect(BOTH);
    let changes = files.editor_changes().expect("the editor's seam keeps its changes");

    let reading = tokio::spawn({
        let files = files.clone();
        async move { files.read_text(read_then_written).await }
    });
    let request = sent(&mut output).await;
    answer(&peer, &request, json!({ "result": { "content": "unsaved buffer\n" } })).await;
    reading.await.expect("joined").expect("text");

    for (path, text) in [(read_then_written, "edited\n"), (created, "fresh\n")] {
        let writing = tokio::spawn({
            let files = files.clone();
            async move { files.write_text(path, text).await }
        });
        let request = sent(&mut output).await;
        answer(&peer, &request, json!({ "result": null })).await;
        writing.await.expect("joined").expect("written");
    }
    let change = changes.take(read_then_written).expect("recorded");
    assert_eq!(
        (change.old.as_deref(), change.new.as_str()),
        (Some("unsaved buffer\n"), "edited\n")
    );
    let change = changes.take(created).expect("recorded");
    assert_eq!((change.old, change.new.as_str()), (None, "fresh\n"));

    let writing = tokio::spawn({
        let (files, outside) = (files.clone(), outside.clone());
        async move { files.write_text(&outside, "y").await }
    });
    let request = sent(&mut output).await;
    let not_found = json!({ "error": { "code": -32002, "message": "Resource not found" } });
    answer(&peer, &request, not_found).await;
    writing.await.expect("joined").expect("disk write");
    assert!(changes.take(&outside).is_none(), "the editor never held this one");
}

/// Zed answers a read of a project file that doesn't exist yet with an empty buffer, and ACP v1 has
/// no way to say "new". An empty reply for a path with nothing on disk is that case, and is
/// reported as missing so `write` may create the file.
///
/// Breaks if the empty reply is taken as an existing file: `write` would refuse to create it as a
/// blind overwrite.
#[tokio::test]
async fn an_empty_reply_for_a_path_not_on_disk_reads_as_a_missing_file() {
    let (files, peer, mut output) = connect(BOTH);
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("new.rs");
    let reading = tokio::spawn({
        let path = path.clone();
        async move { files.read_text(&path).await }
    });
    let request = sent(&mut output).await;
    answer(&peer, &request, json!({ "result": { "content": "" } })).await;
    let error = reading.await.expect("joined").expect_err("a missing file");
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
}

/// An empty reply for a file that is on disk is an empty file, and unsaved text for a path that
/// isn't on disk is a file the editor holds: neither is missing.
///
/// Breaks if emptiness alone, or the disk alone, decides.
#[tokio::test]
async fn an_empty_file_on_disk_and_unsaved_text_are_not_missing() {
    let dir = tempfile::tempdir().expect("temp dir");
    let empty = dir.path().join("empty.rs");
    std::fs::write(&empty, "").expect("seed");
    let unsaved = dir.path().join("unsaved.rs");
    for (path, content) in [(empty, ""), (unsaved, "fn buffer() {}\n")] {
        let (files, peer, mut output) = connect(BOTH);
        let reading = tokio::spawn({
            let path = path.clone();
            async move { files.read_text(&path).await }
        });
        let request = sent(&mut output).await;
        answer(&peer, &request, json!({ "result": { "content": content } })).await;
        let text = reading.await.expect("joined").expect("the file exists");
        assert_eq!(text, content, "{}", path.display());
    }
}
