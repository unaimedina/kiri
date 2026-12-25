//! Hides and restores the taskbars of a made-up desktop, and dies at every step of it.

use super::*;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

const PRIMARY: isize = 10;
const EXPLORER: u32 = 500;
const KIRI: u32 = 1000;
const NEXT_KIRI: u32 = 2000;
const ON_TOP: i32 = 2;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Window {
    id: isize,
    rect: RECT,
    visible: bool,
    ghost: bool,
}

/// What the user sees.
#[derive(Clone, Debug, PartialEq)]
struct Picture {
    windows: Vec<Window>,
    state: i32,
}

type Reaction = Box<dyn Fn(&Fake)>;

struct Fake {
    now: RefCell<Picture>,
    screens: RefCell<Vec<Screen>>,
    explorer: Cell<u32>,
    /// How many more changes this process lives for.
    life: Cell<usize>,
    changes: Cell<usize>,
    /// While set, a change without this file on disk is an error.
    needs: RefCell<Option<PathBuf>>,
    /// Runs after each change.
    after: RefCell<Option<Reaction>>,
}

impl Fake {
    fn new(state: i32) -> Self {
        let window = |id, rect| Window {
            id,
            rect,
            visible: true,
            ghost: false,
        };
        let screen = |area, is_primary| Screen { area, is_primary };
        Self {
            now: RefCell::new(Picture {
                windows: vec![
                    window(PRIMARY, rect(0, 1032, 1920, 1080)),
                    window(21, rect(1920, 1392, 4480, 1440)),
                    window(22, rect(-1920, 1032, 0, 1080)),
                ],
                state,
            }),
            screens: RefCell::new(vec![
                screen(rect(0, 0, 1920, 1080), true),
                screen(rect(1920, 0, 4480, 1440), false),
                screen(rect(-1920, 0, 0, 1080), false),
            ]),
            explorer: Cell::new(EXPLORER),
            life: Cell::new(usize::MAX),
            changes: Cell::new(0),
            needs: RefCell::new(None),
            after: RefCell::new(None),
        }
    }

    fn picture(&self) -> Picture {
        self.now.borrow().clone()
    }

    /// Whether the change happened: a dead process changes nothing.
    fn change(&self, act: impl FnOnce(&mut Picture)) -> bool {
        if self.life.get() == 0 {
            return false;
        }
        self.life.set(self.life.get() - 1);
        self.changes.set(self.changes.get() + 1);
        if let Some(path) = &*self.needs.borrow() {
            let Found::Marker(marker) = Found::read(path) else {
                panic!("a change without a marker");
            };
            assert!(marker.state.is_some() && marker.pid.is_some());
        }
        act(&mut self.now.borrow_mut());
        if let Some(after) = &*self.after.borrow() {
            after(self);
        }
        true
    }

    fn change_window(&self, bar: isize, act: impl FnOnce(&mut Window)) -> bool {
        self.change(|now| act(now.windows.iter_mut().find(|w| w.id == bar).unwrap()))
    }

    fn window(&self, bar: isize) -> Option<Window> {
        self.picture().windows.into_iter().find(|w| w.id == bar)
    }

    /// Explorer moves or shows a window by itself.
    fn explorer_sets(&self, bar: isize, rect: RECT, visible: bool) {
        let mut now = self.now.borrow_mut();
        let window = now.windows.iter_mut().find(|w| w.id == bar).unwrap();
        (window.rect, window.visible) = (rect, visible);
    }
}

