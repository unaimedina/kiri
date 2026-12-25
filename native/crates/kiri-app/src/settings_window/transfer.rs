//! Export and import of the settings: a file dialog, the work off the UI thread, and a result
//! that shows on the row for a moment.
use std::path::Path;
use std::time::Duration;

use rune::Tx;

use super::model::FileStatus;
use super::{dialogs, SettingsWindowState};
use crate::platform;
use crate::state::Shell;
use crate::t;

/// How long a row shows its result. A failure asks for more reading.
const SHOW_SUCCESS: Duration = Duration::from_secs(2);
const SHOW_ERROR: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Export,
    Import,
}

impl Action {
    fn row(self, w: &mut SettingsWindowState) -> (&mut FileStatus, &mut u64) {
        match self {
            Action::Export => (&mut w.export, &mut w.export_generation),
            Action::Import => (&mut w.import, &mut w.import_generation),
        }
    }
}

/// One run of an action. What comes back later only counts for the same run in the same
/// window: reopening it starts the counters again.
#[derive(Clone, Copy, Debug)]
struct Run {
    action: Action,
    session: u64,
    generation: u64,
}

impl Run {
    /// Marks the row busy; none if it is busy already.
    fn start(s: &mut Shell, action: Action) -> Option<Self> {
        let w = &mut s.settings_win;
        let session = w.session;
        let (status, generation) = action.row(w);
        if *status == FileStatus::Busy {
            return None;
        }
        *status = FileStatus::Busy;
        *generation += 1;
        Some(Self {
            action,
            session,
            generation: *generation,
        })
    }

    fn is_current(self, s: &mut Shell) -> bool {
        let w = &mut s.settings_win;
        w.session == self.session && *self.action.row(w).1 == self.generation
    }

    fn show(self, s: &mut Shell, status: FileStatus) {
        if self.is_current(s) {
            *self.action.row(&mut s.settings_win).0 = status;
        }
    }

    /// Runs `work` on the chosen file and shows how it went.
    fn work(self, path: &Path, work: fn(&Path) -> Result<(), String>) {
        let path = path.to_path_buf();
        crate::app::spawn(
            "settings-file",
            move || work(&path),
            move |s, result, _| self.finish(s, result),
        );
    }

    fn finish(self, s: &mut Shell, result: Result<(), String>) {
        let (status, time) = match result {
            Ok(()) => (FileStatus::Success, SHOW_SUCCESS),
            Err(e) => {
                eprintln!("kiri: settings {:?}: {e}", self.action);
                (FileStatus::Error, SHOW_ERROR)
            }
        };
        self.show(s, status);
        crate::overlay::after(time, move |s, _| self.show(s, FileStatus::Idle));
    }
}

/// Asks where to, and writes the settings there.
pub(super) fn export_settings(s: &mut Shell, _: &mut Tx) {
    let Some(run) = Run::start(s, Action::Export) else {
        return;
    };
    dialogs::save_json(
        super::owner(),
        t!("settings.dialogs.exportTitle"),
        move |s: &mut Shell, path: Option<std::path::PathBuf>, _: &mut Tx| match path {
            Some(path) if run.is_current(s) => run.work(&path, platform::settings::export_to),
            _ => run.show(s, FileStatus::Idle),
        },
    );
}

/// Asks for a file and takes its settings. The platform sends an event for each one, so
/// everything follows by itself.
pub(super) fn import_settings(s: &mut Shell, _: &mut Tx) {
    let Some(run) = Run::start(s, Action::Import) else {
        return;
    };
    dialogs::open_json(
        super::owner(),
        t!("settings.dialogs.importTitle"),
        move |s: &mut Shell, path: Option<std::path::PathBuf>, _: &mut Tx| match path {
            Some(path) if crate::app::dev_instance().is_some() => {
                eprintln!("kiri (dev): not importing {}", path.display());
                run.show(s, FileStatus::Idle);
            }
            Some(path) if run.is_current(s) => run.work(&path, platform::settings::import_from),
            _ => run.show(s, FileStatus::Idle),
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Settings;

    fn shell() -> Shell {
        Shell::new(Settings::default(), None)
    }

    #[test]
    fn a_busy_row_ignores_another_press() {
        let mut s = shell();
        let run = Run::start(&mut s, Action::Export).unwrap();
        assert_eq!(s.settings_win.export, FileStatus::Busy);
        assert!(Run::start(&mut s, Action::Export).is_none());
        run.show(&mut s, FileStatus::Idle);
        assert!(Run::start(&mut s, Action::Export).is_some());
    }

    #[test]
    fn each_row_ends_its_own_message() {
        let mut s = shell();
        let export = Run::start(&mut s, Action::Export).unwrap();
        let import = Run::start(&mut s, Action::Import).unwrap();
        export.finish(&mut s, Ok(()));
        import.finish(&mut s, Err("not a settings file".into()));
        assert_eq!(s.settings_win.export, FileStatus::Success);
        assert_eq!(s.settings_win.import, FileStatus::Error);
        export.show(&mut s, FileStatus::Idle);
        assert_eq!(s.settings_win.export, FileStatus::Idle);
        assert_eq!(s.settings_win.import, FileStatus::Error);
    }

    #[test]
    fn a_reopened_window_hears_nothing_of_the_old_one() {
        let mut s = shell();
        let old = Run::start(&mut s, Action::Export).unwrap();
        s.settings_win.reset();
        let new = Run::start(&mut s, Action::Export).unwrap();
        assert_eq!(old.generation, new.generation);
        old.show(&mut s, FileStatus::Error);
        assert_eq!(s.settings_win.export, FileStatus::Busy);
    }
}
