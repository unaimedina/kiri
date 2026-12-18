//! File side of an update: hashing the download, extracting `kiri.exe` from
//! the release zip and swapping it with the running executable.
//!
//! Windows lets a running executable be renamed (its image is mapped with
//! delete sharing) but not overwritten, so the swap is: `kiri.exe` →
//! `kiri.exe.old`, then the new file → `kiri.exe`. The old file is deleted on
//! the next start, once the previous process has exited.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use super::github;

/// Upper bound for a release zip; anything larger is not a Kiri release.
pub const MAX_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;
/// Upper bound for the extracted executable.
const MAX_EXE_BYTES: u64 = 256 * 1024 * 1024;

/// `<exe>.old`, next to the executable.
pub fn old_path(exe: &Path) -> PathBuf {
    sibling(exe, ".old")
}

/// `<exe>.new`, where the extracted update waits before the swap. Same folder
/// as the executable so the swap is a rename on one volume.
pub fn new_path(exe: &Path) -> PathBuf {
    sibling(exe, ".new")
}

fn sibling(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    exe.with_file_name(name)
}

/// Copies `reader` into `out` (at most `limit` bytes), calling `progress`
/// with the bytes written so far. Returns the lowercase SHA-256 of the data.
pub fn copy_hashed(
    reader: &mut impl Read,
    out: &mut impl Write,
    limit: u64,
    mut progress: impl FnMut(u64),
) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut written = 0u64;
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        written += n as u64;
        if written > limit {
            return Err(io::Error::other("download is larger than expected"));
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        progress(written);
    }
    out.flush()?;
    Ok(github::hex(&hasher.finalize()))
}

/// Percent for the progress bar, `None` when the size is unknown.
pub fn percent(done: u64, total: u64) -> Option<u8> {
    (total > 0).then(|| (done.saturating_mul(100) / total).min(100) as u8)
}

