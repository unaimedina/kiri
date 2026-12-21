//! Odometer-style text (the `RollDigit` of src/App.tsx): when a character changes, the old
//! one rolls up and out while the new one rolls in from below (0.4 s, Kiri's curve).
//! Characters are matched from the right, so digits keep their slot when the text grows
//! (`9:59` → `10:00`). Reusable by the timer.
//!
//! The roll is driven by hand from a poll ([`RollText::step`]): the text changes from a timer,
//! and Rune only animates commits an input caused.
use std::time::Duration;

use rune::{el, row, text, Anim, El, TextStyle};

use crate::anim::{Easing, Tween};

const DURATION: Duration = Duration::from_millis(400);
const EASE: Easing = Easing::KIRI;
/// How far a character travels, as a share of the line height.
const TRAVEL: f32 = 0.72;

#[derive(Clone, Debug)]
struct Slot {
    current: char,
    previous: Option<char>,
    /// 0 → 1 as the change rolls in.
    progress: Tween,
}

/// The state of a rolling text; keep it in the state, [`RollText::set`] it from a poll and
/// [`RollText::step`] it every frame while it moves.
#[derive(Clone, Debug, Default)]
pub struct RollText {
    slots: Vec<Slot>,
}

impl RollText {
    pub fn new(text: &str) -> Self {
        let mut r = Self::default();
        r.snap(text);
        r
    }

    /// Shows `text` at once, without rolling.
    pub fn snap(&mut self, text: &str) {
        self.slots = text
            .chars()
            .map(|c| Slot {
                current: c,
                previous: None,
                progress: Tween::new(1., DURATION, EASE),
            })
            .collect();
    }

    pub fn text(&self) -> String {
        self.slots.iter().map(|s| s.current).collect()
    }

    /// Rolls the characters that differ from the current text.
    pub fn set(&mut self, text: &str) {
        if self.text() == text {
            return;
        }
        let new: Vec<char> = text.chars().collect();
        let old = std::mem::take(&mut self.slots);
        let offset = new.len() as isize - old.len() as isize;
        self.slots = new
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                let j = i as isize - offset;
                match (j >= 0).then(|| old.get(j as usize)).flatten() {
                    Some(slot) if slot.current == c => slot.clone(),
                    Some(slot) => {
                        let mut progress = Tween::new(0., DURATION, EASE);
                        progress.set_target(1.);
                        Slot {
                            current: c,
                            previous: Some(slot.current),
                            progress,
                        }
                    }
                    None => Slot {
                        current: c,
                        previous: None,
                        progress: Tween::new(1., DURATION, EASE),
                    },
                }
            })
            .collect();
    }

    /// Advances the animations; true while any character is still rolling.
    pub fn step(&mut self, dt: f32) -> bool {
        let mut moving = false;
        for slot in &mut self.slots {
            if slot.progress.step(dt) {
                moving = true;
            } else if slot.previous.is_some() && slot.progress.is_settled() {
                slot.previous = None;
            }
        }
        moving
    }

    /// The text as one row of glyph boxes, `line_height` px tall, in `font` and `color`.
    pub fn element(&self, key: &str, line_height: f32, font: TextStyle, color: rune::Color) -> El {
        let lh = line_height;
        let glyph = |c: char| text(c.to_string()).font(font).color(color);
        row()
            .key(key)
            .items_center()
            .h(lh)
            .clip_y()
            .children(self.slots.iter().enumerate().map(|(i, slot)| {
                let t = slot.progress.value().clamp(0., 1.);
                let mut cell = el().key(format!("{key}/{i}")).h(lh).items_center().child(
                    glyph(slot.current)
                        .offset(0., lh * TRAVEL * (1. - t))
                        .opacity(t)
                        .offset_motion(Anim::INSTANT)
                        .opacity_motion(Anim::INSTANT),
                );
                if let Some(prev) = slot.previous.filter(|_| t < 1.) {
                    cell = cell.child(
                        el().absolute(0., 0.)
                            .h(lh)
                            .items_center()
                            .offset(0., -lh * TRAVEL * t)
                            .opacity(1. - t)
                            .offset_motion(Anim::INSTANT)
                            .opacity_motion(Anim::INSTANT)
                            .child(glyph(prev)),
                    );
                }
                cell
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolls_only_changed_characters_matched_from_the_right() {
        let mut r = RollText::new("9:59");
        r.set("10:00");
        assert_eq!(r.text(), "10:00");
        let rolling: Vec<bool> = r.slots.iter().map(|s| s.previous.is_some()).collect();
        // '1' is new (no previous), '0' replaced '9', ':' kept, '0' '0' replaced '5' '9'.
        assert_eq!(rolling, vec![false, true, false, true, true]);
        while r.step(0.05) {}
        assert!(r.slots.iter().all(|s| s.previous.is_none()));
    }

    #[test]
    fn setting_the_same_text_keeps_the_roll() {
        let mut r = RollText::new("10:00");
        r.set("10:01");
        r.step(0.1);
        r.set("10:01");
        assert!(r.slots[4].previous.is_some());
    }
}
