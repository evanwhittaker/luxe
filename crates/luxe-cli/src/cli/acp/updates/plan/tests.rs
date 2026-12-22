use super::*;
use luxe_core::workspace::{ProjectIdentity, WorkspaceScopeId, WorkspaceSnapshot};
use luxe_core::TodoSummary;
use serde_json::json;

fn item(id: u32, subject: &str, status: TodoSummaryStatus) -> TodoSummaryItem {
    TodoSummaryItem { id: id.to_string(), subject: subject.into(), status, blocked_by: Vec::new() }
}

fn snapshot(items: Vec<TodoSummaryItem>) -> Event {
    let mut snapshot = WorkspaceSnapshot::empty(
        WorkspaceScopeId::new("scope"),
        ProjectIdentity::non_git("/work/app".into(), "app", "~/work/app"),
    );
    snapshot.todos = TodoSummary { total: items.len(), items, ..TodoSummary::default() };
    Event::WorkspaceUpdated(Box::new(snapshot))
}

fn sent(update: Option<SessionUpdate>) -> serde_json::Value {
    serde_json::to_value(update.expect("a plan update")).expect("serializes")
}

/// Pinned to the `plan` update Zed reads (`update_plan` in `acp_thread`): `entries` with
/// `content`, `priority` and `status`. A rename of any of them leaves the plan card empty.
#[test]
fn a_checklist_goes_out_as_the_plan() {
    let mut card = PlanCard::default();
    let event = snapshot(vec![
        item(1, "Write the test", TodoSummaryStatus::Completed),
        item(2, "Make it pass", TodoSummaryStatus::InProgress),
        item(3, "Update the guide", TodoSummaryStatus::Pending),
    ]);
    assert_eq!(
        sent(card.update(&event)),
        json!({ "sessionUpdate": "plan", "entries": [
            { "content": "Write the test", "priority": "medium", "status": "completed" },
            { "content": "Make it pass", "priority": "medium", "status": "in_progress" },
            { "content": "Update the guide", "priority": "medium", "status": "pending" },
        ] })
    );
}

/// The protocol has three states; a blocked item is one still waiting.
#[test]
fn a_blocked_item_reads_as_pending() {
    let mut card = PlanCard::default();
    let update = sent(card.update(&snapshot(vec![item(1, "Ship", TodoSummaryStatus::Blocked)])));
    assert_eq!(update["entries"][0]["status"], "pending");
}

/// Snapshots arrive for a changed file or a moved branch too; the same checklist is not re-sent.
#[test]
fn an_unchanged_checklist_sends_nothing() {
    let mut card = PlanCard::default();
    let rows = || vec![item(1, "One", TodoSummaryStatus::InProgress)];
    assert!(card.update(&snapshot(rows())).is_some());
    assert!(card.update(&snapshot(rows())).is_none());
}

#[test]
fn a_change_in_status_or_subject_sends_the_plan_again() {
    let mut card = PlanCard::default();
    card.update(&snapshot(vec![item(1, "One", TodoSummaryStatus::InProgress)]));
    let done = snapshot(vec![item(1, "One", TodoSummaryStatus::Completed)]);
    assert_eq!(sent(card.update(&done))["entries"][0]["status"], "completed");
    let renamed = snapshot(vec![item(1, "Uno", TodoSummaryStatus::Completed)]);
    assert_eq!(sent(card.update(&renamed))["entries"][0]["content"], "Uno");
}

/// A session with no checklist has no card to show or clear.
#[test]
fn no_checklist_and_none_shown_sends_nothing() {
    let mut card = PlanCard::default();
    assert!(card.update(&snapshot(Vec::new())).is_none());
}

/// Zed replaces the card with each plan, so emptying the checklist is an empty plan; otherwise the
/// finished list would stay on screen.
#[test]
fn a_checklist_that_empties_clears_the_card() {
    let mut card = PlanCard::default();
    card.update(&snapshot(vec![item(1, "One", TodoSummaryStatus::Completed)]));
    assert_eq!(
        sent(card.update(&snapshot(Vec::new()))),
        json!({ "sessionUpdate": "plan", "entries": [] })
    );
    assert!(card.update(&snapshot(Vec::new())).is_none(), "cleared once");
}

#[test]
fn other_events_send_no_plan() {
    let mut card = PlanCard::default();
    assert!(card.update(&Event::TurnStarted).is_none());
}

/// Through the translator the pump uses, a checklist change is the plan update and the usage meter
/// is untouched, so a session that only reports a checklist sends no usage update.
#[test]
fn the_translator_sends_the_plan_for_a_workspace_snapshot() {
    let mut translator = super::super::Translator::new("/work/app".into());
    let event = snapshot(vec![item(1, "One", TodoSummaryStatus::InProgress)]);
    let updates = translator.translate(&event);
    assert_eq!(updates.len(), 1);
    assert_eq!(serde_json::to_value(&updates[0]).expect("serializes")["sessionUpdate"], "plan");
    assert!(translator.translate(&event).is_empty(), "the same checklist, once");
}
