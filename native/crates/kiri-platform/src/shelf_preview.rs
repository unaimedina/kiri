//! The picture or opening text of each file on the shelf.
//!
//! Dropped files are untrusted: every reader here has limits on what it takes in and produces.

use std::fs::File;
use std::io::{BufRead, BufReader, Cursor, Read};
use std::path::Path;
use std::sync::Arc;

use image::codecs::png::PngEncoder;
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

/// Up to `limit` bytes; `None` if there are more. Counting them is the only safe way: a file can
/// grow, and an archive can lie about its sizes.
fn read_limited(source: impl Read, limit: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    source.take(limit + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

/// The start of a text for a small card: no blank lines, and single spaces between words.
fn snippet(text: &str) -> Option<String> {
    const LONGEST: usize = 400;
    let words = text.lines().flat_map(|line| {
        let gaps = std::iter::once('\n').chain(std::iter::repeat(' '));
        gaps.zip(line.split_whitespace())
    });
    let short: String = words
        .flat_map(|(gap, word)| std::iter::once(gap).chain(word.chars()))
        // The gap before the first word.
        .skip(1)
        .take(LONGEST)
        .collect();
    (!short.is_empty()).then_some(short)
}

fn text_file(path: &Path) -> Option<String> {
    const ENOUGH: usize = 4096;
    let mut file = BufReader::with_capacity(ENOUGH, File::open(path).ok()?);
    let start = file.fill_buf().ok()?;
    let is_binary = start.contains(&0);
    let text = start.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(start);
    (!is_binary).then(|| snippet(&String::from_utf8_lossy(text)))?
}

/// Decodes a picture of any known format, unless it would take too much memory.
fn decode(encoded: &[u8]) -> Option<image::DynamicImage> {
    const LONGEST_SIDE: u32 = 8192;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 << 20);
    limits.max_image_width = Some(LONGEST_SIDE);
    limits.max_image_height = Some(LONGEST_SIDE);
    let mut reader = image::ImageReader::new(Cursor::new(encoded));
    reader.limits(limits);
    reader.with_guessed_format().ok()?.decode().ok()
}

/// A picture that fits the preview, as PNG.
fn shrink(encoded: &[u8]) -> Option<Png> {
    let picture = decode(encoded)?;
    let fits = picture.width() <= SIDE && picture.height() <= SIDE;
    let small = if fits {
        picture
    } else {
        picture.thumbnail(SIDE, SIDE)
    };
    let mut png = Vec::new();
    // PNG can't hold every kind of pixel, such as the ones with decimals.
    small
        .into_rgba8()
        .write_with_encoder(PngEncoder::new(&mut png))
        .ok()?;
    Some(png.into())
}

fn image_file(path: &Path) -> Option<Png> {
    const LIMIT: u64 = 32 << 20;
    if !path.is_file() {
        return None;
    }
    shrink(&read_limited(File::open(path).ok()?, LIMIT)?)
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
    use std::path::PathBuf;

    /// A file that is deleted at the end of the test.
    struct Dropped(PathBuf);

    impl Dropped {
        fn new(name: &str, content: impl AsRef<[u8]>) -> Self {
            let name = format!("kiri-shelf-{}-{name}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, content).unwrap();
            Self(path)
        }

        fn path(&self) -> &str {
            self.0.to_str().unwrap()
        }
    }

    impl Drop for Dropped {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn picture(width: u32, height: u32) -> Vec<u8> {
        let mut png = Vec::new();
        image::GrayImage::new(width, height)
            .write_with_encoder(PngEncoder::new(&mut png))
            .unwrap();
        png
    }

    #[test]
    fn a_snippet_has_no_empty_space() {
        for (text, expected) in [
            (
                "fn main() {\r\n\t\r\n\tgo( 1,\t 2 );\r\n}",
                Some("fn main() {\ngo( 1, 2 );\n}"),
            ),
            ("\n \n   last", Some("last")),
            ("\t\n \r\n", None),
            ("", None),
        ] {
            assert_eq!(snippet(text).as_deref(), expected);
        }
    }

    #[test]
    fn a_snippet_is_cut_by_letters_and_not_by_bytes() {
        for word in ["é", "🦊", "ab "] {
            let cut = snippet(&word.repeat(700)).unwrap();
            assert_eq!(cut.chars().count(), 400, "{word}");
        }
        assert_eq!(snippet(&"o".repeat(400)), Some("o".repeat(400)));
    }

    #[test]
    fn only_the_start_of_a_text_file_is_read() {
        let read = |content: &[u8]| text_file(&Dropped::new("notes.md", content).0);
        assert_eq!(read(b"\xEF\xBB\xBF# To do").as_deref(), Some("# To do"));
        assert_eq!(read(b"caf\xE9").as_deref(), Some("caf\u{FFFD}"));
        assert_eq!(read(b"PK\x03\x04\0\0"), None);
        assert_eq!(read(b""), None);
        // The zero is too far to be seen.
        let long = [&[b'-'; 5000][..], &[0]].concat();
        assert_eq!(read(&long), Some("-".repeat(400)));
        assert_eq!(text_file(Path::new("Q:\\gone.md")), None);
    }

    #[test]
    fn a_limit_includes_its_last_byte() {
        assert_eq!(
            read_limited(&b"12345"[..], 5).as_deref(),
            Some(&b"12345"[..])
        );
        assert_eq!(read_limited(&b"123456"[..], 5), None);
    }

    #[test]
    fn pictures_keep_their_shape_and_never_grow() {
        // The content tells the format, not the name.
        for ((width, height), expected) in [
            ((300, 900), (85, 256)),
            ((512, 128), (256, 64)),
            ((256, 256), (256, 256)),
            ((40, 7), (40, 7)),
        ] {
            let file = Dropped::new("scan.bmp", picture(width, height));
            let small = image::load_from_memory(&image_file(&file.0).unwrap()).unwrap();
            assert_eq!((small.width(), small.height()), expected);
        }
    }

    #[test]
    fn pictures_that_are_huge_or_broken_are_left_out() {
        assert!(shrink(&picture(1, 8192)).is_some());
        assert!(shrink(&picture(1, 8193)).is_none());
        let whole = picture(64, 64);
        assert!(shrink(&whole[..whole.len() / 2]).is_none());
        assert!(shrink(b"GIF, or so it says").is_none());
        assert!(image_file(&std::env::temp_dir()).is_none());
    }

    #[test]
    fn the_last_extension_in_any_case_decides() {
        for (name, expected) in [
            ("Budget.XLSX", Sort::Office),
            ("slides.v2.Odp", Sort::Office),
            ("photo.txt.WebP", Sort::Image),
            ("invoice.PDF", Sort::Pdf),
            ("Cargo.toml", Sort::Text),
            ("setup.msi", Sort::Other),
            ("Makefile", Sort::Other),
            // It is all name.
            (".conf", Sort::Other),
        ] {
            assert_eq!(sort(&extension(Path::new(name))), expected, "{name}");
        }
    }

    #[test]
    fn files_that_are_gone_leave_the_shelf() {
        let kept = Dropped::new("kept.dat", [7]);
        let deleted = Dropped::new("deleted.dat", [7]).path().to_owned();
        assert!(preview(&deleted).found().is_none());
        let shelf = vec![kept.path().to_owned(), deleted];
        assert_eq!(prune(shelf), [kept.path()]);
    }
}
