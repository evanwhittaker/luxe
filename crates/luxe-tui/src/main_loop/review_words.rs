//! Review words — what follows `luxe review`, read as the source `/diff` would be given.
//!
//! The slash command's parser does the reading, so one grammar names a review's source in both
//! places. What is the command line's own is the two words that mean something only inside a
//! running session, and the wording of the refusals.

use super::Opening;

const USAGE: &str =
    "luxe review takes base <ref>, commit <oid> or pr <number or URL>; with none, it reviews \
     the uncommitted work";

/// Why the words after `luxe review` name no source.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ReviewWordsError(String);

/// The opening for `luxe review` followed by `words`, or why they name no review.
///
/// Each word is one argument as a shell delivered it, so `base main` arrives as one or two and
/// reads the same.
pub fn review_opening(words: &[String]) -> Result<Opening, ReviewWordsError> {
    let joined = words.join(" ");
    let joined = joined.trim();
    if let Some(word) = ["turn", "refresh"].into_iter().find(|word| *word == joined) {
        return Err(ReviewWordsError(format!(
            "`{word}` is for a running session, which `luxe review` doesn't have yet. {USAGE}"
        )));
    }
    let arguments = (!joined.is_empty()).then_some(joined);
    crate::app::parse_review_target(arguments, None)
        .map(Opening::Review)
        .map_err(|_| ReviewWordsError(USAGE.to_owned()))
}

#[cfg(test)]
mod tests;
