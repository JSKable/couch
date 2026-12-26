//! Cover and background images: downloaded once, shrunk, and kept on disk.

use crate::{data, store};
use gpui::RenderImage;
use image::{DynamicImage, Frame, imageops::FilterType};
use std::{fs, sync::Arc};

fn file(id: &str, hero: bool) -> std::path::PathBuf {
    let name: String = id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    data::dir().join("art").join(format!("{name}-{}.jpg", if hero { "hero" } else { "cover" }))
}

/// Removes a game's saved images.
pub fn forget(id: &str) {
    for hero in [true, false] {
        let _ = fs::remove_file(file(id, hero));
    }
}

/// Loads an image, from disk if possible. Blocks, so call it from a worker thread.
pub fn load(id: &str, url: &str, hero: bool) -> Option<Arc<RenderImage>> {
    let path = file(id, hero);
    let _ = fs::create_dir_all(path.parent()?);
    if let Some(img) = fs::read(&path).ok().and_then(|b| image::load_from_memory(&b).ok()) {
        return Some(to_gpui(img));
    }
    let url = match url.strip_prefix("gogdb:") {
        Some(id) => store::gog::resolve_art(id, hero)?,
        None => url.to_string(),
    };
    let mut r = store::HTTP.get(&url).call().ok().filter(|r| r.status().is_success())?;
    let bytes = r.body_mut().with_config().limit(32 << 20).read_to_vec().ok()?;
    let (w, h) = if hero { (1920, 1080) } else { (440, 660) };
    let img = image::load_from_memory(&bytes).ok()?;
    let img = if img.width() > w || img.height() > h { img.resize(w, h, FilterType::CatmullRom) } else { img };
    let img = DynamicImage::from(img.to_rgb8());
    // Written under another name first, so a half-written image is never read back.
    let tmp = path.with_extension(format!("{:?}.tmp", std::thread::current().id()).replace(['(', ')'], ""));
    if img.save_with_format(&tmp, image::ImageFormat::Jpeg).is_ok() {
        let _ = fs::rename(&tmp, &path);
    }
    Some(to_gpui(img))
}

/// An app's icon from disk.
pub fn icon(id: &str) -> Option<Arc<RenderImage>> {
    fs::read(crate::apps::icon_file(id)).ok().and_then(|b| image::load_from_memory(&b).ok()).map(to_gpui)
}

/// gpui wants BGRA.
fn to_gpui(img: DynamicImage) -> Arc<RenderImage> {
    let mut b = img.into_rgba8();
    b.pixels_mut().for_each(|p| p.0.swap(0, 2));
    Arc::new(RenderImage::new(vec![Frame::new(b)]))
}
