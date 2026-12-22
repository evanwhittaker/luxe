//! A registry's text-file seam reaches the tools an engine dispatches.

use std::path::Path;
use std::sync::Arc;

use luxe_core::engine::{Action, Engine, EngineConfig};
use luxe_core::session::{JsonlSessionStore, SessionStore};
use luxe_core::text_files::TextFiles;
use luxe_core::tool::{Tool, ToolContext, ToolRegistry, ToolResultData};

use super::fixtures::{base_config, events_until_turn_end, MockProvider};

/// Serves one fixed text for any path, so a tool's answer shows which seam it read through.
#[derive(Debug)]
struct FixedText(&'static str);

#[async_trait::async_trait]
impl TextFiles for FixedText {
    async fn read_text(&self, _path: &Path) -> std::io::Result<String> {
        Ok(self.0.to_string())
    }

    async fn write_text(&self, _path: &Path, _text: &str) -> std::io::Result<()> {
        Ok(())
    }
}

/// A `read` that answers with what `cx.files()` serves, remembering it.
struct SeamReader {
    answers: std::sync::Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl Tool for SeamReader {
    fn name(&self) -> &str {
        "read"
    }

    fn schema(&self) -> luxe_core::provider::ToolSchema {
        luxe_core::provider::ToolSchema {
            name: "read".to_string(),
            description: "Read a file.".to_string(),
            parameters: serde_json::json!({
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"],
            }),
        }
    }

    async fn run(&self, _args: serde_json::Value, cx: &ToolContext) -> ToolResultData {
        let text = cx.files().read_text(Path::new("anything")).await.unwrap_or_default();
        self.answers.lock().expect("no panic holds this lock").push(text.clone());
        ToolResultData::text(text)
    }
}

/// Runs one turn in which the model calls `read`, and the text the tool got from its context.
async fn answer_with(registry: ToolRegistry, reader: Arc<SeamReader>) -> Vec<String> {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = JsonlSessionStore::new(tmp.path().to_path_buf());
    let session_id = store.create(&tmp.path().display().to_string()).unwrap();
    let config = EngineConfig {
        tool_registry: registry,
        ..base_config(store, session_id, Arc::new(MockProvider::new()))
    };
    let (action_tx, mut event_rx) = Engine::spawn(config);
    let message = Action::SubmitUserMessage {
        content: "Read test.txt".to_string(),
        images: vec![],
        remediation: None,
    };
    action_tx.send(message).await.unwrap();
    events_until_turn_end(&mut event_rx).await;
    let answers = reader.answers.lock().expect("no panic holds this lock").clone();
    answers
}

/// The seam a registry carries is the one its tools read through: dispatch puts it in the
/// `ToolContext`.
///
/// Breaks if dispatch builds the context with no seam, so the tool reads the disk instead.
#[tokio::test]
async fn a_registrys_seam_is_the_one_a_dispatched_tool_reads_through() {
    let reader = Arc::new(SeamReader { answers: Default::default() });
    let mut registry = ToolRegistry::new().with_text_files(Arc::new(FixedText("from the editor")));
    registry.register(reader.clone());
    assert_eq!(answer_with(registry, reader).await, ["from the editor"]);
}

/// A registry with no seam leaves the tools on the disk, as every front-end but the editor's does.
///
/// Breaks if a missing seam is treated as an empty one.
#[tokio::test]
async fn a_registry_without_a_seam_leaves_tools_on_the_disk() {
    let reader = Arc::new(SeamReader { answers: Default::default() });
    let mut registry = ToolRegistry::new();
    registry.register(reader.clone());
    let answers = answer_with(registry, reader).await;
    assert_eq!(answers, [""], "`anything` is not on the disk, so the disk read fails");
}
