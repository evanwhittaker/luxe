//! Screen text — mouse selection for views that draw text but keep no model of it.
//!
//! The transcript, the composer and the Changes pane select over text they laid out themselves.
//! The review's panes and the GitHub dialogs only draw, so right after one draws, [`publish`] reads
//! its rows back out of the frame, keeps them in the hit map for the next gesture, and paints the
//! selection over them. A selection lives in the area's own cells: it copies what is on screen,
//! soft wraps included, and a scroll drops it rather than leave it highlighting text that moved.

use ratatui::{buffer::Buffer, layout::Rect, style::Style};

use std::ops::Range;

use crate::app::App;
use crate::mouse::{ScreenArea, ScreenRows};
use crate::selection::{cell_width, slice_columns, GridSelection, SelectionSpan, TextPoint};

/// A selection over the cells one area drew.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ScreenSelection {
    /// The area it was made in
    pub(crate) area: ScreenArea,
    /// The covered cells, in the area's own rows and columns
    pub(crate) grid: GridSelection,
}

/// Makes the text just drawn into `rect` selectable as `area`, and paints the selection over it.
///
/// Called right after the view draws `rect`, so a dialog drawn later still sits on top of the
/// highlight. `rect` should hold text alone, since a border inside it is copied too; text with
/// line numbers down its side wants [`publish_with_gutter`].
pub(crate) fn publish(buf: &mut Buffer, app: &App, rect: Rect, area: ScreenArea) {
    publish_with_gutter(buf, app, (rect, 0), area);
}

/// Publishes every area a view marked with [`crate::mouse::HitRegions::mark_screen`] while it
/// drew. Called straight after that view, before anything is drawn over it.
pub(crate) fn publish_marked(buf: &mut Buffer, app: &App) {
    let marks = app.hit.borrow_mut().take_marks();
    for (rect, area) in marks {
        publish(buf, app, rect, area);
    }
}

/// [`publish`] for text with `gutter` columns of chrome down its left, like a diff's line
/// numbers. A selection begun past the gutter keeps to the text on every row it crosses.
pub(crate) fn publish_with_gutter(
    buf: &mut Buffer,
    app: &App,
    (rect, gutter): (Rect, u16),
    area: ScreenArea,
) {
    let rect = rect.intersection(buf.area);
    if rect.is_empty() {
        return;
    }
    let mut rows = ScreenRows::with_capacity(rect.height, rect.width, gutter.into());
    for y in rect.y..rect.bottom() {
        read_row(buf, (rect, y), &mut rows);
    }
    if let Some(selection) = app.pointer.screen.filter(|selection| selection.area == area) {
        paint(buf, rect, &rows, selection.grid, app.theme_styles.selected_bg);
    }
    app.hit.borrow_mut().push_screen(rect, area, rows);
}

/// Reads screen row `y` of `rect` into `rows`, a wide glyph's trailing cell skipped so columns
/// stay cells.
fn read_row(buf: &Buffer, (rect, y): (Rect, u16), rows: &mut ScreenRows) {
    let mut x = rect.x;
    while x < rect.right() {
        let symbol = buf[(x, y)].symbol();
        // An empty symbol is a cell a widget left blank, still one column wide
        rows.push_cell(if symbol.is_empty() { " " } else { symbol });
        let width = u16::try_from(cell_width(symbol).max(1)).unwrap_or(1);
        x = x.saturating_add(width);
    }
    rows.end_row();
}

/// Restyles the covered cells of `rows`, drawn at `rect`.
fn paint(buf: &mut Buffer, rect: Rect, rows: &ScreenRows, grid: GridSelection, style: Style) {
    for (line, (row, y)) in rows.rows().zip(rect.y..rect.bottom()).enumerate() {
        let Some(columns) = covered(grid, (line, cell_width(row)), rows.gutter) else { continue };
        for column in columns {
            let x = rect.x.saturating_add(u16::try_from(column).unwrap_or(u16::MAX));
            if x < rect.right() {
                buf[(x, y)].set_style(style);
            }
        }
    }
}

/// The cells of `line`, `width` wide, that `grid` covers. A selection that starts past `gutter`
/// leaves it out on every row, so line numbers stay off the clipboard the way an editor's do; one
/// started inside it takes whole rows.
fn covered(
    grid: GridSelection,
    (line, width): (usize, usize),
    gutter: usize,
) -> Option<Range<usize>> {
    let columns = grid.columns_on(line, width)?;
    if grid.bounds().0.column < gutter {
        return Some(columns);
    }
    let columns = columns.start.max(gutter)..columns.end;
    (!columns.is_empty()).then_some(columns)
}

/// The text `grid` covers in `rows`, a line per row, trailing blanks trimmed.
fn extract(grid: GridSelection, rows: &ScreenRows) -> String {
    let (start, end) = grid.bounds();
    let lines = rows.rows().enumerate().take(end.line + 1).skip(start.line);
    let text: Vec<String> = lines
        .map(|(line, row)| match covered(grid, (line, cell_width(row)), rows.gutter) {
            Some(columns) => slice_columns(row, columns).trim_end().to_owned(),
            None => String::new(),
        })
        .collect();
    text.join("\n")
}

/// Starts a selection at `point` in `area`, as much of it as `span` claims. A double-click off any
/// word selects nothing rather than guess.
pub(crate) fn begin(app: &mut App, area: ScreenArea, point: TextPoint, span: SelectionSpan) {
    let grid = match span {
        SelectionSpan::Caret => GridSelection::collapsed(point),
        SelectionSpan::Word => word_at(app, area, point).unwrap_or(GridSelection::collapsed(point)),
        SelectionSpan::Line => GridSelection::whole_line(point.line),
    };
    app.pointer.screen = Some(ScreenSelection { area, grid });
}

/// The word under `point`, from the rows `area` drew last frame.
fn word_at(app: &App, area: ScreenArea, point: TextPoint) -> Option<GridSelection> {
    let hit = app.hit.borrow();
    let row = hit.screen_rows(area)?.row(point.line)?;
    let word = crate::selection::word_columns(row, point.column)?;
    Some(GridSelection {
        anchor: TextPoint::new(point.line, word.start),
        cursor: TextPoint::new(point.line, word.end),
    })
}

/// Moves the free end of a selection in `area` to `point`.
pub(crate) fn extend(app: &mut App, area: ScreenArea, point: TextPoint) {
    if let Some(selection) = app.pointer.screen.as_mut().filter(|selection| selection.area == area)
    {
        selection.grid.cursor = point;
    }
}

/// The selected text, while a selection covers cells of an area still on screen.
pub(crate) fn selected_text(app: &App) -> Option<String> {
    let selection = app.pointer.screen.filter(|selection| !selection.grid.is_empty())?;
    let hit = app.hit.borrow();
    let text = extract(selection.grid, hit.screen_rows(selection.area)?);
    (!text.trim().is_empty()).then_some(text)
}

/// Whether a selection covers cells of an area still on screen. One whose area was put away is
/// gone with it, so it never holds Esc back from what the reader meant it for.
pub(crate) fn is_active(app: &App) -> bool {
    app.pointer.screen.is_some_and(|selection| {
        !selection.grid.is_empty() && app.hit.borrow().screen_rows(selection.area).is_some()
    })
}

#[cfg(test)]
mod tests;
