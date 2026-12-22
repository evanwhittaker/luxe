//! Symbolic links — a path is judged where it leads as well as how it is spelled.

use std::os::unix::fs::symlink;

use super::*;
use crate::permission::PermissionAction::{Allow, Ask, Deny};
use crate::permission::{rule, PermissionEngine};

/// A project and a directory beside it, in a fresh temp dir.
struct Layout {
    _dir: tempfile::TempDir,
    project: PathBuf,
    outside: PathBuf,
}

fn layout() -> Layout {
    let dir = tempfile::tempdir().expect("temp dir");
    let project = dir.path().join("project");
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(project.join("secret")).expect("project");
    std::fs::create_dir_all(&outside).expect("outside");
    Layout { _dir: dir, project, outside }
}

fn guardrails() -> PermissionEngine {
    PermissionEngine::permissive()
}

fn decide(engine: &PermissionEngine, tool: &str, args: serde_json::Value, root: &Path) -> String {
    format!("{:?}", engine.decide(&build_request(tool, &args, root)))
}

/// Breaks if `read` judges only the link's own name: `notes.txt` is allowed, its target is not.
#[test]
fn reading_a_link_to_a_secret_is_denied() {
    let at = layout();
    std::fs::write(at.project.join("secret/.env"), "KEY=1").expect("secret");
    symlink(".env", at.project.join("secret/notes.txt")).expect("link");
    let engine = guardrails();
    let read = |args| decide(&engine, "read", args, &at.project);
    assert_eq!(read(json!({"path": "secret/notes.txt"})), format!("{Deny:?}"));
    assert_eq!(read(json!({"paths": ["src.rs", "secret/notes.txt"]})), format!("{Deny:?}"));
}

/// Breaks if `edit` and `write` skip the target: a rule about `vault/` has to hold for a link into
/// it, whichever tool writes.
#[test]
fn writing_through_a_link_meets_the_targets_rules() {
    let at = layout();
    std::fs::create_dir_all(at.project.join("vault")).expect("vault");
    std::fs::write(at.project.join("vault/key.md"), "k").expect("key");
    symlink("vault/key.md", at.project.join("notes.md")).expect("link");
    let engine = PermissionEngine::new(vec![rule("edit", "*/vault/*", Deny)], vec![], false);
    for tool in ["edit", "write"] {
        let verdict = decide(&engine, tool, json!({"path": "notes.md"}), &at.project);
        assert_eq!(verdict, format!("{Deny:?}"), "{tool}");
    }
}

/// Breaks if an applied change's paths skip the target: an `ast_grep` replace on a link rewrites
/// the file behind it, so the edit rule about `vault/` holds there too.
#[test]
fn an_applied_replace_through_a_link_meets_the_targets_rules() {
    let at = layout();
    std::fs::create_dir_all(at.project.join("vault")).expect("vault");
    std::fs::write(at.project.join("vault/key.md"), "k").expect("key");
    symlink("vault/key.md", at.project.join("notes.md")).expect("link");
    let engine = PermissionEngine::new(vec![rule("edit", "*/vault/*", Deny)], vec![], false);
    let args = json!({"action": "replace", "apply": true, "pattern": "k", "paths": ["notes.md"]});
    assert_eq!(decide(&engine, "ast_grep", args, &at.project), format!("{Deny:?}"));
}

/// Breaks if a search root is taken at its word: `grep` on a link reads the secret behind it.
#[test]
fn searching_a_link_to_a_secret_is_denied() {
    let at = layout();
    std::fs::write(at.project.join("secret/.env"), "KEY=1").expect("secret");
    symlink(".env", at.project.join("secret/notes.txt")).expect("link");
    let verdict = decide(
        &guardrails(),
        "grep",
        json!({"pattern": "KEY", "path": "secret/notes.txt"}),
        &at.project,
    );
    assert_eq!(verdict, format!("{Deny:?}"));
}

/// Breaks if the out-of-project guard reads the spelling: a link inside the project that leads out
/// of it asks, for a file and for a folder a search names.
#[test]
fn a_link_out_of_the_project_asks() {
    let at = layout();
    std::fs::write(at.outside.join("diary.md"), "d").expect("diary");
    symlink(at.outside.join("diary.md"), at.project.join("diary.md")).expect("file link");
    symlink(&at.outside, at.project.join("elsewhere")).expect("folder link");
    let engine = guardrails();
    let verdict = |tool, args| decide(&engine, tool, args, &at.project);
    assert_eq!(verdict("read", json!({"path": "diary.md"})), format!("{Ask:?}"));
    assert_eq!(verdict("read", json!({"path": "elsewhere/diary.md"})), format!("{Ask:?}"));
    assert_eq!(verdict("glob", json!({"pattern": "*", "path": "elsewhere"})), format!("{Ask:?}"));
}

