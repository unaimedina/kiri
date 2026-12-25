//! The icons the user chose, in the `custom_icons` folder.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use image::imageops::{overlay, FilterType};
use image::{DynamicImage, ImageFormat, RgbaImage};

use super::{get_cache_key, icon_cache, Png};
use crate::util::atomic_write_file;

/// Which key each file is for, since a file name can't hold every character.
const MANIFEST: &str = "custom_icons.json";

fn folder() -> PathBuf {
    let folder = crate::settings::config_dir().join("custom_icons");
    let _ = std::fs::create_dir_all(&folder);
    folder
}

fn stem(key: &str) -> String {
    key.replace([':', '\\', '/', '*', '?', '"', '<', '>', '|'], "_")
}

fn icon_file(folder: &Path, key: &str) -> PathBuf {
    folder.join(format!("{}.png", stem(key)))
}

type Manifest = HashMap<String, String>;

fn read_manifest(folder: &Path) -> Manifest {
    std::fs::read(folder.join(MANIFEST))
        .ok()
        .and_then(|content| serde_json::from_slice(&content).ok())
        .unwrap_or_default()
}

/// Without the manifest an icon is still found, by the name of its file.
fn edit_manifest(folder: &Path, edit: impl FnOnce(&mut Manifest)) {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let mut manifest = read_manifest(folder);
    edit(&mut manifest);
    if let Ok(content) = serde_json::to_vec(&manifest) {
        let _ = atomic_write_file(&folder.join(MANIFEST), &content);
    }
}

pub(super) fn find(key: &str) -> Option<Png> {
    let folder = crate::settings::config_dir().join("custom_icons");
    std::fs::read(icon_file(&folder, key)).ok().map(Into::into)
}

/// Any picture as an icon: big ones are shrunk and centred on a square.
fn prepare(picture: &[u8]) -> Result<Vec<u8>, String> {
    const SIDE: u32 = 256;
    let mut picture =
        image::load_from_memory(picture).map_err(|error| format!("Invalid image: {error}"))?;
    if picture.width() < 16 || picture.height() < 16 {
        return Err("Icon must be at least 16x16 pixels".into());
    }
    if picture.width() > SIDE || picture.height() > SIDE {
        let small = picture
            .resize(SIDE, SIDE, FilterType::Lanczos3)
            .into_rgba8();
        let mut square = RgbaImage::new(SIDE, SIDE);
        let margin = |length: u32| i64::from((SIDE - length) / 2);
        overlay(
            &mut square,
            &small,
            margin(small.width()),
            margin(small.height()),
        );
        picture = square.into();
    }
    let mut png = Cursor::new(Vec::new());
    DynamicImage::from(picture.into_rgba8())
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|error| format!("Failed to encode PNG: {error}"))?;
    Ok(png.into_inner())
}

/// Saves the icon for a key and returns it as PNG. The error is shown to the user.
pub fn set_custom_icon(cache_key: &str, image: &[u8]) -> Result<Png, String> {
    let png = prepare(image)?;
    let folder = folder();
    std::fs::write(icon_file(&folder, cache_key), &png).map_err(|error| error.to_string())?;
    edit_manifest(&folder, |manifest| {
        manifest.insert(stem(cache_key), cache_key.to_owned());
    });
    Ok(png.into())
}

/// Goes back to the icon of the app.
pub fn remove_custom_icon(path: &str, name: Option<&str>) -> Result<(), String> {
    let key = get_cache_key(path, name);
    let folder = folder();
    let file = icon_file(&folder, &key);
    if file.exists() {
        std::fs::remove_file(file).map_err(|error| error.to_string())?;
    }
    edit_manifest(&folder, |manifest| {
        manifest.remove(&stem(&key));
    });
    icon_cache::remove(&key);
    Ok(())
}

/// Every icon the user chose, by key.
pub fn get_custom_icons() -> Result<HashMap<String, Png>, String> {
    let folder = folder();
    let mut manifest = read_manifest(&folder);
    let icons = std::fs::read_dir(&folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let stem = name.strip_suffix(".png")?;
            let png = std::fs::read(entry.path()).ok()?;
            let key = manifest.remove(stem).unwrap_or_else(|| stem.to_owned());
            Some((key, png.into()))
        })
        .collect();
    Ok(icons)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(width, height)
            .write_to(&mut bytes, ImageFormat::Bmp)
            .unwrap();
        bytes.into_inner()
    }

    fn prepared(width: u32, height: u32) -> RgbaImage {
        let png = prepare(&picture(width, height)).unwrap();
        image::load_from_memory(&png).unwrap().into_rgba8()
    }

    #[test]
    fn keys_become_file_names() {
        assert_eq!(stem("C:\\a\\chrome.exe:youtube"), "C__a_chrome.exe_youtube");
    }

    #[test]
    fn big_pictures_are_centred_on_a_square() {
        let icon = prepared(512, 256);
        assert_eq!(icon.dimensions(), (256, 256));
        let alpha = |y| icon.get_pixel(128, y).0[3];
        assert_eq!([63, 64, 191, 192].map(alpha), [0, 255, 255, 0]);
        assert_eq!(prepared(100, 50).dimensions(), (100, 50));
    }

    #[test]
    fn unusable_pictures_are_explained() {
        assert_eq!(
            prepare(&picture(15, 16)).unwrap_err(),
            "Icon must be at least 16x16 pixels"
        );
        assert!(prepare(b"<svg/>")
            .unwrap_err()
            .starts_with("Invalid image: "));
    }
}
