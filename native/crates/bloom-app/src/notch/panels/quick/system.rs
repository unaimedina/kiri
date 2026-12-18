//! The System panel (`src/components/SystemPanel.tsx`, `SystemPanel.css`): a quiet grid of
//! metric tiles (processor, memory, storage, network, graphics), sampled once a second
//! only while the panel shows.
use std::time::Duration;

use gpui::{div, prelude::*, rems, Context, FontWeight, SharedString, Task, Window};

use super::{style, watch_shown};
use crate::notch::panels::PanelId;
use crate::platform::system::{self, SystemSnapshot};
use crate::state::theme::{ColorExt, Palette};
use crate::state::Theme;
use crate::t;
use crate::ui::IconName;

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

pub struct SystemPanel {
    snapshot: Option<SystemSnapshot>,
    ticker: Option<Task<()>>,
}

impl SystemPanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        watch_shown(cx, PanelId::System, |this, shown, cx| {
            this.ticker = shown.then(|| {
                cx.spawn(async move |this, cx| loop {
                    let next = cx
                        .background_executor()
                        .spawn(async { system::snapshot() })
                        .await;
                    if this
                        .update(cx, |this, cx| {
                            this.snapshot = Some(next);
                            cx.notify();
                        })
                        .is_err()
                    {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                })
            });
        });
        Self {
            snapshot: None,
            ticker: None,
        }
    }
}

struct Tile {
    icon: IconName,
    label: String,
    value: String,
    detail: Option<String>,
}

fn tile(t: Tile, compact: bool, height: f32, p: &Palette) -> gpui::Div {
    let muted = p.text_muted.hsla();
    div()
        .flex_1()
        .min_w_0()
        .h(rems(height))
        .flex()
        .flex_col()
        .overflow_hidden()
        .pt(rems(if compact { 7. } else { 8. }))
        .px(rems(if compact { 9. } else { 10. }))
        .pb(rems(if compact { 6. } else { 7. }))
        .rounded(rems(crate::ui::kiri::R_INSET))
        .bg(p.group_bg.hsla())
        .border_1()
        .border_color(p.border.hsla())
        .child(
            div()
                .flex()
                .items_center()
                .gap(rems(5.))
                .min_w_0()
                .text_color(muted)
                .child(style::icon(
                    t.icon,
                    if compact { 10. } else { 11. },
                    muted.opacity(0.55),
                ))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(rems(if compact { 9. } else { 9.5 }))
                        .font_weight(FontWeight::MEDIUM)
                        .child(t.label),
                ),
        )
        .child(div().flex_1())
        .child(
            div()
                .pt(rems(3.))
                .truncate()
                .text_size(rems(if compact { 15. } else { 20. }))
                .line_height(rems(if compact { 16.5 } else { 22. }))
                .font_weight(FontWeight::MEDIUM)
                .child(SharedString::from(t.value)),
        )
        .children(t.detail.map(|d| {
            div()
                .mt(rems(1.))
                .truncate()
                .text_size(rems(if compact { 8. } else { 8.5 }))
                .text_color(muted.opacity(0.65))
                .child(d)
        }))
}

impl Render for SystemPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Theme::global(cx).palette;
        let s = self.snapshot.as_ref();
        let dash = || "\u{2014}".to_string();
        let tiles = [
            Tile {
                icon: IconName::Cpu,
                label: t!("notch.system.processor"),
                value: s.map_or_else(dash, |s| format!("{}%", s.cpu_percent)),
                detail: s.map(|s| {
                    crate::i18n::t_count("notch.system.coreCount", i64::from(s.cpu_cores), &[])
                }),
            },
            Tile {
                icon: IconName::MemoryStick,
                label: t!("notch.system.memory"),
                value: s.map_or_else(dash, |s| format_bytes(s.memory_used_bytes, 1)),
                detail: s.map(|s| {
                    t!(
                        "notch.system.ofTotal",
                        total = format_bytes(s.memory_total_bytes, 1)
                    )
                }),
            },
            Tile {
                icon: IconName::HardDrive,
                label: t!("notch.system.storage"),
                value: s.map_or_else(dash, |s| format_bytes(s.disk_free_bytes, 1)),
                detail: s.map(|s| {
                    t!(
                        "notch.system.freeOfTotal",
                        total = format_bytes(s.disk_total_bytes, 1)
                    )
                }),
            },
            Tile {
                icon: IconName::ArrowUpDown,
                label: t!("notch.system.network"),
                value: s.map_or_else(dash, |s| {
                    t!("notch.system.download", value = format_rate(s.net_down_bps))
                }),
                detail: s.map(|s| t!("notch.system.upload", value = format_rate(s.net_up_bps))),
            },
            Tile {
                icon: IconName::MonitorCog,
                label: t!("notch.system.graphics"),
                value: s
                    .and_then(|s| s.gpu_percent)
                    .map_or_else(dash, |g| format!("{g}%")),
                detail: gpu_detail(s.and_then(|s| s.gpu_percent)),
            },
        ];
        let mut tiles = tiles.into_iter();
        let mut next = || tiles.next().expect("five tiles");
        // The grid: 6 columns, rows 1.12fr / 1fr in 160px with a 6px gap.
        let (top, bottom) = (81.4, 72.6);
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(rems(8.))
            .pt(rems(2.))
            .px(rems(12.))
            .pb(rems(10.))
            .text_color(p.text.hsla())
            .text_size(rems(11.))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(rems(20.))
                    .px(rems(2.))
                    .text_size(rems(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .child(t!("notch.system.title")),
            )
            .child(
                div()
                    .flex()
                    .gap(rems(6.))
                    .child(tile(next(), false, top, &p))
                    .child(tile(next(), false, top, &p)),
            )
            .child(
                div()
                    .flex()
                    .gap(rems(6.))
                    .child(tile(next(), true, bottom, &p))
                    .child(tile(next(), true, bottom, &p))
                    .child(tile(next(), true, bottom, &p)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
