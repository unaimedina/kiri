//! A small local log of starts, failures and panics that users can attach to a bug report.
//!
//! It stays off until [`initialize`] runs, so helper processes can call code that logs.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock, TryLockError};
use std::time::Duration;

const FOLDER: &str = "com.unaimedina.kiri";
const FILE: &str = "diagnostics.log";
const MAX_FILE_BYTES: u64 = 1024 * 1024;
const MAX_DETAIL_CHARS: usize = 500;
const LOCK_TRIES: u32 = 50;
const LOCK_PAUSE: Duration = Duration::from_millis(2);

static LOG: OnceLock<PathBuf> = OnceLock::new();
static WRITING: Mutex<()> = Mutex::new(());

/// Opens the log under `%LOCALAPPDATA%`, records panics from now on and logs the start.
/// Without a usable folder, logging stays off.
pub fn initialize() {
    let Some(folder) = std::env::var_os("LOCALAPPDATA").map(|root| Path::new(&root).join(FOLDER))
    else {
        return;
    };
    if fs::create_dir_all(&folder).is_err() || LOG.set(folder.join(FILE)).is_err() {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        record("panic", &describe_panic(info));
        previous(info);
    }));
    record("startup", concat!("version=", env!("CARGO_PKG_VERSION")));
}

/// The log's folder, once it is open.
pub fn directory() -> Option<PathBuf> {
    LOG.get()?.parent().map(Path::to_path_buf)
}

/// Adds one line. Never fails or panics: a line that can't be written is lost.
pub fn record(event: &str, detail: &str) {
    let Some(path) = LOG.get() else {
        return;
    };
    let line = format_line(crate::util::now_ms(), std::process::id(), event, detail);
    if let Some(_writing) = lock_briefly(&WRITING) {
        let _ = append(path, &line);
    }
}

fn describe_panic(info: &PanicHookInfo) -> String {
    let payload = info.payload();
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown panic");
    let place = info.location().map_or_else(
        || "unknown".to_owned(),
        |at| format!("{}:{}", at.file(), at.line()),
    );
    format!("at={place} message={message}")
}

fn format_line(now_ms: i64, pid: u32, event: &str, detail: &str) -> String {
    let detail: String = detail
        .chars()
        .take(MAX_DETAIL_CHARS)
        .map(|c| if matches!(c, '\r' | '\n') { ' ' } else { c })
        .collect();
    let (seconds, millis) = (now_ms.div_euclid(1000), now_ms.rem_euclid(1000));
    format!("{seconds}.{millis:03} pid={pid} {event} {detail}\n")
}

/// Threads often log at the same moment, so wait for the lock; but not for ever, because the
/// panic hook may run on the very thread that holds it.
fn lock_briefly(lock: &Mutex<()>) -> Option<MutexGuard<'_, ()>> {
    for _ in 0..LOCK_TRIES {
        match lock.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => std::thread::sleep(LOCK_PAUSE),
        }
    }
    None
}

/// Appends `line`, first setting a file it would overfill aside as `diagnostics.log.old`.
fn append(path: &Path, line: &str) -> io::Result<()> {
    let size = fs::metadata(path).map_or(0, |file| file.len());
    if size > 0 && size + line.len() as u64 > MAX_FILE_BYTES {
        fs::rename(path, path.with_extension("log.old"))?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A log path in a folder of its own, deleted at the end of the test.
    struct TempLog(PathBuf);

    impl TempLog {
        fn new(test: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("kiri-log-{test}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            Self(folder.join(FILE))
        }

        fn old(&self) -> PathBuf {
            self.0.with_file_name("diagnostics.log.old")
        }
    }

    impl Drop for TempLog {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(self.0.parent().unwrap());
        }
    }

    #[test]
    fn a_full_log_is_set_aside() {
        let log = TempLog::new("full");
        fs::write(log.old(), "older").unwrap();
        fs::write(&log.0, vec![b'x'; MAX_FILE_BYTES as usize]).unwrap();
        append(&log.0, "new event\n").unwrap();
        assert_eq!(fs::read_to_string(&log.0).unwrap(), "new event\n");
        assert_eq!(fs::metadata(log.old()).unwrap().len(), MAX_FILE_BYTES);
    }

    #[test]
    fn reaching_the_limit_exactly_keeps_the_file() {
        let log = TempLog::new("exact");
        append(&log.0, "a\n").unwrap();
        fs::write(&log.0, vec![b'x'; MAX_FILE_BYTES as usize - 2]).unwrap();
        append(&log.0, "b\n").unwrap();
        assert_eq!(fs::metadata(&log.0).unwrap().len(), MAX_FILE_BYTES);
        assert!(!log.old().exists());
    }

    #[test]
    fn lines_have_a_fixed_shape() {
        assert_eq!(
            format_line(1_766_534_400_007, 4312, "startup", "version=1.1.1"),
            "1766534400.007 pid=4312 startup version=1.1.1\n"
        );
        assert_eq!(format_line(0, 1, "e", "a\r\nb"), "0.000 pid=1 e a  b\n");
        let long = format_line(0, 1, "e", &"霧".repeat(600));
        assert_eq!(long.matches('霧').count(), MAX_DETAIL_CHARS);
    }

    #[test]
    fn a_held_lock_drops_the_line_and_a_poisoned_one_does_not() {
        let lock = Mutex::new(());
        let held = lock.lock().unwrap();
        assert!(lock_briefly(&lock).is_none());
        drop(held);
        std::thread::scope(|scope| {
            let poison = scope.spawn(|| {
                let _held = lock.lock().unwrap();
                std::panic::resume_unwind(Box::new(()));
            });
            assert!(poison.join().is_err());
        });
        assert!(lock.is_poisoned());
        assert!(lock_briefly(&lock).is_some());
    }
}
