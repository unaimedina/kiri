//! What happens on the screen at startup: the splash, then first-run setup if it is due.
//!
//! The splash plays on a first run and after an update. Its record is written twice: the
//! version as it starts, "first run done" only as it ends, so a first run that was killed
//! half-way shows it again.
use rune::Tx;

use super::after;
use super::splash::{self, Record};
use super::stage::{self, Owner};
use crate::platform;
use crate::state::Shell;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Reads what the splash and setup need to know, then runs them.
pub(super) fn start(_: &mut Shell, _: &mut Tx) {
    crate::app::spawn(
        "overlay-startup",
        || {
            let completed = platform::onboarding::completed().unwrap_or_else(|e| {
                // An unreadable file must not bring setup back on every start.
                eprintln!("kiri: setup state: {e}");
                true
            });
            (completed, splash::load_record())
        },
        |s, (completed, record), tx| begin(s, completed, record, tx),
    );
}

fn begin(s: &mut Shell, setup_completed: bool, record: Record, tx: &mut Tx) {
    if s.overlay.claims.holds(Owner::Setup) {
        // Someone opened setup while the files were read: it stands in for all of this.
        s.overlay.splash_done = true;
        return;
    }
    s.overlay.setup_due = !setup_completed;
    if !splash::should_play(&record, VERSION) {
        s.overlay.splash_done = true;
        open_due_setup(s, tx);
        return;
    }
    let started = Record {
        app_version: Some(VERSION.to_string()),
        ..record
    };
    crate::app::spawn(
        "splash-record",
        move || splash::save_record(&started),
        |_, (), _| {},
    );
    play_splash(s, tx);
}

/// Plays the startup splash (once at a time).
pub(super) fn play_splash(s: &mut Shell, tx: &mut Tx) {
    if s.overlay.claims.holds(Owner::Splash) {
        return;
    }
    if !splash::open_splash(s) {
        eprintln!("kiri: no monitor for the splash");
        end_splash(s, tx);
        return;
    }
    stage::claim(s, Owner::Splash, tx);
    after(splash::DONE_AFTER, |s, _| s.overlay.splash_done = true);
    after(splash::DURATION + splash::CLOSE_DELAY, end_splash);
}

fn end_splash(s: &mut Shell, tx: &mut Tx) {
    s.overlay.splash_done = true;
    crate::app::spawn(
        "splash-record",
        || {
            splash::save_record(&Record {
                first_run_done: true,
                ..splash::load_record()
            })
        },
        |_, (), _| {},
    );
    splash::close_splash(s);
    stage::release(s, Owner::Splash, tx);
    open_due_setup(s, tx);
}

/// Opens first-run setup if it is due and nothing else owns the screen.
pub(super) fn open_due_setup(s: &mut Shell, tx: &mut Tx) {
    if s.overlay.setup_due && s.overlay.claims.free() {
        open_setup(s, tx);
    }
}

/// Opens the setup tour, unless it is open.
pub(super) fn open_setup(s: &mut Shell, tx: &mut Tx) {
    if s.overlay.claims.holds(Owner::Setup) {
        return;
    }
    s.overlay.setup_due = false;
    // Claimed first: without a monitor the tour calls back before `open` returns.
    stage::claim(s, Owner::Setup, tx);
    crate::onboarding::open(s, tx, |s, tx| stage::release(s, Owner::Setup, tx));
}

#[cfg(test)]
mod tests {
    use super::super::Mode;
    use super::*;
    use crate::state::Settings;

    fn shell() -> Shell {
        let mut s = Shell::new(Settings::default(), None);
        s.overlay.initialized = true;
        s
    }

    fn seen(version: &str) -> Record {
        Record {
            first_run_done: true,
            app_version: Some(version.to_string()),
        }
    }

    #[test]
    fn a_normal_start_shows_nothing() {
        let (mut s, mut tx) = (shell(), Tx::default());
        begin(&mut s, true, seen(VERSION), &mut tx);
        assert!(s.overlay.splash_done);
        assert!(s.overlay.claims.free());
        assert_eq!(s.overlay.mode, Mode::Idle);
    }

    #[test]
    fn setup_already_open_replaces_the_startup() {
        let (mut s, mut tx) = (shell(), Tx::default());
        stage::claim(&mut s, Owner::Setup, &mut tx);
        begin(&mut s, false, Record::default(), &mut tx);
        assert!(s.overlay.splash_done, "or the memory is never trimmed");
        assert!(!s.overlay.setup_due);
        assert_eq!(s.overlay.mode, Mode::Onboarding);
    }

    #[test]
    fn setup_waits_for_an_update_that_outlasts_the_splash() {
        let (mut s, mut tx) = (shell(), Tx::default());
        s.overlay.setup_due = true;
        stage::claim(&mut s, Owner::Splash, &mut tx);
        stage::claim(&mut s, Owner::Update, &mut tx);
        end_splash(&mut s, &mut tx);
        assert!(s.overlay.splash_done && s.overlay.setup_due);
        assert_eq!(s.overlay.mode, Mode::Update);

        // Without a window (as in tests) the tour closes again at once.
        stage::release(&mut s, Owner::Update, &mut tx);
        open_due_setup(&mut s, &mut tx);
        assert!(!s.overlay.setup_due);
        assert!(s.overlay.claims.free());
        assert_eq!(s.overlay.mode, Mode::Idle);
    }
}