/// Breaks if a file that doesn't exist yet escapes the check: its folder is a link out.
#[test]
fn a_new_file_in_a_linked_folder_asks() {
    let at = layout();
    symlink(&at.outside, at.project.join("elsewhere")).expect("folder link");
    let args = json!({"path": "elsewhere/new.md", "content": "x"});
    assert_eq!(decide(&guardrails(), "write", args, &at.project), format!("{Ask:?}"));
}

/// Breaks if every path gets a second check: no link, nothing added.
#[test]
fn a_plain_file_owes_no_extra_check() {
    let at = layout();
    std::fs::write(at.project.join("main.rs"), "fn main() {}").expect("file");
    let request = build_request("read", &json!({"path": "main.rs"}), &at.project);
    assert_eq!(request.checks.len(), 1, "{:?}", request.checks);
}

/// Breaks if the project's own location counts as a link: a project reached through one (macOS's
/// `/tmp`, an immutable distro's `/home`) would ask about every file in it.
#[test]
fn a_project_reached_through_a_link_is_still_the_project() {
    let at = layout();
    std::fs::write(at.project.join("main.rs"), "fn main() {}").expect("file");
    let via = at.outside.join("via");
    symlink(&at.project, &via).expect("project link");
    let request = build_request("read", &json!({"path": "main.rs"}), &via);
    assert_eq!(request.checks.len(), 1, "{:?}", request.checks);
    assert_eq!(
        decide(&guardrails(), "read", json!({"path": "main.rs"}), &via),
        format!("{Allow:?}")
    );
}

/// Breaks if a dangling link is resolved to somewhere: it has no target to judge, and a write
/// replaces the link itself.
#[test]
fn a_dangling_link_is_judged_as_written() {
    let at = layout();
    symlink(at.outside.join("gone.md"), at.project.join("gone.md")).expect("link");
    let args = json!({"path": "gone.md"});
    assert_eq!(decide(&guardrails(), "read", args, &at.project), format!("{Allow:?}"));
}

/// Breaks if "always" covers only the spelling: the target's folder would ask again next time.
#[test]
fn always_for_a_link_out_covers_its_target() {
    let at = layout();
    std::fs::write(at.outside.join("diary.md"), "d").expect("diary");
    symlink(at.outside.join("diary.md"), at.project.join("diary.md")).expect("link");
    let mut engine = guardrails();
    let request = build_request("read", &json!({"path": "diary.md"}), &at.project);
    engine.approve(request.always.clone());
    assert_eq!(engine.decide(&request), Allow, "{:?}", request.always);
}

/// Breaks if "always" on a search through a link covers only the folder as written. Two cases: a
/// link in the project to a folder outside it, and an outside path that itself goes through a link,
/// as `/tmp` does on macOS, where every later search there would ask again.
#[test]
fn always_for_a_search_through_a_link_covers_its_target() {
    let at = layout();
    std::fs::create_dir_all(at.outside.join("real/sub")).expect("real");
    symlink(at.outside.join("real"), at.project.join("elsewhere")).expect("in-project link");
    symlink(at.outside.join("real"), at.outside.join("alias")).expect("outside link");
    let alias = at.outside.join("alias").to_string_lossy().into_owned();
    for scope in ["elsewhere".to_string(), alias] {
        let mut engine = guardrails();
        let search = |path: String| {
            build_request("grep", &json!({"pattern": "x", "path": path}), &at.project)
        };
        let request = search(scope.clone());
        assert_eq!(engine.decide(&request), Ask, "{scope}");
        engine.approve(request.always.clone());
        assert_eq!(engine.decide(&request), Allow, "{scope}: {:?}", request.always);
        assert_eq!(engine.decide(&search(format!("{scope}/sub"))), Allow, "{scope}/sub");
    }
}

/// Breaks if the external-work record and the guard disagree: a write through a link out of the
/// project changes the file outside, so that is the one recorded.
#[test]
fn external_target_names_where_a_link_leads() {
    let at = layout();
    std::fs::write(at.outside.join("diary.md"), "d").expect("diary");
    symlink(at.outside.join("diary.md"), at.project.join("diary.md")).expect("link");
    let target = external_target("edit", &json!({"path": "diary.md"}), &at.project);
    let real = at.outside.join("diary.md").canonicalize().expect("real");
    assert_eq!(target, Some(real));
    let plain = external_target("edit", &json!({"path": "main.rs"}), &at.project);
    assert_eq!(plain, None, "a file of the project's own is not external");
}
