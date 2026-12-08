//! Terminal hints — which terminal luxe is in, read from the environment it sets, and the one
//! setting that makes it draw with the installed font.
//!
//! Checked most specific first: a terminal's own variable survives a multiplexer like tmux or
//! herdr, while `TERM_PROGRAM` names the multiplexer instead.

use super::{FONT_FAMILY, FONT_SHORT_FAMILY};

/// How to put the font to use in one terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalHint {
    /// The terminal by name, or `None` when the environment doesn't say
    pub terminal: Option<&'static str>,
    /// What to change, in words the reader can follow or paste
    pub setting: String,
}

/// The terminals luxe can name, each told apart by a variable it sets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Emulator {
    Kitty,
    Ghostty,
    WezTerm,
    Alacritty,
    Foot,
    WindowsTerminal,
    ITerm,
    AppleTerminal,
    VsCode,
    Konsole,
    Gnome,
}

/// The setting that uses the installed font in the terminal `env` describes.
pub fn terminal_hint(env: &dyn Fn(&str) -> Option<String>) -> TerminalHint {
    match detect(env) {
        Some(terminal) => {
            TerminalHint { terminal: Some(terminal.name()), setting: terminal.setting() }
        }
        None => TerminalHint {
            terminal: None,
            setting: format!("Set your terminal's font to {FONT_FAMILY}"),
        },
    }
}

/// The terminal `env` points at, by the first variable that names one.
fn detect(env: &dyn Fn(&str) -> Option<String>) -> Option<Emulator> {
    let has = |name: &str| env(name).is_some_and(|value| !value.is_empty());
    let term = env("TERM").unwrap_or_default();
    let program = env("TERM_PROGRAM").unwrap_or_default();
    let by_variable = [
        (has("KITTY_WINDOW_ID") || term == "xterm-kitty", Emulator::Kitty),
        (has("GHOSTTY_RESOURCES_DIR") || term == "xterm-ghostty", Emulator::Ghostty),
        (has("WEZTERM_EXECUTABLE"), Emulator::WezTerm),
        (has("ALACRITTY_WINDOW_ID") || term == "alacritty", Emulator::Alacritty),
        (term.starts_with("foot"), Emulator::Foot),
        (has("WT_SESSION"), Emulator::WindowsTerminal),
        (has("KONSOLE_VERSION"), Emulator::Konsole),
    ];
    let found = by_variable.into_iter().find_map(|(matched, terminal)| matched.then_some(terminal));
    found.or_else(|| by_program(&program)).or_else(|| has("VTE_VERSION").then_some(Emulator::Gnome))
}

/// The terminals known only by the `TERM_PROGRAM` they set.
fn by_program(program: &str) -> Option<Emulator> {
    match program {
        "iTerm.app" => Some(Emulator::ITerm),
        "Apple_Terminal" => Some(Emulator::AppleTerminal),
        "vscode" => Some(Emulator::VsCode),
        "WezTerm" => Some(Emulator::WezTerm),
        "ghostty" => Some(Emulator::Ghostty),
        _ => None,
    }
}

impl Emulator {
    fn name(self) -> &'static str {
        match self {
            Self::Kitty => "kitty",
            Self::Ghostty => "Ghostty",
            Self::WezTerm => "WezTerm",
            Self::Alacritty => "Alacritty",
            Self::Foot => "foot",
            Self::WindowsTerminal => "Windows Terminal",
            Self::ITerm => "iTerm2",
            Self::AppleTerminal => "Terminal",
            Self::VsCode => "VS Code",
            Self::Konsole => "Konsole",
            Self::Gnome => "GNOME Terminal",
        }
    }

    fn setting(self) -> String {
        let short = FONT_SHORT_FAMILY;
        let picker = |path: &str| format!("{path}, choose {FONT_FAMILY}");
        match self {
            Self::Kitty => format!("In kitty.conf: font_family {short}"),
            Self::Ghostty => format!("In Ghostty's config: font-family = {short}"),
            Self::WezTerm => format!("In .wezterm.lua: config.font = wezterm.font(\"{short}\")"),
            Self::Alacritty => format!("In alacritty.toml: font.normal.family = \"{short}\""),
            Self::Foot => format!("In foot.ini: font={short}:size=11"),
            Self::VsCode => {
                format!("In settings.json: \"terminal.integrated.fontFamily\": \"{short}\"")
            }
            Self::WindowsTerminal => picker("Settings › your profile › Appearance › Font face"),
            Self::ITerm => picker("Settings › Profiles › Text › Font"),
            Self::AppleTerminal => picker("Settings › Profiles › Text › Font › Change"),
            Self::Konsole => picker("Settings › Edit Current Profile › Appearance › Font"),
            Self::Gnome => picker("Preferences › your profile › Custom font"),
        }
    }
}
