use super::*;

/// The groups this generator slices by are the art's own, and they tile it without gaps or
/// overlaps — the one way a letter can silently lose half of itself.
#[test]
fn the_groups_tile_the_art() {
    let rows = Wordmark::Full.rows();
    let width = rows[0].chars().count();
    assert!(rows.iter().all(|row| row.chars().count() == width), "ragged art");

    let mut covered = 0usize;
    let mut previous_end = 0usize;
    for group in 0..Wordmark::Full.group_count() {
        let span = group_span(group);
        assert!(span.start >= previous_end, "group {group} overlaps the one before it");
        previous_end = span.end;
        covered += span.len();
    }
    assert!(covered <= width, "the groups claim more columns than the art has");
}

/// Every inked cell reaches the output. A dropped glyph is a hole in the mark, and the art's own
/// guard only checks the art — not that this generator understood all of it.
#[test]
fn every_inked_cell_becomes_geometry() {
    let rows = Wordmark::Full.rows();
    let inked = rows.iter().flat_map(|row| row.chars()).filter(|glyph| *glyph != ' ').count();
    let emitted: usize = (0..Wordmark::Full.group_count())
        .map(|letter| {
            let path = letter_path(rows, letter);
            // Each subpath starts with `M`; a merged run stands for its whole width.
            path.split('M').skip(1).map(cells_in_subpath).sum::<usize>()
        })
        .sum();
    assert_eq!(emitted, inked, "the vector twin lost cells the art draws");
}

/// How many cells one subpath accounts for: a merged block run by its width, a half block as
/// one.
fn cells_in_subpath(part: &str) -> usize {
    match part.split_once('h') {
        Some((_, rest)) => {
            let width: u32 = rest
                .chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
                .parse()
                .unwrap_or(CELL_W);
            (width / CELL_W) as usize
        }
        None => 1,
    }
}

/// The generated document is well-formed enough to be trusted without opening a browser.
#[test]
fn the_document_is_shaped_like_an_svg() {
    let svg = svg(Wordmark::Full.rows(), 0..4);
    assert!(svg.starts_with("<svg xmlns="));
    assert!(svg.trim_end().ends_with("</svg>"));
    assert_eq!(svg.matches("<path").count(), 4, "one path per letter");
    assert!(svg.contains("--luxe-wordmark-1"), "letters are themable from CSS");
    assert!(svg.contains("aria-label=\"luxe\""));
    assert!(svg.contains("data-cell=\"10 22\""), "the grid the highlight is drawn in");
}

/// The app's copy is the wordmark with the drift's depth on its root.
///
/// The break this catches: the attribute left off, or put somewhere other than the `<svg>` tag,
/// which leaves the app swinging by a guess.
#[test]
fn the_app_copy_carries_the_drift_depth() {
    let rows = Wordmark::Full.rows();
    let app = app_svg(rows);
    let root = app.lines().next().expect("a root tag");
    let depth = luxe_tui::widgets::DRIFT_DEPTH;
    assert!(root.contains(&format!("data-drift-depth=\"{depth}\"")), "{root}");
    let paths = |doc: &str| doc.lines().skip(1).collect::<Vec<_>>().join("\n");
    assert_eq!(paths(&app), paths(&svg(rows, 0..Wordmark::Full.group_count())));
}

