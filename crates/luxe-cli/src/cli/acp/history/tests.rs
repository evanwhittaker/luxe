use super::*;

fn stored(n: usize) -> Vec<StoredSession> {
    (0..n)
        .map(|i| StoredSession {
            id: format!("id-{i}"),
            title: Some(format!("title {i}")),
            // Newest first, as the store hands them over
            updated_at: 1_792_682_583 - i as i64 * 60,
            cwd: "/work/app".into(),
        })
        .collect()
}

fn ids(page: &ListSessionsResponse) -> Vec<String> {
    page.sessions.iter().map(|session| session.session_id.0.to_string()).collect()
}

/// Pinned to the shape v1 gives a client: camelCase fields, an ISO 8601 `updatedAt`, and no
/// `nextCursor` on the last page. Breaks if a field is renamed, the time loses its UTC form, or a
/// title is dropped.
#[test]
fn a_session_is_listed_with_its_folder_title_and_time() {
    let page = page_of(&stored(1), None, 50).expect("a page");
    let wire = serde_json::to_value(&page).expect("serializes");
    assert_eq!(
        wire,
        serde_json::json!({ "sessions": [{
            "sessionId": "id-0",
            "cwd": "/work/app",
            "title": "title 0",
            "updatedAt": "2026-10-22T15:23:03Z"
        }] })
    );
}

/// A session with no title says none, rather than an empty one the editor would draw as a blank.
#[test]
fn a_session_without_a_title_has_none() {
    let mut sessions = stored(1);
    sessions[0].title = None;
    let page = page_of(&sessions, None, 50).expect("a page");
    let wire = serde_json::to_value(&page).expect("serializes");
    assert_eq!(wire["sessions"][0].get("title"), None, "{wire}");
}

/// The first page is the newest sessions, and the cursor names where the next begins.
#[test]
fn pages_follow_each_other_without_gaps_or_repeats() {
    let sessions = stored(5);
    let first = page_of(&sessions, None, 2).expect("a page");
    assert_eq!(ids(&first), ["id-0", "id-1"]);
    let second = page_of(&sessions, first.next_cursor.as_deref(), 2).expect("a page");
    assert_eq!(ids(&second), ["id-2", "id-3"]);
    let last = page_of(&sessions, second.next_cursor.as_deref(), 2).expect("a page");
    assert_eq!(ids(&last), ["id-4"]);
    assert_eq!(last.next_cursor, None);
}

/// Exactly a page's worth has nothing after it, so no cursor leads to an empty page.
#[test]
fn a_full_last_page_has_no_cursor() {
    let page = page_of(&stored(2), None, 2).expect("a page");
    assert_eq!(page.next_cursor, None);
}

/// No sessions is an empty list, not an error.
#[test]
fn nothing_stored_is_an_empty_list() {
    let page = page_of(&[], None, 50).expect("a page");
    assert!(page.sessions.is_empty());
    assert_eq!(page.next_cursor, None);
}

/// A cursor the agent didn't hand out is refused, so a stale or made-up one is noticed.
#[test]
fn a_cursor_that_is_not_ours_is_refused() {
    for cursor in ["", "abc", "-1", "next:3", "3.5"] {
        assert!(page_of(&stored(3), Some(cursor), 2).is_err(), "{cursor:?}");
    }
}

/// A cursor past the end is an empty last page: the list shrank since it was handed out.
#[test]
fn a_cursor_past_the_end_is_an_empty_page() {
    let page = page_of(&stored(3), Some("9"), 2).expect("a page");
    assert!(page.sessions.is_empty());
    assert_eq!(page.next_cursor, None);
}

/// The civil-date arithmetic at the places it goes wrong: the epoch, a leap day (2024 and the
/// century leap year 2000), and the last second before 2100. The literals are `date -u -d @N`.
#[test]
fn times_are_right_at_the_calendar_s_edges() {
    for (seconds, text) in [
        (0, "1970-01-01T00:00:00Z"),
        (951_782_400, "2000-02-29T00:00:00Z"),
        (1_709_210_096, "2024-02-29T12:34:56Z"),
        (4_102_444_799, "2099-12-31T23:59:59Z"),
    ] {
        assert_eq!(rfc3339(seconds), text);
    }
}

/// A time before the epoch, which luxe never writes, reads as the epoch rather than a wrong date.
#[test]
fn a_time_before_the_epoch_reads_as_the_epoch() {
    assert_eq!(rfc3339(-5), "1970-01-01T00:00:00Z");
}

mod stored {
    use super::super::*;
    use luxe_core::message::Message;
    use luxe_core::session::JsonlSessionStore;

