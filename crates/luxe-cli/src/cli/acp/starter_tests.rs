//! The real starter's choice of session: a new one, or a stored one it checks before building.

use luxe_core::session::SessionStore;

use super::*;
use crate::engine_setup::test_env::{isolated_env, ENV_LOCK};
use crate::engine_setup::{open_session_store, AgentSettings};

/// Engines for a project at `root`, which holds one stored session with a message in it.
fn engines_with_a_session(root: &Path) -> (LuxeEngines, luxe_core::session::SessionId) {
    let mut store = open_session_store(root);
    let id = store.create(&root.to_string_lossy()).expect("a session");
    let said = luxe_core::session::EntryKind::Message(luxe_core::message::Message::user("hi"));
    store.append(&id, None, said).expect("appended");
    let _env = ENV_LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let _home = isolated_env();
    let settings = AgentSettings::resolve(root.to_path_buf(), Default::default());
    (LuxeEngines::new(settings), id)
}

/// Listing a folder in another project reads that project's own store, with no luxe started there.
/// Breaks if it lists this project's sessions instead, which the folder filter would then hide.
#[test]
fn another_projects_sessions_are_listed_from_its_own_store() {
    let (here, there) =
        (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("one more"));
    let (engines, _) = engines_with_a_session(here.path());
    let mut store = open_session_store(there.path());
    let theirs = store.create(&there.path().to_string_lossy()).expect("a session");
    let said = luxe_core::session::EntryKind::Message(luxe_core::message::Message::user("yo"));
    store.append(&theirs, None, said).expect("appended");
    let listed = engines.stored_sessions(Some(there.path()));
    let ids: Vec<_> = listed.into_iter().map(|stored| stored.id).collect();
    assert_eq!(ids, [theirs.0]);
}

/// A new session is settings with nothing to resume.
#[test]
fn a_new_session_resumes_nothing() {
    let dir = tempfile::tempdir().expect("a folder");
    let (engines, _) = engines_with_a_session(dir.path());
    let settings = engines.settings_for(None).expect("settings");
    assert_eq!(settings.resume, ResumeMode::New);
}

/// A stored session is opened by its id.
#[test]
fn a_stored_session_is_opened_by_its_id() {
    let dir = tempfile::tempdir().expect("a folder");
    let (engines, id) = engines_with_a_session(dir.path());
    let settings = engines.settings_for(Some(&id.0)).expect("settings");
    assert_eq!(settings.resume, ResumeMode::Session(id.0));
}

/// An id this project doesn't have is refused before any engine is built, with the error v1 keeps
/// for a session that doesn't exist: -32002 naming it in `data.sessionId`. Breaks if it goes back
/// to bad params, which a client can't tell from a malformed request.
#[test]
fn an_unknown_session_is_refused_as_not_found() {
    let dir = tempfile::tempdir().expect("a folder");
    let (engines, _) = engines_with_a_session(dir.path());
    let refused = engines.settings_for(Some("nope")).expect_err("unknown");
    assert_eq!(refused.code, RpcError::resource_not_found(None).code);
    assert_eq!(refused.data, Some(serde_json::json!({ "sessionId": "nope" })));
}

/// A session another luxe holds is refused with the words `--resume` uses.
#[test]
fn a_session_open_in_another_luxe_is_refused_with_the_reason() {
    let dir = tempfile::tempdir().expect("a folder");
    let (engines, id) = engines_with_a_session(dir.path());
    let store = open_session_store(dir.path());
    let lock = store.session_path(&id).expect("its file").with_extension("lock");
    let other_luxe = std::fs::File::create(lock).expect("a lock file");
    other_luxe.try_lock().expect("held");
    let refused = engines.settings_for(Some(&id.0)).expect_err("held elsewhere");
    assert_eq!(refused.code, RpcError::invalid_params().code);
    let reason = refused.data.expect("a reason").to_string();
    assert!(reason.contains(&format!("session {id} is already open in another luxe")), "{reason}");
}
