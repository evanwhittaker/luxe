//! Editor writes — the file-changed hook leaves formatting to an editor that already did it.

use super::*;
use crate::formatter::FormatterSpec;
use crate::text_files::EditorWrites;

/// A formatter that fixes `a:i32`, standing in for rustfmt. Through stdin, since `sed -i` takes
/// a backup suffix on macOS and a script on Linux.
fn fixing_registry() -> FormatterRegistry {
    let mut registry = FormatterRegistry::default();
    let spec = FormatterSpec {
        command: "sed".to_string(),
        args: vec!["s/a:i32/a: i32/".to_string()],
        via_stdin: true,
    };
    registry.register("fixturefmt", spec);
    registry
}

fn context() -> HookCtx {
    HookCtx {
        session_id: "test".to_string(),
        event_tx: tokio::sync::mpsc::channel(1).0,
        hook_registry: crate::hook::HookRegistry::new(),
    }
}

/// Runs the hook for `operation` on a fresh `.fixturefmt` file holding `a:i32`, and what it holds
/// after.
async fn after_change(hook: &FileChangedHook, writes: &EditorWrites, noted: bool) -> String {
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("sample.fixturefmt");
    std::fs::write(&file, "fn sub(a:i32) {}\n").expect("seed");
    if noted {
        writes.note(&file);
    }
    let event =
        HookEvent::FileChanged { path: file.display().to_string(), operation: "write".into() };
    hook.on(HookPoint::FileChanged, &event, &context()).await;
    std::fs::read_to_string(&file).expect("read back")
}

/// A file the editor wrote is not formatted again, and an ordinary file still is.
///
/// Breaks if the hook formats every change (the editor's own formatter and luxe's would both run
/// over the file) or none (a disk write would go unformatted).
#[tokio::test]
async fn a_file_the_editor_wrote_is_left_for_the_editor_to_format() {
    let writes = EditorWrites::default();
    let hook =
        FileChangedHook::new(Some(fixing_registry()), None).with_editor_writes(writes.clone());
    assert_eq!(after_change(&hook, &writes, true).await, "fn sub(a:i32) {}\n");
    assert_eq!(after_change(&hook, &writes, false).await, "fn sub(a: i32) {}\n");
}

/// The note is for one change: the hook formats the same file the next time it changes, since the
/// editor wrote only the first.
///
/// Breaks if the hook checks the note without clearing it, which would switch formatting off for a
/// file for good.
#[tokio::test]
async fn a_note_covers_one_change_only() {
    let writes = EditorWrites::default();
    let hook =
        FileChangedHook::new(Some(fixing_registry()), None).with_editor_writes(writes.clone());
    let dir = tempfile::tempdir().expect("temp dir");
    let file = dir.path().join("sample.fixturefmt");
    std::fs::write(&file, "fn sub(a:i32) {}\n").expect("seed");
    writes.note(&file);
    let event =
        HookEvent::FileChanged { path: file.display().to_string(), operation: "write".into() };

    hook.on(HookPoint::FileChanged, &event, &context()).await;
    assert_eq!(std::fs::read_to_string(&file).expect("read"), "fn sub(a:i32) {}\n", "the editor's");

    hook.on(HookPoint::FileChanged, &event, &context()).await;
    assert_eq!(std::fs::read_to_string(&file).expect("read"), "fn sub(a: i32) {}\n", "luxe's");
}
