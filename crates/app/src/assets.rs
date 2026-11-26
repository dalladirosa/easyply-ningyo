//! Bundled icons: our own minimal tab shapes (1.5 px lines on a 24 px grid) plus three Lucide
//! glyphs (ISC) the hover card uses.

use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

const ICONS: [(&str, &[u8]); 8] = [
    (
        "icons/overview.svg",
        include_bytes!("../assets/icons/overview.svg"),
    ),
    ("icons/jobs.svg", include_bytes!("../assets/icons/jobs.svg")),
    (
        "icons/needs-you.svg",
        include_bytes!("../assets/icons/needs-you.svg"),
    ),
    (
        "icons/rules.svg",
        include_bytes!("../assets/icons/rules.svg"),
    ),
    (
        "icons/settings.svg",
        include_bytes!("../assets/icons/settings.svg"),
    ),
    ("icons/plus.svg", include_bytes!("../assets/icons/plus.svg")),
    (
        "icons/arrow-up-right.svg",
        include_bytes!("../assets/icons/arrow-up-right.svg"),
    ),
    ("icons/flame.svg", include_bytes!("../assets/icons/flame.svg")),
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}
