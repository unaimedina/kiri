//! The icon that stands for a file with no picture of its own.

use crate::ui::IconName;

/// Extensions (lower case) by what people know the files as.
const GROUPS: &[(IconName, &[&str])] = &[
    (
        IconName::FileImage,
        &[
            "ai", "apng", "arw", "avif", "bmp", "cr2", "cr3", "dng", "eps", "gif", "heic", "heif",
            "ico", "jfif", "jpeg", "jpg", "jxl", "kra", "nef", "orf", "png", "psb", "psd", "raf",
            "rw2", "svg", "tga", "tif", "tiff", "webp", "xcf",
        ],
    ),
    (
        IconName::FileVideoCamera,
        &[
            "3gp", "avi", "flv", "m2ts", "m4v", "mkv", "mov", "mp4", "mpeg", "mpg", "ogv", "webm",
            "wmv",
        ],
    ),
    (
        IconName::FileMusic,
        &[
            "aac", "aif", "aiff", "ape", "flac", "m4a", "m4b", "mid", "midi", "mka", "mp3", "oga",
            "ogg", "opus", "wav", "wma",
        ],
    ),
    (
        IconName::FileSpreadsheet,
        &[
            "csv", "ods", "ots", "tsv", "xls", "xlsb", "xlsm", "xlsx", "xlt", "xltx",
        ],
    ),
    (
        IconName::Presentation,
        &[
            "odp", "otp", "pot", "potx", "pps", "ppsx", "ppt", "pptm", "pptx",
        ],
    ),
    (
        IconName::FileText,
        &[
            "azw3", "doc", "docm", "docx", "dot", "dotx", "epub", "log", "markdown", "md", "mobi",
            "odt", "ott", "pdf", "rtf", "txt", "xps",
        ],
    ),
    (
        IconName::FileArchive,
        &[
            "7z", "bz2", "cab", "gz", "lz", "lzma", "rar", "tar", "tgz", "txz", "xz", "zip", "zst",
        ],
    ),
    (
        IconName::FileCode,
        &[
            "bat", "c", "cc", "cfg", "cjs", "cmd", "conf", "cpp", "cs", "css", "dart", "env", "go",
            "h", "hpp", "htm", "html", "ini", "ipynb", "java", "js", "json", "jsonc", "jsx", "kt",
            "less", "lua", "mjs", "php", "ps1", "psm1", "py", "r", "rb", "reg", "rs", "scss", "sh",
            "sql", "svelte", "swift", "toml", "ts", "tsx", "vue", "xml", "yaml", "yml", "zig",
        ],
    ),
    (
        IconName::AppWindow,
        &[
            "apk",
            "appinstaller",
            "appx",
            "appxbundle",
            "com",
            "exe",
            "jar",
            "lnk",
            "msi",
            "msix",
            "msixbundle",
            "scr",
            "url",
            "website",
        ],
    ),
    (
        IconName::Disc,
        &[
            "bin", "cue", "dmg", "img", "iso", "mdf", "nrg", "vhd", "vhdx", "vmdk",
        ],
    ),
    (
        IconName::FileType,
        &["eot", "fon", "otf", "ttc", "ttf", "woff", "woff2"],
    ),
];

pub fn type_icon(name: &str, folder: bool) -> IconName {
    if folder {
        return IconName::Folder;
    }
    let Some((_, extension)) = name.rsplit_once('.') else {
        return IconName::File;
    };
    let extension = extension.to_lowercase();
    GROUPS
        .iter()
        .find(|(_, extensions)| extensions.contains(&extension.as_str()))
        .map_or(IconName::File, |(icon, _)| *icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_picks_the_icon() {
        for (name, icon) in [
            ("Sunset.JPG", IconName::FileImage),
            ("main.ts", IconName::FileCode),
            ("backup.tar.gz", IconName::FileArchive),
            ("Setup.msi", IconName::AppWindow),
            ("budget.csv", IconName::FileSpreadsheet),
            ("README", IconName::File),
            ("data.qqq", IconName::File),
        ] {
            assert!(type_icon(name, false) == icon, "{name}");
        }
        assert!(type_icon("holiday.png", true) == IconName::Folder);
    }

    #[test]
    fn no_extension_is_in_two_groups() {
        let mut all: Vec<&str> = GROUPS.iter().flat_map(|(_, e)| e.iter().copied()).collect();
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
    }
}
