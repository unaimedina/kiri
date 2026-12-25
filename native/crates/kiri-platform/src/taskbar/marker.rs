//! The crash marker: a small file that says that the taskbar is hidden, by whom, and how it was.
//!
//! It is on disk before the first change and stays until a restore was checked, so whoever finds
//! it (the watchdog, the next Kiri, the installer) can put everything back. Other Kiri versions
//! read it too, so the format can't change.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::io;
use std::path::Path;

use windows::Win32::Foundation::RECT;

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Marker {
    /// The user's own `ABM_GETSTATE`.
    pub state: Option<i32>,
    /// The Kiri that hid the taskbar.
    pub pid: Option<u32>,
    pub primary: Option<RECT>,
    /// By window handle.
    pub secondaries: BTreeMap<isize, RECT>,
}

fn rect_text(rect: &RECT) -> String {
    format!("{},{},{},{}", rect.left, rect.top, rect.right, rect.bottom)
}

fn parse_rect(text: &str) -> Option<RECT> {
    let mut numbers = text.split(',').map(|number| number.trim().parse());
    let mut next = || numbers.next()?.ok();
    let rect = RECT {
        left: next()?,
        top: next()?,
        right: next()?,
        bottom: next()?,
    };
    numbers.next().is_none().then_some(rect)
}

impl Marker {
    /// Damaged and unknown lines are skipped: what is left is still worth restoring.
    pub fn parse(text: &str) -> Self {
        let mut marker = Self {
            state: text
                .lines()
                .next()
                .and_then(|line| line.strip_prefix("abstate="))
                .and_then(|state| state.trim().parse().ok()),
            ..Self::default()
        };
        for (name, value) in text.lines().filter_map(|line| line.split_once('=')) {
            match name {
                "pid" => marker.pid = value.trim().parse().ok(),
                "primary" => marker.primary = parse_rect(value),
                "secondary" => {
                    if let Some((window, rect)) = value.split_once(',') {
                        if let (Ok(window), Some(rect)) = (window.trim().parse(), parse_rect(rect))
                        {
                            marker.secondaries.insert(window, rect);
                        }
                    }
                }
                _ => {}
            }
        }
        marker
    }

    pub fn to_text(&self) -> String {
        let mut text = String::new();
        // Writing to a string can't fail.
        if let Some(state) = self.state {
            let _ = writeln!(text, "abstate={state}");
        }
        if let Some(pid) = self.pid {
            let _ = writeln!(text, "pid={pid}");
        }
        if let Some(rect) = &self.primary {
            let _ = writeln!(text, "primary={}", rect_text(rect));
        }
        for (window, rect) in &self.secondaries {
            let _ = writeln!(text, "secondary={window},{}", rect_text(rect));
        }
        text
    }
}

/// What is at the marker's path.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Found {
    Nothing,
    Marker(Marker),
    /// Something is there, but it can't be read now.
    Unreadable,
}

