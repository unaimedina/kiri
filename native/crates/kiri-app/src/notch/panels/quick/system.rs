//! The System panel: processor, memory, storage, network and graphics, read once a second
//! while it shows.
use std::time::{Duration, Instant};

use rune::{col, el, row, text, Cx, El, Tx};

use super::style;
use crate::app;
use crate::platform::system::{self, SystemSnapshot};
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::ui::{kiri, IconName};
use crate::{i18n, t};

const SAMPLE: Duration = Duration::from_secs(1);

/// Shown before the first sample, and for what the PC doesn't report.
const UNKNOWN: &str = "\u{2014}";

/// A size in the largest unit that leaves a number, with a decimal while it is short.
fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024. && unit + 1 < UNITS.len() {
        value /= 1024.;
        unit += 1;
    }
    let decimals = usize::from(unit > 0 && value < 100.);
    format!("{value:.decimals$} {}", UNITS[unit])
}

fn format_rate(bytes_per_second: u64) -> String {
    format!("{}/s", format_bytes(bytes_per_second))
}

/// How hard the graphics card works, in a word.
fn load_key(percent: u32) -> &'static str {
    match percent {
        0..15 => "notch.system.quiet",
        15..60 => "notch.system.active",
        _ => "notch.system.busy",
    }
}

/// The System panel's state.
#[derive(Default)]
pub struct System {
    shown: bool,
    pub(super) snapshot: Option<SystemSnapshot>,
    /// A sample is being read.
    sampling: bool,
    next: Option<Instant>,
}

fn st(s: &mut Shell) -> &mut System {
    &mut s.notch.panels.quick.system
}

pub(super) fn set_shown(s: &mut Shell, shown: bool, tx: &mut Tx) {
    st(s).shown = shown;
    if shown {
        st(s).next = Some(Instant::now());
        tx.wake_after(Duration::ZERO);
    } else {
        st(s).next = None;
    }
}

pub(super) fn poll(s: &mut Shell, now: Instant, _: &mut Tx) -> bool {
    let sys = st(s);
    if !sys.shown || sys.sampling || !super::due(&mut sys.next, now) {
        return false;
    }
    sys.sampling = true;
    app::spawn("system-sample", system::snapshot, |s, snapshot, tx| {
        let sys = st(s);
        sys.sampling = false;
        sys.snapshot = Some(snapshot);
        if sys.shown {
            super::arm(&mut sys.next, SAMPLE, tx);
        }
    });
    false
}

struct Tile {
    icon: IconName,
    label: String,
    value: String,
    detail: Option<String>,
}

/// The five tiles, in order; the first two are the large ones.
fn tiles(snap: Option<&SystemSnapshot>) -> [Tile; 5] {
    let tile = |icon, label, reading: Option<(String, Option<String>)>| {
        let (value, detail) = reading.unwrap_or_else(|| (UNKNOWN.to_owned(), None));
        Tile {
            icon,
            label,
            value,
            detail,
        }
    };
    [
        tile(
            IconName::Cpu,
            t!("notch.system.processor"),
            snap.map(|s| {
                let cores = i18n::t_count("notch.system.coreCount", i64::from(s.cpu_cores), &[]);
                (format!("{}%", s.cpu_percent), Some(cores))
            }),
        ),
        tile(
            IconName::MemoryStick,
            t!("notch.system.memory"),
            snap.map(|s| {
                let total = format_bytes(s.memory_total_bytes);
                let detail = t!("notch.system.ofTotal", total = total);
                (format_bytes(s.memory_used_bytes), Some(detail))
            }),
        ),
        tile(
            IconName::HardDrive,
            t!("notch.system.storage"),
            snap.map(|s| {
                let total = format_bytes(s.disk_total_bytes);
                let detail = t!("notch.system.freeOfTotal", total = total);
                (format_bytes(s.disk_free_bytes), Some(detail))
            }),
        ),
        tile(
            IconName::ArrowUpDown,
            t!("notch.system.network"),
            snap.map(|s| {
                let down = t!("notch.system.download", value = format_rate(s.net_down_bps));
                let up = t!("notch.system.upload", value = format_rate(s.net_up_bps));
                (down, Some(up))
            }),
        ),
        tile(
            IconName::MonitorCog,
            t!("notch.system.graphics"),
            snap.and_then(|s| s.gpu_percent)
                .map(|load| (format!("{load}%"), Some(t!(load_key(load))))),
        ),
    ]
}

