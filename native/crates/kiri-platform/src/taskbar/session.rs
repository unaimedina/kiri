//! The two operations, step by step: hide every taskbar, and put every one back.
//!
//! The steps are in an order that lets the process die between any two of them: whatever was
//! changed by then is written down in the marker. The desktop is behind [`Desktop`], so that the
//! tests can do exactly that, on taskbars nobody uses.

use std::collections::BTreeMap;
use std::path::Path;

use windows::Win32::Foundation::RECT;
use windows::Win32::UI::Shell::ABS_AUTOHIDE;

use super::marker::{self, Found, Marker};
use super::places::{self, Bar, Screen};

pub(super) const AUTO_HIDE: i32 = ABS_AUTOHIDE as i32;

/// Explorer's taskbars. Windows are plain numbers.
pub(super) trait Desktop {
    fn primary(&self) -> Option<isize>;
    fn secondaries(&self) -> Vec<isize>;
    fn process_of(&self, bar: isize) -> Option<u32>;
    fn rect(&self, bar: isize) -> Option<RECT>;
    fn is_visible(&self, bar: isize) -> bool;
    fn set_visible(&self, bar: isize, visible: bool);
    fn move_to(&self, bar: isize, corner: (i32, i32)) -> bool;
    /// Undoes the transparency that the tray module uses.
    fn make_solid(&self, bar: isize);
    /// `ABS_*` flags. They are for all screens, and Explorer remembers them for ever.
    fn state(&self) -> i32;
    fn set_state(&self, primary: isize, state: i32);
    /// Where Explorer thinks that the primary taskbar is.
    fn reported_place(&self) -> Option<RECT>;
    fn screens(&self) -> Vec<Screen>;
}

/// How everything was before Kiri touched it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Memory {
    /// The user's own state. Known from the first hide to the restore that was checked: in
    /// between, Explorer would answer with Kiri's.
    pub state: Option<i32>,
    pub primary: Option<RECT>,
    pub secondaries: BTreeMap<isize, RECT>,
    /// The primary taskbar's window and process, to notice a new Explorer.
    pub owner: Option<(isize, u32)>,
}

impl Memory {
    pub const fn new() -> Self {
        Self {
            state: None,
            primary: None,
            secondaries: BTreeMap::new(),
            owner: None,
        }
    }

    /// Whether this is another Explorer than before. The places were those of windows that are
    /// gone. The state stays: the new Explorer starts with the one Kiri had set.
    pub fn notice(&mut self, owner: (isize, u32)) -> bool {
        let renewed = self.owner.is_some_and(|known| known != owner);
        self.owner = Some(owner);
        if renewed {
            self.primary = None;
            self.secondaries.clear();
        }
        renewed
    }

    /// Fills in what a marker knows and this doesn't.
    pub fn learn(&mut self, marker: &Marker) {
        self.state = self.state.or(marker.state);
        self.primary = self.primary.or(marker.primary.filter(places::is_placed));
        for (window, rect) in &marker.secondaries {
            if places::is_placed(rect) {
                self.secondaries.entry(*window).or_insert(*rect);
            }
        }
    }

    /// The first place seen is kept: a later one may be the parking.
    fn remember_place(&mut self, primary: isize, bar: isize, rect: RECT) {
        if bar == primary {
            self.primary.get_or_insert(rect);
        } else {
            self.secondaries.entry(bar).or_insert(rect);
        }
    }

    fn place(&self, primary: isize, bar: isize) -> Option<RECT> {
        if bar == primary {
            self.primary
        } else {
            self.secondaries.get(&bar).copied()
        }
    }

    fn marker(&self, pid: u32) -> Marker {
        Marker {
            state: self.state,
            pid: Some(pid),
            primary: self.primary,
            secondaries: self.secondaries.clone(),
        }
    }

    /// The user may move the taskbar or change its state now, so it has to be read again.
    fn forget(&mut self) {
        *self = Self {
            owner: self.owner,
            ..Self::new()
        };
    }
}

/// Whether the taskbar may be hidden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Permission {
    Granted,
    /// A tray operation needs the taskbar for a moment, and undoes what it does itself.
    Later,
    /// The taskbar has to be there.
    Denied,
}

pub(super) fn permission(dock_enabled: bool, shutting_down: bool, tray_active: bool) -> Permission {
    if !dock_enabled || shutting_down {
        Permission::Denied
    } else if tray_active {
        Permission::Later
    } else {
        Permission::Granted
    }
}

/// What a hide needs from the rest of Kiri.
pub(super) struct HideHelp<'a> {
    pub permission: &'a dyn Fn() -> Permission,
    /// Whether the process that recovers from a crash is on duty.
    pub guarded: &'a dyn Fn() -> bool,
    /// Gets what was learnt before anything changes.
    pub publish: &'a dyn Fn(&Memory),
    pub is_running: &'a dyn Fn(u32) -> bool,
}

pub(super) struct Session<'a, D: Desktop> {
    pub desktop: &'a D,
    /// Unknown in a process that didn't set it: then nothing can be hidden.
    pub marker: Option<&'a Path>,
    pub pid: u32,
    pub memory: Memory,
}

