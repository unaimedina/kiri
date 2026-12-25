//! Previews of Office and OpenDocument files, which are ZIP archives.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

use zip::read::ZipReadOptions;
use zip::ZipArchive;

use super::{read_limited, shrink, snippet, ShelfPreview};

const THUMBNAILS: [&str; 4] = [
    "docProps/thumbnail.jpeg",
    "docProps/thumbnail.jpg",
    "docProps/thumbnail.png",
    "Thumbnails/thumbnail.png",
];

/// The entry with the opening text, and the types that have it. The cells of a spreadsheet make no
/// readable text.
const TEXTS: [(&str, &[&str]); 3] = [
    ("content.xml", &["odt", "odp"]),
    ("ppt/slides/slide1.xml", &["pptx", "pptm"]),
    ("word/document.xml", &["docx", "docm", "dotx"]),
];

/// The content of an entry of a reasonable size. ZIP describes each one twice; when the
/// descriptions differ, someone has tampered with the file.
fn entry<R: Read + Seek>(archive: &mut ZipArchive<R>, name: &str) -> Option<Vec<u8>> {
    const LIMIT: u64 = 8 << 20;
    let strict = ZipReadOptions::new().enforce_header_consistency(true);
    let file = archive.by_name_with_options(name, strict).ok()?;
    let is_small = file.size() <= LIMIT;
    is_small.then(|| read_limited(file, LIMIT))?
}

fn unescape(text: &str) -> String {
    const ENTITIES: [(&str, char); 5] = [
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&quot;", '"'),
        ("&apos;", '\''),
        ("&amp;", '&'),
    ];
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        plain.push_str(&rest[..at]);
        rest = &rest[at..];
        let (raw, character) = ENTITIES
            .into_iter()
            .find(|(raw, _)| rest.starts_with(raw))
            .unwrap_or(("&", '&'));
        plain.push(character);
        rest = &rest[raw.len()..];
    }
    plain + rest
}

/// The text between the tags, with a line break after each paragraph. Stops after a while: only
/// the start is shown.
fn xml_text(xml: &str) -> String {
    let mut text = String::new();
    for piece in xml.split('<') {
        // Before the first tag there is no '>', and a tag cut in half has none either.
        let Some((tag, content)) = piece.split_once('>') else {
            continue;
        };
        if matches!(tag.trim_end(), "/w:p" | "/a:p" | "/text:p" | "/text:h") {
            text.push('\n');
        }
        text.push_str(&unescape(content));
        if text.len() > 8000 {
            break;
        }
    }
    text
}

pub(super) fn preview(path: &Path, extension: &str) -> ShelfPreview {
    let Some(mut archive) = File::open(path)
        .ok()
        .and_then(|file| ZipArchive::new(file).ok())
    else {
        return ShelfPreview::default();
    };
    let thumbnail = THUMBNAILS
        .iter()
        .find_map(|name| shrink(&entry(&mut archive, name)?));
    if thumbnail.is_some() {
        return ShelfPreview::picture(thumbnail);
    }
    let text = TEXTS
        .iter()
        .find(|(_, types)| types.contains(&extension))
        .and_then(|(name, _)| entry(&mut archive, name))
        .and_then(|xml| snippet(&xml_text(&String::from_utf8_lossy(&xml))));
    ShelfPreview::text(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;

    const SLIDE: &str = "ppt/slides/slide1.xml";

    /// A presentation with one slide, compressed.
    fn presentation(slide: &[u8]) -> Vec<u8> {
        let mut bytes = Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut bytes);
        zip.start_file(SLIDE, SimpleFileOptions::default()).unwrap();
        zip.write_all(slide).unwrap();
        zip.finish().unwrap();
        bytes.into_inner()
    }

    fn slide_of(presentation: &[u8]) -> Option<Vec<u8>> {
        let mut archive = ZipArchive::new(Cursor::new(presentation)).unwrap();
        assert_eq!(entry(&mut archive, "ppt/slides/slide2.xml"), None);
        entry(&mut archive, SLIDE)
    }

    #[test]
    fn a_slide_can_be_read_unless_it_was_tampered_with() {
        let mut file = presentation(b"<p:sld/>");
        assert_eq!(slide_of(&file).as_deref(), Some(&b"<p:sld/>"[..]));
        // A ZIP starts with the name of the first entry, after 30 bytes; the list at the end has
        // it too.
        assert_eq!(&file[30..33], b"ppt");
        file[32] = b'x';
        assert_eq!(slide_of(&file), None);
    }

    #[test]
    fn a_small_file_can_hold_too_much() {
        const MOST: usize = 8 * 1024 * 1024;
        let mut slide = vec![b'\n'; MOST];
        let file = presentation(&slide);
        assert!(file.len() < MOST / 100);
        assert_eq!(slide_of(&file).map(|slide| slide.len()), Some(MOST));
        slide.push(b'\n');
        assert_eq!(slide_of(&presentation(&slide)), None);
    }

    #[test]
    fn each_type_has_its_text_somewhere() {
        for (extension, expected) in [
            ("pptm", "Q3 results\nUp 4 %"),
            // It would be in another entry, or nowhere.
            ("docx", ""),
            ("xlsx", ""),
        ] {
            let slide = "<a:p><a:t>Q3 results</a:t></a:p><a:p><a:t>Up 4 %</a:t></a:p>";
            let name = format!("kiri-office-{}.{extension}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, presentation(slide.as_bytes())).unwrap();
            let text = preview(&path, extension).text.unwrap_or_default();
            std::fs::remove_file(&path).unwrap();
            assert_eq!(text, expected, "{extension}");
        }
    }

    #[test]
    fn only_paragraphs_break_the_line() {
        let xml = "<?xml version='1.0' encoding='UTF-8'?>\n<office:body>\
                   <text:h text:level='1'>Salt &lt; Sugar</text:h >\
                   <text:p>One <text:span>and</text:span> the same</text:p></office:body>";
        assert_eq!(
            snippet(&xml_text(xml)).as_deref(),
            Some("Salt < Sugar\nOne and the same")
        );
    }

    #[test]
    fn strange_xml_gives_what_it_can() {
        for (xml, expected) in [
            // Decoding twice would give a quote.
            ("<t>&amp;quot;</t>", "&quot;"),
            ("<t>R&D &apos;25&apos; &#8364; &</t>", "R&D '25' &#8364; &"),
            ("<t>cut</t><w:t xml:spa", "cut"),
            ("no tags", ""),
            ("", ""),
        ] {
            assert_eq!(xml_text(xml), expected);
        }
    }
}
