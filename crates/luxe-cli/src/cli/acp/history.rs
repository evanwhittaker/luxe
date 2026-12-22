//! History — the project's stored sessions as the editor lists them, a page at a time.
//!
//! luxe keeps every session of a project on disk; `session/list` shows them newest first. The
//! cursor is only the offset of the next page, written as a number: the list is short enough to
//! hold whole, and a cursor that isn't a number can only be one this agent never handed out.

use std::path::PathBuf;

use agent_client_protocol_schema::v1::{Error as RpcError, ListSessionsResponse, SessionInfo};
use luxe_core::message::Role;
use luxe_core::session::{Entry, EntryKind, SessionStore};
use serde_json::Value;

/// Sessions on a page when the editor doesn't say; v1 leaves the size to the agent.
pub(super) const PAGE_SIZE: usize = 50;

/// One stored session, as much of it as a list shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct StoredSession {
    /// The session's id, as luxe names it
    pub(super) id: String,
    /// What the first message said, when there is one
    pub(super) title: Option<String>,
    /// Seconds since the Unix epoch of the last write
    pub(super) updated_at: i64,
    /// The folder the session was started in
    pub(super) cwd: String,
}

/// The most sessions read from disk for a list: a project that has run for a year has more than
/// anyone scrolls to, and each one is read whole to find its title.
const SCAN_LIMIT: usize = 500;

/// The sessions in `store` that hold a conversation, newest first.
///
/// An empty session (a header and nothing said) is left out: it has nothing to reopen. A session
/// that can't be read is skipped with a warning rather than failing the list.
pub(super) fn stored_in(store: &impl SessionStore) -> Vec<StoredSession> {
    store
        .recent_sessions(SCAN_LIMIT)
        .into_iter()
        .filter_map(|(id, modified)| {
            let entries = store.load(&id).inspect_err(|error| {
                tracing::warn!(session = %id, %error, "acp: a stored session can't be read");
            });
            let entries = entries.ok()?;
            let title = first_said(&entries)?;
            Some(StoredSession {
                id: id.0,
                title: Some(title_line(&title)),
                updated_at: seconds_since_epoch(modified),
                cwd: started_in(&entries)?,
            })
        })
        .collect()
}

/// The first words the person wrote, leaving out the notes luxe adds for the model: a message of
/// an image alone is followed by the editor note, which is no title.
fn first_said(entries: &[Entry]) -> Option<String> {
    entries.iter().find_map(|entry| {
        let EntryKind::Message(message) = &entry.kind else { return None };
        if message.role != Role::User {
            return None;
        }
        luxe_core::briefs::readers_words(&message.content)
            .into_iter()
            .map(|(_, text)| text)
            .find(|text| !text.trim().is_empty())
    })
}

/// A first message as a one-line title: whitespace collapsed, and cut where a list would.
fn title_line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(TITLE_CHARS) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line,
    }
}

/// The longest title, in characters, before it is cut.
const TITLE_CHARS: usize = 80;

fn seconds_since_epoch(time: std::time::SystemTime) -> i64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX))
}

/// The folder the session's header says it started in.
fn started_in(entries: &[Entry]) -> Option<String> {
    entries.iter().find_map(|entry| match &entry.kind {
        EntryKind::Header { cwd, .. } => Some(cwd.clone()),
        _ => None,
    })
}

/// The page of `sessions` (newest first) that `cursor` points at, at most `size` long.
///
/// `cursor` is `None` for the first page, and otherwise what the previous page handed out.
pub(super) fn page_of(
    sessions: &[StoredSession],
    cursor: Option<&str>,
    size: usize,
) -> Result<ListSessionsResponse, RpcError> {
    let start = offset(cursor)?;
    let end = start.saturating_add(size).min(sessions.len());
    let shown = sessions.get(start..end).unwrap_or_default();
    let next = (end < sessions.len()).then(|| end.to_string());
    Ok(ListSessionsResponse::new(shown.iter().map(info).collect()).next_cursor(next))
}

/// Where a cursor says the page starts.
fn offset(cursor: Option<&str>) -> Result<usize, RpcError> {
    let Some(text) = cursor else { return Ok(0) };
    text.parse::<usize>().map_err(|_| {
        let message = format!("`{text}` is not a cursor this agent handed out");
        RpcError::invalid_params().data(Value::String(message))
    })
}

fn info(stored: &StoredSession) -> SessionInfo {
    SessionInfo::new(stored.id.clone(), PathBuf::from(&stored.cwd))
        .title(stored.title.clone())
        .updated_at(rfc3339(stored.updated_at))
}

/// `2026-10-22T15:23:03Z` for `seconds` since the Unix epoch, by civil-date arithmetic since the
/// tree has no date dependency; before 1970 there is nothing luxe wrote.
fn rfc3339(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Howard Hinnant's `civil_from_days`
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    let (hour, minute, second) = (rest / 3_600, rest % 3_600 / 60, rest % 60);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

#[cfg(test)]
mod tests;
