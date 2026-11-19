//! The menu-bar status title: pure rules, first match wins, at most 18 characters of text.

use crate::l10n::{plural, tr, Key};
use career_protocol::{AgentState, IslandSnapshot};

/// Input the rules need; built from the snapshot plus shell facts (online, signed in).
#[derive(Clone, Copy, Debug, Default)]
pub struct TitleInput {
    pub signed_in: bool,
    pub online: bool,
    pub agent: AgentState,
    /// Pending approvals.
    pub approvals: u32,
    /// Confirmed submissions today.
    pub submitted_today: u32,
    /// Replies not yet seen (today's replies until the server tracks "seen").
    pub replies_unseen: u32,
    pub demo: bool,
    pub show_title: bool,
}

/// What the menu bar item shows; `None` means icon only (the "show status title" setting is off).
pub fn title(input: &TitleInput) -> Option<String> {
    if !input.show_title {
        return None;
    }
    let text = body(input);
    Some(if input.demo {
        format!("{}{}", tr(Key::DemoPrefix), text)
    } else {
        text
    })
}

fn body(i: &TitleInput) -> String {
    use AgentState as S;
    if !i.signed_in {
        return tr(Key::Setup).into();
    }
    if !i.online {
        return tr(Key::Offline).into();
    }
    if i.agent == S::Error {
        return tr(Key::AgentError).into();
    }
    if i.approvals > 0 {
        return format!("! {} {}", i.approvals, plural(i.approvals, "approval", "approvals"));
    }
    if i.agent == S::Paused {
        return tr(Key::Paused).into();
    }
    match i.agent {
        S::Searching => return tr(Key::Searching).into(),
        S::Evaluating | S::Preparing | S::Submitting => {
            return format!("{} · ✓{}", tr(Key::Working), i.submitted_today);
        }
        _ => {}
    }
    if i.replies_unseen > 0 {
        return format!("✉ {} {}", i.replies_unseen, plural(i.replies_unseen, "reply", "replies"));
    }
    if i.submitted_today > 0 {
        return format!("✓ {} {}", i.submitted_today, tr(Key::Sent));
    }
    tr(Key::Idle).into()
}

/// Builds the input from the wire snapshot and shell facts.
pub fn from_snapshot(snap: &IslandSnapshot, online: bool, signed_in: bool, show_title: bool) -> TitleInput {
    TitleInput {
        signed_in,
        online,
        agent: snap.agent.state,
        approvals: snap.today.approvals_pending.max(snap.approvals.len() as u32),
        submitted_today: snap.today.submitted_confirmed,
        replies_unseen: snap.today.replies,
        demo: snap.demo,
        show_title,
    }
}

/// What the tray icon itself draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayVisual {
    Idle,
    Working,
    NeedsYou(u32),
    Good,
    Error,
}

/// The icon that goes with a state: error beats needs-you beats working.
pub fn visual(input: &TitleInput) -> TrayVisual {
    use AgentState as S;
    if i_needs_error(input) {
        return TrayVisual::Error;
    }
    if input.approvals > 0 {
        return TrayVisual::NeedsYou(input.approvals);
    }
    match input.agent {
        S::Searching | S::Evaluating | S::Preparing | S::Submitting | S::Monitoring => {
            TrayVisual::Working
        }
        _ => {
            if input.submitted_today > 0 || input.replies_unseen > 0 {
                TrayVisual::Good
            } else {
                TrayVisual::Idle
            }
        }
    }
}

fn i_needs_error(input: &TitleInput) -> bool {
    input.signed_in && input.online && input.agent == AgentState::Error
}

/// Full sentence for the status item's accessibility label, e.g.
/// "Career Island: agent working, 1 approval required".
pub fn accessibility_label(input: &TitleInput) -> String {
    use AgentState as S;
    let state = match input.agent {
        S::Error => "agent error".to_string(),
        S::Paused => "agent paused".to_string(),
        S::Searching => "agent searching".to_string(),
        S::Evaluating | S::Preparing | S::Submitting => "agent working".to_string(),
        S::Monitoring => "agent monitoring mail".to_string(),
        _ => "agent idle".to_string(),
    };
    let mut parts = vec![format!("{}: {}", tr(Key::TitleAccessibility), state)];
    if !input.signed_in {
        parts.push("not set up".into());
    }
    if !input.online {
        parts.push("offline".into());
    }
    if input.approvals > 0 {
        parts.push(format!(
            "{} {} required",
            input.approvals,
            plural(input.approvals, "approval", "approvals")
        ));
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> TitleInput {
        TitleInput {
            signed_in: true,
            online: true,
            show_title: true,
            ..Default::default()
        }
    }

    #[test]
    fn priority_order() {
        let mut i = input();
        assert_eq!(title(&i).unwrap(), "☾ Idle");
        i.submitted_today = 2;
        assert_eq!(title(&i).unwrap(), "✓ 2 sent");
        i.replies_unseen = 1;
        assert_eq!(title(&i).unwrap(), "✉ 1 reply");
        i.agent = AgentState::Evaluating;
        assert_eq!(title(&i).unwrap(), "✦ Working · ✓2");
        i.agent = AgentState::Searching;
        assert_eq!(title(&i).unwrap(), "✦ Searching…");
        i.agent = AgentState::Paused;
        assert_eq!(title(&i).unwrap(), "❙❙ Paused");
        i.approvals = 3;
        assert_eq!(title(&i).unwrap(), "! 3 approvals");
        i.agent = AgentState::Error;
        assert_eq!(title(&i).unwrap(), "! Agent error");
        i.online = false;
        assert_eq!(title(&i).unwrap(), "○ Offline");
        i.signed_in = false;
        assert_eq!(title(&i).unwrap(), "Set up");
        i.show_title = false;
        assert_eq!(title(&i), None);
    }

    #[test]
    fn demo_prefixes_and_caps() {
        let mut i = input();
        i.demo = true;
        i.approvals = 1;
        assert_eq!(title(&i).unwrap(), "DEMO ! 1 approval");
        for i in [input()] {
            assert!(title(&i).unwrap().chars().count() <= 18);
        }
        let mut many = input();
        many.approvals = 42;
        assert_eq!(title(&many).unwrap(), "DEMO ! 42 approvals".replacen("DEMO ", "", 1));
        assert!(title(&many).unwrap().chars().count() <= 18);
    }

    #[test]
    fn visual_matches_state() {
        let mut i = input();
        assert_eq!(visual(&i), TrayVisual::Idle);
        i.submitted_today = 1;
        assert_eq!(visual(&i), TrayVisual::Good);
        i.agent = AgentState::Evaluating;
        assert_eq!(visual(&i), TrayVisual::Working);
        i.approvals = 2;
        assert_eq!(visual(&i), TrayVisual::NeedsYou(2));
        i.agent = AgentState::Error;
        assert_eq!(visual(&i), TrayVisual::Error);
    }
}