    /// A session in `store` where `said` was the first thing said (nothing, for an empty one),
    /// last written `age_secs` seconds after the epoch.
    fn session(
        store: &mut JsonlSessionStore,
        dir: &std::path::Path,
        said: Option<&str>,
        modified: u64,
    ) -> String {
        let id = store.create("/work/app").expect("a session");
        if let Some(text) = said {
            store.append(&id, None, EntryKind::Message(Message::user(text))).expect("appended");
        }
        let file = std::fs::read_dir(dir)
            .expect("the store's folder")
            .flatten()
            .find_map(|entry| {
                let path = entry.path().join(format!("{}.jsonl", id.0));
                path.exists().then_some(path)
            })
            .or_else(|| Some(dir.join(format!("{}.jsonl", id.0))))
            .expect("the session's file");
        let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(modified);
        std::fs::File::options()
            .write(true)
            .open(file)
            .expect("opens")
            .set_modified(when)
            .expect("sets");
        id.0
    }

    /// Titles are the first message on one line, the folder is the header's, and the newest session
    /// leads. Breaks if the list is oldest first, a title keeps its line breaks, or `cwd` is lost.
    #[test]
    fn sessions_are_listed_newest_first_with_a_one_line_title() {
        let dir = tempfile::tempdir().expect("a folder");
        let mut store = JsonlSessionStore::new(dir.path());
        let old = session(&mut store, dir.path(), Some("fix the\n  build"), 1_000_000);
        let new = session(&mut store, dir.path(), Some("add a flag"), 2_000_000);
        let listed = stored_in(&store);
        let seen: Vec<_> = listed.iter().map(|s| (s.id.clone(), s.title.clone())).collect();
        assert_eq!(
            seen,
            [(new, Some("add a flag".to_string())), (old, Some("fix the build".to_string()))]
        );
        assert_eq!(listed[0].cwd, "/work/app");
        assert_eq!(listed[0].updated_at, 2_000_000);
    }

    /// A session nobody said anything in has nothing to reopen, and isn't offered.
    #[test]
    fn an_empty_session_is_left_out() {
        let dir = tempfile::tempdir().expect("a folder");
        let mut store = JsonlSessionStore::new(dir.path());
        session(&mut store, dir.path(), None, 1_000_000);
        let kept = session(&mut store, dir.path(), Some("hello"), 900_000);
        let ids: Vec<_> = stored_in(&store).into_iter().map(|s| s.id).collect();
        assert_eq!(ids, [kept]);
    }

    /// A message of an image alone reaches the log with luxe's editor note after it. The note is
    /// for the model, so it never titles a session: the title is the first thing the person wrote.
    /// Breaks if the title is the first text block rather than the first the reader wrote.
    #[test]
    fn an_image_only_message_is_not_titled_with_the_editor_note() {
        let dir = tempfile::tempdir().expect("a folder");
        let mut store = JsonlSessionStore::new(dir.path());
        let id = store.create("/work/app").expect("a session");
        let picture = luxe_core::message::ContentBlock::Image {
            data: "AAAA".into(),
            mime: "image/png".into(),
            name: None,
        };
        let note = luxe_core::message::ContentBlock::Text("[editor] You are in Zed.".into());
        let first = Message { content: vec![picture, note], ..Message::user("") };
        store.append(&id, None, EntryKind::Message(first)).expect("appended");
        let said = EntryKind::Message(Message::user("what is in this picture"));
        store.append(&id, None, said).expect("appended");
        let titles: Vec<_> = stored_in(&store).into_iter().map(|s| s.title).collect();
        assert_eq!(titles, [Some("what is in this picture".to_string())]);
    }

    /// Only the person's words title a session: an assistant message ahead of them (a greeting a
    /// hook wrote, say) doesn't. Breaks if the title is the first message of any role.
    #[test]
    fn the_title_is_what_the_person_said_not_the_assistant() {
        let dir = tempfile::tempdir().expect("a folder");
        let mut store = JsonlSessionStore::new(dir.path());
        let id = store.create("/work/app").expect("a session");
        let greeting = EntryKind::Message(Message::assistant("Welcome back."));
        store.append(&id, None, greeting).expect("appended");
        store.append(&id, None, EntryKind::Message(Message::user("fix it"))).expect("appended");
        let titles: Vec<_> = stored_in(&store).into_iter().map(|s| s.title).collect();
        assert_eq!(titles, [Some("fix it".to_string())]);
    }

    /// A long first message is cut to a title with an ellipsis, on a character boundary.
    #[test]
    fn a_long_title_is_cut() {
        let long = "é".repeat(200);
        assert_eq!(title_line(&long), format!("{}…", "é".repeat(80)));
        assert_eq!(title_line(&"é".repeat(80)), "é".repeat(80));
    }
}
