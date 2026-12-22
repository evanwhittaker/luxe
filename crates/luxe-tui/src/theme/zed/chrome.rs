//! Chrome — the editor's frame (panels, tabs, borders, status colors, the terminal) from luxe's
//! tokens.
//!
//! Each Zed key reads one luxe token, in tables, so the whole mapping can be read at a glance and
//! a key is changed by changing its row.

use super::Paint;
use serde_json::{json, Map, Value};

/// Zed keys that take a token as it is.
const PLAIN: &[(&str, &str)] = &[
    // the editor
    ("editor.background", "background"),
    ("editor.foreground", "text"),
    ("editor.gutter.background", "background"),
    ("editor.subheader.background", "background"),
    ("editor.active_line.background", "userMsgBg"),
    ("editor.highlighted_line.background", "selectedBg"),
    ("editor.line_number", "dim"),
    ("editor.active_line_number", "text"),
    ("editor.invisible", "dim"),
    // the frame around it, in the editor's own background: borders mark the edges, and only what
    // floats over the rest (menus, modals) is raised
    ("background", "background"),
    ("surface.background", "background"),
    ("elevated_surface.background", "selectedBg"),
    ("panel.background", "background"),
    ("title_bar.background", "background"),
    ("title_bar.inactive_background", "background"),
    ("status_bar.background", "background"),
    ("toolbar.background", "background"),
    ("tab_bar.background", "background"),
    ("tab.active_background", "background"),
    ("tab.inactive_background", "background"),
    ("search.match_background", "selectedBg"),
    ("drop_target.background", "selectedBg"),
    // lines
    ("border.transparent", "background"),
    ("border.focused", "accent"),
    ("border.selected", "accent"),
    ("panel.focused_border", "accent"),
    ("pane.focused_border", "accent"),
    // elements
    ("element.background", "userMsgBg"),
    ("element.hover", "selectedBg"),
    ("element.active", "selectedBg"),
    ("element.selected", "selectedBg"),
    ("element.disabled", "userMsgBg"),
    ("ghost_element.background", "background"),
    ("ghost_element.hover", "selectedBg"),
    ("ghost_element.active", "selectedBg"),
    ("ghost_element.selected", "selectedBg"),
    ("ghost_element.disabled", "background"),
    // text and icons
    ("text", "text"),
    ("text.muted", "muted"),
    ("text.placeholder", "dim"),
    ("text.disabled", "dim"),
    ("text.accent", "accent"),
    ("link_text.hover", "mdLink"),
    ("icon", "text"),
    ("icon.muted", "muted"),
    ("icon.disabled", "dim"),
    ("icon.placeholder", "muted"),
    ("icon.accent", "accent"),
    // scrollbars
    ("scrollbar.track.background", "background"),
    ("scrollbar.track.border", "background"),
    ("scrollbar.thumb.background", "selectedBg"),
    ("scrollbar.thumb.hover_background", "dim"),
    ("scrollbar.thumb.border", "selectedBg"),
    // the integrated terminal
    ("terminal.background", "background"),
    ("terminal.foreground", "text"),
    ("terminal.bright_foreground", "text"),
    ("terminal.dim_foreground", "muted"),
];

/// Zed's status families, each with the token that colors it. A family is its own color, plus the
/// same color faint behind it and as a border.
const STATUS: &[(&str, &str)] = &[
    ("error", "error"),
    ("warning", "warning"),
    ("success", "success"),
    ("info", "info"),
    ("hint", "info"),
    ("predictive", "muted"),
    ("created", "success"),
    ("modified", "warning"),
    ("deleted", "error"),
    ("renamed", "info"),
    ("conflict", "warning"),
    ("hidden", "muted"),
    ("ignored", "muted"),
    ("unreachable", "muted"),
];

/// Terminal colors: each ANSI name, its token, and the token it brightens to.
const ANSI: &[(&str, &str, &str)] = &[
    ("black", "background", "dim"),
    ("red", "error", "error"),
    ("green", "success", "success"),
    ("yellow", "warning", "warning"),
    ("blue", "info", "info"),
    ("magenta", "accentSecondary", "thinkingUltra"),
    ("cyan", "info", "info"),
    ("white", "muted", "text"),
];

/// Adds every chrome key to `style`.
pub(super) fn add(style: &mut Map<String, Value>, paint: &Paint<'_>) {
    for (key, token) in PLAIN {
        style.insert((*key).into(), paint.hex(token).into());
    }
    add_lines(style, paint);
    add_status(style, paint);
    add_ansi(style, paint);
}

fn add_status(style: &mut Map<String, Value>, paint: &Paint<'_>) {
    for (family, token) in STATUS {
        style.insert((*family).into(), paint.hex(token).into());
        style.insert(format!("{family}.background"), paint.hex_alpha(token, 0x26).into());
        style.insert(format!("{family}.border"), paint.hex_alpha(token, 0x66).into());
    }
}

fn add_ansi(style: &mut Map<String, Value>, paint: &Paint<'_>) {
    for (name, token, bright) in ANSI {
        style.insert(format!("terminal.ansi.{name}"), paint.hex(token).into());
        style.insert(format!("terminal.ansi.bright_{name}"), paint.hex(bright).into());
        style.insert(format!("terminal.ansi.dim_{name}"), paint.hex_alpha(token, 0xb3).into());
    }
}

/// The editor's and the frame's lines, in two strengths. luxe names its two line colors by role
/// (`border`, `borderMuted`) and themes disagree about which is stronger, so the stronger is
/// whichever stands further from the background: the active wrap guide and a pane's border take
/// it, the quieter guides and inner rules take the other.
fn add_lines(style: &mut Map<String, Value>, paint: &Paint<'_>) {
    let (strong, quiet) = paint.by_strength("border", "borderMuted");
    let rows = [
        ("editor.active_wrap_guide", &strong),
        ("editor.wrap_guide", &quiet),
        ("border", &strong),
        ("border.variant", &quiet),
        ("border.disabled", &quiet),
    ];
    for (key, color) in rows {
        style.insert(key.into(), color.clone().into());
    }
}

/// The collaborators' colors, the first being the person at the keyboard: luxe's accent, then its
/// other hues. A selection is the cursor's color at a fifth of its strength, so text stays legible.
pub(super) fn players(paint: &Paint<'_>) -> Value {
    let tokens = ["accent", "accentSecondary", "info", "success", "warning", "thinkingUltra"];
    let each = tokens.iter().map(|token| {
        let color = paint.hex(token);
        json!({ "cursor": color, "background": color, "selection": paint.hex_alpha(token, 0x33) })
    });
    Value::Array(each.collect())
}
