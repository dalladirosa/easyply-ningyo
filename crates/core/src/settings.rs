//! Typed settings kept as plain strings in the store's `settings` table.

use crate::store::{Store, StoreError};
use crate::summary::DEFAULT_GOAL;
use std::ops::RangeInclusive;

pub const GOAL_RANGE: RangeInclusive<u32> = 1..=100;
pub const DEFAULT_BASE_URL: &str = "https://api.commandcode.ai/provider/v1";
// Command Code id for GLM 5.3 Flash; it reads PDFs only as extracted text (no file input).
pub const DEFAULT_MODEL: &str = "z-ai/glm-5.3-flash";

const HOTKEY: &str = "hotkey_enabled";
const GOAL: &str = "daily_goal";
const BASE_URL: &str = "provider_base_url";
const MODEL: &str = "provider_model";
const CONSENT: &str = "import_consent";
const PDF: &str = "pdf_capable";

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub hotkey_enabled: bool,
    pub daily_goal: u32,
    pub provider_base_url: String,
    pub provider_model: String,
    pub import_consent: bool,
    pub pdf_capable: Option<bool>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            hotkey_enabled: true,
            daily_goal: DEFAULT_GOAL,
            provider_base_url: DEFAULT_BASE_URL.into(),
            provider_model: DEFAULT_MODEL.into(),
            import_consent: false,
            pdf_capable: None,
        }
    }
}

fn parse_bool(raw: Option<String>) -> Option<bool> {
    raw.and_then(|v| v.parse().ok())
}

impl Settings {
    /// Missing or unparsable values fall back to the defaults.
    pub fn load(store: &Store) -> Result<Settings, StoreError> {
        let d = Settings::default();
        let goal = store.setting(GOAL)?.and_then(|v| v.parse::<u32>().ok());
        Ok(Settings {
            hotkey_enabled: parse_bool(store.setting(HOTKEY)?).unwrap_or(d.hotkey_enabled),
            daily_goal: goal
                .filter(|g| GOAL_RANGE.contains(g))
                .unwrap_or(d.daily_goal),
            provider_base_url: store.setting(BASE_URL)?.unwrap_or(d.provider_base_url),
            provider_model: store.setting(MODEL)?.unwrap_or(d.provider_model),
            import_consent: parse_bool(store.setting(CONSENT)?).unwrap_or(d.import_consent),
            pdf_capable: parse_bool(store.setting(PDF)?),
        })
    }

    pub fn save(&self, store: &Store) -> Result<(), StoreError> {
        store.set_setting(HOTKEY, &self.hotkey_enabled.to_string())?;
        store.set_setting(GOAL, &self.daily_goal.to_string())?;
        store.set_setting(BASE_URL, &self.provider_base_url)?;
        store.set_setting(MODEL, &self.provider_model)?;
        store.set_setting(CONSENT, &self.import_consent.to_string())?;
        match self.pdf_capable {
            Some(v) => store.set_setting(PDF, &v.to_string()),
            None => store.clear_setting(PDF),
        }
    }

    pub fn with_goal(&self, goal: u32) -> Settings {
        Settings {
            daily_goal: goal.clamp(*GOAL_RANGE.start(), *GOAL_RANGE.end()),
            ..self.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_default_when_empty() {
        let s = Settings::load(&Store::open_in_memory().unwrap()).unwrap();
        assert!(s.hotkey_enabled);
        assert_eq!(s.daily_goal, 17);
        assert_eq!(
            s.provider_base_url,
            "https://api.commandcode.ai/provider/v1"
        );
        assert!(!s.import_consent);
        assert_eq!(s.pdf_capable, None);
    }

    #[test]
    fn settings_round_trip() {
        let store = Store::open_in_memory().unwrap();
        let s = Settings {
            hotkey_enabled: false,
            daily_goal: 5,
            provider_base_url: "http://localhost:1".into(),
            provider_model: "m".into(),
            import_consent: true,
            pdf_capable: Some(false),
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
    fn goal_is_clamped() {
        let s = Settings::default();
        assert_eq!(s.with_goal(0).daily_goal, 1);
        assert_eq!(s.with_goal(500).daily_goal, 100);
        assert_eq!(s.with_goal(20).daily_goal, 20);
    }

    #[test]
    fn bad_goal_value_falls_back() {
        let store = Store::open_in_memory().unwrap();
        for raw in ["abc", "0", "500"] {
            store.set_setting("daily_goal", raw).unwrap();
            assert_eq!(Settings::load(&store).unwrap().daily_goal, 17);
        }
    }
}
