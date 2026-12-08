//! Selectable text — the rows each text surface publishes, and the hit tests over them.
//!
//! Most surfaces publish rows of text they laid out themselves. A view that only draws publishes
//! a [`ScreenArea`] instead: its rows as they landed in the frame, read back by `screen_text`, so
//! a gesture there can resolve words and copies without a text model.

use ratatui::layout::Rect;

use super::{rect_contains, HitRegions};
use crate::selection::TextPoint;

/// A surface whose rendered text can be selected with the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextSurface {
    /// The chat conversation transcript.
    Conversation,
    /// The prompt composer.
    Composer,
    /// The Changes pane's code: the File view, or one side of the diff.
    Peek(PeekSide),
    /// A view's drawn text, selected in its screen cells.
    Screen(ScreenArea),
}

/// Which text of the Changes pane a selection runs through.
///
/// A side-by-side diff draws two files on one row, so a drag down the right column has to stay in
/// the new file rather than pick up the deletions the left column shows beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PeekSide {
    /// Every row: the File view, or the unified diff
    Whole,
    /// The old file, the left column of a side-by-side diff
    Old,
    /// The new file, the right column of a side-by-side diff
    New,
}

/// A view whose text is selected in the cells it drew, for views that keep no text model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenArea {
    /// The Guided Review's unified diff
    ReviewDiff,
    /// The section's story above the Guided Review's diff
    ReviewNarration,
    /// The old column of the Guided Review's side-by-side diff
    ReviewDiffOld,
    /// The new column of the Guided Review's side-by-side diff
    ReviewDiffNew,
    /// The Guided Review's guide rail, or the context block above the diff on narrower screens
    ReviewGuide,
    /// The body of the GitHub pull request or issue window
    GithubDetail,
    /// The title and facts above the GitHub window's tabs
    GithubDetailHead,
    /// The Post to GitHub dialog's title, verdict and notes
    GithubPost,
    /// The comment or summary open in the Post to GitHub dialog
    GithubPostItem,
    /// A pull request's description, opened over the review
    PullRequestDescription,
    /// Where setup installed the Nerd Font, and the setting that uses it
    SetupFont,
}

/// The text a [`ScreenArea`] drew, read back from the frame.
///
/// Every row lives in one string, since the review reads its panes back on every frame and a
/// string per row cost the frame an allocation per row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScreenRows {
    /// Every row's text end to end, a cell per column
    text: String,
    /// Where each row ends in `text`
    ends: Vec<usize>,
    /// Columns at the left of every row that are chrome, like a diff's line numbers
    pub gutter: usize,
}

impl ScreenRows {
    /// Room for `rows` rows of `width` cells, most of them one byte each.
    pub fn with_capacity(rows: u16, width: u16, gutter: usize) -> Self {
        let cells = usize::from(rows) * usize::from(width);
        Self { text: String::with_capacity(cells), ends: Vec::with_capacity(rows.into()), gutter }
    }

    /// Adds a row's next cell.
    pub fn push_cell(&mut self, symbol: &str) {
        self.text.push_str(symbol);
    }

    /// Ends the row being read.
    pub fn end_row(&mut self) {
        self.ends.push(self.text.len());
    }

    /// Row `index`, when there is one.
    pub fn row(&self, index: usize) -> Option<&str> {
        let end = *self.ends.get(index)?;
        let start = index.checked_sub(1).map_or(0, |previous| self.ends[previous]);
        self.text.get(start..end)
    }

    /// Every row, top to bottom.
    pub fn rows(&self) -> impl Iterator<Item = &str> {
        (0..self.ends.len()).filter_map(|index| self.row(index))
    }
}

/// A rendered transcript line's stable identity.
///
/// A selection recorded as a bare line index dies the moment the transcript reflows under it — a
/// card opening, a token arriving — which is every interesting moment. Pinning each end to the item
/// it landed in lets the next frame find it again wherever it moved to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextPin {
    /// Transcript item the line belongs to.
    pub item: crate::app::ConversationItemId,
    /// Which of that item's rendered lines it is.
    pub visual_line_within_item: usize,
}

/// A published text row: which surface drew it, which line it is, and where its first column sits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextRow {
    /// Surface that published the row.
    pub surface: TextSurface,
    /// Line index within that surface's rendered lines.
    pub line: usize,
    /// Screen x of the row's first cell.
    pub x: u16,
    /// Column of the whole line the row's first cell shows: nonzero for the second and later rows
    /// of a wrapped line, so a hit lands on the line's own column rather than the row's.
    pub first_column: usize,
    /// Stable identity of the row, for a surface that reflows under a live selection. The composer
    /// has none: its selection is buffer offsets, which reflow cannot move.
    pub pin: Option<TextPin>,
}

