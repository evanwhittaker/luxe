//! JSONC — JSON with comments, read the way Zed reads its settings and keymap.
//!
//! Zed's `settings.json` and `keymap.json` allow `//` and `/* */` comments and a comma after the
//! last item. `serde_json` allows neither, and the guide's Zed examples are copied into those
//! files, so they are held to Zed's reading of them rather than to strict JSON.

/// `text` as strict JSON: comments blanked and a trailing comma before `}` or `]` dropped, with
/// everything inside a string left alone.
pub(super) fn plain(text: &str) -> Result<String, String> {
    let without_comments = blank_comments(text)?;
    Ok(drop_trailing_commas(&without_comments))
}

/// `text` with each comment replaced by spaces, so a parse error still names the right line.
fn blank_comments(text: &str) -> Result<String, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let skipped = match (chars[at], chars.get(at + 1)) {
            ('"', _) => copy_string(&chars, at, &mut out)?,
            ('/', Some('/')) => blank_line_comment(&chars, at, &mut out),
            ('/', Some('*')) => blank_block_comment(&chars, at, &mut out)?,
            (c, _) => {
                out.push(c);
                1
            }
        };
        at += skipped;
    }
    Ok(out)
}

/// Copies the string starting at `at` as it is; how many characters it took.
fn copy_string(chars: &[char], at: usize, out: &mut String) -> Result<usize, String> {
    let mut end = at + 1;
    while end < chars.len() {
        match chars[end] {
            '\\' => end += 2,
            '"' => {
                out.extend(&chars[at..=end]);
                return Ok(end + 1 - at);
            }
            _ => end += 1,
        }
    }
    Err("a string is never closed".to_string())
}

/// Blanks a `//` comment up to, not including, its line break; how many characters it took.
fn blank_line_comment(chars: &[char], at: usize, out: &mut String) -> usize {
    let length = chars[at..].iter().take_while(|c| **c != '\n').count();
    out.extend(std::iter::repeat_n(' ', length));
    length
}

/// Blanks a `/* */` comment, keeping its line breaks; how many characters it took.
fn blank_block_comment(chars: &[char], at: usize, out: &mut String) -> Result<usize, String> {
    let close = (at + 2..chars.len().saturating_sub(1))
        .find(|&end| chars[end] == '*' && chars[end + 1] == '/')
        .ok_or("a /* comment is never closed")?;
    let length = close + 2 - at;
    out.extend(chars[at..at + length].iter().map(|c| if *c == '\n' { '\n' } else { ' ' }));
    Ok(length)
}

/// `text` without a comma that follows a value and only precedes a closing `}` or `]`, outside
/// strings. A comma with nothing before it (`{ , }`) is no trailing comma and is left to fail.
fn drop_trailing_commas(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    let mut previous = ' ';
    while at < chars.len() {
        if chars[at] == '"' {
            let mut ignored = String::new();
            let taken = copy_string(&chars, at, &mut ignored).unwrap_or(chars.len() - at);
            out.extend(&chars[at..at + taken]);
            at += taken;
            previous = '"';
            continue;
        }
        let follows_value = !matches!(previous, ' ' | '{' | '[' | ',' | ':');
        let closes = chars[at + 1..].iter().find(|n| !n.is_whitespace());
        let trailing = chars[at] == ',' && follows_value && matches!(closes, Some('}' | ']'));
        out.push(if trailing { ' ' } else { chars[at] });
        if !chars[at].is_whitespace() {
            previous = chars[at];
        }
        at += 1;
    }
    out
}

#[cfg(test)]
mod tests;
