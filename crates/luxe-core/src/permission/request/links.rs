//! Links — the checks a path owes when a symbolic link sends it somewhere its spelling doesn't say.
//!
//! Rules match paths as written, so `notes.txt -> .env` would pass as `notes.txt`. A path a call
//! names is judged at its target too whenever a link on the way changes where it leads, and the
//! strictest answer wins as for every other check. Only links below the project count for a path
//! inside it: a project that itself sits behind one (macOS's `/tmp`, an immutable distro's
//! `/home`) would otherwise owe a second check on every call. A path outside the project counts
//! every link, since the guard asks about it either way.
//!
//! The answer is as good as the moment it's taken: a link swapped between the check and the tool
//! opening the file is out of its reach, as it is for any permission check made ahead of time.

use std::path::{Component, Path, PathBuf};

use super::{normalize, rule, Check, Rule, EXTERNAL_DIRECTORY};
use crate::paths;
use crate::permission::PermissionAction;

/// The checks `input` owes at its target, under `permission` and the out-of-project guard; none
/// when no link changes where it leads.
pub(super) fn target_checks(permission: &str, input: &str, root: &Path) -> Vec<Check> {
    let Some(target) = link_target(input, root) else { return Vec::new() };
    let rendered = paths::display(&target);
    let mut checks = vec![Check { permission: permission.into(), input: rendered.clone() }];
    if !paths::contains(&real_root(root), &target) {
        checks.push(Check { permission: EXTERNAL_DIRECTORY.into(), input: rendered });
    }
    checks
}

/// Where `input` really leads when it's outside the project only because of a link, else `None`.
pub(super) fn external_link_target(input: &str, root: &Path) -> Option<PathBuf> {
    link_target(input, root).filter(|target| !paths::contains(&real_root(root), target))
}

/// What an "always" answer adds for a link out of the project: its target's folder and everything
/// under it, for the guard and for `key`, or the target's own check would ask again next time.
pub(super) fn target_always(key: &str, input: &str, root: &Path) -> Vec<Rule> {
    let Some(folder) = external_link_target(input, root)
        .and_then(|target| target.parent().map(|folder| format!("{}/*", paths::display(folder))))
    else {
        return Vec::new();
    };
    [EXTERNAL_DIRECTORY, key]
        .into_iter()
        .map(|permission| rule(permission, &folder, PermissionAction::Allow))
        .collect()
}

/// Where `input` leads, when a link on the way makes that somewhere else than its spelling.
fn link_target(input: &str, root: &Path) -> Option<PathBuf> {
    if input.is_empty() {
        return None;
    }
    let lexical = normalize(input, root);
    let lexical_root = normalize(&root.to_string_lossy(), Path::new("/"));
    let (start, rest) = match lexical.strip_prefix(&lexical_root) {
        Ok(rest) => (lexical_root.clone(), rest),
        Err(_) => (PathBuf::new(), lexical.as_path()),
    };
    passes_through_link(start, rest).then(|| paths::real(&lexical)).flatten()
}

/// Whether a part of `rest`, taken from `start`, is a symbolic link. Stops at the first part that
/// doesn't exist, since nothing under it can.
fn passes_through_link(start: PathBuf, rest: &Path) -> bool {
    let mut current = start;
    for part in rest.components() {
        current.push(part);
        // A drive or root is where the spelling starts, not a link on the way, whatever the
        // filesystem says of it: wine reports `Z:\` as one, since it maps `/` through a link
        if !matches!(part, Component::Normal(_)) {
            continue;
        }
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_type().is_symlink() => return true,
            Ok(_) => {}
            Err(_) => return false,
        }
    }
    false
}

/// The project as the filesystem resolves it, so a target is compared like with like.
fn real_root(root: &Path) -> PathBuf {
    let lexical = normalize(&root.to_string_lossy(), Path::new("/"));
    paths::real(&lexical).unwrap_or(lexical)
}
