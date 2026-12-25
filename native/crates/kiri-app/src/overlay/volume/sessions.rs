//! The mixer's apps: read when it opens, and again and again while it is open.
use std::time::{Duration, Instant};

use super::super::after;
use super::levels::{flash_tile, percent};
use super::{hud, report_mixer_rect, sync_region, DragTarget, VolumeHud};
use crate::platform::{self, types::AudioSessionInfo};
use crate::state::Shell;
use crate::ui;

/// From an answer to the next question.
const READ_EVERY: Duration = Duration::from_secs(2);
/// A write takes a moment to land: readings asked for this soon after it may still be old.
const LANDS_WITHIN: Duration = Duration::from_millis(150);

/// How the last reading of the apps went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    /// None came yet.
    Waiting,
    Listed,
    Failed,
}

/// An app in the mixer.
pub(super) struct Tile {
    pub info: AudioSessionInfo,
    pub showing_pct: bool,
    pub pct_generation: u64,
    /// When the user last changed it, or that change was written.
    pub touched: Option<Instant>,
}

impl Tile {
    pub fn new(info: AudioSessionInfo) -> Self {
        Self {
            info,
            showing_pct: false,
            pct_generation: 0,
            touched: None,
        }
    }

    pub fn percent(&self) -> i32 {
        percent(self.info.volume, self.info.is_muted)
    }

    /// A reading asked for at `asked` may not know the user's last change.
    fn newer_than(&self, asked: Instant) -> bool {
        self.touched.is_some_and(|at| at + LANDS_WITHIN > asked)
    }
}

/// The mixer opened: reads the apps until `poll_generation` moves on. The list of the last
/// time stays meanwhile, so the card opens at its final width.
pub(super) fn start_polling(s: &mut Shell) {
    let h = hud(s);
    if h.tiles.is_empty() {
        h.answer = Answer::Waiting;
    }
    h.poll_generation += 1;
    let generation = h.poll_generation;
    read(generation);
}

fn read(generation: u64) {
    let asked = Instant::now();
    crate::app::spawn(
        "mixer-sessions",
        platform::audio::sessions,
        move |s, answer, _| receive(s, generation, asked, answer),
    );
}

/// Takes an answer to the question asked at `asked` in the opening `generation`.
pub(super) fn receive(
    s: &mut Shell,
    generation: u64,
    asked: Instant,
    answer: Result<Vec<AudioSessionInfo>, String>,
) {
    if hud(s).poll_generation != generation {
        return;
    }
    match answer {
        Ok(sessions) => {
            hud(s).answer = Answer::Listed;
            for pid in merge(hud(s), sessions, asked) {
                flash_tile(s, pid);
            }
            request_icons(s);
            // The card is as wide as its apps.
            sync_region(s, false);
            report_mixer_rect(s);
        }
        Err(e) => {
            eprintln!("kiri: mixer: {e}");
            hud(s).answer = Answer::Failed;
        }
    }
    after(READ_EVERY, move |s, _| {
        if hud(s).poll_generation == generation {
            read(generation);
        }
    });
}

/// Replaces the list with `sessions`, keeping what the user is changing. Returns the apps
/// whose percentage changed from outside.
fn merge(h: &mut VolumeHud, sessions: Vec<AudioSessionInfo>, asked: Instant) -> Vec<u32> {
    let mut old = std::mem::take(&mut h.tiles);
    let mut changed = Vec::new();
    for info in sessions {
        let pid = info.pid;
        let Some(at) = old.iter().position(|t| t.info.pid == pid) else {
            h.tiles.push(Tile::new(info));
            continue;
        };
        let mut tile = old.swap_remove(at);
        let mine = h.drag == Some(DragTarget::App(pid))
            || h.app_pending.iter().any(|(p, _)| *p == pid)
            || tile.newer_than(asked);
        if mine {
            tile.info.name = info.name;
            tile.info.process_path = info.process_path;
        } else {
            let before = tile.percent();
            tile.info = info;
            if tile.percent() != before {
                changed.push(pid);
            }
        }
        h.tiles.push(tile);
    }
    changed
}

fn request_icons(s: &mut Shell) {
    let apps: Vec<(String, String)> = hud(s)
        .tiles
        .iter()
        .filter_map(|t| Some((t.info.process_path.clone()?, t.info.name.clone())))
        .collect();
    for (path, name) in apps {
        request_icon(s, path, name);
    }
}

/// Loads an app's icon, once per path; one that fails is remembered as missing.
fn request_icon(s: &mut Shell, path: String, name: String) {
    let h = hud(s);
    if h.icons.contains_key(&path) || !h.icon_requests.insert(path.clone()) {
        return;
    }
    let key = path.clone();
    crate::app::spawn(
        "mixer-icon",
        move || {
            platform::apps::get_app_icon(&path, Some(&name), None)
                .ok()
                .flatten()
                .and_then(|png| ui::decode_pixels(&png))
        },
        move |s, pixels, _| {
            let h = hud(s);
            h.icon_requests.remove(&key);
            h.icons.insert(key, pixels);
        },
    );
}
