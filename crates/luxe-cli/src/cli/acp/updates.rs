//! ACP updates — the engine's events as `session/update` payloads, and a turn's end as a stop reason.
//!
//! Pure: an event in, updates out, with only the tool calls already announced remembered, since ACP
//! announces a call once (`tool_call`) and changes it after (`tool_call_update`). Tool calls come
//! from the bridge's activity cards rather than raw tool events, so the editor gets the same labels
//! and states the TUI draws.

use std::collections::HashMap;
use std::path::PathBuf;

use agent_client_protocol_schema::v1::{
    Content, ContentBlock, ContentChunk, Diff, SessionUpdate, StopReason, TextContent, ToolCall,
    ToolCallContent, ToolCallLocation, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields,
    ToolKind,
};
use luxe_core::activity::{ToolActivity, ToolActivityState};
use luxe_core::text_files::{EditorChanges, TextFiles};
use luxe_core::Event;

/// Turns one session's events into updates.
#[derive(Debug)]
pub(super) struct Translator {
    /// Calls the editor knows about, by id, with the tool each runs and whether it has ended
    calls: HashMap<String, (String, bool)>,
    /// The order calls were announced in, newest last
    order: Vec<String>,
    /// The session's folder, which a relative path in a call is relative to
    cwd: PathBuf,
    /// Each call's arguments, by id, from the message that made it: the activity card carries only
    /// a bounded, redacted preview of them
    arguments: HashMap<String, serde_json::Value>,
    /// What the editor's seam changed in each file, for the diff on a finished edit's card
    changes: Option<EditorChanges>,
    /// The context fill and spend the editor was last told
    usage: usage::UsageMeter,
    /// The checklist the editor was last told
    plan: plan::PlanCard,
    /// What each running shell call's card last showed, so an unchanged one isn't re-sent
    shown: HashMap<String, Vec<String>>,
}

impl Translator {
    /// A translator for a session working in `cwd`.
    pub(super) fn new(cwd: PathBuf) -> Self {
        Self {
            calls: HashMap::new(),
            order: Vec::new(),
            cwd,
            arguments: HashMap::new(),
            changes: None,
            usage: usage::UsageMeter::default(),
            plan: plan::PlanCard::default(),
            shown: HashMap::new(),
        }
    }

    /// A translator for a session in `cwd` whose files go through `files`: an `edit` or `write` the
    /// seam took shows as the diff it made, when the seam keeps one.
    pub(super) fn for_session(cwd: PathBuf, files: Option<&dyn TextFiles>) -> Self {
        let translator = Self::new(cwd);
        match files.and_then(|files| files.editor_changes()) {
            Some(changes) => translator.with_changes(changes),
            None => translator,
        }
    }

    fn with_changes(mut self, changes: EditorChanges) -> Self {
        self.changes = Some(changes);
        self
    }

    /// The updates `event` makes, often none.
    pub(super) fn translate(&mut self, event: &Event) -> Vec<SessionUpdate> {
        // A command's result, which the terminal draws as a line or a table
        if let Some(text) = results::text_of(event) {
            return vec![results::paragraph(&text)];
        }
        let update = match event {
            Event::TokenDelta { delta, .. } if !delta.is_empty() => {
                SessionUpdate::AgentMessageChunk(chunk(delta))
            }
            Event::ThinkingDelta { delta, .. } if !delta.is_empty() => {
                SessionUpdate::AgentThoughtChunk(chunk(delta))
            }
            Event::ToolActivityUpdated(activity) => self.tool_update(activity),
            Event::MessageCommitted { message, .. } => {
                self.remember_calls(message);
                return Vec::new();
            }
            // In the conversation, since a v1 client has no other place that's sure to show it,
            // worded as the TUI's system lines are: Markdown markers would italicize a notice's
            // underscores and bold a prefix the TUI doesn't
            Event::Error(message) => {
                SessionUpdate::AgentMessageChunk(chunk(&format!("\n\n[error] {message}\n\n")))
            }
            Event::Notice(message) => {
                SessionUpdate::AgentMessageChunk(chunk(&format!("\n\n{message}\n\n")))
            }
            _ => return self.meters(event),
        };
        vec![update]
    }

    /// The updates from the figures and lists an event changes: the meter, the checklist.
    fn meters(&mut self, event: &Event) -> Vec<SessionUpdate> {
        let usage = self.usage.update(event);
        usage.into_iter().chain(self.plan.update(event)).collect()
    }

    /// Keeps the arguments of a call a replayed message made, as a live message's are kept, so its
    /// card can name the files it was about.
    pub(super) fn remember_arguments(&mut self, call: &str, arguments: &serde_json::Value) {
        self.arguments.insert(call.to_string(), arguments.clone());
    }