/// The tile is a plain square and keeps the letter inside its own padding, which is what decides
/// whether it survives a 16px tab strip.
#[test]
fn the_tile_is_a_plain_square() {
    let rows = Wordmark::Full.rows();
    let svg = tile(rows, tile_colors());
    assert!(svg.contains(&format!("viewBox=\"0 0 {TILE} {TILE}\"")), "the tile is square");
    assert_eq!(svg.matches("<path").count(), 2, "a plate and a letter");
    // Colors written in: a favicon is an image, and no page variable reaches it
    assert!(!svg.contains("var("), "{svg}");
    let (plate_color, ink) = tile_colors();
    assert!(
        svg.contains(&format!("fill=\"{plate_color}\""))
            && svg.contains(&format!("fill=\"{ink}\""))
    );
    assert_ne!(plate_color, ink);

    // Four corners and the close: no cut, no curve.
    let plate = svg.split("d=\"").nth(1).and_then(|rest| rest.split('"').next()).expect("plate");
    let vertices = plate.chars().filter(|glyph| "MHVLz".contains(*glyph)).count();
    assert_eq!(vertices, 5, "a square: {plate}");
    assert!(!plate.contains('A') && !plate.contains('C'), "square, never rounded: {plate}");

    // The letter is scaled to its padding rather than overflowing the plate it sits on.
    let scale: f64 = svg
        .split("scale(")
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .and_then(|raw| raw.parse().ok())
        .expect("a scale factor");
    let drawn = scale * f64::from(rows.len() as u32 * CELL_H);
    assert!(
        (drawn - f64::from(TILE - TILE_PAD * 2)).abs() < 1.0,
        "the letter fills its box exactly: {drawn}"
    );
}

/// The break this catches: the blank column the L's group starts with counted as part of the
/// letter, which sets the ink half a column right of center.
#[test]
fn the_tile_centers_the_ink() {
    let rows = Wordmark::Full.rows();
    let svg = tile(rows, tile_colors());
    let offset: f64 = svg
        .split("translate(")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|raw| raw.parse().ok())
        .expect("an offset");
    let scale = f64::from(TILE - TILE_PAD * 2) / f64::from(rows.len() as u32 * CELL_H);
    let left = offset + f64::from(first_inked_column(rows, 0) * CELL_W) * scale;
    let right = f64::from(TILE) - (offset + f64::from(ink_right(rows, 0..1) * CELL_W) * scale);
    assert!((left - right).abs() < 0.1, "margins {left} and {right}");
}

/// The ACP Registry's icon passes the checks its CI runs: 16 by 16, square, and one color that
/// follows the editor's theme. Breaks if a color is written in, the box stops being square, or
/// the L moves off center inside the plate.
#[test]
fn the_registry_icon_is_a_square_in_the_editors_one_color() {
    let icon = registry_icon(Wordmark::Full.rows());
    let root = icon.lines().next().expect("a root tag");
    assert!(root.contains("width=\"16\" height=\"16\""), "{root}");
    let fills: Vec<&str> =
        icon.split("fill=\"").skip(1).filter_map(|rest| rest.split('"').next()).collect();
    assert_eq!(fills, ["currentColor"], "one color, the theme's");
    assert!(icon.contains("fill-rule=\"evenodd\""), "the L is cut out of the plate");

    let view = view_box(root);
    assert_eq!(view[2], view[3], "square: {view:?}");
    let ink_left = f64::from(first_inked_column(Wordmark::Full.rows(), 0) * CELL_W);
    let ink_right = f64::from(ink_right(Wordmark::Full.rows(), 0..1) * CELL_W);
    let (left, right) = (ink_left - view[0], view[0] + view[2] - ink_right);
    assert!((left - right).abs() < 0.01, "margins {left} and {right}");
}

/// The four numbers of the `viewBox` on `root`.
fn view_box(root: &str) -> Vec<f64> {
    let raw = root.split("viewBox=\"").nth(1).and_then(|rest| rest.split('"').next());
    let numbers = raw.expect("a viewBox").split(' ');
    numbers.map(|number| number.parse().expect("a number")).collect()
}

/// The single-letter mark crops to its own ink instead of carrying three empty letters of
/// padding.
#[test]
fn the_mark_crops_to_the_letter_it_draws() {
    let rows = Wordmark::Full.rows();
    let mark = svg(rows, 0..1);
    assert_eq!(mark.matches("<path").count(), 1);
    let full_width = (rows[0].chars().count() as u32 * CELL_W).to_string();
    assert!(!mark.contains(&format!("width=\"{full_width}\"")), "the mark is not the wordmark");
}
