//! Cost — what `/cost` shows an editor: the session's spend as the terminal words it.
//!
//! The figures arrive on events the pump already reads, so the newest of each is kept, and a
//! `/cost` prompt is answered from them without asking the engine.

use luxe_core::provider::PlanUsage;
use luxe_core::usage::SessionUsage;
use luxe_core::Event;

/// The newest spend and plan allowance a session has reported.
#[derive(Debug, Default)]
pub(super) struct CostFigures {
    usage: SessionUsage,
    plan: Option<PlanUsage>,
}

impl CostFigures {
    /// Keeps what `event` reports, if it reports either figure.
    pub(super) fn observe(&mut self, event: &Event) {
        match event {
            Event::SessionUsage(usage) => self.usage = usage.clone(),
            Event::PlanUsage(plan) => self.plan = Some(plan.clone()),
            _ => {}
        }
    }

    /// The report, worded as the terminal's `/cost`.
    ///
    /// The plan's resets are as it last reported them: the terminal counts them down by the time
    /// since, which a thread has no clock for.
    pub(super) fn report(&self) -> String {
        luxe_tui::cost_report::render_with_plan(&self.usage, self.plan.as_ref())
    }
}

#[cfg(test)]
mod tests;
