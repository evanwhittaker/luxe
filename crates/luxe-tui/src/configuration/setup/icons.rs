//! Setup's Icons step — a sample drawn in the Nerd Font icons whatever the tier, the reader's word
//! on whether it shows, and a font installed for them when it doesn't.
//!
//! Detection can only ask fontconfig, so on macOS and Windows a reader with the font still gets
//! plain shapes. Asking the person looking at the screen settles it on every platform, and their
//! answer is written as an explicit `glyphs` (and `brand_icons`) that detection then never
//! second-guesses.

mod render;

use luxe_core::config::{Config, GlyphStyle};
use luxe_core::font_setup::{InstalledFont, TerminalHint};

use crate::configuration::ConfigOutcome;

/// The step's rows, in the order they're offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IconsRow {
    /// Every icon in the sample shows
    SeeThemAll,
    /// Download and install the font
    Install,
    /// Settle for shapes every font has
    Plain,
}

impl IconsRow {
    const ALL: [Self; 3] = [Self::SeeThemAll, Self::Install, Self::Plain];
}

/// Where an install the reader asked for stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FontInstall {
    /// Nothing asked for yet
    NotAsked,
    /// Downloading and copying
    Running,
    /// Installed, with where it went and how this terminal uses it
    Done {
        /// The folder, home-relative
        folder: String,
        /// The setting that puts the font to use
        hint: TerminalHint,
    },
    /// Stopped, with the reason
    Failed(String),
}

/// The Icons step's state.
#[derive(Debug)]
pub(crate) struct IconsStep {
    row: usize,
    install: FontInstall,
}

impl IconsStep {
    /// Open on the row the config and detection point at: plain shapes when the reader chose them,
    /// the first row when every icon already shows, and the install otherwise.
    pub(crate) fn open(config: &Config, detected_all: bool) -> Self {
        let row = match config.glyphs() {
            GlyphStyle::Unicode | GlyphStyle::Ascii => IconsRow::Plain,
            _ if detected_all || config.brand_icons == Some(true) => IconsRow::SeeThemAll,
            _ => IconsRow::Install,
        };
        Self { row: Self::index_of(row), install: FontInstall::NotAsked }
    }

    fn index_of(row: IconsRow) -> usize {
        IconsRow::ALL.iter().position(|each| *each == row).unwrap_or(0)
    }

    /// The row under the cursor.
    pub(crate) fn row(&self) -> IconsRow {
        IconsRow::ALL[self.row]
    }

    /// The cursor and the row count.
    pub(crate) fn list(&self) -> (usize, usize) {
        (self.row, IconsRow::ALL.len())
    }

    /// Put the cursor on row `index`, when there is one.
    pub(crate) fn select(&mut self, index: usize) {
        if index < IconsRow::ALL.len() {
            self.row = index;
        }
    }

    /// Enter on the install row: start one unless one is running. `None` means the row moves on
    /// like any other.
    pub(crate) fn activate(&mut self) -> Option<ConfigOutcome> {
        if self.row() != IconsRow::Install {
            return None;
        }
        if self.install != FontInstall::Running {
            self.install = FontInstall::Running;
            return Some(ConfigOutcome::InstallFont);
        }
        Some(ConfigOutcome::Consumed)
    }

    /// The install finished. On success the cursor moves to the first row, the likeliest answer
    /// once the terminal draws with the font.
    pub(crate) fn installed(&mut self, outcome: Result<InstalledFont, String>, hint: TerminalHint) {
        self.install = match outcome {
            Ok(font) => {
                self.row = Self::index_of(IconsRow::SeeThemAll);
                let folder = luxe_core::paths::home_relative(&font.folder);
                FontInstall::Done { folder, hint }
            }
            Err(error) => FontInstall::Failed(error),
        };
    }

    /// What the answer writes: `glyphs`, and whether the brand marks are drawn. Moving on from the
    /// install row writes nothing, since the reader hasn't said what they see.
    pub(crate) fn choice(&self) -> (Option<GlyphStyle>, Option<bool>) {
        match self.row() {
            IconsRow::SeeThemAll => (Some(GlyphStyle::Nerd), Some(true)),
            IconsRow::Plain => (Some(GlyphStyle::Unicode), None),
            IconsRow::Install => (None, None),
        }
    }
}

#[cfg(test)]
mod tests;
