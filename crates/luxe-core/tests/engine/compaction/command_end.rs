//! A command that isn't a turn says when it has ended, so an editor waiting on it can answer.

use super::*;

/// Every event up to and including the next `CommandFinished`, which has to come.
async fn until_finished(event_rx: &mut tokio::sync::mpsc::Receiver<Event>) -> Vec<Event> {
    let mut seen = Vec::new();
    loop {
        match tokio::time::timeout(std::time::Duration::from_secs(10), event_rx.recv()).await {
            Ok(Some(Event::CommandFinished)) => return seen,
            Ok(Some(event)) => seen.push(event),
            Ok(None) => panic!("the channel closed before the command finished: {seen:?}"),
            Err(_) => panic!("no command_finished within 10s; saw {seen:?}"),
        }
    }
}

async fn engine_with_turns(
    turns: usize,
    tmp: &std::path::Path,
) -> (tokio::sync::mpsc::Sender<Action>, tokio::sync::mpsc::Receiver<Event>) {
    let mut store = JsonlSessionStore::new(tmp.join("sessions"));
    let session_id = store.create("/tmp/test").unwrap();
    let provider = Arc::new(CompactingProvider { calls: Arc::new(Mutex::new(Vec::new())) });
    let (action_tx, mut event_rx) = Engine::spawn(config(store, session_id, provider, tmp));
    for turn in 0..turns {
        run_turn(&action_tx, &mut event_rx, bulky(&format!("TURN-{turn}"))).await;
    }
    (action_tx, event_rx)
}

/// The end comes after the result, not before: an editor that answers on it would otherwise
/// answer ahead of the summary it is waiting for.
#[tokio::test]
async fn compacting_ends_after_its_result() {
    let tmp = tempfile::tempdir().unwrap();
    let (action_tx, mut event_rx) = engine_with_turns(6, tmp.path()).await;
    action_tx.send(Action::CompactNow { focus: None }).await.unwrap();
    let seen = until_finished(&mut event_rx).await;
    assert!(seen.iter().any(|event| matches!(event, Event::CompactionDone { .. })), "{seen:?}");
    action_tx.send(Action::Close).await.unwrap();
}

/// Nothing to compact is a notice, not a result, and the command has still ended.
#[tokio::test]
async fn compacting_nothing_still_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let (action_tx, mut event_rx) = engine_with_turns(0, tmp.path()).await;
    action_tx.send(Action::CompactNow { focus: None }).await.unwrap();
    let seen = until_finished(&mut event_rx).await;
    assert!(seen.iter().any(|event| matches!(event, Event::Error(_))), "{seen:?}");
    action_tx.send(Action::Close).await.unwrap();
}

#[tokio::test]
async fn the_context_report_ends_after_its_result() {
    let tmp = tempfile::tempdir().unwrap();
    let (action_tx, mut event_rx) = engine_with_turns(2, tmp.path()).await;
    action_tx.send(Action::RequestContextComposition).await.unwrap();
    let seen = until_finished(&mut event_rx).await;
    assert!(seen.iter().any(|event| matches!(event, Event::ContextComposition(_))), "{seen:?}");
    action_tx.send(Action::Close).await.unwrap();
}

/// A new session loads, then ends: the load's `SessionLoaded` comes first, so an editor that
/// answers on the end has something to say.
#[tokio::test]
async fn a_new_session_ends_after_it_loads() {
    let tmp = tempfile::tempdir().unwrap();
    let (action_tx, mut event_rx) = engine_with_turns(1, tmp.path()).await;
    action_tx.send(Action::NewSession).await.unwrap();
    let seen = until_finished(&mut event_rx).await;
    assert!(seen.iter().any(|event| matches!(event, Event::SessionLoaded { .. })), "{seen:?}");
    action_tx.send(Action::Close).await.unwrap();
}

/// Asking for a new session from an empty one reuses it and still ends.
#[tokio::test]
async fn a_new_session_from_an_empty_one_still_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let (action_tx, mut event_rx) = engine_with_turns(0, tmp.path()).await;
    action_tx.send(Action::NewSession).await.unwrap();
    let seen = until_finished(&mut event_rx).await;
    assert!(seen.iter().any(|event| matches!(event, Event::SessionLoaded { .. })), "{seen:?}");
    action_tx.send(Action::Close).await.unwrap();
}