impl Desktop for Fake {
    fn primary(&self) -> Option<isize> {
        self.window(PRIMARY).map(|w| w.id)
    }
    fn secondaries(&self) -> Vec<isize> {
        let ids = self.picture().windows.into_iter().map(|w| w.id);
        ids.filter(|id| *id != PRIMARY).collect()
    }
    fn process_of(&self, _: isize) -> Option<u32> {
        Some(self.explorer.get())
    }
    fn rect(&self, bar: isize) -> Option<RECT> {
        self.window(bar).map(|w| w.rect)
    }
    fn is_visible(&self, bar: isize) -> bool {
        self.window(bar).is_some_and(|w| w.visible)
    }
    fn set_visible(&self, bar: isize, visible: bool) {
        self.change_window(bar, |w| w.visible = visible);
    }
    fn move_to(&self, bar: isize, (x, y): (i32, i32)) -> bool {
        self.change_window(bar, |w| {
            let (width, height) = (w.rect.right - w.rect.left, w.rect.bottom - w.rect.top);
            w.rect = rect(x, y, x + width, y + height);
        })
    }
    fn make_solid(&self, bar: isize) {
        if self.window(bar).is_some_and(|w| w.ghost) {
            self.change_window(bar, |w| w.ghost = false);
        }
    }
    fn state(&self) -> i32 {
        self.now.borrow().state
    }
    fn set_state(&self, _: isize, state: i32) {
        self.change(|now| now.state = state);
    }
    fn reported_place(&self) -> Option<RECT> {
        None
    }
    fn screens(&self) -> Vec<Screen> {
        self.screens.borrow().clone()
    }
}

