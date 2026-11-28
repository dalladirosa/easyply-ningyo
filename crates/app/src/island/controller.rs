//! The island's brain: a pure reducer. Every external fact arrives as an `Input`, every
//! side effect leaves as an `Effect`; the shell between them only pumps pointers and timers.

use crate::hover::Zone;
use crate::island::geometry::{Placement, COMPACT, LOG, WINDOW};
use crate::island::title::{self, TitleInput, TrayVisual};
use career_protocol::{IslandSnapshot, LogApplicationRequest};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Compact,
    /// The Quick Log form ("+ Log ⌘N").
    Log,
}

impl Mode {
    pub fn size(self) -> (f32, f32) {
        match self {
            Mode::Compact => COMPACT,
            Mode::Log => LOG,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Input {
    TrayEnter { icon: Zone },
    /// `button` is left or right; right is ignored (the native menu owns it).
    TrayClick { icon: Zone, button: TrayButton },
    /// Latest pointer position, sampled only while polling runs.
    PointerSample { at: (f32, f32) },
    Hotkey,
    MenuItem(String),
    Escape,
    PinToggled,
    Snapshot(Box<IslandSnapshot>),
    /// Server reachability flips (M2 drives this).
    #[allow(dead_code)]
    Online(bool),
    /// A poll beat; the controller decides from elapsed time what to do.
    Tick,
    /// A text field gained or lost editing focus inside the panel (M4 fields send this).
    #[allow(dead_code)]
    Editing(bool),
    /// Open the full tracker window: the card's "Tracker ↗" link and "need you" badge, and
    /// notification links.
    OpenTracker,
    /// "+ Log ⌘N" (card or tracker): show the Quick Log form.
    OpenQuickLog,
    /// Quick Log's Save with a validated request.
    SaveLog(Box<LogApplicationRequest>),
    /// The server answered a `LogApplication` effect.
    LogSaved { ok: bool },
    /// The tracker's "Move Stage" picked a new status for an application.
    MoveStage { id: uuid::Uuid, status: career_protocol::ApplicationStatus },
    /// An API effect finished; `ok=false` marks the client offline.
    ApiDone { ok: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayButton {
    Left,
    Right,
}

/// How a Quick Log save ended, for the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogOutcome {
    /// Recorded; the form starts over.
    Saved,
    /// Not recorded; the form keeps the draft and says so.
    Failed,
}

/// Everything the shell must do; it never guesses.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// Open (or move) the window showing `mode`, anchored under `anchor` (points).
    Open { mode: Mode, anchor: Anchor },
    /// The visible card animates to another mode (window stays).
    Resize(Mode),
    Close,
    SetTitle(Option<String>),
    SetTrayVisual(TrayVisual),
    /// Tray accessibility label.
    SetTrayLabel(String),
    StartPointerPoll,
    StopPointerPoll,
    /// Deliver a local notification.
    Notify(Notice),
    /// Rebuild the native menu from this spec.
    RebuildMenu(MenuSpec),
    /// Open or focus the full tracker window (PopUp must be closed first).
    OpenTracker,
    /// Open or focus the WorkCat window on its Career Memory page (tray menu).
    OpenCareerMemory,
    /// Make the panel key (hotkey, menu, Quick Log only).
    FocusPanel,
    /// Ask the server to pause/resume (M3; recorded intent meanwhile).
    SetAgentPaused(bool),
    /// Ask the server to run discovery (M3).
    RunDiscovery,
    /// Settings were touched: persist + re-derive dependent state.
    SettingsChanged,
    /// Resolve an approval locally (demo mode only, in-memory).
    DemoResolveApproval { id: String, approved: bool },
    /// Ask the server to move an application to `status`.
    MoveStage { id: uuid::Uuid, status: career_protocol::ApplicationStatus },
    /// Move an application locally (demo mode only, in-memory).
    DemoMoveStage { id: uuid::Uuid, status: career_protocol::ApplicationStatus },
    /// Ask the server to record a Quick Log; it answers with `Input::LogSaved`.
    LogApplication(Box<LogApplicationRequest>),
    /// Record a Quick Log locally (demo mode only, in-memory).
    DemoLogApplication(Box<LogApplicationRequest>),
    /// Tell the Quick Log form how its save ended.
    QuickLog(LogOutcome),
    /// Quit the app (menu Quit).
    Quit,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    /// Where the icon sat when we opened; `None` uses the placement fallback.
    pub icon: Option<Zone>,
    pub placement: Placement,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub id: String,
    pub category: String,
    pub priority: Priority,
    pub title: String,
    pub body: String,
    pub link: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Low,
    Normal,
    High,
    Critical,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MenuSpec {
    pub status_line: String,
    /// (approval id, "Company: question")
    pub approvals: Vec<(String, String)>,
    pub paused: bool,
    pub demo: bool,
}

/// Submissions the hover card's Daily/Weekly bars count toward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Goals {
    pub daily: u32,
    pub weekly: u32,
}

/// Settings the controller consults; the shell loads them and passes a copy in.
#[derive(Clone, Debug)]
pub struct ControllerSettings {
    pub hover_delay: Duration,
    pub collapse_grace: Duration,
    pub placement: Placement,
    pub show_status_title: bool,
    pub pinned_default: bool,
    pub goals: Goals,
}

impl Default for ControllerSettings {
    fn default() -> Self {
        Self {
            hover_delay: Duration::from_millis(150),
            collapse_grace: Duration::from_millis(400),
            placement: Placement::Icon,
            show_status_title: false,
            pinned_default: false,
            goals: Goals { daily: 3, weekly: 15 },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hover {
    Closed,
    /// Inside the icon, counting to `hover_delay` before opening.
    Warming { since: Instant },
    Open { mode: Mode },
}

pub struct Controller {
    settings: ControllerSettings,
    snapshot: Option<IslandSnapshot>,
    online: bool,
    signed_in: bool,
    hover: Hover,
    pinned: bool,
    editing: bool,
    icon: Option<Zone>,
    panel_zone: Option<Zone>,
    pointer: Option<(f32, f32)>,
    outside_since: Option<Instant>,
    agent_paused: bool,
}

impl Controller {
    pub fn new(settings: ControllerSettings) -> Controller {
        Controller {
            pinned: settings.pinned_default,
            settings,
            snapshot: None,
            online: true,
            signed_in: true,
            hover: Hover::Closed,
            editing: false,
            icon: None,
            panel_zone: None,
            pointer: None,
            outside_since: None,
            agent_paused: false,
        }
    }

    pub fn snapshot(&self) -> Option<&IslandSnapshot> {
        self.snapshot.as_ref()
    }

    pub fn mode(&self) -> Option<Mode> {
        match self.hover {
            Hover::Open { mode } => Some(mode),
            _ => None,
        }
    }

    pub fn pinned(&self) -> bool {
        self.pinned
    }

    pub fn agent_paused(&self) -> bool {
        self.agent_paused
    }

    pub fn goals(&self) -> Goals {
        self.settings.goals
    }

    fn title_input(&self) -> TitleInput {
        match &self.snapshot {
            Some(snap) => {
                let mut t = title::from_snapshot(
                    snap,
                    self.online,
                    self.signed_in,
                    self.settings.show_status_title,
                );
                if self.agent_paused {
                    t.agent = career_protocol::AgentState::Paused;
                }
                t
            }
            None => TitleInput {
                signed_in: self.signed_in,
                online: self.online,
                agent: if self.agent_paused {
                    career_protocol::AgentState::Paused
                } else {
                    career_protocol::AgentState::Idle
                },
                show_title: self.settings.show_status_title,
                ..Default::default()
            },
        }
    }

    fn title_effects(&self) -> Vec<Effect> {
        let input = self.title_input();
        vec![
            Effect::SetTitle(title::title(&input)),
            Effect::SetTrayVisual(title::visual(&input)),
            Effect::SetTrayLabel(title::accessibility_label(&input)),
            Effect::RebuildMenu(self.menu_spec()),
        ]
    }

    fn menu_spec(&self) -> MenuSpec {
        let snap = self.snapshot();
        MenuSpec {
            status_line: snap
                .map(|s| match &s.agent.current {
                    Some(c) => c.clone(),
                    None => format!("agent: {}", state_word(s.agent.state)),
                })
                .unwrap_or_else(|| "agent: idle".to_string()),
            approvals: snap
                .map(|s| {
                    s.approvals
                        .iter()
                        .map(|a| (a.id.to_string(), format!("{}: {}", a.company, a.question)))
                        .collect()
                })
                .unwrap_or_default(),
            paused: self.agent_paused
                || snap.is_some_and(|s| s.agent.state == career_protocol::AgentState::Paused),
            demo: snap.is_some_and(|s| s.demo),
        }
    }

    /// One input in, zero or more effects out. `now` only decides timeouts.
    pub fn step(&mut self, input: Input, now: Instant) -> Vec<Effect> {
        use Input as I;
        match input {
            I::Snapshot(snap) => {
                let mut fx = self.notices(self.snapshot.as_ref(), &snap);
                self.snapshot = Some(*snap);
                fx.extend(self.title_effects());
                fx
            }
            I::Online(online) => {
                self.online = online;
                self.title_effects()
            }
            I::TrayEnter { icon } => {
                self.icon = Some(icon);
                match self.hover {
                    Hover::Closed => {
                        self.hover = Hover::Warming { since: now };
                        // Any earlier sample predates the enter; wait for a fresh one.
                        self.pointer = None;
                        vec![Effect::StartPointerPoll]
                    }
                    _ => vec![],
                }
            }
            I::TrayClick { icon, button } => {
                self.icon = Some(icon);
                match button {
                    // Right-click is the native menu's; left-click opens the tracker window.
                    TrayButton::Right => vec![],
                    TrayButton::Left => {
                        let mut fx = self.close();
                        fx.push(Effect::OpenTracker);
                        fx
                    }
                }
            }
            I::Hotkey => match self.hover {
                Hover::Open { .. } => self.close(),
                _ => {
                    let mut fx = self.open(Mode::Compact);
                    fx.push(Effect::FocusPanel);
                    fx
                }
            },
            I::Escape => match self.hover {
                Hover::Open { mode: Mode::Log } => self.to_compact(),
                Hover::Open { mode: Mode::Compact } => self.close(),
                _ => vec![],
            },
            I::PinToggled => {
                self.pinned = !self.pinned;
                vec![Effect::SettingsChanged]
            }
            I::Editing(on) => {
                self.editing = on;
                vec![]
            }
            I::PointerSample { at } => {
                self.pointer = Some(at);
                self.pointer_step(now)
            }
            I::Tick => self.pointer_step(now),
            I::MenuItem(id) => self.menu(&id),
            I::OpenTracker => {
                let mut fx = self.close();
                fx.push(Effect::OpenTracker);
                fx
            }
            I::OpenQuickLog => {
                let mut fx = match self.hover {
                    Hover::Open { mode: Mode::Log } => vec![],
                    Hover::Open { .. } => {
                        self.hover = Hover::Open { mode: Mode::Log };
                        vec![Effect::Resize(Mode::Log)]
                    }
                    Hover::Closed | Hover::Warming { .. } => self.open(Mode::Log),
                };
                fx.push(Effect::FocusPanel);
                fx
            }
            I::SaveLog(req) => match self.hover {
                Hover::Open { mode: Mode::Log } if self.snapshot.as_ref().is_some_and(|s| s.demo) => {
                    let mut fx = vec![
                        Effect::DemoLogApplication(req),
                        Effect::QuickLog(LogOutcome::Saved),
                    ];
                    fx.extend(self.to_compact());
                    fx
                }
                Hover::Open { mode: Mode::Log } => vec![Effect::LogApplication(req)],
                // The form is gone (closed meanwhile): nothing to save from.
                _ => vec![],
            },
            I::LogSaved { ok: false } => vec![Effect::QuickLog(LogOutcome::Failed)],
            I::LogSaved { ok: true } => {
                let mut fx = vec![Effect::QuickLog(LogOutcome::Saved)];
                if self.hover == (Hover::Open { mode: Mode::Log }) {
                    fx.extend(self.to_compact());
                }
                fx
            }
            I::MoveStage { id, status } => {
                if self.snapshot.as_ref().is_some_and(|s| s.demo) {
                    vec![Effect::DemoMoveStage { id, status }]
                } else {
                    vec![Effect::MoveStage { id, status }]
                }
            }
            I::ApiDone { ok } => {
                if !ok {
                    self.online = false;
                }
                self.title_effects()
            }
        }
    }

    /// Shared pointer/hover logic for `PointerSample` and `Tick`.
    fn pointer_step(&mut self, now: Instant) -> Vec<Effect> {
        let icon = self.icon;
        let inside = |zone: &Zone| self.pointer.is_some_and(|p| zone.contains(p));
        match self.hover {
            Hover::Closed => vec![],
            Hover::Warming { since } => match (icon, self.pointer) {
                // No sample since the enter yet: keep waiting.
                (Some(_), None) | (None, _) => vec![],
                (Some(icon), Some(p)) if icon.contains(p) => {
                    if now.duration_since(since) >= self.settings.hover_delay {
                        self.open(Mode::Compact)
                    } else {
                        vec![]
                    }
                }
                (Some(_), Some(_)) => {
                    self.hover = Hover::Closed;
                    vec![Effect::StopPointerPoll]
                }
            },
            Hover::Open { mode } => {
                // Typing into Quick Log must not be lost to a stray pointer: it stays until
                // saved or dismissed.
                if self.pinned || self.editing || mode == Mode::Log {
                    self.outside_since = None;
                    return vec![];
                }
                let hot = match (icon, self.panel_zone) {
                    (Some(i), Some(p)) => i.union(&p),
                    (Some(i), None) => i,
                    (None, Some(p)) => p,
                    (None, None) => return vec![],
                };
                if inside(&hot) {
                    self.outside_since = None;
                    return vec![];
                }
                let since = *self.outside_since.get_or_insert(now);
                if now.duration_since(since) >= self.settings.collapse_grace {
                    match mode {
                        Mode::Log => self.to_compact(),
                        Mode::Compact => self.close(),
                    }
                } else {
                    vec![]
                }
            }
        }
    }

    fn open(&mut self, mode: Mode) -> Vec<Effect> {
        self.hover = Hover::Open { mode };
        self.outside_since = None;
        vec![
            Effect::Open {
                mode,
                anchor: Anchor {
                    icon: self.icon,
                    placement: self.settings.placement,
                },
            },
            Effect::StartPointerPoll,
        ]
    }

    /// Back to the overview card (Esc, "← Overview", a finished Quick Log).
    fn to_compact(&mut self) -> Vec<Effect> {
        self.hover = Hover::Open { mode: Mode::Compact };
        self.outside_since = None;
        vec![Effect::Resize(Mode::Compact)]
    }

    pub fn close(&mut self) -> Vec<Effect> {
        if matches!(self.hover, Hover::Closed) {
            return vec![];
        }
        self.hover = Hover::Closed;
        self.outside_since = None;
        self.editing = false;
        vec![Effect::Close, Effect::StopPointerPoll]
    }

    /// The panel's on-screen zone, reported by the shell after the window is placed; pointer
    /// logic is meaningless until then.
    pub fn set_panel_zone(&mut self, zone: Option<Zone>) {
        self.panel_zone = zone;
    }

    fn menu(&mut self, id: &str) -> Vec<Effect> {
        match id {
            "open_island" => self.open(Mode::Compact),
            "pause" | "resume" => {
                self.agent_paused = !self.agent_paused;
                let mut fx = vec![Effect::SetAgentPaused(self.agent_paused)];
                fx.extend(self.title_effects());
                fx
            }
            "run_discovery" => vec![Effect::RunDiscovery],
            "career_memory" => {
                let mut fx = self.close();
                fx.push(Effect::OpenCareerMemory);
                fx
            }
            "quit" => {
                let mut fx = self.close();
                fx.push(Effect::Quit);
                fx
            }
            id if id.starts_with("approval:") || id.starts_with("app:") => {
                let mut fx = self.close();
                fx.push(Effect::OpenTracker);
                fx
            }
            id if id.starts_with("approve:") => vec![Effect::DemoResolveApproval {
                id: id.trim_start_matches("approve:").to_string(),
                approved: true,
            }],
            id if id.starts_with("skip:") => vec![Effect::DemoResolveApproval {
                id: id.trim_start_matches("skip:").to_string(),
                approved: false,
            }],
            _ => vec![],
        }
    }

    /// New approvals and activity items since the last snapshot become notifications.
    /// The first snapshot establishes the baseline — nothing notifies on it.
    fn notices(&self, prev: Option<&IslandSnapshot>, snap: &IslandSnapshot) -> Vec<Effect> {
        use std::collections::HashSet;
        let mut fx = Vec::new();
        let seen: HashSet<String> = prev
            .map(|p| p.approvals.iter().map(|a| a.id.to_string()).collect())
            .unwrap_or_else(|| {
                snap.approvals.iter().map(|a| a.id.to_string()).collect()
            });
        for a in &snap.approvals {
            if seen.contains(&a.id.to_string()) {
                continue;
            }
            fx.push(Effect::Notify(Notice {
                id: format!("approval-{}", a.id),
                category: "approval".into(),
                priority: Priority::Critical,
                title: "Needs you".into(),
                body: format!("{} — {}", a.company, a.question),
                link: Some(format!("careerisland://approval/{}", a.id)),
            }));
        }
        let last_activity = prev
            .and_then(|p| p.activity.iter().map(|e| e.id).max())
            .unwrap_or(i64::MAX);
        for e in &snap.activity {
            if e.id <= last_activity {
                continue;
            }
            let (priority, title) = match e.kind.as_str() {
                k if k.contains("reply") => (Priority::Normal, "Reply"),
                k if k.contains("interview") => (Priority::High, "Interview"),
                k if k.contains("submitted") => (Priority::Low, "Submitted"),
                _ => continue,
            };
            fx.push(Effect::Notify(Notice {
                id: format!("activity-{}", e.id),
                category: e.kind.clone(),
                priority,
                title: title.into(),
                body: e.message.clone(),
                link: e
                    .application_id
                    .map(|id| format!("careerisland://app/{id}")),
            }));
        }
        fx
    }

    /// Where the card sits inside the window for a mode: top-centred in the `WINDOW`.
    pub fn card_rect(mode: Mode) -> (f32, f32, f32, f32) {
        let (w, h) = mode.size();
        ((WINDOW.0 - w) / 2.0, 0.0, w, h)
    }
}

fn state_word(s: career_protocol::AgentState) -> &'static str {
    use career_protocol::AgentState as S;
    match s {
        S::Idle => "idle",
        S::Searching => "searching",
        S::Evaluating => "evaluating",
        S::Preparing => "preparing",
        S::AwaitingApproval => "waiting for approval",
        S::Submitting => "submitting",
        S::Monitoring => "watching mail",
        S::Paused => "paused",
        S::Error => "error",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use career_protocol::{AgentState, AgentSummary, TodayCounts};

    fn now() -> Instant {
        Instant::now()
    }

    fn ctl() -> Controller {
        Controller::new(ControllerSettings::default())
    }

    fn snap() -> IslandSnapshot {
        IslandSnapshot {
            seq: 1,
            generated_at: chrono::Utc::now(),
            demo: false,
            agent: AgentSummary {
                state: AgentState::Idle,
                paused: false,
                autonomy: "copilot".into(),
                current: None,
            },
            today: TodayCounts::default(),
            latest: None,
            activity: vec![],
            approvals: vec![],
            applications: vec![],
            pipeline: Default::default(),
        }
    }

    fn icon() -> Zone {
        Zone { x0: 100.0, y0: 0.0, x1: 136.0, y1: 33.0 }
    }

    #[test]
    fn hover_delay_then_compact() {
        let mut c = ctl();
        let t0 = now();
        let fx = c.step(Input::TrayEnter { icon: icon() }, t0);
        assert_eq!(fx, vec![Effect::StartPointerPoll]);
        // Before the delay: nothing opens.
        c.step(Input::PointerSample { at: (110.0, 10.0) }, t0 + Duration::from_millis(50));
        assert_eq!(c.mode(), None);
        // After the delay inside the icon: compact opens.
        let fx = c.step(
            Input::PointerSample { at: (110.0, 10.0) },
            t0 + Duration::from_millis(200),
        );
        assert!(matches!(fx[0], Effect::Open { mode: Mode::Compact, .. }));
    }

    #[test]
    fn leaving_icon_before_delay_cancels() {
        let mut c = ctl();
        let t0 = now();
        c.step(Input::TrayEnter { icon: icon() }, t0);
        let fx = c.step(Input::PointerSample { at: (10.0, 10.0) }, t0 + Duration::from_millis(50));
        assert_eq!(fx, vec![Effect::StopPointerPoll]);
        assert_eq!(c.mode(), None);
    }

    #[test]
    fn tick_before_the_first_sample_keeps_warming() {
        let mut c = ctl();
        let t0 = now();
        // A sample from an earlier hover, outside the icon, must not cancel the next one.
        c.step(Input::TrayEnter { icon: icon() }, t0);
        c.step(Input::PointerSample { at: (10.0, 10.0) }, t0);
        let t1 = t0 + Duration::from_secs(1);
        c.step(Input::TrayEnter { icon: icon() }, t1);
        assert!(c.step(Input::Tick, t1).is_empty());
        let fx = c.step(
            Input::PointerSample { at: (110.0, 10.0) },
            t1 + Duration::from_millis(200),
        );
        assert!(matches!(fx[0], Effect::Open { mode: Mode::Compact, .. }));
    }

    #[test]
    fn compact_collapses_after_grace_outside() {
        let mut c = ctl();
        let t0 = now();
        c.step(Input::TrayEnter { icon: icon() }, t0);
        c.step(Input::PointerSample { at: (110.0, 10.0) }, t0 + Duration::from_millis(200));
        c.set_panel_zone(Some(Zone { x0: 0.0, y0: 40.0, x1: 360.0, y1: 252.0 }));
        // Inside the union (icon ∪ panel): stays open.
        c.step(Input::PointerSample { at: (110.0, 10.0) }, t0 + Duration::from_millis(300));
        assert_eq!(c.mode(), Some(Mode::Compact));
        // Outside past the grace: closes.
        let t1 = t0 + Duration::from_millis(400);
        c.step(Input::PointerSample { at: (500.0, 500.0) }, t1);
        let fx = c.step(Input::PointerSample { at: (500.0, 500.0) }, t1 + Duration::from_millis(500));
        assert!(fx.contains(&Effect::Close));
        assert_eq!(c.mode(), None);
    }

    #[test]
    fn pin_and_editing_block_collapse() {
        let mut c = ctl();
        let t0 = now();
        c.step(Input::MenuItem("open_island".into()), t0);
        c.step(Input::PinToggled, t0);
        let fx = c.step(Input::PointerSample { at: (900.0, 900.0) }, t0 + Duration::from_secs(5));
        assert!(fx.is_empty());
        assert_eq!(c.mode(), Some(Mode::Compact));
        let mut c = ctl();
        c.step(Input::MenuItem("open_island".into()), t0);
        c.step(Input::Editing(true), t0);
        let fx = c.step(Input::PointerSample { at: (900.0, 900.0) }, t0 + Duration::from_secs(5));
        assert!(fx.is_empty());
    }

    #[test]
    fn escape_closes_the_card() {
        let mut c = ctl();
        let t0 = now();
        c.step(Input::MenuItem("open_island".into()), t0);
        let fx = c.step(Input::Escape, t0);
        assert!(fx.contains(&Effect::Close));
        let fx = c.step(Input::Escape, t0);
        assert!(fx.is_empty());
    }

    #[test]
    fn hotkey_toggles_and_focuses() {
        let mut c = ctl();
        let t0 = now();
        c.step(Input::TrayEnter { icon: icon() }, t0);
        let fx = c.step(Input::Hotkey, t0);
        assert!(fx.iter().any(|e| matches!(e, Effect::Open { mode: Mode::Compact, .. })));
        assert!(fx.contains(&Effect::FocusPanel));
        let fx = c.step(Input::Hotkey, t0);
        assert!(fx.contains(&Effect::Close));
    }

    #[test]
    fn left_click_opens_tracker_right_click_does_nothing() {
        let mut c = ctl();
        let t0 = now();
        let fx = c.step(Input::TrayClick { icon: icon(), button: TrayButton::Right }, t0);
        assert!(fx.is_empty());
        let fx = c.step(Input::TrayClick { icon: icon(), button: TrayButton::Left }, t0);
        assert_eq!(fx, vec![Effect::OpenTracker]);
        // An open island closes first so the tracker isn't covered by the popup.
        c.step(Input::MenuItem("open_island".into()), t0);
        let fx = c.step(Input::TrayClick { icon: icon(), button: TrayButton::Left }, t0);
        assert_eq!(fx, vec![Effect::Close, Effect::StopPointerPoll, Effect::OpenTracker]);
        assert_eq!(c.mode(), None);
    }

    #[test]
    fn tracker_link_closes_the_card_then_opens_the_tracker() {
        let mut c = ctl();
        let t0 = now();
        c.step(Input::MenuItem("open_island".into()), t0);
        let fx = c.step(Input::OpenTracker, t0);
        assert_eq!(fx, vec![Effect::Close, Effect::StopPointerPoll, Effect::OpenTracker]);
        assert_eq!(c.mode(), None);
    }

    #[test]
    fn career_memory_menu_closes_the_card_then_opens_the_page() {
        let mut c = ctl();
        let t0 = now();
        c.step(Input::MenuItem("open_island".into()), t0);
        let fx = c.step(Input::MenuItem("career_memory".into()), t0);
        assert_eq!(fx, vec![Effect::Close, Effect::StopPointerPoll, Effect::OpenCareerMemory]);
        assert_eq!(c.mode(), None);
    }

    #[test]
    fn move_stage_is_local_in_demo_and_remote_otherwise() {
        use career_protocol::ApplicationStatus as S;
        let id = uuid::Uuid::from_u128(7);
        let mut c = ctl();
        c.step(Input::Snapshot(Box::new(snap())), now());
        let fx = c.step(Input::MoveStage { id, status: S::Offer }, now());
        assert_eq!(fx, vec![Effect::MoveStage { id, status: S::Offer }]);
        let mut demo = snap();
        demo.demo = true;
        c.step(Input::Snapshot(Box::new(demo)), now());
        let fx = c.step(Input::MoveStage { id, status: S::Offer }, now());
        assert_eq!(fx, vec![Effect::DemoMoveStage { id, status: S::Offer }]);
    }

    #[test]
    fn approval_menu_items_open_the_tracker() {
        let mut c = ctl();
        let t0 = now();
        c.step(Input::MenuItem("open_island".into()), t0);
        let fx = c.step(Input::MenuItem("approval:a1".into()), t0);
        assert_eq!(fx, vec![Effect::Close, Effect::StopPointerPoll, Effect::OpenTracker]);
    }

    #[test]
    fn snapshot_updates_title_and_menu() {
        let mut c = Controller::new(ControllerSettings {
            show_status_title: true,
            ..ControllerSettings::default()
        });
        let mut s = snap();
        s.today.approvals_pending = 2;
        let fx = c.step(Input::Snapshot(Box::new(s)), now());
        assert!(fx.contains(&Effect::SetTitle(Some("! 2 approvals".into()))));
        assert!(fx.iter().any(|e| matches!(e, Effect::RebuildMenu(_))));
    }

    #[test]
    fn pause_menu_item_flips_pause() {
        let mut c = ctl();
        let fx = c.step(Input::MenuItem("pause".into()), now());
        assert!(fx.contains(&Effect::SetAgentPaused(true)));
        let fx = c.step(Input::MenuItem("resume".into()), now());
        assert!(fx.contains(&Effect::SetAgentPaused(false)));
    }

    fn open_compact(c: &mut Controller) {
        let t0 = now();
        c.step(Input::TrayEnter { icon: icon() }, t0);
        c.step(Input::PointerSample { at: (110.0, 10.0) }, t0 + Duration::from_millis(200));
        assert_eq!(c.mode(), Some(Mode::Compact));
    }

    fn request() -> Box<LogApplicationRequest> {
        Box::new(LogApplicationRequest {
            company: "Figma".into(),
            role: "Senior Product Designer".into(),
            status: career_protocol::ApplicationStatus::Submitted,
            applied_on: chrono::Local::now().date_naive(),
            location: None,
            compensation: None,
            url: None,
            note: None,
        })
    }

    #[test]
    fn quick_log_opens_from_the_card_and_from_closed() {
        let mut c = ctl();
        open_compact(&mut c);
        let fx = c.step(Input::OpenQuickLog, now());
        assert_eq!(fx, vec![Effect::Resize(Mode::Log), Effect::FocusPanel]);

        let mut closed = ctl();
        let fx = closed.step(Input::OpenQuickLog, now());
        assert!(matches!(fx[0], Effect::Open { mode: Mode::Log, .. }));
        assert_eq!(fx.last(), Some(&Effect::FocusPanel));
    }

    #[test]
    fn quick_log_survives_the_pointer_leaving_and_esc_returns_to_the_card() {
        let mut c = ctl();
        open_compact(&mut c);
        c.set_panel_zone(Some(Zone { x0: 0.0, y0: 40.0, x1: 348.0, y1: 544.0 }));
        c.step(Input::OpenQuickLog, now());
        let t0 = now();
        c.step(Input::PointerSample { at: (900.0, 900.0) }, t0);
        let fx = c.step(Input::Tick, t0 + Duration::from_secs(5));
        assert_eq!(fx, vec![]);
        assert_eq!(c.mode(), Some(Mode::Log));
        assert_eq!(c.step(Input::Escape, now()), vec![Effect::Resize(Mode::Compact)]);
    }

    #[test]
    fn quick_log_saves_remotely_and_returns_only_on_success() {
        let mut c = ctl();
        c.step(Input::Snapshot(Box::new(snap())), now());
        open_compact(&mut c);
        c.step(Input::OpenQuickLog, now());
        assert_eq!(c.step(Input::SaveLog(request()), now()), vec![Effect::LogApplication(request())]);

        assert_eq!(c.step(Input::LogSaved { ok: false }, now()), vec![Effect::QuickLog(LogOutcome::Failed)]);
        assert_eq!(c.mode(), Some(Mode::Log), "a failed save keeps the form up");

        let fx = c.step(Input::LogSaved { ok: true }, now());
        assert_eq!(fx, vec![Effect::QuickLog(LogOutcome::Saved), Effect::Resize(Mode::Compact)]);
    }

    #[test]
    fn quick_log_saves_locally_in_demo() {
        let mut c = ctl();
        let mut demo = snap();
        demo.demo = true;
        c.step(Input::Snapshot(Box::new(demo)), now());
        open_compact(&mut c);
        c.step(Input::OpenQuickLog, now());
        let fx = c.step(Input::SaveLog(request()), now());
        assert_eq!(fx, vec![
            Effect::DemoLogApplication(request()),
            Effect::QuickLog(LogOutcome::Saved),
            Effect::Resize(Mode::Compact),
        ]);
        // A save that arrives after the form closed is dropped.
        c.close();
        assert_eq!(c.step(Input::SaveLog(request()), now()), vec![]);
    }
}
