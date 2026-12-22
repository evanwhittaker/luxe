//! A registry that asks for streaming gives a dispatched tool a reporter for its own call.

use std::sync::Arc;

use luxe_core::engine::{Action, Engine, EngineConfig};
use luxe_core::event::Event;
use luxe_core::session::{JsonlSessionStore, SessionStore};
use luxe_core::tool::{Tool, ToolContext, ToolRegistry, ToolResultData};

use super::fixtures::{base_config, events_until_turn_end, MockProvider};

/// A `read` that reports one chunk of output through the reporter it is given, if it is given one.
struct Chatty;

#[async_trait::async_trait]
impl Tool for Chatty {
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

    async fn run(&self, _args: serde_json::Value, _cx: &ToolContext) -> ToolResultData {
        if let Some(progress) = luxe_core::tool_progress::current() {
            progress.report("output so far\n".to_string());
        }
        ToolResultData::text("done")
    }
}

/// The progress events one turn calling `Chatty` sends, as (call id, chunk).
async fn progress_of(mut registry: ToolRegistry) -> Vec<(String, String)> {
    registry.register(Arc::new(Chatty));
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
    events_until_turn_end(&mut event_rx)
        .await
        .into_iter()
        .filter_map(|event| match event {
            Event::ToolProgress { call_id, chunk } => Some((call_id, chunk)),
            _ => None,
        })
        .collect()
}

/// With streaming on, the tool reports under the id of the call the model made.
///
/// Breaks if dispatch scopes no reporter (the tool sends nothing) or scopes one for another id.
#[tokio::test]
async fn a_streaming_registry_gives_the_tool_a_reporter_for_its_call() {
    let registry = ToolRegistry::new().with_progress_streaming();
    let progress = progress_of(registry).await;
    assert_eq!(progress, [("call_1".to_string(), "output so far\n".to_string())]);
}

/// Without it, no tool is given a reporter, so no front-end but the one that asked sees progress.
///
/// Breaks if the reporter is scoped for every registry.
#[tokio::test]
async fn a_registry_that_did_not_ask_streams_nothing() {
    assert!(progress_of(ToolRegistry::new()).await.is_empty());
}