/// Writes the zip's `kiri.exe` entry to `dest` and checks it is a PE image.
pub fn extract_exe(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(File::open(zip_path).map_err(|e| e.to_string())?)
        .map_err(|e| format!("invalid update archive: {e}"))?;
    let index = (0..archive.len())
        .find(|&i| {
            archive.by_index(i).is_ok_and(|entry| {
                entry.is_file() && entry.name().is_ok_and(|n| github::is_exe_entry(&n))
            })
        })
        .ok_or("the update archive has no kiri.exe")?;
    let entry = archive.by_index(index).map_err(|e| e.to_string())?;
    if entry.size() > MAX_EXE_BYTES {
        return Err("kiri.exe in the update archive is too large".into());
    }
    let result = (|| {
        let mut out = File::create(dest).map_err(|e| e.to_string())?;
        let copied =
            io::copy(&mut entry.take(MAX_EXE_BYTES), &mut out).map_err(|e| e.to_string())?;
        out.sync_all().map_err(|e| e.to_string())?;
        if copied < 2 {
            return Err("kiri.exe in the update archive is empty".to_string());
        }
        let mut magic = [0u8; 2];
        File::open(dest)
            .and_then(|mut f| f.read_exact(&mut magic))
            .map_err(|e| e.to_string())?;
        if &magic != b"MZ" {
            return Err("kiri.exe in the update archive is not an executable".into());
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(dest);
    }
    result
}

/// Moves `new` into `exe`'s place, keeping the current file as
/// [`old_path`]. On failure everything is put back as it was.
pub fn swap_exe(exe: &Path, new: &Path) -> Result<(), String> {
    let old = old_path(exe);
    if old.exists() {
        std::fs::remove_file(&old).map_err(|e| format!("cannot remove {}: {e}", old.display()))?;
    }
    std::fs::rename(exe, &old).map_err(|e| format!("cannot move the running Kiri aside: {e}"))?;
    if let Err(e) = std::fs::rename(new, exe) {
        if let Err(back) = std::fs::rename(&old, exe) {
            return Err(format!(
                "cannot install the update ({e}) nor restore the previous version ({back})"
            ));
        }
        return Err(format!("cannot install the update: {e}"));
    }
    Ok(())
}

/// Undoes [`swap_exe`]: puts `<exe>.old` back as `exe`.
pub fn restore_exe(exe: &Path) -> Result<(), String> {
    let old = old_path(exe);
    if !old.exists() {
        return Err("no previous version to restore".into());
    }
    let _ = std::fs::remove_file(exe);
    std::fs::rename(&old, exe).map_err(|e| e.to_string())
}

/// Deletes a leftover `<exe>.old` / `<exe>.new`. Returns true when none remains.
pub fn remove_leftovers(exe: &Path) -> bool {
    [old_path(exe), new_path(exe)]
        .iter()
        .all(|p| !p.exists() || std::fs::remove_file(p).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "kiri-updater-test-{tag}-{}-{:?}",
                std::process::id(),
                std::thread::current().id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn names_siblings() {
        let exe = Path::new(r"C:\Apps\Kiri\kiri.exe");
        assert_eq!(old_path(exe), Path::new(r"C:\Apps\Kiri\kiri.exe.old"));
        assert_eq!(new_path(exe), Path::new(r"C:\Apps\Kiri\kiri.exe.new"));
    }

    #[test]
    fn hashes_while_copying() {
        let mut out = Vec::new();
        let mut seen = Vec::new();
        let digest =
            copy_hashed(&mut Cursor::new(b"test"), &mut out, 10, |n| seen.push(n)).expect("copies");
        assert_eq!(
            digest,
            "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
        );
        assert_eq!(out, b"test");
        assert_eq!(seen.last(), Some(&4));
        assert!(copy_hashed(&mut Cursor::new(b"test"), &mut Vec::new(), 3, |_| {}).is_err());
    }

    #[test]
    fn computes_percent() {
        assert_eq!(percent(0, 0), None);
        assert_eq!(percent(50, 200), Some(25));
        assert_eq!(percent(300, 200), Some(100));
    }

    #[test]
    fn extracts_kiri_exe() {
        let dir = TempDir::new("extract");
        let zip = dir.0.join("update.zip");
        std::fs::write(
            &zip,
            zip_with(&[("LICENSE", b"MIT"), ("kiri.exe", b"MZ\x90\0new")]),
        )
        .unwrap();
        let dest = dir.0.join("kiri.exe.new");
        extract_exe(&zip, &dest).expect("extracts");
        assert_eq!(std::fs::read(&dest).unwrap(), b"MZ\x90\0new");
    }

    #[test]
    fn rejects_archives_without_a_valid_exe() {
        let dir = TempDir::new("extract-bad");
        let dest = dir.0.join("kiri.exe.new");

        let zip = dir.0.join("no-exe.zip");
        std::fs::write(&zip, zip_with(&[("LICENSE", b"MIT")])).unwrap();
        assert!(extract_exe(&zip, &dest).is_err());

        let zip = dir.0.join("not-pe.zip");
        std::fs::write(&zip, zip_with(&[("kiri.exe", b"<html>")])).unwrap();
        assert!(extract_exe(&zip, &dest).is_err());
        assert!(!dest.exists(), "a rejected exe is removed");

        let zip = dir.0.join("garbage.zip");
        std::fs::write(&zip, b"not a zip").unwrap();
        assert!(extract_exe(&zip, &dest).is_err());
    }

    #[test]
    fn swaps_and_restores() {
        let dir = TempDir::new("swap");
        let exe = dir.0.join("kiri.exe");
        let new = new_path(&exe);
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(old_path(&exe), b"stale").unwrap();
        std::fs::write(&new, b"new").unwrap();

        swap_exe(&exe, &new).expect("swaps");
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(old_path(&exe)).unwrap(), b"old");
        assert!(!new.exists());

        restore_exe(&exe).expect("restores");
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert!(!old_path(&exe).exists());
        assert!(restore_exe(&exe).is_err());
    }

    #[test]
    fn failed_swap_keeps_the_current_exe() {
        let dir = TempDir::new("swap-fail");
        let exe = dir.0.join("kiri.exe");
        std::fs::write(&exe, b"old").unwrap();
        // The new file is missing, so the second rename fails.
        assert!(swap_exe(&exe, &new_path(&exe)).is_err());
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert!(!old_path(&exe).exists());
    }

    #[test]
    fn removes_leftovers() {
        let dir = TempDir::new("leftovers");
        let exe = dir.0.join("kiri.exe");
        std::fs::write(&exe, b"current").unwrap();
        std::fs::write(old_path(&exe), b"old").unwrap();
        std::fs::write(new_path(&exe), b"new").unwrap();
        assert!(remove_leftovers(&exe));
        assert!(!old_path(&exe).exists());
        assert!(!new_path(&exe).exists());
        assert!(exe.exists());
        assert!(remove_leftovers(&exe));
    }
}
