//! Typed settings kept as plain strings in the store's `settings` table.

use crate::store::{Store, StoreError};

pub const DEFAULT_BASE_URL: &str = "https://api.commandcode.ai/provider/v1";
// Command Code id for GLM 5.3 Flash; it reads PDFs only as extracted text (no file input).
pub const DEFAULT_MODEL: &str = "z-ai/glm-5.3-flash";

const HOTKEY: &str = "hotkey_enabled";
const BASE_URL: &str = "provider_base_url";
const MODEL: &str = "provider_model";
const CONSENT: &str = "import_consent";
const PDF: &str = "pdf_capable";
const HOVER_DELAY_MS: &str = "island_hover_delay_ms";
const COLLAPSE_GRACE_MS: &str = "island_collapse_grace_ms";
const PLACEMENT: &str = "island_placement";
const SHOW_TITLE: &str = "island_show_status_title";
const PINNED: &str = "island_pinned";
const AGENT_PAUSED: &str = "agent_paused";
const SERVER_URL: &str = "server_url";
const LAUNCH_AT_LOGIN: &str = "launch_at_login";
const DEMO_SEEN: &str = "demo_seen";
const DAILY_GOAL: &str = "island_daily_goal";
const WEEKLY_GOAL: &str = "island_weekly_goal";

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub hotkey_enabled: bool,
    pub provider_base_url: String,
    pub provider_model: String,
    pub import_consent: bool,
    pub pdf_capable: Option<bool>,
    /// Pointer-in-icon delay before the compact card opens (ms).
    pub island_hover_delay_ms: u32,
    /// Pointer-outside grace before collapse/close (ms).
    pub island_collapse_grace_ms: u32,
    /// "icon" | "top-center" | "top-right".
    pub island_placement: String,
    /// Show the status title next to the tray icon.
    pub island_show_status_title: bool,
    /// Start the island pinned open.
    pub island_pinned: bool,
    /// User toggled the agent off locally (pre-server pause).
    pub agent_paused: bool,
    /// Career-server URL; empty until M2 signs in.
    pub server_url: String,
    /// Register as a login item.
    pub launch_at_login: bool,
    /// The demo walkthrough card was dismissed.
    pub demo_seen: bool,
    /// Submissions per day the island's Daily bar counts toward.
    pub island_daily_goal: u32,
    /// Submissions per Monday-started week the island's Weekly bar counts toward.
    pub island_weekly_goal: u32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            hotkey_enabled: true,
            provider_base_url: DEFAULT_BASE_URL.into(),
            provider_model: DEFAULT_MODEL.into(),
            import_consent: false,
            pdf_capable: None,
            island_hover_delay_ms: 150,
            island_collapse_grace_ms: 400,
            island_placement: "icon".into(),
            island_show_status_title: false,
            island_pinned: false,
            agent_paused: false,
            server_url: String::new(),
            launch_at_login: false,
            demo_seen: false,
            island_daily_goal: 3,
            island_weekly_goal: 15,
        }
    }
}

fn parse_bool(raw: Option<String>) -> Option<bool> {
    raw.and_then(|v| v.parse().ok())
}

fn parse_u32(raw: Option<String>) -> Option<u32> {
    raw.and_then(|v| v.parse().ok())
}

impl Settings {
    /// Missing or unparsable values fall back to the defaults.
    pub fn load(store: &Store) -> Result<Settings, StoreError> {
        let d = Settings::default();
        Ok(Settings {
            hotkey_enabled: parse_bool(store.setting(HOTKEY)?).unwrap_or(d.hotkey_enabled),
            provider_base_url: store.setting(BASE_URL)?.unwrap_or(d.provider_base_url),
            provider_model: store.setting(MODEL)?.unwrap_or(d.provider_model),
            import_consent: parse_bool(store.setting(CONSENT)?).unwrap_or(d.import_consent),
            pdf_capable: parse_bool(store.setting(PDF)?),
            island_hover_delay_ms: parse_u32(store.setting(HOVER_DELAY_MS)?)
                .filter(|v| *v <= 2000)
                .unwrap_or(d.island_hover_delay_ms),
            island_collapse_grace_ms: parse_u32(store.setting(COLLAPSE_GRACE_MS)?)
                .filter(|v| *v <= 5000)
                .unwrap_or(d.island_collapse_grace_ms),
            island_placement: store
                .setting(PLACEMENT)?
                .filter(|v| matches!(v.as_str(), "icon" | "top-center" | "top-right"))
                .unwrap_or(d.island_placement),
            island_show_status_title: parse_bool(store.setting(SHOW_TITLE)?)
                .unwrap_or(d.island_show_status_title),
            island_pinned: parse_bool(store.setting(PINNED)?).unwrap_or(d.island_pinned),
            agent_paused: parse_bool(store.setting(AGENT_PAUSED)?).unwrap_or(d.agent_paused),
            server_url: store.setting(SERVER_URL)?.unwrap_or(d.server_url),
            launch_at_login: parse_bool(store.setting(LAUNCH_AT_LOGIN)?)
                .unwrap_or(d.launch_at_login),
            demo_seen: parse_bool(store.setting(DEMO_SEEN)?).unwrap_or(d.demo_seen),
            island_daily_goal: parse_u32(store.setting(DAILY_GOAL)?)
                .filter(|v| (1..=100).contains(v))
                .unwrap_or(d.island_daily_goal),
            island_weekly_goal: parse_u32(store.setting(WEEKLY_GOAL)?)
                .filter(|v| (1..=700).contains(v))
                .unwrap_or(d.island_weekly_goal),
        })
    }

