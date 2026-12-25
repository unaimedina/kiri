//! The picture or opening text of each file on the shelf.
//!
//! Dropped files are untrusted: every reader here has limits on what it takes in and produces.

use std::io::{Cursor, Read};
use std::path::Path;
use std::sync::Arc;

use windows::core::{Interface, Result, HSTRING};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, IRandomAccessStream, InMemoryRandomAccessStream};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_THUMBNAILONLY,
};

use crate::com::ComScope;

mod office;

/// The side of the square a preview fits in.
const SIDE: u32 = 256;

type Png = Arc<[u8]>;

#[derive(Clone, Debug, Default)]
pub struct ShelfPreview {
    /// PNG.
    pub thumb: Option<Png>,
    pub text: Option<String>,
    pub folder: bool,
}

impl ShelfPreview {
    fn picture(thumb: Option<Png>) -> Self {
        Self {
            thumb,
            ..Self::default()
        }
    }

    fn text(text: Option<String>) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }

    fn found(self) -> Option<Self> {
        (self.thumb.is_some() || self.text.is_some()).then_some(self)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sort {
    Image,
    Pdf,
    Office,
    Text,
    Other,
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

fn sort(extension: &str) -> Sort {
    match extension {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "tif" | "tiff" => Sort::Image,
        "pdf" => Sort::Pdf,
        "docx" | "docm" | "dotx" | "xlsx" | "xlsm" | "pptx" | "pptm" | "odt" | "ods" | "odp" => {
            Sort::Office
        }
        "txt" | "md" | "markdown" | "log" | "csv" | "tsv" | "json" | "xml" | "yml" | "yaml"
        | "toml" | "ini" | "cfg" | "conf" | "env" | "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs"
        | "py" | "rs" | "c" | "h" | "cpp" | "hpp" | "cs" | "java" | "kt" | "go" | "rb" | "php"
        | "swift" | "html" | "htm" | "css" | "scss" | "sh" | "ps1" | "bat" | "cmd" | "sql"
        | "lua" | "srt" | "vtt" => Sort::Text,
        _ => Sort::Other,
    }
}

/// The start of a text, tidied up for a small card.
fn snippet(text: &str) -> Option<String> {
    let lines: Vec<String> = text
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect();
    let short: String = lines.join("\n").chars().take(400).collect();
    (!short.is_empty()).then_some(short)
}

fn text_file(path: &Path) -> Option<String> {
    let mut start = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(4096)
        .read_to_end(&mut start)
        .ok()?;
    if start.contains(&0) {
        return None;
    }
    let text = String::from_utf8_lossy(&start);
    snippet(text.strip_prefix('\u{feff}').unwrap_or(&text))
}

/// A picture that fits the preview, as PNG.
fn shrink(encoded: &[u8]) -> Option<Png> {
    let mut reader = image::ImageReader::new(Cursor::new(encoded))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(256 << 20);
    reader.limits(limits);
    let mut picture = reader.decode().ok()?;
    if picture.width().max(picture.height()) > SIDE {
        picture = picture.thumbnail(SIDE, SIDE);
    }
    let mut png = Vec::new();
    // Some decoded formats have no PNG equivalent.
    image::DynamicImage::from(picture.into_rgba8())
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(png.into())
}

fn image_file(path: &Path) -> Option<Png> {
    const LIMIT: u64 = 32 << 20;
    if !path.is_file() {
        return None;
    }
    let mut encoded = Vec::new();
    // One byte more tells a file that is too big, even if it grows meanwhile.
    std::fs::File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut encoded)
        .ok()?;
    (encoded.len() as u64 <= LIMIT)
        .then(|| shrink(&encoded))
        .flatten()
}

/// The first page. Needs COM.
fn pdf(path: &str) -> Result<Png> {
    let file =
        StorageFile::GetFileFromPathAsync(&HSTRING::from(path.replace('/', "\\")))?.join()?;
    let page = PdfDocument::LoadFromFileAsync(&file)?.join()?.GetPage(0)?;
    let options = PdfPageRenderOptions::new()?;
    options.SetDestinationWidth(SIDE)?;
    let stream: IRandomAccessStream = InMemoryRandomAccessStream::new()?.cast()?;
    page.RenderWithOptionsToStreamAsync(&stream, &options)?
        .join()?;
    let size = u32::try_from(stream.Size()?).unwrap_or(0);
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    let mut png = vec![0; reader.LoadAsync(size)?.join()? as usize];
    reader.ReadBytes(&mut png)?;
    if png.is_empty() {
        return Err(windows::Win32::Foundation::E_FAIL.into());
    }
    Ok(png.into())
}

/// Explorer's own thumbnail, never a generic icon. Needs COM.
fn explorer_thumbnail(path: &str) -> Option<Png> {
    let side = SIDE as i32;
    // SAFETY: plain shell calls; the bitmap is owned here and deleted once.
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let bitmap = item
            .GetImage(
                SIZE { cx: side, cy: side },
                SIIGBF_THUMBNAILONLY | SIIGBF_BIGGERSIZEOK,
            )
            .ok()?;
        let png = crate::util::hbitmap_to_png(bitmap);
        let _ = DeleteObject(bitmap.into());
        png
    }
}

