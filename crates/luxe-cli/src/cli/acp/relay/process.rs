//! Relay processes — starting a child `luxe --acp` in another project, and ending it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use agent_client_protocol_schema::v1::Error as RpcError;
use luxe_core::program::TreeGuard;
use serde_json::Value;

use super::{ChildLauncher, ChildPipes};

/// Set in a child's environment: a luxe that has it serves one project and starts no children.
pub(in crate::cli::acp) const RELAYED_ENV: &str = "LUXE_ACP_RELAYED";

/// Flags a child takes with a value: how to reach a model and how much to allow. Nothing that names
/// a project, a session or a worktree; those belong to the luxe they were given to.
const WITH_VALUE: &[&str] = &[
    "--provider",
    "--model",
    "--api-key",
    "--base-url",
    "--thinking",
    "--permission-mode",
    "--on-ask",
    "--no-tool",
    "--with-tool",
];

/// Switches a child takes. `--trust-project` is left out on purpose: you trusted the project you
/// started luxe in, not every folder an editor later opens a session in.
const SWITCHES: &[&str] = &["--acp", "--plan", "--read-only", "--yolo", "--auto-approve"];

/// The running child, killed with everything it started when dropped.
pub(in crate::cli::acp) struct ChildProcess {
    // Fields drop in order: the tree first, then the child handle, which reaps it
    _tree: TreeGuard,
    _child: tokio::process::Child,
}

/// Starts children as this same luxe executable, with the launch flags that carry over.
pub(in crate::cli::acp) struct ProcessLauncher {
    program: PathBuf,
    args: Vec<OsString>,
}

impl ProcessLauncher {
    /// A launcher for this process's own executable and command line.
    pub(in crate::cli::acp) fn for_this_process() -> std::io::Result<Self> {
        let program = std::env::current_exe()?;
        Ok(Self { program, args: relay_args(std::env::args_os().skip(1)) })
    }
}

impl ChildLauncher for ProcessLauncher {
    fn launch(&self, root: &Path) -> Result<ChildPipes, RpcError> {
        let mut command = tokio::process::Command::new(&self.program);
        command.args(&self.args).current_dir(root).env(RELAYED_ENV, "1");
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        command.kill_on_drop(true);
        // Its own process group, so ending it reaches the tools it is running too
        luxe_core::program::detach_from_terminal(&mut command);
        let mut child = command.spawn().map_err(|error| {
            let reason = format!("could not start luxe in {}: {error}", root.display());
            RpcError::internal_error().data(Value::String(reason))
        })?;
        let tree = TreeGuard::arm(&child);
        let input = child.stdin.take().expect("stdin is piped above");
        let output = child.stdout.take().expect("stdout is piped above");
        let process = ChildProcess { _tree: tree, _child: child };
        Ok(ChildPipes { input: Box::new(input), output: Box::new(output), process: Some(process) })
    }
}

/// The launch arguments a child gets: the allowed flags of `args`, in order, and `--acp`.
///
/// An allowlist rather than a list of what to drop, so a project-scoped flag added later stays with
/// the luxe it was given to unless it is added here on purpose.
pub(super) fn relay_args(args: impl IntoIterator<Item = OsString>) -> Vec<OsString> {
    let mut kept = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let Some(text) = arg.to_str() else { continue };
        let (name, inline_value) = text.split_once('=').map_or((text, false), |(n, _)| (n, true));
        if SWITCHES.contains(&text) {
            kept.push(arg);
        } else if WITH_VALUE.contains(&name) {
            kept.push(arg.clone());
            if !inline_value {
                kept.extend(args.next());
            }
        }
    }
    if !kept.iter().any(|arg| arg == "--acp") {
        kept.push("--acp".into());
    }
    kept
}
