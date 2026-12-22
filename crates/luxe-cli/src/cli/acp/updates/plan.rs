//! Plan — the session's checklist as the editor's plan card, from the workspace snapshots.
//!
//! The checklist reaches a front-end as part of each workspace snapshot, the same rows the
//! terminal's dock shows. A snapshot arrives for many reasons (a file changed, a branch moved), so
//! the plan goes out only when its rows differ from the last ones sent.

use agent_client_protocol_schema::v1::{
    Plan, PlanEntry, PlanEntryPriority, PlanEntryStatus, SessionUpdate,
};
use luxe_core::{Event, TodoSummaryItem, TodoSummaryStatus};

/// The checklist the editor was last told.
#[derive(Debug, Default)]
pub(super) struct PlanCard {
    /// The entries last sent, as `(subject, status)`; none before the first plan
    sent: Option<Vec<(String, PlanEntryStatus)>>,
}

impl PlanCard {
    /// The update `event` makes, when the checklist differs from the one the editor shows.
    pub(super) fn update(&mut self, event: &Event) -> Option<SessionUpdate> {
        let Event::WorkspaceUpdated(snapshot) = event else {
            return None;
        };
        let rows: Vec<_> = snapshot.todos.items.iter().map(row).collect();
        // Nothing to show and nothing shown: the editor has no card to clear
        if rows.is_empty() && self.sent.is_none() {
            return None;
        }
        if self.sent.as_ref() == Some(&rows) {
            return None;
        }
        let entries = rows
            .iter()
            .map(|(subject, status)| {
                PlanEntry::new(subject.clone(), PlanEntryPriority::Medium, status.clone())
            })
            .collect();
        self.sent = Some(rows);
        Some(SessionUpdate::Plan(Plan::new(entries)))
    }
}

/// An item as an entry reads: a blocked one is waiting, which the protocol calls pending.
fn row(item: &TodoSummaryItem) -> (String, PlanEntryStatus) {
    let status = match item.status {
        TodoSummaryStatus::Pending | TodoSummaryStatus::Blocked => PlanEntryStatus::Pending,
        TodoSummaryStatus::InProgress => PlanEntryStatus::InProgress,
        TodoSummaryStatus::Completed => PlanEntryStatus::Completed,
    };
    (item.subject.clone(), status)
}

#[cfg(test)]
mod tests;
