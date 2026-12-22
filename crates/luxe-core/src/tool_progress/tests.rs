use super::*;

/// Outside a scope there is no reporter, so a tool run by a front-end that didn't ask streams
/// nothing.
///
/// Breaks if `current` returns a reporter by default (every front-end would get progress events).
#[tokio::test]
async fn there_is_no_reporter_outside_a_scope() {
    assert!(current().is_none());
}

/// Inside a scope the reporter sends `ToolProgress` for the scoped call id.
///
/// Pinned to the event's fields. Breaks if the call id is dropped or swapped for another call's.
#[tokio::test]
async fn a_scoped_reporter_sends_progress_for_its_call() {
    let (tx, mut rx) = mpsc::channel(4);
    scope(ToolProgress::new("c7", tx), async {
        current().expect("a reporter in scope").report("so far\n".into());
    })
    .await;
    match rx.recv().await {
        Some(Event::ToolProgress { call_id, chunk }) => {
            assert_eq!((call_id.as_str(), chunk.as_str()), ("c7", "so far\n"));
        }
        other => panic!("expected progress, got {other:?}"),
    }
    assert!(current().is_none(), "the scope ends with the call");
}

/// A full channel drops the report and returns at once.
///
/// Breaks if `report` waits for room: a tool would stall behind a slow front-end.
#[tokio::test]
async fn a_full_channel_never_blocks_the_tool() {
    let (tx, mut rx) = mpsc::channel(1);
    let progress = ToolProgress::new("c1", tx);
    progress.report("first".into());
    progress.report("second".into());
    assert!(matches!(rx.recv().await, Some(Event::ToolProgress { chunk, .. }) if chunk == "first"));
    // Let anything that was queued instead of dropped get its turn
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    assert!(rx.try_recv().is_err(), "the second was dropped, not queued");
}
