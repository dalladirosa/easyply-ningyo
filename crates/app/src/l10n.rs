//! Every user-facing string the island owns, in one table so a locale can drop in later.
//! Keys are descriptive; values are final English copy.

#[allow(dead_code)] // Keys exist for later milestones; tr() is the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    AppName,
    Setup,
    Offline,
    AgentError,
    Approval,
    Approvals,
    Paused,
    Searching,
    Working,
    Reply,
    Replies,
    Sent,
    Idle,
    DemoPrefix,
    DemoChip,
    DemoMenuLine,
    TitleAccessibility,
    ViewActivity,
    CareerAutopilot,
    JobsDiscovered,
    JobsMatched,
    AppsSubmitted,
    RecruiterReplies,
    ApprovalsRequired,
    NothingNeedsYou,
    LatestEvent,
    Overview,
    Applications,
    Activity,
    Agent,
    Pin,
    Unpin,
    OpenIsland,
    OpenDashboard,
    PauseAgent,
    ResumeAgent,
    RunDiscovery,
    Settings,
    Quit,
    ApprovalBadgeAi,
    ApprovalBadgeVerified,
    ApprovalBadgePreference,
    ApprovalBadgeSaved,
    ApprovalBadgeNone,
    ApprovalFillSentence,
    Approve,
    Skip,
    Edit,
    ViewApplication,
    NoApprovals,
    NoApplications,
    NoActivity,
    RunDiscoveryNow,
    OfflineReconnecting,
    SubmitOnlyByYou,
    NotifNeedsBundle,
    Active,
    StageApplied,
    StageScreening,
    StageInterview,
    StageOffers,
    Momentum,
    DayStreak,
    Daily,
    Weekly,
    Recent,
    Log,
    Tracker,
    NeedYou,
    Offer,
    Offers,
}

/// English table. Keep every arm on one line so it diffs like data.
pub fn tr(key: Key) -> &'static str {
    use Key::*;
    match key {
        AppName => "Career Island",
        Setup => "Set up",
        Offline => "○ Offline",
        AgentError => "! Agent error",
        Approval => "approval",
        Approvals => "approvals",
        Paused => "❙❙ Paused",
        Searching => "✦ Searching…",
        Working => "✦ Working",
        Reply => "reply",
        Replies => "replies",
        Sent => "sent",
        Idle => "☾ Idle",
        DemoPrefix => "DEMO ",
        DemoChip => "Demo data",
        DemoMenuLine => "Demo data, not connected",
        TitleAccessibility => "Career Island",
        ViewActivity => "View activity",
        CareerAutopilot => "Career Autopilot",
        JobsDiscovered => "Jobs discovered",
        JobsMatched => "Jobs matched",
        AppsSubmitted => "Applications submitted",
        RecruiterReplies => "Recruiter replies",
        ApprovalsRequired => "Approvals required",
        NothingNeedsYou => "Nothing needs you right now",
        LatestEvent => "Latest",
        Overview => "Overview",
        Applications => "Applications",
        Activity => "Activity",
        Agent => "Agent",
        Pin => "Pin",
        Unpin => "Unpin",
        OpenIsland => "Open Island",
        OpenDashboard => "Open Dashboard",
        PauseAgent => "Pause agent",
        ResumeAgent => "Resume agent",
        RunDiscovery => "Run discovery now",
        Settings => "Settings…",
        Quit => "Quit Career Island",
        ApprovalBadgeAi => "AI suggestion · not verified",
        ApprovalBadgeVerified => "From your verified profile",
        ApprovalBadgePreference => "Your preference",
        ApprovalBadgeSaved => "Saved answer",
        ApprovalBadgeNone => "No source — type it yourself",
        ApprovalFillSentence => "Approving lets Career Island fill this answer into the application. Nothing is sent until you press Submit on the form.",
        Approve => "Approve",
        Skip => "Skip",
        Edit => "Edit",
        ViewApplication => "View application",
        NoApprovals => "No pending approvals",
        NoApplications => "No applications yet",
        NoActivity => "No activity yet",
        RunDiscoveryNow => "Run discovery now",
        OfflineReconnecting => "Offline, reconnecting",
        SubmitOnlyByYou => "You press Submit; the app never does.",
        NotifNeedsBundle => "Notifications need the app bundle (run scripts/run-dev.sh)",
        Active => "Active",
        StageApplied => "Applied",
        StageScreening => "Screening",
        StageInterview => "Interview",
        StageOffers => "Offers",
        Momentum => "28-DAY MOMENTUM",
        DayStreak => "-day streak",
        Daily => "Daily",
        Weekly => "Weekly",
        Recent => "RECENT",
        Log => "Log",
        Tracker => "Tracker",
        NeedYou => "need you",
        Offer => "offer",
        Offers => "offers",
    }
}

/// Picks the singular or plural form by count.
pub fn plural(n: u32, one: &'static str, other: &'static str) -> &'static str {
    if n == 1 {
        one
    } else {
        other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plural_switches_on_one() {
        assert_eq!(plural(1, "approval", "approvals"), "approval");
        assert_eq!(plural(0, "approval", "approvals"), "approvals");
        assert_eq!(plural(2, "approval", "approvals"), "approvals");
    }
}
