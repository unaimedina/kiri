//! Previews of Office and OpenDocument files, which are ZIP archives.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::Path;

use zip::read::ZipReadOptions;
use zip::ZipArchive;

use super::{shrink, snippet, ShelfPreview};

const THUMBNAILS: [&str; 4] = [
    "docProps/thumbnail.jpeg",
    "docProps/thumbnail.jpg",
    "docProps/thumbnail.png",
    "Thumbnails/thumbnail.png",
];

/// Where each type keeps its opening text. Spreadsheets have none worth showing.
fn text_entry(extension: &str) -> Option<&'static str> {
    match extension {
        "docx" | "docm" | "dotx" => Some("word/document.xml"),
        "pptx" | "pptm" => Some("ppt/slides/slide1.xml"),
        "odt" | "odp" => Some("content.xml"),
        _ => None,
    }
}

/// The content of an entry, if it is small and its two headers agree: an archive that disagrees
/// with itself is made to deceive.
fn entry<R: Read + Seek>(archive: &mut ZipArchive<R>, name: &str) -> Option<Vec<u8>> {
    const LIMIT: u64 = 8 << 20;
    let options = ZipReadOptions::new().enforce_header_consistency(true);
    let entry = archive.by_name_with_options(name, options).ok()?;
    if entry.size() > LIMIT {
        return None;
    }
    let mut content = Vec::new();
    entry.take(LIMIT + 1).read_to_end(&mut content).ok()?;
    (content.len() as u64 <= LIMIT).then_some(content)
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
    let text = text_entry(extension)
        .and_then(|name| entry(&mut archive, name))
        .and_then(|xml| snippet(&xml_text(&String::from_utf8_lossy(&xml))));
    ShelfPreview::text(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;

    const DOCUMENT: &str = "word/document.xml";

    fn archive(content: &[u8]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options =
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        writer.start_file(DOCUMENT, options).unwrap();
        writer.write_all(content).unwrap();
        writer.finish().unwrap().into_inner()
    }

    fn read(archive: Vec<u8>, name: &str) -> Option<Vec<u8>> {
        entry(&mut ZipArchive::new(Cursor::new(archive)).ok()?, name)
    }

    #[test]
    fn entries_are_read_by_name() {
        let bytes = archive(b"<document>Hello</document>");
        assert_eq!(
            read(bytes.clone(), DOCUMENT).as_deref(),
            Some(&b"<document>Hello</document>"[..])
        );
        assert_eq!(read(bytes, "missing.xml"), None);
    }

    #[test]
    fn an_archive_that_contradicts_itself_is_refused() {
        let mut bytes = archive(b"x");
        // The first letter of the name in the local header.
        bytes[30] = b'W';
        assert_eq!(read(bytes, DOCUMENT), None);
    }

    #[test]
    fn entries_that_expand_too_much_are_refused() {
        assert_eq!(read(archive(&vec![b' '; (8 << 20) + 1]), DOCUMENT), None);
        assert!(read(archive(&vec![b' '; 8 << 20]), DOCUMENT).is_some());
    }

    #[test]
    fn paragraphs_become_lines() {
        let xml = "<?xml version=\"1.0\"?><w:p><w:t>Hello &amp; welcome</w:t></w:p>\
                   <w:p><w:t>Second  </w:t><w:t>line</w:t></w:p>";
        assert_eq!(
            snippet(&xml_text(xml)).as_deref(),
            Some("Hello & welcome\nSecond line")
        );
    }

    #[test]
    fn entities_are_decoded_once_and_broken_xml_is_tolerated() {
        assert_eq!(
            xml_text("<t>&amp;lt; &#65; & &quot;</t>"),
            "&lt; &#65; & \""
        );
        assert_eq!(xml_text("<t>start</t><unclosed"), "start");
        assert_eq!(xml_text(""), "");
    }
}
