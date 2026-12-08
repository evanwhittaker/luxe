//! The Icons step, drawn: the question, the sample, the three answers, and where an install stands.

use ratatui::{
    layout::Rect,
    style::Modifier,
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
    Frame,
};

use super::{FontInstall, IconsRow, IconsStep};
use crate::glyphs::{GlyphTier, Icon, Mark};
use crate::mouse::{HitRegions, MouseTarget};
use crate::theme::styles::ThemeStyles;
use crate::widgets::selection_block;
use luxe_core::font_setup::FONT_FAMILY;

/// Everyday icons from across the product, for the sample's first row.
const EVERYDAY: [Icon; 10] = [
    Icon::Folder,
    Icon::Branch,
    Icon::PullRequest,
    Icon::GitHub,
    Icon::Model,
    Icon::Thinking,
    Icon::Plan,
    Icon::Changes,
    Icon::Mcp,
    Icon::ModeBuild,
];

/// The marks only Nerd Fonts 3.5 and later have, each with its name.
const BRANDS: [(Icon, &str); 3] = [
    (Icon::ProviderOpenAi, "OpenAI"),
    (Icon::ModelClaude, "Claude"),
    (Icon::ProviderCopilot, "Copilot"),
];

impl IconsStep {
    /// Draw the step into `body`.
    pub(crate) fn render(
        &self,
        f: &mut Frame,
        body: Rect,
        theme: &ThemeStyles,
        hit: &std::cell::RefCell<HitRegions>,
    ) {
        render_intro(f, body, theme);
        let list_top = body.y + 6;
        let list = Rect { y: list_top, height: body.bottom().saturating_sub(list_top), ..body };
        let used = self.render_rows(f, list, theme, hit);
        let status = Rect { y: list.y + used, height: list.height.saturating_sub(used), ..list };
        // untrimmed, so the setting keeps the indent that sets it apart
        let lines = Paragraph::new(self.status_lines(theme)).wrap(Wrap { trim: false });
        f.render_widget(lines, status);
        if matches!(self.install, FontInstall::Done { .. } | FontInstall::Failed(_)) {
            hit.borrow_mut().mark_screen(status, crate::mouse::ScreenArea::SetupFont);
        }
    }

    /// The answers, as selection blocks; returns the rows drawn.
    fn render_rows(
        &self,
        f: &mut Frame,
        list: Rect,
        theme: &ThemeStyles,
        hit: &std::cell::RefCell<HitRegions>,
    ) -> u16 {
        let width = usize::from(list.width);
        let mut lines: Vec<Line<'static>> = Vec::new();
        let mut regions = hit.borrow_mut();
        for (index, row) in IconsRow::ALL.iter().enumerate() {
            let chosen = index == self.row;
            let y = list.y + lines.len() as u16;
            if y < list.bottom() {
                let height = 2.min(list.bottom() - y);
                regions
                    .push(Rect::new(list.x, y, list.width, height), MouseTarget::ConfigRow(index));
            }
            lines.extend(self.row_lines(*row, chosen, width, theme));
        }
        drop(regions);
        let drawn = (lines.len() as u16).min(list.height);
        f.render_widget(Paragraph::new(lines), list);
        drawn + 1
    }

    /// One answer: its label, then what it does.
    fn row_lines(
        &self,
        row: IconsRow,
        chosen: bool,
        width: usize,
        theme: &ThemeStyles,
    ) -> Vec<Line<'static>> {
        let cursor =
            Span::styled(Mark::Cursor.gutter(chosen), theme.accent.add_modifier(Modifier::BOLD));
        let label = Span::styled(self.label(row), theme.label_on(chosen));
        let detail = vec![Span::raw("  "), Span::styled(self.detail(row), theme.muted)];
        selection_block(vec![vec![cursor, label], detail], width, chosen, theme)
    }

    fn label(&self, row: IconsRow) -> &'static str {
        match (row, &self.install) {
            (IconsRow::SeeThemAll, _) => "I can see them all",
            (IconsRow::Install, FontInstall::Running) => "Installing a Nerd Font…",
            (IconsRow::Install, FontInstall::Done { .. }) => "Install the Nerd Font again",
            (IconsRow::Install, _) => "Install a Nerd Font for me",
            (IconsRow::Plain, _) => "Use plain shapes",
        }
    }

    fn detail(&self, row: IconsRow) -> String {
        match row {
            IconsRow::SeeThemAll => "Use these icons, OpenAI's and Claude's marks too".into(),
            IconsRow::Install => format!("{FONT_FAMILY}, from GitHub into your own fonts folder"),
            IconsRow::Plain => "Shapes every font has. Change this later in /settings".into(),
        }
    }

    /// What the install has to say, under the answers.
    fn status_lines(&self, theme: &ThemeStyles) -> Vec<Line<'static>> {
        match &self.install {
            FontInstall::NotAsked => Vec::new(),
            FontInstall::Running => vec![Line::from(Span::styled(
                format!("Downloading {FONT_FAMILY} from github.com…"),
                theme.muted,
            ))],
            FontInstall::Done { folder, hint } => done_lines(folder, hint, theme),
            FontInstall::Failed(error) => vec![
                Line::from(Span::styled(
                    format!("Couldn't install the font: {error}"),
                    theme.error,
                )),
                Line::from(Span::styled(
                    "Press enter to try again, or get it from nerdfonts.com, or pick plain shapes.",
                    theme.muted,
                )),
            ],
        }
    }
}

/// The question, then the sample it asks about.
fn render_intro(f: &mut Frame, body: Rect, theme: &ThemeStyles) {
    let question = "Can you see every icon below? Each should be a small picture, not a box, a \
                    question mark or a blank.";
    let intro = Paragraph::new(Span::styled(question, theme.muted)).wrap(Wrap { trim: true });
    f.render_widget(intro, Rect { height: 2.min(body.height), ..body });
    let sample = Rect { y: body.y + 3, height: 2, ..body };
    if sample.bottom() <= body.bottom() {
        f.render_widget(Paragraph::new(sample_lines(theme)), sample);
    }
}

/// The sample: the everyday icons, then the brand marks with their names. Drawn at the Nerd tier
/// whatever is active, since what's being asked is whether the font can draw them.
fn sample_lines(theme: &ThemeStyles) -> Vec<Line<'static>> {
    let icon_style = theme.accent;
    let mut everyday = vec![Span::raw("  ")];
    for icon in EVERYDAY {
        everyday.push(Span::styled(format!("{}  ", icon.at(GlyphTier::Nerd)), icon_style));
    }
    let mut brands = vec![Span::raw("  ")];
    for (icon, name) in BRANDS {
        brands.push(Span::styled(icon.at(GlyphTier::Nerd).to_string(), icon_style));
        brands.push(Span::styled(format!(" {name}    "), theme.text));
    }
    vec![Line::from(everyday), Line::from(brands)]
}

/// Where the font went, the setting that uses it, and what to do then.
fn done_lines(
    folder: &str,
    hint: &luxe_core::font_setup::TerminalHint,
    theme: &ThemeStyles,
) -> Vec<Line<'static>> {
    let lead = match hint.terminal {
        Some(terminal) => format!("To use it in {terminal}:"),
        None => "To use it:".to_string(),
    };
    vec![
        Line::from(Span::styled(format!("Installed in {folder}. {lead}"), theme.success)),
        Line::from(Span::styled(format!("  {}", hint.setting), theme.accent)),
        Line::from(Span::styled(
            "Then restart the terminal and look at the icons again. Some terminals find the font \
             without either step.",
            theme.muted,
        )),
    ]
}
