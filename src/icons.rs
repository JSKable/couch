//! Small line icons, drawn for Couch and coloured by the interface.

use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

pub struct Icons;

/// Lines on a 24 by 24 grid.
const ICONS: &[(&str, &str)] = &[
    ("search", r#"<circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5 21 21"/>"#),
    ("plus", r#"<path d="M12 4v16M4 12h16"/>"#),
    ("sort", r#"<path d="M4 6h16M4 12h11M4 18h6"/>"#),
    ("download", r#"<path d="M12 3v12M6.5 10 12 15.5 17.5 10M4 20.5h16"/>"#),
    ("pause", r#"<path d="M8 5v14M16 5v14"/>"#),
    ("play", r#"<path d="M7 4.5v15L19.5 12z" fill="black"/>"#),
    ("star", r#"<path d="m12 3 2.8 5.8 6.2.9-4.5 4.4 1.1 6.3L12 17.4l-5.6 3 1.1-6.3L3 9.7l6.2-.9z" fill="black"/>"#),
    ("hide", r#"<path d="M3 12s3.5-6 9-6 9 6 9 6-3.5 6-9 6-9-6-9-6zM4 20 20 4"/>"#),
    ("show", r#"<path d="M3 12s3.5-6 9-6 9 6 9 6-3.5 6-9 6-9-6-9-6z"/><circle cx="12" cy="12" r="2.5"/>"#),
    ("globe", r#"<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c3 3 4 6 4 9s-1 6-4 9c-3-3-4-6-4-9s1-6 4-9z"/>"#),
    ("phone", r#"<rect x="7" y="2.5" width="10" height="19" rx="2.5"/><path d="M11 18.2h2"/>"#),
    ("bag", r#"<path d="M4.5 8h15l-1 12.5h-13zM8.5 8V6.5a3.5 3.5 0 0 1 7 0V8"/>"#),
    ("edit", r#"<path d="M4 20l1-4.5L16.5 4 20 7.5 8.5 19zM14 6.5 17.5 10"/>"#),
    ("bin", r#"<path d="M4 6.5h16M9 6.5V4h6v2.5M6 6.5 7 20.5h10l1-14M10 10.5v6M14 10.5v6"/>"#),
    ("front", r#"<path d="M4 4v16M20 12H8.5M13 7l-5 5 5 5"/>"#),
    ("pad", r#"<path d="M7.5 7h9a5 5 0 0 1 4.9 4.2l.6 4a2.6 2.6 0 0 1-4.6 2L15.5 15h-7l-1.9 2.2a2.6 2.6 0 0 1-4.6-2l.6-4A5 5 0 0 1 7.5 7zM8 9.5v3M6.5 11h3M15.5 11h.1M17.5 11h.1"/>"#),
    ("tv", r#"<rect x="3" y="4.5" width="18" height="12.5" rx="2"/><path d="M8 20.5h8"/>"#),
    ("moon", r#"<path d="M20 14.5A8.5 8.5 0 0 1 9.5 4 8.5 8.5 0 1 0 20 14.5z"/>"#),
    ("restart", r#"<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3L20 9.4M20 4v5.4h-5.4"/>"#),
    ("power", r#"<path d="M12 3v8M7 6.2a8 8 0 1 0 10 0"/>"#),
    ("exit", r#"<path d="M10 4H5v16h5M9.5 12H20M15.5 7.5 20 12l-4.5 4.5"/>"#),
    ("back", r#"<path d="M20 12H4.5M10.5 6l-6 6 6 6"/>"#),
    ("folder", r#"<path d="M3 6.5h6.5l2 2.5H21v10.5H3z"/>"#),
    ("user", r#"<circle cx="12" cy="8" r="4"/><path d="M4 20.5c.8-4 4-6 8-6s7.200 2 8 6"/>"#),
    ("shield", r#"<path d="M12 3 4.500 6v5.500c0 4.500 3 8 7.500 9.500 4.500-1.500 7.500-5 7.500-9.500V6z"/><path d="m9 11.800 2.200 2.200L15 10"/>"#),
    ("check", r#"<path d="m4.500 12.500 5 5 10-11"/>"#),
];

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|i| i.0 == path).map(|(_, lines)| {
            format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{lines}</svg>"#
            ).into_bytes().into()
        }))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|i| i.0.into()).collect())
    }
}

/// Whether there is an icon by this name, for tests of the names used elsewhere.
#[cfg(test)]
pub fn has(name: &str) -> bool {
    ICONS.iter().any(|i| i.0 == name)
}
