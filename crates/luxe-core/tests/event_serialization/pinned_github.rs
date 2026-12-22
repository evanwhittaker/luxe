//! The GitHub payloads the pinned frames carry, kept out of the table that uses them.

/// The overview the pinned `github_overview_read` frame carries.
pub(super) fn pinned_overview() -> luxe_core::github::overview::PullRequestOverview {
    use luxe_core::github::overview::*;
    use luxe_core::github::{Author, CheckRollup, PullRequestState, ReviewDecision};
    PullRequestOverview {
        node_id: String::new(),
        number: 142,
        title: "Route digests by category".into(),
        body: "Routes each digest.".into(),
        url: "https://github.com/acme/app/pull/142".into(),
        repository: "acme/app".into(),
        author: Author { login: "mara".into(), bot: false },
        state: PullRequestState::Open,
        draft: false,
        base_ref: "main".into(),
        head_ref: "digest-routing".into(),
        head_oid: "4c1e2a0f9b".into(),
        cross_repository: false,
        additions: 96,
        deletions: 31,
        changed_files: 7,
        commits: 6,
        updated_at: 1_790_265_600,
        labels: vec![Label { name: "backend".into(), color: "1d76db".into() }],
        merge_status: MergeStatus::Blocked,
        review_decision: Some(ReviewDecision::ChangesRequested),
        reviewers: vec![Reviewer {
            login: "jon".into(),
            kind: ReviewerKind::User,
            verdict: Verdict::ChangesRequested,
            at: Some(1_790_254_800),
        }],
        checks: CheckRollup { passed: 11, failed: 1, pending: 0, skipped: 0 },
        failing: vec![FailingCheckName { name: "test (ubuntu-latest)".into(), required: true }],
        unresolved_threads: 2,
        stack: None,
        viewer: Viewer { author: true, can_push: true, can_merge: true },
        merge_methods: vec![MergeMethod::Merge, MergeMethod::Squash],
        merge_settings: Default::default(),
        conversation_count: 7,
    }
}

/// One of each kind of conversation entry, as the pinned `github_conversation_read` frame carries.
pub(super) fn pinned_conversation() -> Vec<luxe_core::github::overview::ConversationEntry> {
    use luxe_core::github::overview::{ConversationEntry, Verdict};
    use luxe_core::github::{Author, ConversationComment, ReviewThread, ThreadComment, ThreadSide};
    let comment = |author: &str, body: &str| ConversationComment {
        id: format!("{author}-1"),
        author: author.into(),
        bot: false,
        mine: false,
        body: body.into(),
        created_at: "2026-09-24T12:00:00Z".into(),
        url: "https://github.com/acme/app/pull/142#issuecomment-1".into(),
    };
    vec![
        ConversationEntry::Opening {
            author: Author { login: "nora".into(), bot: false },
            body: "Routes each digest.".into(),
            at: 1_790_260_000,
        },
        ConversationEntry::Comment(comment("mara", "Reads well.")),
        ConversationEntry::Review {
            comment: comment("jon", "Two things first."),
            verdict: Verdict::ChangesRequested,
            line_comments: 2,
        },
        ConversationEntry::Thread(ReviewThread {
            id: "PRRT_1".into(),
            path: "src/dispatch/router.rs".into(),
            line: Some(88),
            start_line: None,
            side: ThreadSide::Right,
            outdated: false,
            resolved: false,
            file_level: false,
            comments: vec![ThreadComment {
                author: "jon".into(),
                body: "This decides the fallback again.".into(),
                created_at: "2026-09-24T12:05:00Z".into(),
                url: "https://github.com/acme/app/pull/142#discussion_r1".into(),
            }],
            total_comments: 1,
            anchor_text: Some("let schedule = fallback();".into()),
            can_reply: true,
            can_resolve: true,
        }),
    ]
}