/// A cursor position resolved onto a text surface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextHit {
    /// Surface the position belongs to.
    pub surface: TextSurface,
    /// Line + column within that surface.
    pub point: TextPoint,
    /// Stable identity of the hit line, when its surface publishes one.
    pub pin: Option<TextPin>,
}

impl HitRegions {
    /// Records `rect` as one selectable text row.
    pub fn push_text(&mut self, rect: Rect, row: TextRow) {
        self.texts.push((rect, row));
    }

    /// Records `rows`, the text `area` drew into `rect` read back one string per screen row, and
    /// makes each row selectable. A later push for the same area replaces what an earlier one
    /// read, since only one of each is on screen.
    pub fn push_screen(&mut self, rect: Rect, area: ScreenArea, rows: ScreenRows) {
        for (line, y) in (rect.y..rect.bottom()).enumerate() {
            let row = TextRow {
                surface: TextSurface::Screen(area),
                line,
                x: rect.x,
                first_column: 0,
                pin: None,
            };
            self.push_text(Rect { y, height: 1, ..rect }, row);
        }
        self.screens.retain(|(published, _)| *published != area);
        self.screens.push((area, rows));
    }

    /// Marks `rect` as text `area` just drew, for a view drawn without the app to hand: the frame
    /// reads it back with `screen_text::publish_marked` once the view returns.
    pub fn mark_screen(&mut self, rect: Rect, area: ScreenArea) {
        self.marks.push((rect, area));
    }

    /// The areas marked since the last call, in the order they were drawn.
    pub(crate) fn take_marks(&mut self) -> Vec<(Rect, ScreenArea)> {
        std::mem::take(&mut self.marks)
    }

    /// The rows `area` drew last frame, or `None` when it wasn't on screen.
    pub fn screen_rows(&self, area: ScreenArea) -> Option<&ScreenRows> {
        let (_, rows) = self.screens.iter().find(|(published, _)| *published == area)?;
        Some(rows)
    }

    /// The text position under `(col, row)`, if the cursor is over a selectable row.
    pub fn text_at(&self, col: u16, row: u16) -> Option<TextHit> {
        self.texts.iter().rev().find(|(rect, _)| rect_contains(rect, col, row)).map(|(_, text)| {
            TextHit {
                surface: text.surface,
                point: TextPoint::new(
                    text.line,
                    text.first_column + usize::from(col.saturating_sub(text.x)),
                ),
                pin: text.pin.clone(),
            }
        })
    }

    /// The vertical span `(top, bottom)` of `surface`'s published rows, so a drag can tell
    /// "pointer left the pane vertically" (scroll it) from "pointer is merely beside it".
    pub fn text_span_y(&self, surface: TextSurface) -> Option<(u16, u16)> {
        let mut span: Option<(u16, u16)> = None;
        for (rect, _) in self.texts.iter().filter(|(_, text)| text.surface == surface) {
            span = Some(match span {
                Some((top, bottom)) => (top.min(rect.y), bottom.max(rect.bottom())),
                None => (rect.y, rect.bottom()),
            });
        }
        span
    }

    /// The position on `surface` nearest to `(col, row)`, used while dragging past its edges so a
    /// selection keeps extending instead of freezing when the pointer leaves the pane.
    pub fn nearest_text(&self, surface: TextSurface, col: u16, row: u16) -> Option<TextHit> {
        let (rect, text) = self
            .texts
            .iter()
            .filter(|(_, text)| text.surface == surface)
            .min_by_key(|(rect, _)| vertical_distance(rect, row))?;
        let column = if col >= rect.right() {
            usize::from(rect.width)
        } else {
            usize::from(col.saturating_sub(text.x))
        };
        // Dragging below the surface should run to the end of the last row, not to its start.
        let column =
            if row >= rect.bottom() { usize::from(rect.width).max(column) } else { column };
        let point = TextPoint::new(text.line, text.first_column + column);
        Some(TextHit { surface, point, pin: text.pin.clone() })
    }
}

/// How far `row` sits outside `rect` vertically (0 when inside).
fn vertical_distance(rect: &Rect, row: u16) -> u16 {
    if row < rect.y {
        rect.y - row
    } else if row >= rect.bottom() {
        row - rect.bottom() + 1
    } else {
        0
    }
}
