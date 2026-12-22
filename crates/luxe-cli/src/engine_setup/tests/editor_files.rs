//! Editor files — the engine setup hands an editor's write ledger to the hook that formats.

use super::*;

/// The file-changed hook the engine builds leaves a file the editor wrote alone and formats the
/// rest, so an editor's own format-on-save isn't run over a second time.
///
/// Breaks if `build_file_changed_hook` drops the ledger it is given.
#[tokio::test]
async fn the_engines_file_changed_hook_honors_the_editors_writes() {
    use luxe_core::hook::{Hook, HookCtx, HookEvent, HookPoint};
    // The un-noted file is formatted by the real rustfmt, which a machine may not have
    if luxe_core::program::resolve("rustfmt").is_none() {
        eprintln!("skipped: rustfmt is not installed");
        return;
    }
    let writes = luxe_core::text_files::EditorWrites::default();
    let dir = tempfile::tempdir().unwrap();
    let hook = build_file_changed_hook(build_lsp_service(), dir.path(), true, Some(writes.clone()));
    let cx = HookCtx {
        session_id: "t".into(),
        event_tx: mpsc::channel(1).0,
        hook_registry: luxe_core::HookRegistry::new(),
    };
    let ugly = "fn  main( ){ }\n";
    let changed = |noted: bool, name: &str| {
        let file = dir.path().join(name);
        std::fs::write(&file, ugly).unwrap();
        if noted {
            writes.note(&file);
        }
        let event =
            HookEvent::FileChanged { path: file.display().to_string(), operation: "write".into() };
        (file, event)
    };
    let (kept, kept_event) = changed(true, "kept.rs");
    let (done, done_event) = changed(false, "done.rs");
    hook.on(HookPoint::FileChanged, &kept_event, &cx).await;
    hook.on(HookPoint::FileChanged, &done_event, &cx).await;
    assert_eq!(std::fs::read_to_string(kept).unwrap(), ugly, "the editor's file is left alone");
    assert_eq!(std::fs::read_to_string(done).unwrap(), "fn main() {}\n", "luxe formats the rest");
}

/// What the hook is given comes from the seam the session was started with: the editor's seam
/// shares its ledger, and no seam, or one that formats nothing, shares none.
///
/// Breaks if the engine setup stops asking the seam, which leaves the editor's files formatted
/// twice.
#[tokio::test]
async fn the_hook_is_given_the_ledger_of_the_seam_the_session_started_with() {
    #[derive(Debug)]
    struct Editor(luxe_core::text_files::EditorWrites);
    #[async_trait::async_trait]
    impl luxe_core::text_files::TextFiles for Editor {
        async fn read_text(&self, _: &std::path::Path) -> std::io::Result<String> {
            Ok(String::new())
        }
        async fn write_text(&self, _: &std::path::Path, _: &str) -> std::io::Result<()> {
            Ok(())
        }
        fn editor_writes(&self) -> Option<luxe_core::text_files::EditorWrites> {
            Some(self.0.clone())
        }
    }
    let ledger = luxe_core::text_files::EditorWrites::default();
    let seam = Editor(ledger.clone());
    let given = editor_writes_of(Some(&seam)).expect("the editor's seam shares its ledger");
    ledger.note(std::path::Path::new("/p/a.rs"));
    assert!(given.take(std::path::Path::new("/p/a.rs")), "the same ledger, not a copy");
    assert!(editor_writes_of(None).is_none());
    assert!(editor_writes_of(Some(&luxe_core::text_files::DiskTextFiles)).is_none());
}