    /// The card for `activity` as it now stands.
    pub(super) fn card(&mut self, activity: &ToolActivity) -> SessionUpdate {
        self.tool_update(activity)
    }

    /// The newest call to `tool` that hasn't ended: the one a permission prompt is about, since
    /// luxe runs one call at a time and asks as it dispatches.
    pub(super) fn open_call(&self, tool: &str) -> Option<&str> {
        self.order
            .iter()
            .rev()
            .map(String::as_str)
            .find(|id| self.calls.get(*id).is_some_and(|(name, ended)| name == tool && !ended))
    }

    /// Keeps the arguments of the calls `message` makes, for the cards that follow.
    fn remember_calls(&mut self, message: &luxe_core::message::Message) {
        for block in &message.content {
            if let luxe_core::message::ContentBlock::ToolCall { id, arguments, .. } = block {
                self.arguments.insert(id.clone(), arguments.clone());
            }
        }
    }

    /// The absolute paths a `read`, `edit` or `write` call is about, as the tool itself reads its
    /// arguments.
    fn files_of(&self, call: &str, tool: &str) -> Vec<PathBuf> {
        let Some(arguments) = self.arguments.get(call) else { return Vec::new() };
        let named = match tool {
            "read" => luxe_tools::read::target_paths(arguments),
            "edit" => luxe_tools::edit::target_paths(arguments),
            "write" => luxe_tools::write::target_paths(arguments),
            _ => Vec::new(),
        };
        let absolute = |path: &String| self.cwd.join(luxe_core::paths::native(path).as_ref());
        named.iter().map(absolute).collect()
    }

    /// The diff a finished `edit` or `write` made, when the editor's seam took it.
    fn diff(&self, activity: &ToolActivity) -> Option<ToolCallContent> {
        let wrote = matches!(activity.name.as_str(), "edit" | "write");
        if !wrote || activity.state != ToolActivityState::Succeeded {
            return None;
        }
        let path = self.files_of(&activity.call_id, &activity.name).into_iter().next()?;
        let change = self.changes.as_ref()?.take(&path)?;
        Some(ToolCallContent::Diff(Diff::new(path, change.new).old_text(change.old)))
    }

    /// The files a call is about, for the editor to open, and the line a `read` starts at.
    fn locations(&self, call: &str, tool: &str) -> Vec<ToolCallLocation> {
        let offset = self.arguments.get(call).and_then(|arguments| arguments.get("offset"));
        // 1-based, as the tool reads it: 0 means the top of the file, which needs no line
        let line = offset.and_then(serde_json::Value::as_u64).filter(|n| *n >= 1);
        let line = line.and_then(|n| u32::try_from(n).ok());
        let located = |path: PathBuf| match line {
            Some(line) => ToolCallLocation::new(path).line(line),
            None => ToolCallLocation::new(path),
        };
        self.files_of(call, tool).into_iter().map(located).collect()
    }

    /// What a call shows under its title: a `bash` command that has a card body, then its output.
    ///
    /// A `bash` card body is the command, not what it printed, so it is its own block and the
    /// output follows it, as in the terminal. Another tool's body is what it shows in full (a
    /// `write`'s file), and stands in for an output it doesn't have.
    fn output(&self, activity: &ToolActivity) -> Vec<String> {
        let file = self.files_of(&activity.call_id, &activity.name).into_iter().next();
        let file = file.as_deref().and_then(std::path::Path::to_str);
        let body = activity.card_body.as_ref().map(|body| body.text.as_str());
        let fenced = |text: Option<&str>| {
            let text = text.filter(|text| !text.trim().is_empty())?;
            Some(fence::fenced(&activity.name, file, text))
        };
        if activity.name == "bash" {
            return [fenced(body), fenced(activity.output_preview.as_deref())]
                .into_iter()
                .flatten()
                .collect();
        }
        let text = body.or(activity.output_preview.as_deref()).or(activity.summary.as_deref());
        fenced(text).into_iter().collect()
    }

    /// A running shell call's card, when what it shows has changed since the card last showed it.
    ///
    /// Content in an update replaces the card's, so the whole of it is sent: a `bash` command, then
    /// the output so far. Compared with what the card last showed, not with the output alone,
    /// because a command still being written grows too. Another tool's preview is an echo of a
    /// result the finished card shows in full, so it isn't live.
    fn live_output(&mut self, activity: &ToolActivity) -> Vec<ToolCallContent> {
        if !matches!(activity.name.as_str(), "bash" | "test") {
            return Vec::new();
        }
        let now = self.output(activity);
        let before = self.shown.get(&activity.call_id).map_or(&[][..], Vec::as_slice);
        if before == now.as_slice() {
            return Vec::new();
        }
        self.shown.insert(activity.call_id.clone(), now.clone());
        text_blocks(now)
    }