impl<D: Desktop> Session<'_, D> {
    fn bars(&self, primary: isize) -> Vec<isize> {
        [primary]
            .into_iter()
            .chain(self.desktop.secondaries())
            .collect()
    }

    fn notice_owner(&mut self, primary: isize) -> bool {
        self.desktop
            .process_of(primary)
            .is_some_and(|pid| self.memory.notice((primary, pid)))
    }

    /// Whether Explorer is another one than at the last look.
    pub fn refresh_owner(&mut self) -> bool {
        self.desktop
            .primary()
            .is_some_and(|primary| self.notice_owner(primary))
    }

    /// True once all taskbars are hidden. A refusal changes nothing; a hide that went wrong
    /// half-way leaves the marker, because something may have changed.
    pub fn hide(&mut self, help: &HideHelp) -> bool {
        if (help.permission)() != Permission::Granted {
            return false;
        }
        let (Some(path), Some(primary)) = (self.marker, self.desktop.primary()) else {
            return false;
        };
        let found = Found::read(path);
        if !found.may_be_replaced_by(self.pid, help.is_running) {
            return false;
        }

        let before = self.memory.clone();
        self.notice_owner(primary);
        if self.memory.state.is_none() {
            // With a marker there, what Explorer says now is Kiri's doing.
            if let Found::Marker(marker) = &found {
                self.memory.learn(marker);
            }
        }
        if self.memory.state.is_none() {
            self.memory.state = Some(self.desktop.state());
        }
        let screens = self.desktop.screens();
        let bars = self.bars(primary);
        for &bar in &bars {
            if let Some(rect) = self.desktop.rect(bar) {
                if places::home(&rect, &screens).is_some() {
                    self.memory.remember_place(primary, bar, rect);
                }
            }
        }
        if !(help.guarded)() || marker::save(path, &self.memory.marker(self.pid)).is_err() {
            self.memory = before;
            return false;
        }
        (help.publish)(&self.memory);
        // An exit that began before the marker was there may have released the watchdog. One that
        // begins from here on finds the marker and doesn't.
        match (help.permission)() {
            Permission::Granted => {}
            Permission::Later => return false,
            Permission::Denied => {
                self.restore(true);
                return false;
            }
        }

        // Without it, the screen keeps an empty strip where the taskbar was.
        if self.desktop.state() & AUTO_HIDE == 0 {
            self.desktop.set_state(primary, AUTO_HIDE);
        }
        let parking = places::parking(&screens);
        for &bar in &bars {
            let was_visible = self.desktop.is_visible(bar);
            if was_visible {
                self.desktop.set_visible(bar, false);
            }
            // One whose place isn't known yet is only hidden. It could never be put back.
            // Explorer likes to take a hidden one from the parking to its auto-hidden place.
            // That is as good, and moving it back would start an endless argument.
            let is_out = self.desktop.rect(bar).is_some_and(|rect| {
                places::on_screen(&rect, &screens)
                    && (was_visible || !places::is_tucked(&rect, &screens))
            });
            if is_out && self.memory.place(primary, bar).is_some() {
                self.desktop.move_to(bar, parking);
            }
        }

        let hidden = !bars.iter().any(|&bar| self.desktop.is_visible(bar));
        match (help.permission)() {
            Permission::Granted => hidden,
            Permission::Later => false,
            // Somebody restored or began to leave meanwhile and may not come back to check.
            Permission::Denied => {
                self.restore(true);
                false
            }
        }
    }

    /// True once every taskbar is back and the marker is gone. With `finish` false the marker
    /// stays, for somebody else to repeat this.
    pub fn restore(&mut self, finish: bool) -> bool {
        let Some(primary) = self.desktop.primary() else {
            return false;
        };
        let found = self.marker.map(Found::read);
        let owner = found.as_ref().and_then(Found::pid);
        self.notice_owner(primary);
        if self.memory.state.is_none() {
            if let Some(Found::Marker(marker)) = &found {
                self.memory.learn(marker);
            }
        }
        let now = self.desktop.state();
        let state = self.memory.state.unwrap_or(now);
        if state != now {
            self.desktop.set_state(primary, state);
        }

        let screens = self.desktop.screens();
        let bars = self.bars(primary);
        let places: Vec<Bar> = bars
            .iter()
            .map(|&bar| Bar {
                saved: self.memory.place(primary, bar),
                current: self.desktop.rect(bar),
            })
            .collect();
        let corners = places::destinations(
            &places,
            self.desktop.reported_place(),
            &screens,
            state & AUTO_HIDE != 0,
        );
        self.desktop.make_solid(primary);
        // Explorer would keep a wrong auto-hide for ever, so that is checked too.
        let mut done = (self.desktop.state() ^ state) & AUTO_HIDE == 0;
        for ((&bar, place), corner) in bars.iter().zip(&places).zip(corners) {
            let is_there = |to| place.current.is_some_and(|now| (now.left, now.top) == to);
            if let Some(corner) = corner.filter(|corner| !is_there(*corner)) {
                done &= self.desktop.move_to(bar, corner);
            }
            if !self.desktop.is_visible(bar) {
                self.desktop.set_visible(bar, true);
            }
        }
        done &= bars.iter().all(|&bar| {
            self.desktop.is_visible(bar)
                && self
                    .desktop
                    .rect(bar)
                    .is_some_and(|rect| places::on_screen(&rect, &screens))
        });
        if !done || !finish {
            return false;
        }
        if let Some(path) = self.marker {
            let gone = match Found::read(path) {
                Found::Nothing => true,
                // A new Kiri may have hidden them again: then the marker is not this one's.
                found => found.pid() == owner && marker::remove(path),
            };
            if !gone {
                return false;
            }
        }
        self.memory.forget();
        true
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
