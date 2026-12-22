//! ACP commands — the luxe slash commands that make sense in an editor, and how a prompt names one.
//!
//! The editor lists them from `available_commands_update` and sends one back as an ordinary prompt
//! reading `/name args`, so the list and the reading of a prompt come from one table.

use agent_client_protocol_schema::v1::{
    AvailableCommand, AvailableCommandInput, AvailableCommandsUpdate, ContentBlock, SessionUpdate,
    UnstructuredCommandInput,
};
use luxe_core::engine::Action;

/// A luxe command an editor can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Command {
    /// Summarize the conversation now, optionally keeping a focus
    Compact,
    /// Show what fills the context window
    Context,
    /// Show what the session has cost
    Cost,
    /// Start a fresh session
    New,
}

impl Command {
    /// Every command, in the order the editor lists them.
    pub(super) const ALL: [Command; 4] =
        [Command::Compact, Command::Context, Command::Cost, Command::New];

    /// The name typed after the slash.
    pub(super) fn name(self) -> &'static str {
        match self {
            Command::Compact => "compact",
            Command::Context => "context",
            Command::Cost => "cost",
            Command::New => "new",
        }
    }

    /// What the terminal says the command does.
    fn description(self) -> &'static str {
        match self {
            Command::Compact => "Summarizes the conversation now, whatever the occupancy.",
            Command::Context => {
                "What is occupying the context window, ranked, with what to do about each."
            }
            Command::Cost => "What this session has cost, by model and by kind of token.",
            Command::New => {
                "Starts a fresh session; the one you leave is kept, and can be resumed."
            }
        }
    }

    /// The hint for what follows the name, for a command that takes something.
    fn input_hint(self) -> Option<&'static str> {
        matches!(self, Command::Compact).then_some("what the summary should keep")
    }

    fn listing(self) -> AvailableCommand {
        let hint = self.input_hint().map(UnstructuredCommandInput::new);
        AvailableCommand::new(self.name(), self.description())
            .input(hint.map(AvailableCommandInput::Unstructured))
    }
}

/// The update that lists the commands.
pub(super) fn available() -> SessionUpdate {
    let listed = Command::ALL.iter().map(|command| command.listing()).collect();
    SessionUpdate::AvailableCommandsUpdate(AvailableCommandsUpdate::new(listed))
}

/// The command a prompt's text names, and what follows the name.
///
/// Only the whole text counts: a `/compact` in the middle of a sentence is a sentence, and a name
/// luxe doesn't list (`/review`, a path like `/etc/hosts`) is the model's to read.
pub(super) fn parse(text: &str) -> Option<(Command, &str)> {
    let rest = text.trim().strip_prefix('/')?;
    let (name, arguments) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let command = Command::ALL.into_iter().find(|command| command.name() == name)?;
    Some((command, arguments.trim()))
}

/// What a prompt that is only a command asks for.
#[derive(Debug)]
pub(super) enum Run {
    /// An action for the engine, which ends the prompt when it reports the command finished
    Engine(Box<Action>),
    /// `/cost`, answered from what the session has reported
    Cost,
}

/// The command a prompt is, when it is only that.
///
/// Anything alongside the text (an image, a file, a selection) makes it a message: what a person
/// attached is theirs, and would otherwise be read as the command's argument.
pub(super) fn run_for(blocks: &[ContentBlock]) -> Option<Run> {
    let [ContentBlock::Text(block)] = blocks else {
        return None;
    };
    let (command, arguments) = parse(&block.text)?;
    Some(match command {
        Command::Compact => Run::Engine(Box::new(Action::CompactNow {
            focus: Some(arguments.to_string()).filter(|text| !text.is_empty()),
        })),
        Command::Context => Run::Engine(Box::new(Action::RequestContextComposition)),
        Command::Cost => Run::Cost,
        Command::New => Run::Engine(Box::new(Action::NewSession)),
    })
}

#[cfg(test)]
mod tests;