fn tile(t: Tile, compact: bool, height: f32, p: &Palette) -> El {
    let muted = p.text_muted.color();
    let mut e = col()
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h(height)
        .pt(if compact { 7. } else { 8. })
        .px(if compact { 9. } else { 10. })
        .pb(if compact { 6. } else { 7. })
        .radius(kiri::R_INSET)
        .fill(p.group_bg.color())
        .border(1., p.border.color())
        .clip_rounded(kiri::R_INSET)
        .child(
            row()
                .items_center()
                .gap(5.)
                .min_w(0.)
                .child(style::icon(
                    t.icon,
                    if compact { 10. } else { 11. },
                    p.text_muted
                        .with_alpha(p.text_muted.a as f32 * 0.55)
                        .color(),
                ))
                .child(
                    text(t.label)
                        .font(style::medium(if compact { 9. } else { 9.5 }))
                        .color(muted)
                        .truncate()
                        .shrink()
                        .min_w(0.),
                ),
        )
        .child(el().grow(1.))
        .child(
            text(t.value)
                .font(
                    style::medium(if compact { 15. } else { 20. }).lh(if compact {
                        16.5
                    } else {
                        22.
                    }),
                )
                .color(p.text.color())
                .truncate()
                .pt(3.),
        );
    if let Some(d) = t.detail {
        e = e.child(
            text(d)
                .font(style::regular(if compact { 8. } else { 8.5 }))
                .color(
                    p.text_muted
                        .with_alpha(p.text_muted.a as f32 * 0.65)
                        .color(),
                )
                .truncate()
                .mt(1.),
        );
    }
    e
}

pub(super) fn view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let p = s.palette();
    let snap = s.notch.panels.quick.system.snapshot.as_ref();
    let mut tiles = tiles(snap).into_iter();
    let mut next = || tiles.next().expect("five tiles");
    let (top, bottom) = (81.4, 72.6);
    col()
        .key("system-grid")
        .w_full()
        .h_full()
        .gap(8.)
        .pt(2.)
        .px(12.)
        .pb(10.)
        .child(
            row().items_center().h(20.).px(2.).child(
                text(t!("notch.system.title"))
                    .font(style::medium(12.5))
                    .color(p.text.color()),
            ),
        )
        .child(
            row()
                .gap(6.)
                .child(tile(next(), false, top, p))
                .child(tile(next(), false, top, p)),
        )
        .child(
            row()
                .gap(6.)
                .child(tile(next(), true, bottom, p))
                .child(tile(next(), true, bottom, p))
                .child(tile(next(), true, bottom, p)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notch::panels::quick::test_util::{runtime, shell};

    #[test]
    fn sizes_and_rates() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(150 << 20), "150 MB");
        assert_eq!(format_bytes(16 << 30), "16.0 GB");
        assert_eq!(format_bytes(5000 << 40), "5000 TB");
        assert_eq!(format_rate(2 << 20), "2.0 MB/s");
    }

    #[test]
    fn graphics_load_words() {
        assert_eq!([0, 14].map(load_key), ["notch.system.quiet"; 2]);
        assert_eq!([15, 59].map(load_key), ["notch.system.active"; 2]);
        assert_eq!([60, 100].map(load_key), ["notch.system.busy"; 2]);
    }

    #[test]
    fn unknown_readings_have_a_dash_and_no_detail() {
        let unread = tiles(None);
        assert!(unread
            .iter()
            .all(|t| t.value == UNKNOWN && t.detail.is_none()));
        let no_gpu = tiles(Some(&SystemSnapshot::default()));
        assert_eq!(no_gpu[4].value, UNKNOWN);
        assert!(no_gpu[4].detail.is_none());
    }

    fn panel_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
        view(s, cx)
    }

    #[test]
    fn the_grid_draws_with_and_without_a_sample() {
        let mut rt = runtime(shell(), panel_view, (340., 160.));
        assert!(rt.find("system-grid").is_some());
        rt.state.notch.panels.quick.system.snapshot = Some(SystemSnapshot {
            cpu_percent: 12,
            cpu_cores: 8,
            gpu_percent: Some(40),
            ..Default::default()
        });
        rt.frame(1.0 / 60.0);
        assert!(rt.find("system-grid").is_some());
    }
}
