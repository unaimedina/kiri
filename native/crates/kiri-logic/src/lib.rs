//! Pure Kiri logic shared by the native UI. No Win32, no GPUI, no I/O.
//!
//! Ported from the TypeScript frontend with its `scripts/*.test.ts` cases.

pub mod agent_alerts;
pub mod battery_tooltip;
pub mod devices;
pub mod dock_apps;
pub mod dock_extras;
pub mod dock_items;
pub mod dock_layout;
pub mod dock_menu;
pub mod edge_contour;
pub mod js;
pub mod message;
pub mod notch_hover;
pub mod onboarding_state;
pub mod pending_saves;
pub mod release_notes;
pub mod reorder;
pub mod run_dialog;
pub mod shortcuts;
pub mod start_menu;
pub mod theme;
pub mod window_region;

pub use message::{Arg, Message};