    /// How many calls' arguments are held.
    #[cfg(test)]
    fn remembered(&self) -> usize {
        self.arguments.len()
    }

    fn tool_update(&mut self, activity: &ToolActivity) -> SessionUpdate {
        let id = activity.call_id.clone();
        let ended = activity.state.is_terminal();
        let title = title(activity);
        let status = status(activity.state);
        let mut content =
            if ended { text_blocks(self.output(activity)) } else { self.live_output(activity) };
        content.extend(self.diff(activity));
        let known = self.calls.contains_key(&id);
        let locations = if known { Vec::new() } else { self.locations(&id, &activity.name) };
        if ended {
            self.shown.remove(&id);
            // A `write`'s arguments hold the whole file, and nothing reads them after the last card
            self.arguments.remove(&id);
        }
        self.calls.insert(id.clone(), (activity.name.clone(), ended));
        if known {
            let fields = ToolCallUpdateFields::new().title(title).status(status);
            let fields = if content.is_empty() { fields } else { fields.content(content) };
            return SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(id, fields));
        }
        self.order.push(id.clone());
        let call = ToolCall::new(id, title).kind(kind(&activity.name)).status(status);
        SessionUpdate::ToolCall(call.content(content).locations(locations))
    }
}

/// How a turn's end reads to the editor, or the error to answer the prompt with instead.
///
/// The engine names non-model endings in words (`luxe_core::engine::turn`); one it adds later
/// reads as an ordinary end rather than failing the prompt.
pub(super) fn stop_reason(reason: &luxe_core::event::StopReason) -> Result<StopReason, ()> {
    use luxe_core::event::StopReason as Ended;
    let Ended::Other(words) = reason else { return Ok(StopReason::EndTurn) };
    match words.as_str() {
        "cancelled" => Ok(StopReason::Cancelled),
        "tool limit" => Ok(StopReason::MaxTurnRequests),
        "truncated" => Ok(StopReason::MaxTokens),
        "prompt blocked" => Ok(StopReason::Refusal),
        "error" => Err(()),
        _ => Ok(StopReason::EndTurn),
    }
}

pub(super) fn chunk(text: &str) -> ContentChunk {
    ContentChunk::new(ContentBlock::Text(TextContent::new(text)))
}

/// `texts` as the text blocks of a card's content.
fn text_blocks(texts: Vec<String>) -> Vec<ToolCallContent> {
    let block =
        |text| ToolCallContent::Content(Content::new(ContentBlock::Text(TextContent::new(text))));
    texts.into_iter().map(block).collect()
}

/// The card's title, as the TUI's header reads: the tool's name, then what the call was about.
///
/// The subject is left off where the card body already shows the whole payload (a `bash`
/// command, a `web_search`'s queries), since the header would only repeat its first line.
fn title(activity: &ToolActivity) -> String {
    let subject: String = header_subject(activity).chars().filter(|c| !c.is_control()).collect();
    match subject.trim() {
        "" => activity.name.clone(),
        subject => format!("{}  {subject}", activity.name),
    }
}

/// What a card header says the call was about, or nothing when its body says it in full.
fn header_subject(activity: &ToolActivity) -> &str {
    let whole_payload =
        activity.card_body.as_ref().is_some_and(|body| body.collapsed_lines.is_none());
    let restated =
        whole_payload && matches!(activity.name.as_str(), "bash" | "web_search" | "websearch");
    if restated {
        return "";
    }
    &activity.label
}

fn status(state: ToolActivityState) -> ToolCallStatus {
    match state {
        ToolActivityState::Composing | ToolActivityState::Queued => ToolCallStatus::Pending,
        ToolActivityState::Running => ToolCallStatus::InProgress,
        ToolActivityState::Succeeded => ToolCallStatus::Completed,
        ToolActivityState::Failed
        | ToolActivityState::Cancelled
        | ToolActivityState::Interrupted => ToolCallStatus::Failed,
    }
}

/// The ACP kind for a luxe tool, which picks the icon the editor shows beside the call.
fn kind(tool: &str) -> ToolKind {
    match tool {
        "read" | "read_symbol" | "module_report" => ToolKind::Read,
        "edit" | "write" | "ast_grep" => ToolKind::Edit,
        "grep" | "glob" | "symbol_search" | "impact" | "lsp_navigation" => ToolKind::Search,
        "bash" | "test" | "debug" => ToolKind::Execute,
        "web_fetch" | "web_search" => ToolKind::Fetch,
        "todo" => ToolKind::Think,
        _ => ToolKind::Other,
    }
}

mod fence;
mod plan;
pub(super) mod results;
#[cfg(test)]
mod tests;
mod usage;
