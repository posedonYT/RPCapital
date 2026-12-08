//! Screenshots live as JPEG files next to the journal; entries only keep the file name.
//! Images are decoded on demand and dropped as soon as the viewer closes.

use image::{RgbImage, RgbaImage, imageops};
use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const MAX_SIDE: u32 = 1280;
pub const THUMB_SIDE: u32 = 360;
const JPEG_QUALITY: u8 = 80;
const MAX_SOURCE_PIXELS: u64 = 8192 * 8192;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Size that fits `max` on the long side, keeping the aspect ratio. Never upscales.
pub fn fit(w: u32, h: u32, max: u32) -> (u32, u32) {
    let long = w.max(h);
    if long <= max || long == 0 {
        return (w.max(1), h.max(1));
    }
    let scale = |v: u32| ((v as u64 * max as u64 + long as u64 / 2) / long as u64).max(1) as u32;
    (scale(w), scale(h))
}

/// Only names this module generates are accepted, so a hand-edited journal can't
/// point the viewer outside the screenshots folder.
pub fn is_valid_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".jpg") else { return false };
    !stem.is_empty() && stem.len() <= 40 && stem.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase() || b == b'-')
}

pub struct ShotStore {
    dir: PathBuf,
}

impl ShotStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        ShotStore { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path(&self, name: &str) -> Option<PathBuf> {
        is_valid_name(name).then(|| self.dir.join(name))
    }

    /// Downscales an RGBA clipboard image, stores it as JPEG and returns its file
    /// name together with a small preview for the form.
    pub fn save_rgba(&self, width: u32, height: u32, rgba: Vec<u8>, now_ms: i64) -> Result<(String, RgbaImage), String> {
        if width == 0 || height == 0 || width as u64 * height as u64 > MAX_SOURCE_PIXELS {
            return Err("Скриншот слишком большой или пустой.".into());
        }
        let source = RgbaImage::from_raw(width, height, rgba).ok_or("Буфер обмена вернул повреждённое изображение.")?;
        let (w, h) = fit(width, height, MAX_SIDE);
        let scaled = if (w, h) == (width, height) { source } else { imageops::resize(&source, w, h, imageops::FilterType::Triangle) };
        let (tw, th) = fit(w, h, THUMB_SIDE);
        let thumb = imageops::thumbnail(&scaled, tw, th);
        let rgb: RgbImage = image::DynamicImage::ImageRgba8(scaled).into_rgb8();

        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let name = format!("{:x}-{:x}.jpg", now_ms.max(0), COUNTER.fetch_add(1, Ordering::Relaxed));
        let mut bytes = Vec::with_capacity(256 * 1024);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY)
            .encode_image(&rgb)
            .map_err(|e| e.to_string())?;
        fs::write(self.dir.join(&name), bytes).map_err(|_| "Не удалось сохранить скриншот на диск.".to_string())?;
        Ok((name, thumb))
    }

    pub fn load(&self, name: &str) -> Result<RgbaImage, String> {
        let path = self.path(name).ok_or("Некорректное имя файла скриншота.")?;
        let bytes = fs::read(path).map_err(|_| "Файл скриншота не найден.".to_string())?;
        image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg).map(|i| i.into_rgba8()).map_err(|e| e.to_string())
    }

    pub fn remove(&self, name: &str) {
        if let Some(path) = self.path(name) {
            let _ = fs::remove_file(path);
        }
    }

    /// Deletes screenshots no entry refers to (e.g. drafts abandoned before a restart).
    pub fn collect_garbage<'a>(&self, referenced: impl IntoIterator<Item = &'a str>) -> io::Result<usize> {
        let keep: HashSet<&str> = referenced.into_iter().collect();
        let read = match fs::read_dir(&self.dir) {
            Ok(r) => r,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(e),
        };
        let mut removed = 0;
        for item in read.flatten() {
            let name = item.file_name();
            let Some(name) = name.to_str() else { continue };
            if is_valid_name(name) && !keep.contains(name) && fs::remove_file(item.path()).is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::TempDir;

    fn rgba(w: u32, h: u32) -> Vec<u8> {
        (0..w * h).flat_map(|i| [(i % 251) as u8, 80, 160, 255]).collect()
    }

    #[test]
    fn fit_keeps_aspect_and_never_upscales() {
        assert_eq!(fit(3840, 2160, 1280), (1280, 720));
        assert_eq!(fit(1080, 2400, 1280), (576, 1280));
        assert_eq!(fit(800, 600, 1280), (800, 600));
        assert_eq!(fit(10_000, 1, 1280), (1280, 1));
        assert_eq!(fit(0, 0, 1280), (1, 1));
    }

    #[test]
    fn names_are_restricted_to_generated_ones() {
        assert!(is_valid_name("19ab3f-0.jpg"));
        for bad in ["../journal.jsonl", "..\\x.jpg", "a/b.jpg", ".jpg", "ABC.jpg", "x.png", "C:\\x.jpg", &format!("{}.jpg", "a".repeat(41))] {
            assert!(!is_valid_name(bad), "{bad}");
        }
        assert!(ShotStore::new("/tmp").path("../secret.jpg").is_none());
    }

    #[test]
    fn save_downscales_to_jpeg_and_load_round_trips_dimensions() {
        let dir = TempDir::new();
        let store = ShotStore::new(dir.path().join("shots"));
        let (name, thumb) = store.save_rgba(2560, 1440, rgba(2560, 1440), 1_795_521_600_000).unwrap();
        assert!(is_valid_name(&name));
        assert_eq!(thumb.dimensions(), (360, 203));
        let file = fs::read(store.path(&name).unwrap()).unwrap();
        assert_eq!(&file[..2], &[0xFF, 0xD8], "JPEG magic");
        assert!(file.len() < 2560 * 1440 * 4 / 20, "compressed far below raw size: {}", file.len());
        assert_eq!(store.load(&name).unwrap().dimensions(), (1280, 720));
    }

    #[test]
    fn consecutive_saves_get_unique_names() {
        let dir = TempDir::new();
        let store = ShotStore::new(dir.path());
        let a = store.save_rgba(4, 4, rgba(4, 4), 5).unwrap().0;
        let b = store.save_rgba(4, 4, rgba(4, 4), 5).unwrap().0;
        assert_ne!(a, b);
    }

    #[test]
    fn bad_input_is_rejected_without_panicking() {
        let store = ShotStore::new(TempDir::new().path());
        assert!(store.save_rgba(0, 10, vec![], 0).is_err());
        assert!(store.save_rgba(10, 10, vec![0; 7], 0).is_err());
        assert!(store.save_rgba(100_000, 100_000, vec![], 0).is_err());
        assert!(store.load("missing.jpg").is_err());
    }

    #[test]
    fn garbage_collection_keeps_referenced_and_foreign_files() {
        let dir = TempDir::new();
        let store = ShotStore::new(dir.path());
        let keep = store.save_rgba(4, 4, rgba(4, 4), 1).unwrap().0;
        let drop = store.save_rgba(4, 4, rgba(4, 4), 2).unwrap().0;
        fs::write(dir.path().join("notes.txt"), "x").unwrap();
        assert_eq!(store.collect_garbage([keep.as_str()]).unwrap(), 1);
        assert!(store.path(&keep).unwrap().exists());
        assert!(!store.path(&drop).unwrap().exists());
        assert!(dir.path().join("notes.txt").exists());
        assert_eq!(ShotStore::new(dir.path().join("none")).collect_garbage([]).unwrap(), 0);
    }
}