impl Found {
    pub fn read(path: &Path) -> Self {
        match std::fs::read(path) {
            Ok(bytes) => Self::Marker(Marker::parse(&String::from_utf8_lossy(&bytes))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::Nothing,
            Err(_) => Self::Unreadable,
        }
    }

    pub fn pid(&self) -> Option<u32> {
        match self {
            Self::Marker(marker) => marker.pid,
            _ => None,
        }
    }

    /// Whether process `me` may write its own marker here. One of a dead Kiri is inherited, or
    /// nobody could hide again after a restore that didn't finish. One without an owner says
    /// that something is hidden and not how it was, so it has to be restored first.
    pub fn may_be_replaced_by(&self, me: u32, is_running: impl Fn(u32) -> bool) -> bool {
        match self {
            Self::Nothing => true,
            Self::Unreadable => false,
            Self::Marker(marker) => marker.pid.is_some_and(|pid| pid == me || !is_running(pid)),
        }
    }

    /// Whether process `me` has to see to the restore: nobody else that is alive would.
    pub fn is_left_to(&self, me: u32, is_running: impl Fn(u32) -> bool) -> bool {
        match self {
            Self::Nothing | Self::Unreadable => false,
            Self::Marker(marker) => marker.pid.is_none_or(|pid| pid == me || !is_running(pid)),
        }
    }
}

/// Doubts count as "there is one": the marker is what keeps the watchdog on duty.
pub(super) fn exists(path: &Path) -> bool {
    !matches!(std::fs::metadata(path), Err(error) if error.kind() == io::ErrorKind::NotFound)
}

/// Returns once the marker is safely on disk. Hiding repeats all the time, so an equal file is
/// left alone.
pub(super) fn save(path: &Path, marker: &Marker) -> Result<(), String> {
    let text = marker.to_text();
    if std::fs::read(path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(());
    }
    crate::util::durable_write_file(path, text.as_bytes())
}

/// Whether there is no marker any more.
pub(super) fn remove(path: &Path) -> bool {
    match std::fs::remove_file(path) {
        Ok(()) => true,
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn full() -> Marker {
        Marker {
            state: Some(2),
            pid: Some(4321),
            primary: Some(rect(0, 1032, 1920, 1080)),
            secondaries: [
                (0x9000, rect(1920, 1032, 3840, 1080)),
                (0x20, rect(-1920, 1032, 0, 1080)),
            ]
            .into(),
        }
    }

    #[test]
    fn the_format_is_the_one_other_versions_read() {
        assert_eq!(
            full().to_text(),
            "abstate=2\npid=4321\nprimary=0,1032,1920,1080\n\
             secondary=32,-1920,1032,0,1080\nsecondary=36864,1920,1032,3840,1080\n"
        );
    }

    #[test]
    fn everything_survives_a_round_trip() {
        for state in 0..=3 {
            for primary in [None, full().primary] {
                let marker = Marker {
                    state: Some(state),
                    primary,
                    ..full()
                };
                assert_eq!(Marker::parse(&marker.to_text()), marker);
            }
        }
    }

    #[test]
    fn windows_line_ends_are_accepted() {
        let marker = Marker::parse("abstate=2\r\n");
        assert_eq!((marker.state, marker.pid), (Some(2), None));
        assert_eq!(
            Marker::parse(&full().to_text().replace('\n', "\r\n")),
            full()
        );
    }

    #[test]
    fn the_state_counts_only_on_the_first_line() {
        for text in ["", "1", "abstate=", "abstate=x", "pid=7\nabstate=1\n"] {
            assert_eq!(Marker::parse(text).state, None, "{text:?}");
        }
        assert_eq!(Marker::parse("1"), Marker::default());
    }

    #[test]
    fn a_damaged_line_costs_only_itself() {
        let marker = Marker::parse(
            "abstate=1\npid=x\nprimary=0,1032,1920\nsecondary=1,2\nsecondary=z,1,2,3,4\n\
             future=yes\nsecondary=5,1,2,3,4,5\nsecondary=6,1,2,3,4\n\u{fffd}",
        );
        let expected = Marker {
            state: Some(1),
            secondaries: [(6, rect(1, 2, 3, 4))].into(),
            ..Marker::default()
        };
        assert_eq!(marker, expected);
    }

    #[test]
    fn only_a_running_kiri_or_an_unknown_owner_keeps_the_marker() {
        let owned = |pid| {
            Found::Marker(Marker {
                pid,
                ..Marker::default()
            })
        };
        let alive = |pid| pid == 20;
        for (found, replace, restore) in [
            (Found::Nothing, true, false),
            (owned(Some(10)), true, true),
            (owned(Some(20)), false, false),
            (owned(Some(30)), true, true),
            (owned(None), false, true),
            (Found::Unreadable, false, false),
        ] {
            assert_eq!(found.may_be_replaced_by(10, alive), replace, "{found:?}");
            assert_eq!(found.is_left_to(10, alive), restore, "{found:?}");
        }
    }

    #[test]
    fn the_file_is_written_only_when_it_changes_and_removed_once() {
        let folder = std::env::temp_dir().join(format!("kiri-marker-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("marker");
        assert!(!exists(&path));
        assert_eq!(Found::read(&path), Found::Nothing);

        save(&path, &full()).unwrap();
        assert_eq!(Found::read(&path), Found::Marker(full()));
        let written = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        save(&path, &full()).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().modified().unwrap(),
            written
        );
        save(&path, &Marker::default()).unwrap();
        assert_eq!(Found::read(&path), Found::Marker(Marker::default()));
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);

        assert!(exists(&path) && remove(&path) && remove(&path) && !exists(&path));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
