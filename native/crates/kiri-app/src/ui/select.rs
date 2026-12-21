//! `.settings-select`: a compact dropdown button. The option list is Windows' native popup
//! menu (`Tx::popup_menu`), so it can leave its window and needs no open state in the shell:
//!
//! ```ignore
//! ui::select(p, "theme-mode", &options, s.settings.theme_mode().as_str(), 80., false,
//!     |_s: &mut Shell, value: &str, _tx: &mut Tx| { let _ = Settings::set("kiri-theme-mode", Some(value)); })
//! ```
use std::rc::Rc;

use rune::{row, text, El, PopupItem, PopupMenu, Tx};

use super::icon_names::IconName;
use super::icons::icon;
use super::{glass, kiri};
use crate::state::theme::{ColorExt, Palette};
use crate::state::Shell;

/// One entry of a [`select`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption {
    pub value: String,
    pub label: String,
    pub disabled: bool,
}

impl SelectOption {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            disabled: false,
        }
    }
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

/// The label shown for `selected` (the first option when nothing matches).
pub fn selected_label(options: &[SelectOption], selected: &str) -> String {
    options
        .iter()
        .find(|o| o.value == selected)
        .or_else(|| options.first())
        .map(|o| o.label.clone())
        .unwrap_or_default()
}

/// The native menu for `options` with `selected` checked.
pub fn popup(options: &[SelectOption], selected: &str) -> PopupMenu {
    let items = options.iter().map(|o| {
        PopupItem::new(o.value.clone(), o.label.clone())
            .enabled(!o.disabled)
            .checked(o.value == selected)
    });
    PopupMenu::new().items(items).selected(selected.to_string())
}

/// A dropdown showing the selected option's label, at least `min_width` px wide (80 in the
/// old app). `on_change(shell, value, tx)` runs when a different option is picked.
pub fn select(
    p: &Palette,
    key: &str,
    options: &[SelectOption],
    selected: &str,
    min_width: f32,
    disabled: bool,
    on_change: impl Fn(&mut Shell, &str, &mut Tx) + 'static,
) -> El {
    let label = selected_label(options, selected);
    let e = row()
        .key(key)
        .role("combobox")
        .min_w(min_width)
        .h(28.)
        .pl(10.)
        .pr(8.)
        .items_center()
        .justify_between()
        .gap(8.)
        .radius(kiri::R_CONTROL)
        .fill(glass::text_mix(p, 0.06))
        .border(1., glass::text_mix(p, 0.10))
        .child(text(label).font(kiri::CAPTION).color(p.text.color()))
        .child(icon(IconName::ChevronDown, 12., p.text_muted.color()));
    if disabled {
        return e.opacity(0.5).disabled(true);
    }
    let menu = popup(options, selected);
    let current = selected.to_string();
    let anchor = key.to_string();
    let on_change = Rc::new(on_change);
    e.hover_fill(glass::text_mix(p, 0.10))
        .cursor(rune::Cursor::Pointer)
        .on_press(move |_: &mut Shell, tx: &mut Tx| {
            let current = current.clone();
            let on_change = on_change.clone();
            tx.popup_menu(
                menu.clone(),
                anchor.as_str(),
                move |s: &mut Shell, pick: Option<&str>, tx: &mut Tx| {
                    if let Some(v) = pick.filter(|v| *v != current) {
                        on_change(s, v, tx);
                    }
                },
            );
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_label_falls_back_to_first() {
        let opts = vec![SelectOption::new("a", "A"), SelectOption::new("b", "B")];
        assert_eq!(selected_label(&opts, "b"), "B");
        assert_eq!(selected_label(&opts, "zz"), "A");
        assert_eq!(selected_label(&[], "zz"), "");
        let menu = popup(&opts, "b");
        assert!(menu.find("b").unwrap().is_checked());
        assert!(!menu.find("a").unwrap().is_checked());
    }
}