/// What to show for a file. Nothing in it means that the type's icon is the best there is. Blocks.
pub fn preview(path: &str) -> ShelfPreview {
    let _com = ComScope::enter();
    let file = Path::new(path);
    let from_explorer = || ShelfPreview::picture(explorer_thumbnail(path));
    if file.is_dir() {
        return ShelfPreview {
            folder: true,
            ..from_explorer()
        };
    }
    let extension = extension(file);
    let own = match sort(&extension) {
        Sort::Image => ShelfPreview::picture(image_file(file)),
        Sort::Pdf => ShelfPreview::picture(pdf(path).ok()),
        Sort::Office => office::preview(file, &extension),
        Sort::Text => {
            return from_explorer()
                .found()
                .unwrap_or_else(|| ShelfPreview::text(text_file(file)))
        }
        Sort::Other => ShelfPreview::default(),
    };
    own.found().unwrap_or_else(from_explorer)
}

pub fn open(path: &str) -> std::result::Result<(), String> {
    crate::util::open_path(path)
}

/// The paths that still exist.
pub fn prune(mut paths: Vec<String>) -> Vec<String> {
    paths.retain(|path| Path::new(path).exists());
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, content: &[u8]) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("kiri-preview-{}-{name}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        path
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::DynamicImage::new_rgb8(width, height)
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn snippets_are_tidy_and_short() {
        assert_eq!(
            snippet("\n\n  a   b \r\n\r\n c\n").as_deref(),
            Some("a b\nc")
        );
        assert_eq!(snippet(" \r\n\t"), None);
        for letter in ["x", "日"] {
            let short = snippet(&letter.repeat(1000)).unwrap();
            assert_eq!(short.chars().count(), 400);
        }
    }

    #[test]
    fn text_files_drop_the_mark_and_binaries_give_nothing() {
        let marked = temp("marked.txt", b"\xEF\xBB\xBFhello");
        let binary = temp("binary.txt", b"h\0i\0");
        assert_eq!(text_file(&marked).as_deref(), Some("hello"));
        assert_eq!(text_file(&binary), None);
        std::fs::remove_file(marked).unwrap();
        std::fs::remove_file(binary).unwrap();
    }

    #[test]
    fn pictures_shrink_to_fit_whatever_their_name() {
        let path = temp("really-a-png.jpg", &png(1024, 512));
        let small = image::load_from_memory(&image_file(&path).unwrap()).unwrap();
        assert_eq!((small.width(), small.height()), (256, 128));
        std::fs::remove_file(path).unwrap();
        assert!(shrink(&png(8193, 1)).is_none());
        assert!(shrink(b"not a picture").is_none());
    }

    #[test]
    fn extensions_choose_the_reader() {
        assert_eq!(sort(&extension(Path::new("a.DOCX"))), Sort::Office);
        assert_eq!(sort(&extension(Path::new("a.tar.JPEG"))), Sort::Image);
        assert_eq!(sort(&extension(Path::new(".env"))), Sort::Other);
        assert_eq!(sort(&extension(Path::new("a.exe"))), Sort::Other);
    }

    #[test]
    fn missing_files_have_no_preview_and_are_pruned() {
        let here = temp("here.bin", b"x");
        let here = here.to_str().unwrap().to_owned();
        let gone = format!("{here}.gone");
        assert!(preview(&gone).found().is_none());
        assert_eq!(
            prune(vec![gone, here.clone()]).as_slice(),
            std::slice::from_ref(&here)
        );
        std::fs::remove_file(here).unwrap();
    }
}
