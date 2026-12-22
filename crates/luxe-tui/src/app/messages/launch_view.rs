//! Launch views — opening luxe on one view of its own, for `luxe review` and `luxe github`.
//!
//! Each is the same thing the slash command does (`/diff`, `/github`) run before the first frame,
//! so the view a launch opens is the view a reader already knows, not a second implementation.

use luxe_core::guided_review::ReviewTarget;

use super::App;

/// The one view a `luxe review` or `luxe github` launch exists for, and whether it has been seen.
///
/// Leaving luxe is tied to the reader *closing* the view, not to it being absent. A review opens
/// only once its capture is built, so absence at the start means "not yet". And a view also goes
/// away when it hands the reader on (reviewing a pull request from the GitHub view, sending
/// findings to the agent), where quitting would drop what was just started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LaunchOnly {
    view: LaunchView,
    shown: bool,
    /// The reader closed the view themselves, as opposed to being handed on
    closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LaunchView {
    Review,
    Github,
}

impl LaunchOnly {
    fn new(view: LaunchView) -> Self {
        Self { view, shown: false, closed: false }
    }
}

impl App {
    /// Opens Guided Review of `target` as soon as the capture is built, rather than leaving it
    /// queued behind the conversation the way `/diff` does when a turn is running.
    pub(crate) fn open_review_on_launch(&mut self, target: ReviewTarget) {
        self.review.launch_only = Some(LaunchOnly::new(LaunchView::Review));
        self.review.open_when_ready = true;
        super::super::commands::start_guided_review(self, target);
    }

    /// Opens the GitHub view and asks the engine for its lists, as `/github` does.
    pub(crate) fn open_github_on_launch(&mut self) {
        use super::super::commands::{github_searches, list_github};
        self.review.launch_only = Some(LaunchOnly::new(LaunchView::Github));
        if !list_github(self) {
            return;
        }
        let configured = self.config.github.sections();
        let searches = github_searches(self);
        self.overlays.github =
            Some(crate::github_panel::GithubPanel::with_searches(&configured, searches));
    }

    /// Records that the reader closed the view with its own close key, for the next check.
    ///
    /// Only the close sites call this. Every other way the view goes away is a hand-off, so a
    /// path nobody thought of defaults to luxe staying open rather than losing the reader's action.
    pub(crate) fn note_launch_view_closed_by_reader(&mut self) {
        if let Some(launch) = self.review.launch_only.as_mut() {
            launch.closed = true;
        }
    }

    /// Leaves luxe once the reader has closed the view a launch opened on, and stops watching once
    /// the view went away any other way.
    ///
    /// A capture that fails never shows the review, so this never fires and the reader is left in
    /// the conversation with the `[review error]` line saying why, rather than luxe vanishing.
    pub(crate) fn quit_if_launch_view_closed(&mut self) {
        let Some(launch) = self.review.launch_only else { return };
        let open = match launch.view {
            LaunchView::Review => self.current_view == crate::app::ViewMode::GuidedReview,
            LaunchView::Github => self.overlays.github.is_some(),
        };
        match (launch.shown, open) {
            (false, true) => self.review.launch_only = Some(LaunchOnly { shown: true, ..launch }),
            // A close key pressed while a sub-mode held the view (help, search) closed that
            // sub-mode and left the view open, so the note is stale and is dropped here
            (true, true) => self.review.launch_only = Some(LaunchOnly { closed: false, ..launch }),
            (true, false) if launch.closed => self.should_quit = true,
            (true, false) => self.review.launch_only = None,
            (false, false) => {}
        }
    }
}

#[cfg(test)]
mod handoff_tests;
#[cfg(test)]
mod tests;
