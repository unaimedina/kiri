//! The System panel (`src/components/SystemPanel.tsx`, `SystemPanel.css`): a quiet grid of
//! metric tiles (processor, memory, storage, network, graphics), sampled once a second only
//! while the panel shows.
use std::time::{Duration, Instant};

use rune::{col, el, row, text, Cx, El, Tx};

use super::style;
use crate::app;
use crate::platform::system::{self, SystemSnapshot};
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;
use crate::t;
use crate::ui::{kiri, IconName};

const SAMPLE: Duration = Duration::from_secs(1);

/// `formatBytes`: binary units, one decimal under 100.
pub fn format_bytes(bytes: u64, digits: usize) -> String {
    if bytes == 0 {
        return "0 B".into();
    }
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024. && unit < UNITS.len() - 1 {
        value /= 1024.;
        unit += 1;
    }
    let places = if unit == 0 || value >= 100. {
        0
    } else {
        digits
    };
    format!("{value:.places$} {}", UNITS[unit])
}

fn format_rate(bytes_per_second: u64) -> String {
    format!("{}/s", format_bytes(bytes_per_second, 1))
}

fn gpu_detail(percent: Option<u32>) -> Option<String> {
    let percent = percent?;
    Some(if percent < 15 {
        t!("notch.system.quiet")
    } else if percent < 60 {
        t!("notch.system.active")
    } else {
        t!("notch.system.busy")
    })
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
    let dash = || "\u{2014}".to_string();
    let tiles = [
        Tile {
            icon: IconName::Cpu,
            label: t!("notch.system.processor"),
            value: snap.map_or_else(dash, |s| format!("{}%", s.cpu_percent)),
            detail: snap.map(|s| {
                crate::i18n::t_count("notch.system.coreCount", i64::from(s.cpu_cores), &[])
            }),
        },
        Tile {
            icon: IconName::MemoryStick,
            label: t!("notch.system.memory"),
            value: snap.map_or_else(dash, |s| format_bytes(s.memory_used_bytes, 1)),
            detail: snap.map(|s| {
                t!(
                    "notch.system.ofTotal",
                    total = format_bytes(s.memory_total_bytes, 1)
                )
            }),
        },
        Tile {
            icon: IconName::HardDrive,
            label: t!("notch.system.storage"),
            value: snap.map_or_else(dash, |s| format_bytes(s.disk_free_bytes, 1)),
            detail: snap.map(|s| {
                t!(
                    "notch.system.freeOfTotal",
                    total = format_bytes(s.disk_total_bytes, 1)
                )
            }),
        },
        Tile {
            icon: IconName::ArrowUpDown,
            label: t!("notch.system.network"),
            value: snap.map_or_else(dash, |s| {
                t!("notch.system.download", value = format_rate(s.net_down_bps))
            }),
            detail: snap.map(|s| t!("notch.system.upload", value = format_rate(s.net_up_bps))),
        },
        Tile {
            icon: IconName::MonitorCog,
            label: t!("notch.system.graphics"),
            value: snap
                .and_then(|s| s.gpu_percent)
                .map_or_else(dash, |g| format!("{g}%")),
            detail: gpu_detail(snap.and_then(|s| s.gpu_percent)),
        },
    ];
    let mut tiles = tiles.into_iter();
    let mut next = || tiles.next().expect("five tiles");
    // The grid: 6 columns, rows 1.12fr / 1fr in 160 px with a 6 px gap.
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
    fn formats_bytes_like_the_web_panel() {
        assert_eq!(format_bytes(0, 1), "0 B");
        assert_eq!(format_bytes(512, 1), "512 B");
        assert_eq!(format_bytes(1536, 1), "1.5 KB");
        assert_eq!(format_bytes(150 * 1024 * 1024, 1), "150 MB");
        assert_eq!(format_bytes(16 * 1024 * 1024 * 1024, 1), "16.0 GB");
        assert_eq!(format_rate(2048), "2.0 KB/s");
    }

    #[test]
    fn graphics_detail_by_load() {
        assert_eq!(gpu_detail(None), None);
        assert_eq!(gpu_detail(Some(5)), Some(t!("notch.system.quiet")));
        assert_eq!(gpu_detail(Some(30)), Some(t!("notch.system.active")));
        assert_eq!(gpu_detail(Some(90)), Some(t!("notch.system.busy")));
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
