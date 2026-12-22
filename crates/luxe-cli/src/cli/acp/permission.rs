//! ACP permission — luxe's approval prompt as `session/request_permission`, and the editor's answer
//! as a `PermissionReply`.
//!
//! Any answer luxe can't read is a rejection: a prompt that fails open would run a command nobody
//! approved.

use agent_client_protocol_schema::v1::{
    PermissionOption, PermissionOptionKind, RequestPermissionOutcome, RequestPermissionResponse,
};
use luxe_core::permission::PermissionReply;
use serde_json::Value;

const ONCE: &str = "once";
const ALWAYS: &str = "always";
const REJECT: &str = "reject";

/// The choices offered: luxe's prompt without "always, and remember it", which writes the global
/// permissions file and belongs in luxe's own interface.
pub(super) fn options() -> Vec<PermissionOption> {
    vec![
        PermissionOption::new(ONCE, "Allow once", PermissionOptionKind::AllowOnce),
        PermissionOption::new(ALWAYS, "Allow for this session", PermissionOptionKind::AllowAlways),
        PermissionOption::new(REJECT, "Reject", PermissionOptionKind::RejectOnce),
    ]
}

/// The reply an editor's answer comes to.
pub(super) fn reply(answer: Value) -> PermissionReply {
    let response: RequestPermissionResponse = match serde_json::from_value(answer) {
        Ok(response) => response,
        Err(error) => {
            tracing::warn!(%error, "acp: unreadable permission answer, rejecting");
            return PermissionReply::Reject;
        }
    };
    let RequestPermissionOutcome::Selected(selected) = response.outcome else {
        return PermissionReply::Reject;
    };
    match &*selected.option_id.0 {
        ONCE => PermissionReply::Once,
        ALWAYS => PermissionReply::Always,
        _ => PermissionReply::Reject,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Pinned to the shape Zed sends (`acp_thread` → `permission_outcome_to_v1`).
    #[test]
    fn a_selected_option_is_the_reply_it_names() {
        let answer = |id: &str| json!({ "outcome": { "outcome": "selected", "optionId": id } });
        assert_eq!(reply(answer("once")), PermissionReply::Once);
        assert_eq!(reply(answer("always")), PermissionReply::Always);
        assert_eq!(reply(answer("reject")), PermissionReply::Reject);
    }

    #[test]
    fn anything_but_an_allow_is_a_rejection() {
        let unknown = json!({ "outcome": { "outcome": "selected", "optionId": "forever" } });
        assert_eq!(reply(unknown), PermissionReply::Reject);
        assert_eq!(
            reply(json!({ "outcome": { "outcome": "cancelled" } })),
            PermissionReply::Reject
        );
        assert_eq!(reply(json!({ "nonsense": true })), PermissionReply::Reject);
    }

    #[test]
    fn every_offered_option_reads_back_as_itself() {
        for option in options() {
            let answer =
                json!({ "outcome": { "outcome": "selected", "optionId": &*option.option_id.0 } });
            let expected = match option.kind {
                PermissionOptionKind::AllowOnce => PermissionReply::Once,
                PermissionOptionKind::AllowAlways => PermissionReply::Always,
                _ => PermissionReply::Reject,
            };
            assert_eq!(reply(answer), expected, "{}", option.name);
        }
    }
}