    pub fn save(&self, store: &Store) -> Result<(), StoreError> {
        store.set_setting(HOTKEY, &self.hotkey_enabled.to_string())?;
        store.set_setting(BASE_URL, &self.provider_base_url)?;
        store.set_setting(MODEL, &self.provider_model)?;
        store.set_setting(CONSENT, &self.import_consent.to_string())?;
        match self.pdf_capable {
            Some(v) => store.set_setting(PDF, &v.to_string()),
            None => store.clear_setting(PDF),
        }?;
        store.set_setting(HOVER_DELAY_MS, &self.island_hover_delay_ms.to_string())?;
        store.set_setting(COLLAPSE_GRACE_MS, &self.island_collapse_grace_ms.to_string())?;
        store.set_setting(PLACEMENT, &self.island_placement)?;
        store.set_setting(SHOW_TITLE, &self.island_show_status_title.to_string())?;
        store.set_setting(PINNED, &self.island_pinned.to_string())?;
        store.set_setting(AGENT_PAUSED, &self.agent_paused.to_string())?;
        store.set_setting(SERVER_URL, &self.server_url)?;
        store.set_setting(LAUNCH_AT_LOGIN, &self.launch_at_login.to_string())?;
        store.set_setting(DEMO_SEEN, &self.demo_seen.to_string())?;
        store.set_setting(DAILY_GOAL, &self.island_daily_goal.to_string())?;
        store.set_setting(WEEKLY_GOAL, &self.island_weekly_goal.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_default_when_empty() {
        let s = Settings::load(&Store::open_in_memory().unwrap()).unwrap();
        assert!(s.hotkey_enabled);
        assert_eq!(
            s.provider_base_url,
            "https://api.commandcode.ai/provider/v1"
        );
        assert!(!s.import_consent);
        assert_eq!(s.pdf_capable, None);
        assert_eq!(s.island_hover_delay_ms, 150);
        assert_eq!(s.island_placement, "icon");
        assert!(!s.island_show_status_title);
        assert!(!s.agent_paused);
        assert!(s.server_url.is_empty());
        assert_eq!((s.island_daily_goal, s.island_weekly_goal), (3, 15));
    }

    #[test]
    fn settings_round_trip() {
        let store = Store::open_in_memory().unwrap();
        let s = Settings {
            hotkey_enabled: false,
            provider_base_url: "http://localhost:1".into(),
            provider_model: "m".into(),
            import_consent: true,
            pdf_capable: Some(false),
            island_hover_delay_ms: 300,
            island_collapse_grace_ms: 900,
            island_placement: "top-right".into(),
            island_show_status_title: false,
            island_pinned: true,
            agent_paused: true,
            server_url: "https://ci.example".into(),
            launch_at_login: true,
            demo_seen: true,
            island_daily_goal: 5,
            island_weekly_goal: 20,
        };
        s.save(&store).unwrap();
        assert_eq!(Settings::load(&store).unwrap(), s);
        let cleared = Settings {
            pdf_capable: None,
            ..s
        };
        cleared.save(&store).unwrap();
        assert_eq!(Settings::load(&store).unwrap(), cleared);
    }

    #[test]
    fn bad_island_values_fall_back() {
        let store = Store::open_in_memory().unwrap();
        store.set_setting("island_hover_delay_ms", "99999").unwrap();
        store.set_setting("island_placement", "bottom").unwrap();
        store.set_setting("island_show_status_title", "maybe").unwrap();
        store.set_setting("island_daily_goal", "0").unwrap();
        let s = Settings::load(&store).unwrap();
        assert_eq!(s.island_hover_delay_ms, 150);
        assert_eq!(s.island_placement, "icon");
        assert!(!s.island_show_status_title);
        assert_eq!(s.island_daily_goal, 3);
    }
}
