//! Shared UI: Kiri's design tokens ([`kiri`]), surface styles ([`glass`]), icons
//! ([`icon`], [`IconName`], [`GlyphName`], the mark), and controls as plain functions
//! returning Rune elements ([`controls`], [`select`], [`stepper`], [`color_picker`],
//! [`text_input`], [`release_notes`]). Colours always come from the shell's palette
//! (`s.theme.palette`).
pub mod color_picker;
pub mod controls;
pub mod file_dialog;
pub mod glass;
pub mod glyphs;
mod icon_names;
pub mod icons;
pub mod kiri;
pub mod release_notes;
pub mod select;
pub mod stepper;
pub mod text_input;

pub use color_picker::color_picker;
pub use controls::{
    menu, pill_button, round_button, scroll_list, segmented, slider, toggle, tooltip, MenuEntry,
};
pub use glyphs::GlyphName;
pub use icon_names::{IconName, ICONS};
pub use icons::{decode_pixels, icon, mark, mark_image, AnyIcon, MarkImage, MARK_SVG};
pub use kiri::FONT;
pub use select::{select, SelectOption};
pub use stepper::stepper;
pub use text_input::{field, input};