/// A marker path in a folder of its own.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = format!("kiri-taskbar-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
    fn marker(&self) -> PathBuf {
        self.0.join("test.flag")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn session<'a>(desktop: &'a Fake, marker: &'a Path, pid: u32) -> Session<'a, Fake> {
    Session {
        desktop,
        marker: Some(marker),
        pid,
        memory: Memory::new(),
    }
}

fn hide_if(session: &mut Session<Fake>, permission: &dyn Fn() -> Permission) -> bool {
    session.hide(&HideHelp {
        permission,
        guarded: &|| true,
        publish: &|_| {},
        is_running: &|_| false,
    })
}

fn hide(session: &mut Session<Fake>) -> bool {
    hide_if(session, &|| Permission::Granted)
}

fn assert_all_hidden(desktop: &Fake) {
    let now = desktop.picture();
    assert_eq!(now.state, AUTO_HIDE);
    for window in now.windows {
        assert!(!window.visible, "{window:?}");
        assert!(!places::on_screen(&window.rect, &desktop.screens()));
    }
}

#[test]
fn hidden_taskbars_come_back_as_they_were() {
    for state in 0..=3 {
        let (folder, desktop) = (Folder::new(), Fake::new(state));
        let (marker, before) = (folder.marker(), desktop.picture());
        *desktop.needs.borrow_mut() = Some(marker.clone());
        let mut kiri = session(&desktop, &marker, KIRI);

        assert!(hide(&mut kiri));
        assert_all_hidden_except_state(&desktop, state);
        assert_eq!(kiri.memory.state, Some(state));
        assert_eq!(kiri.memory.primary, Some(before.windows[0].rect));

        assert!(kiri.restore(true));
        assert_eq!(desktop.picture(), before);
        assert!(!marker::exists(&marker));
        assert_eq!((kiri.memory.state, kiri.memory.primary), (None, None));
    }
}

/// A user who has auto-hide keeps the other flag too.
fn assert_all_hidden_except_state(desktop: &Fake, original: i32) {
    if original & AUTO_HIDE == 0 {
        assert_all_hidden(desktop);
    } else {
        assert_eq!(desktop.state(), original);
        assert!(desktop.picture().windows.iter().all(|w| !w.visible));
    }
}

#[test]
fn hiding_again_changes_nothing() {
    let (folder, desktop) = (Folder::new(), Fake::new(0));
    let marker = folder.marker();
    let mut kiri = session(&desktop, &marker, KIRI);
    assert!(hide(&mut kiri));
    let (changes, memory) = (desktop.changes.get(), kiri.memory.clone());
    assert!(hide(&mut kiri));
    assert_eq!(desktop.changes.get(), changes);
    assert_eq!(kiri.memory, memory);

    // Explorer shows one again.
    desktop.explorer_sets(21, rect(1920, 1392, 4480, 1440), true);
    assert!(hide(&mut kiri));
    assert_eq!(desktop.changes.get(), changes + 2);
    assert_all_hidden(&desktop);
}

#[test]
fn a_hidden_taskbar_may_wait_at_its_own_edge() {
    let (folder, desktop) = (Folder::new(), Fake::new(0));
    let (marker, before) = (folder.marker(), desktop.picture());
    let mut kiri = session(&desktop, &marker, KIRI);
    assert!(hide(&mut kiri));
    let changes = desktop.changes.get();
    desktop.explorer_sets(PRIMARY, rect(0, 1078, 1920, 1126), false);
    assert!(hide(&mut kiri));
    assert_eq!(desktop.changes.get(), changes);
    // Out in the open it is not left.
    desktop.explorer_sets(PRIMARY, rect(0, 1032, 1920, 1080), false);
    assert!(hide(&mut kiri));
    assert_eq!(desktop.changes.get(), changes + 1);
    desktop.explorer_sets(PRIMARY, rect(0, 1078, 1920, 1126), false);
    assert!(kiri.restore(true));
    assert_eq!(desktop.picture(), before);
}

#[test]
fn restoring_changes_nothing_when_nothing_is_hidden() {
    let (folder, desktop) = (Folder::new(), Fake::new(ON_TOP));
    let marker = folder.marker();
    let before = desktop.picture();
    assert!(session(&desktop, &marker, KIRI).restore(true));
    assert_eq!((desktop.picture(), desktop.changes.get()), (before, 0));
}

/// Dies after each number of changes, and lets `recover` do its work from the marker alone.
fn die_everywhere(state: i32, run: impl Fn(&mut Session<Fake>)) {
    for life in 0.. {
        let (folder, desktop) = (Folder::new(), Fake::new(state));
        let (marker, before) = (folder.marker(), desktop.picture());
        desktop.life.set(life);
        run(&mut session(&desktop, &marker, KIRI));
        let survived = desktop.life.get() > 0;

        let changed = desktop.picture() != before;
        assert!(
            !changed || marker::exists(&marker),
            "changed without a marker after {life} changes"
        );
        desktop.life.set(usize::MAX);
        if marker::exists(&marker) {
            assert_eq!(Found::read(&marker).pid(), Some(KIRI));
            assert!(session(&desktop, &marker, NEXT_KIRI).restore(true));
        }
        assert_eq!(desktop.picture(), before, "after {life} changes");
        assert!(!marker::exists(&marker));
        if survived {
            assert!(life > 5);
            return;
        }
    }
}

#[test]
fn a_death_while_hiding_can_be_undone_from_the_marker() {
    for state in 0..=3 {
        die_everywhere(state, |kiri| {
            hide(kiri);
        });
    }
}

#[test]
fn a_death_while_restoring_can_be_finished_from_the_marker() {
    for state in 0..=3 {
        die_everywhere(state, |kiri| {
            hide(kiri);
            kiri.restore(true);
        });
    }
}

#[test]
fn the_next_kiri_inherits_the_users_state_even_if_it_cannot_restore() {
    let (folder, desktop) = (Folder::new(), Fake::new(ON_TOP));
    let (marker, before) = (folder.marker(), desktop.picture());
    assert!(hide(&mut session(&desktop, &marker, KIRI)));

    // It hides without having restored first. What Explorer says now is Kiri's own auto-hide.
    let mut next = session(&desktop, &marker, NEXT_KIRI);
    assert!(hide(&mut next));
    assert_eq!(next.memory.state, Some(ON_TOP));
    assert_eq!(Found::read(&marker).pid(), Some(NEXT_KIRI));
    assert!(next.restore(true));
    assert_eq!(desktop.picture(), before);
}

#[test]
fn refusals_change_nothing() {
    let refused = |prepare: &dyn Fn(&Fake, &Path), help: &HideHelp| {
        let (folder, desktop) = (Folder::new(), Fake::new(0));
        let marker = folder.marker();
        prepare(&desktop, &marker);
        let (before, found) = (desktop.picture(), Found::read(&marker));
        let mut kiri = session(&desktop, &marker, KIRI);
        assert!(!kiri.hide(help));
        assert_eq!(desktop.picture(), before);
        assert_eq!(Found::read(&marker), found);
        assert_eq!(kiri.memory, Memory::new());
    };
    let nothing = |_: &Fake, _: &Path| {};
    let help = HideHelp {
        permission: &|| Permission::Granted,
        guarded: &|| true,
        publish: &|_| {},
        is_running: &|_| true,
    };
    for permission in [Permission::Later, Permission::Denied] {
        let permission = &|| permission;
        refused(&nothing, &HideHelp { permission, ..help });
    }
    let guarded = &|| false;
    refused(&nothing, &HideHelp { guarded, ..help });
    refused(
        &|desktop, _| desktop.now.borrow_mut().windows.clear(),
        &help,
    );
    refused(
        &|_, marker| std::fs::write(marker, "abstate=0\npid=77\n").unwrap(),
        &help,
    );
    refused(&|_, marker| std::fs::write(marker, "1").unwrap(), &help);
    // A folder in its place: it can be neither read nor written.
    refused(&|_, marker| std::fs::create_dir(marker).unwrap(), &help);

    let desktop = Fake::new(0);
    let mut unset = Session {
        marker: None,
        ..session(&desktop, Path::new(""), KIRI)
    };
    assert!(!hide(&mut unset) && desktop.changes.get() == 0);
}

#[test]
fn a_hide_that_is_overtaken_by_the_exit_undoes_itself() {
    let (folder, desktop) = (Folder::new(), Fake::new(ON_TOP));
    let (marker, before) = (folder.marker(), desktop.picture());
    let mut kiri = session(&desktop, &marker, KIRI);
    let denied_once_begun = || match desktop.changes.get() {
        0 => Permission::Granted,
        _ => Permission::Denied,
    };
    assert!(!hide_if(&mut kiri, &denied_once_begun));
    assert_eq!(desktop.picture(), before);
    assert!(!marker::exists(&marker));
}

#[test]
fn an_exit_during_the_preparations_stops_a_hide_before_it_changes_anything() {
    let (folder, desktop) = (Folder::new(), Fake::new(0));
    let marker = folder.marker();
    let mut kiri = session(&desktop, &marker, KIRI);
    let denied_with_marker = || match marker::exists(&marker) {
        false => Permission::Granted,
        true => Permission::Denied,
    };
    assert!(!hide_if(&mut kiri, &denied_with_marker));
    assert_eq!(desktop.changes.get(), 0);
    assert!(!marker::exists(&marker) && kiri.memory.state.is_none());
}

#[test]
fn a_hide_that_meets_a_tray_operation_stays_recoverable() {
    let (folder, desktop) = (Folder::new(), Fake::new(ON_TOP));
    let (marker, before) = (folder.marker(), desktop.picture());
    let mut kiri = session(&desktop, &marker, KIRI);
    let later_once_begun = || match desktop.changes.get() {
        0 => Permission::Granted,
        _ => Permission::Later,
    };
    assert!(!hide_if(&mut kiri, &later_once_begun));
    assert!(marker::exists(&marker));
    assert!(kiri.restore(true));
    assert_eq!(desktop.picture(), before);
}

#[test]
fn what_was_learnt_is_published_before_the_first_change() {
    let (folder, desktop) = (Folder::new(), Fake::new(ON_TOP));
    let marker = folder.marker();
    let published = RefCell::new(None);
    let mut kiri = session(&desktop, &marker, KIRI);
    kiri.hide(&HideHelp {
        permission: &|| Permission::Granted,
        guarded: &|| true,
        publish: &|memory| {
            assert_eq!(desktop.changes.get(), 0);
            *published.borrow_mut() = Some(memory.clone());
        },
        is_running: &|_| false,
    });
    assert_eq!(published.into_inner(), Some(kiri.memory));
}

#[test]
fn a_restore_out_of_turn_leaves_the_marker() {
    let (folder, desktop) = (Folder::new(), Fake::new(0));
    let (marker, before) = (folder.marker(), desktop.picture());
    let mut kiri = session(&desktop, &marker, KIRI);
    assert!(hide(&mut kiri));
    assert!(!kiri.restore(false));
    assert_eq!(desktop.picture(), before);
    assert!(marker::exists(&marker) && kiri.memory.state == Some(0));
    assert!(kiri.restore(true));
}

#[test]
fn without_explorer_nothing_is_touched_and_the_marker_stays() {
    let (folder, desktop) = (Folder::new(), Fake::new(0));
    let marker = folder.marker();
    let mut kiri = session(&desktop, &marker, KIRI);
    assert!(hide(&mut kiri));
    desktop.now.borrow_mut().windows.clear();
    let changes = desktop.changes.get();
    assert!(!kiri.restore(true) && !hide(&mut kiri));
    assert!(!kiri.refresh_owner());
    assert_eq!(desktop.changes.get(), changes);
    assert!(marker::exists(&marker));
}

#[test]
fn a_new_explorer_is_hidden_and_restored_with_the_old_state() {
    let (folder, desktop) = (Folder::new(), Fake::new(ON_TOP));
    let (marker, before) = (folder.marker(), desktop.picture());
    let mut kiri = session(&desktop, &marker, KIRI);
    assert!(!kiri.refresh_owner(), "the first one is not a change");
    assert!(hide(&mut kiri));
    assert!(!kiri.refresh_owner());
    assert!(kiri.memory.primary.is_some());

    // The new windows start in Kiri's auto-hide, and the primary one without a size.
    desktop.explorer.set(501);
    *desktop.now.borrow_mut() = Picture {
        state: AUTO_HIDE,
        ..before.clone()
    };
    desktop.explorer_sets(PRIMARY, RECT::default(), true);
    assert!(kiri.refresh_owner() && !kiri.refresh_owner());
    assert_eq!(kiri.memory.primary, None);
    assert_eq!(kiri.memory.state, Some(ON_TOP));

    assert!(hide(&mut kiri));
    assert_eq!(kiri.memory.primary, None);
    assert_eq!(desktop.rect(PRIMARY), Some(RECT::default()));
    desktop.explorer_sets(PRIMARY, before.windows[0].rect, true);
    assert!(hide(&mut kiri));
    assert!(kiri.restore(true));
    assert_eq!(desktop.picture(), before);
}

#[test]
fn a_screen_added_later_is_hidden_and_written_down() {
    let (folder, desktop) = (Folder::new(), Fake::new(0));
    let marker = folder.marker();
    let extra = desktop.now.borrow_mut().windows.pop().unwrap();
    let mut kiri = session(&desktop, &marker, KIRI);
    assert!(hide(&mut kiri));
    desktop.now.borrow_mut().windows.push(extra.clone());
    assert!(hide(&mut kiri));
    assert_all_hidden(&desktop);
    let Found::Marker(saved) = Found::read(&marker) else {
        panic!("no marker");
    };
    assert_eq!(saved.secondaries.get(&extra.id), Some(&extra.rect));
}

#[test]
fn a_change_of_resolution_while_hidden_still_ends_at_an_edge() {
    let (folder, desktop) = (Folder::new(), Fake::new(0));
    let marker = folder.marker();
    let mut kiri = session(&desktop, &marker, KIRI);
    assert!(hide(&mut kiri));
    desktop.screens.borrow_mut().truncate(1);
    desktop.screens.borrow_mut()[0].area = rect(0, 0, 2560, 1440);
    desktop.now.borrow_mut().windows.truncate(1);
    assert!(kiri.restore(true));
    assert_eq!(desktop.rect(PRIMARY), Some(rect(0, 1392, 1920, 1440)));
}

#[test]
fn a_taskbar_that_stays_out_of_sight_keeps_the_marker() {
    let (folder, desktop) = (Folder::new(), Fake::new(0));
    let marker = folder.marker();
    let mut kiri = session(&desktop, &marker, KIRI);
    assert!(hide(&mut kiri));
    // Something hides the last one again.
    *desktop.after.borrow_mut() = Some(Box::new(|desktop| {
        desktop.now.borrow_mut().windows[2].visible = false;
    }));
    assert!(!kiri.restore(true));
    assert!(marker::exists(&marker));
    assert_eq!(kiri.memory.state, Some(0));
    *desktop.after.borrow_mut() = None;
    assert!(kiri.restore(true));
}

#[test]
fn the_marker_of_a_kiri_that_took_over_is_left_alone() {
    let (folder, desktop) = (Folder::new(), Fake::new(0));
    let marker = folder.marker();
    let mut kiri = session(&desktop, &marker, KIRI);
    assert!(hide(&mut kiri));
    let theirs = marker.clone();
    *desktop.after.borrow_mut() = Some(Box::new(move |_| {
        std::fs::write(&theirs, format!("abstate=0\npid={NEXT_KIRI}\n")).unwrap();
    }));
    assert!(!kiri.restore(true));
    assert_eq!(Found::read(&marker).pid(), Some(NEXT_KIRI));
}

#[test]
fn a_marker_without_details_still_brings_the_taskbars_back() {
    let (folder, desktop) = (Folder::new(), Fake::new(0));
    let marker = folder.marker();
    assert!(hide(&mut session(&desktop, &marker, KIRI)));
    std::fs::write(&marker, "1").unwrap();
    assert!(session(&desktop, &marker, NEXT_KIRI).restore(true));
    // The user's state is lost; the taskbars are not.
    assert_eq!(desktop.state(), AUTO_HIDE);
    let mut corners: Vec<_> = desktop.picture().windows;
    corners.sort_by_key(|window| window.rect.left);
    let tops: Vec<_> = corners.iter().map(|w| (w.rect.left, w.rect.top)).collect();
    assert_eq!(tops, [(-1920, 1032), (0, 1032), (1920, 1392)]);
    assert!(corners.iter().all(|window| window.visible));
    assert!(!marker::exists(&marker));
}

#[test]
fn the_transparency_of_the_tray_module_goes() {
    let (folder, desktop) = (Folder::new(), Fake::new(0));
    let (marker, before) = (folder.marker(), desktop.picture());
    let mut kiri = session(&desktop, &marker, KIRI);
    assert!(hide(&mut kiri));
    desktop.now.borrow_mut().windows[0].ghost = true;
    assert!(kiri.restore(true));
    assert_eq!(desktop.picture(), before);
}

#[test]
fn the_users_new_choices_are_read_again_after_a_restore() {
    let (folder, desktop) = (Folder::new(), Fake::new(0));
    let marker = folder.marker();
    let mut kiri = session(&desktop, &marker, KIRI);
    assert!(hide(&mut kiri) && kiri.restore(true));
    desktop.now.borrow_mut().state = AUTO_HIDE | ON_TOP;
    desktop.explorer_sets(PRIMARY, rect(0, 0, 1920, 48), true);
    let changed = desktop.picture();
    assert!(hide(&mut kiri) && kiri.restore(true));
    assert_eq!(desktop.picture(), changed);
}

#[test]
fn hiding_needs_the_dock_a_running_kiri_and_no_tray_operation() {
    use Permission::*;
    for (dock_enabled, shutting_down, tray_active, expected) in [
        (true, false, false, Granted),
        (true, false, true, Later),
        (true, true, false, Denied),
        (true, true, true, Denied),
        (false, false, false, Denied),
        (false, false, true, Denied),
        (false, true, true, Denied),
    ] {
        assert_eq!(
            permission(dock_enabled, shutting_down, tray_active),
            expected
        );
    }
}

#[test]
fn a_state_that_does_not_come_back_keeps_the_marker() {
    let (folder, desktop) = (Folder::new(), Fake::new(ON_TOP));
    let marker = folder.marker();
    let mut kiri = session(&desktop, &marker, KIRI);
    assert!(hide(&mut kiri));
    *desktop.after.borrow_mut() = Some(Box::new(|desktop| {
        desktop.now.borrow_mut().state = AUTO_HIDE;
    }));
    assert!(!kiri.restore(true));
    assert!(marker::exists(&marker));
    *desktop.after.borrow_mut() = None;
    assert!(kiri.restore(true));
    assert_eq!(desktop.state(), ON_TOP);
}
