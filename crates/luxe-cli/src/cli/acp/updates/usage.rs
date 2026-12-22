//! Usage — the context meter and session cost an editor shows, from the engine's usage events.
//!
//! The two figures arrive in separate events (`ContextUsage` per call, `SessionUsage` after it), and
//! a `usage_update` carries both, so each is remembered for the other's update.

use agent_client_protocol_schema::v1::{Cost, SessionUpdate, UsageUpdate};
use luxe_core::Event;

/// What the meter last read.
#[derive(Debug, Default)]
pub(super) struct UsageMeter {
    /// Tokens in context and the window's size, once a call has reported them
    context: Option<(u64, u64)>,
    /// The session's spend in USD, once a call has been priced
    cost_usd: Option<f64>,
}

impl UsageMeter {
    /// The update `event` makes, when it changes what the editor shows.
    pub(super) fn update(&mut self, event: &Event) -> Option<SessionUpdate> {
        match event {
            // A zero window has no fill to show, and a meter would divide by it
            Event::ContextUsage { used_tokens, context_window } if *context_window > 0 => {
                self.context = Some((u64::from(*used_tokens), u64::from(*context_window)));
            }
            Event::SessionUsage(usage) => {
                // A zero is an unpriced or subscription session, not a free one
                self.cost_usd = (usage.total.cost_usd > 0.0).then_some(usage.total.cost_usd);
            }
            _ => return None,
        }
        self.current()
    }

    fn current(&self) -> Option<SessionUpdate> {
        let (used, size) = self.context?;
        let cost = self.cost_usd.map(|amount| Cost::new(amount, "USD"));
        Some(SessionUpdate::UsageUpdate(UsageUpdate::new(used, size).cost(cost)))
    }
}
