//! Assets bundled into the binary: our own minimal glyphs (1.5 px lines on a 24 px grid),
//! the Lucide glyphs (ISC, see `assets/icons/lucide/LICENSE`) the hover card and the tracker
//! window use, and the WorkCat brand mark.

use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

macro_rules! asset {
    ($path:literal) => {
        ($path, include_bytes!(concat!("../assets/", $path)) as &[u8])
    };
}

const ASSETS: [(&str, &[u8]); 16] = [
    asset!("icons/plus.svg"),
    asset!("icons/arrow-up-right.svg"),
    asset!("icons/flame.svg"),
    asset!("icons/lucide/search.svg"),
    asset!("icons/lucide/layers.svg"),
    asset!("icons/lucide/calendar.svg"),
    asset!("icons/lucide/message-square.svg"),
    asset!("icons/lucide/sparkles.svg"),
    asset!("icons/lucide/archive.svg"),
    asset!("icons/lucide/x.svg"),
    asset!("icons/lucide/arrow-left.svg"),
    asset!("icons/lucide/building-2.svg"),
    asset!("icons/lucide/briefcase.svg"),
    asset!("icons/lucide/link.svg"),
    asset!("icons/lucide/sticky-note.svg"),
    asset!("brand/workcat.svg"),
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ASSETS
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, bytes)| Cow::Borrowed(*bytes)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ASSETS
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}
