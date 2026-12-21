//! Kiri's motion tokens as Rune values ([`motion`]), and a small spring + tween engine for
//! the few values Kiri needs as numbers while they move (window regions and frames that
//! follow an animated shape). Element motion itself is Rune's (`El::motion`, transitions).
//!
//! Everything is target-based: calling `set_target` mid-flight keeps the current value and
//! velocity, so interruptions retarget smoothly. Drive it from a feature's `poll`:
//!
//! ```ignore
//! let dt = s.notch.clock.tick();              // FrameClock
//! let moving = s.notch.width.step(dt);        // SpringValue / Tween / SpringRect
//! if moving { tx.wake_after(Duration::from_millis(16)); }
//! ```
use std::time::{Duration, Instant};

/// framer-motion style spring parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringConfig {
    pub stiffness: f32,
    pub damping: f32,
    pub mass: f32,
    /// Settles when |velocity| is below this (units/s)…
    pub rest_speed: f32,
    /// …and |target - value| below this (units).
    pub rest_delta: f32,
}

impl SpringConfig {
    pub const fn new(stiffness: f32, damping: f32, mass: f32) -> Self {
        Self {
            stiffness,
            damping,
            mass,
            rest_speed: 0.5,
            rest_delta: 0.25,
        }
    }
    /// For 0..1 quantities such as opacity or progress.
    pub const fn unit(self) -> Self {
        Self {
            rest_speed: 0.01,
            rest_delta: 0.001,
            ..self
        }
    }
    /// Geometry that follows the pointer or content: critically damped, no overshoot.
    pub const SNAPPY: Self = Self::new(400.0, 40.0, 1.0);
    /// Softer, still critically damped.
    pub const GENTLE: Self = Self::new(260.0, 33.0, 1.0);
    /// Fast with no overshoot.
    pub const STIFF: Self = Self::new(600.0, 50.0, 1.0);
    /// [`motion::SETTLE`] for the engine.
    pub const SETTLE: Self = Self::new(400.0, 40.0, 1.0);
    /// [`motion::SETTLE_FAST`] for the engine.
    pub const SETTLE_FAST: Self = Self::new(900.0, 60.0, 1.0);

    /// Whether this spring settles without overshooting (damping ≥ 2·√(k·m)).
    pub fn is_critically_damped(&self) -> bool {
        self.damping + 0.5 >= 2.0 * (self.stiffness * self.mass).sqrt()
    }
}

impl Default for SpringConfig {
    fn default() -> Self {
        Self::SNAPPY
    }
}

/// A single damped spring.
#[derive(Clone, Debug, PartialEq)]
pub struct SpringValue {
    value: f32,
    velocity: f32,
    target: f32,
    pub config: SpringConfig,
}

const SUBSTEP: f32 = 1.0 / 240.0;

impl SpringValue {
    pub fn new(value: f32, config: SpringConfig) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            config,
        }
    }
    pub fn value(&self) -> f32 {
        self.value
    }
    pub fn target(&self) -> f32 {
        self.target
    }
    pub fn velocity(&self) -> f32 {
        self.velocity
    }
    /// Retargets, keeping current value and velocity.
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }
    /// Jumps to `value` with no motion.
    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }
    pub fn is_settled(&self) -> bool {
        self.value == self.target && self.velocity == 0.0
    }
    /// Advances by `dt` seconds; returns true while still moving.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.is_settled() {
            return false;
        }
        let c = self.config;
        let mut remaining = dt.clamp(0.0, 0.1);
        while remaining > 0.0 {
            let h = remaining.min(SUBSTEP);
            let force = -c.stiffness * (self.value - self.target) - c.damping * self.velocity;
            self.velocity += force / c.mass.max(0.001) * h;
            self.value += self.velocity * h;
            remaining -= h;
        }
        if self.velocity.abs() < c.rest_speed && (self.target - self.value).abs() < c.rest_delta {
            self.snap(self.target);
            return false;
        }
        true
    }
}

/// Timing curves for tweens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Easing {
    Linear,
    /// `cubic-bezier(x1, y1, x2, y2)` as in CSS.
    CubicBezier(f32, f32, f32, f32),
}

impl Easing {
    pub const EASE: Self = Self::CubicBezier(0.25, 0.1, 0.25, 1.0);
    pub const EASE_OUT: Self = Self::CubicBezier(0.0, 0.0, 0.58, 1.0);
    pub const EASE_IN_OUT: Self = Self::CubicBezier(0.42, 0.0, 0.58, 1.0);
    /// Kiri's one curve, `cubic-bezier(0.22, 1, 0.36, 1)`: quick start, long quiet settle.
    pub const KIRI: Self = Self::CubicBezier(0.22, 1.0, 0.36, 1.0);

    /// Eased progress for linear progress `t` in 0..=1.
    pub fn apply(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::CubicBezier(x1, y1, x2, y2) => {
                let bez = |a: f32, b: f32, s: f32| {
                    let u = 1.0 - s;
                    3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
                };
                let dbez = |a: f32, b: f32, s: f32| {
                    let u = 1.0 - s;
                    3.0 * u * u * a + 6.0 * u * s * (b - a) + 3.0 * s * s * (1.0 - b)
                };
                // Newton, falling back to bisection.
                let mut s = t;
                for _ in 0..8 {
                    let err = bez(x1, x2, s) - t;
                    if err.abs() < 1e-5 {
                        return bez(y1, y2, s);
                    }
                    let d = dbez(x1, x2, s);
                    if d.abs() < 1e-6 {
                        break;
                    }
                    s = (s - err / d).clamp(0.0, 1.0);
                }
                let (mut lo, mut hi) = (0.0f32, 1.0f32);
                s = t;
                for _ in 0..30 {
                    let x = bez(x1, x2, s);
                    if (x - t).abs() < 1e-5 {
                        break;
                    }
                    if x < t {
                        lo = s;
                    } else {
                        hi = s;
                    }
                    s = (lo + hi) / 2.0;
                }
                bez(y1, y2, s)
            }
        }
    }
}

/// A duration-based tween; retargeting restarts from the current value.
#[derive(Clone, Debug, PartialEq)]
pub struct Tween {
    from: f32,
    to: f32,
    elapsed: f32,
    duration: f32,
    pub easing: Easing,
}

impl Tween {
    pub fn new(value: f32, duration: Duration, easing: Easing) -> Self {
        let d = duration.as_secs_f32();
        Self {
            from: value,
            to: value,
            elapsed: d,
            duration: d,
            easing,
        }
    }
    pub fn value(&self) -> f32 {
        if self.duration <= 0.0 {
            return self.to;
        }
        let p = self.easing.apply(self.elapsed / self.duration);
        self.from + (self.to - self.from) * p
    }
    pub fn target(&self) -> f32 {
        self.to
    }
    pub fn set_target(&mut self, to: f32) {
        if to == self.to {
            return;
        }
        self.from = self.value();
        self.to = to;
        self.elapsed = 0.0;
    }
    pub fn snap(&mut self, value: f32) {
        self.from = value;
        self.to = value;
        self.elapsed = self.duration;
    }
    pub fn is_settled(&self) -> bool {
        self.elapsed >= self.duration
    }
    pub fn step(&mut self, dt: f32) -> bool {
        if self.is_settled() {
            return false;
        }
        self.elapsed = (self.elapsed + dt.max(0.0)).min(self.duration);
        !self.is_settled()
    }
}

/// Position + size springs, e.g. a notch pill morph or a window rect.
#[derive(Clone, Debug, PartialEq)]
pub struct SpringRect {
    pub x: SpringValue,
    pub y: SpringValue,
    pub w: SpringValue,
    pub h: SpringValue,
}

impl SpringRect {
    pub fn new(x: f32, y: f32, w: f32, h: f32, config: SpringConfig) -> Self {
        Self {
            x: SpringValue::new(x, config),
            y: SpringValue::new(y, config),
            w: SpringValue::new(w, config),
            h: SpringValue::new(h, config),
        }
    }
    pub fn set_target(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.x.set_target(x);
        self.y.set_target(y);
        self.w.set_target(w);
        self.h.set_target(h);
    }
    pub fn snap(&mut self, x: f32, y: f32, w: f32, h: f32) {
        self.x.snap(x);
        self.y.snap(y);
        self.w.snap(w);
        self.h.snap(h);
    }
    /// `(x, y, w, h)`.
    pub fn value(&self) -> (f32, f32, f32, f32) {
        (
            self.x.value(),
            self.y.value(),
            self.w.value(),
            self.h.value(),
        )
    }
    pub fn step(&mut self, dt: f32) -> bool {
        // Non-short-circuiting: every axis must advance.
        let a = self.x.step(dt);
        let b = self.y.step(dt);
        let c = self.w.step(dt);
        let d = self.h.step(dt);
        a | b | c | d
    }
    pub fn is_settled(&self) -> bool {
        self.x.is_settled() && self.y.is_settled() && self.w.is_settled() && self.h.is_settled()
    }
}

/// Measures frame deltas for a view. The first tick after idling returns a nominal 1/60 s
/// so animations don't jump after a pause.
#[derive(Clone, Debug, Default)]
pub struct FrameClock {
    last: Option<Instant>,
}

impl FrameClock {
    pub fn new() -> Self {
        Self::default()
    }
    /// Seconds since the previous tick (clamped to 0..=0.05).
    pub fn tick(&mut self) -> f32 {
        let now = Instant::now();
        let dt = match self.last {
            Some(prev) => (now - prev).as_secs_f32().min(0.05),
            None => 1.0 / 60.0,
        };
        self.last = Some(now);
        dt
    }
    /// Call when animations settle so the next start uses a nominal delta.
    pub fn idle(&mut self) {
        self.last = None;
    }
}

/// Kiri's motion tokens: one curve (`cubic-bezier(0.22, 1, 0.36, 1)`), three durations and
/// two critically damped springs. Motion explains where something comes from (the notch
/// opening from its tab, the dock rising from its edge, a menu rising a few px from where it
/// opens); nothing loops, bounces or wobbles for decoration.
///
/// The constants are Rune values: pass them to `El::motion` / `El::transition_motion` /
/// `El::hover_motion` / `Tx::motion` / `Tx::motion_curve` / `WindowHandle::set_frame`. Use
/// [`motion::dur`] for timers. The hand-written engine in this module (`SpringValue`,
/// `Tween`, `SpringRect`) is for values Kiri needs as numbers while they move (window regions
/// and window frames that follow an animated shape); its configs are
/// [`SpringConfig::SETTLE`] and [`SpringConfig::SETTLE_FAST`].
pub mod motion {
    use rune::{Curve, Easing, Spring};

    /// The curve every tween uses (`Easing::KIRI` of the engine).
    pub const EASE: Easing = Easing::cubic(0.22, 1.0, 0.36, 1.0);
    /// Hover, press, toggles, content cross-fades.
    pub const FEEDBACK: Curve = Curve::tween(0.150, EASE);
    /// Menus, popovers, tooltips, HUDs.
    pub const MENU: Curve = Curve::tween(0.200, EASE);
    /// Surfaces entering or changing shape.
    pub const ENTER: Curve = Curve::tween(0.320, EASE);
    /// How far a menu or popup rises as it enters (px).
    pub const RISE: f32 = 8.;
    /// Geometry that can be retargeted mid-flight (size/position): critically damped
    /// (stiffness 400, damping 40, mass 1).
    pub const SETTLE: Spring = Spring::from_omega_zeta(20.0, 1.0);
    /// A quicker settle for small things (radius, indicators): stiffness 900, damping 60.
    pub const SETTLE_FAST: Spring = Spring::from_omega_zeta(30.0, 1.0);

    /// The three durations, for timers (`Tx::wake_after`) and the engine's `Tween`.
    pub mod dur {
        use std::time::Duration;

        pub const FEEDBACK: Duration = Duration::from_millis(150);
        pub const MENU: Duration = Duration::from_millis(200);
        pub const ENTER: Duration = Duration::from_millis(320);
    }
}

/// Linear interpolation helper.
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(s: &mut SpringValue, secs: f32) -> (f32, f32) {
        let mut max = s.value();
        let mut t = 0.0;
        while t < secs {
            s.step(1.0 / 60.0);
            max = max.max(s.value());
            t += 1.0 / 60.0;
        }
        (s.value(), max)
    }

    #[test]
    fn spring_settles_on_target() {
        let mut s = SpringValue::new(0.0, SpringConfig::SNAPPY);
        s.set_target(100.0);
        assert!(s.step(1.0 / 60.0));
        let (v, _) = run(&mut s, 2.0);
        assert_eq!(v, 100.0);
        assert!(s.is_settled());
        assert!(!s.step(1.0 / 60.0));
    }

    #[test]
    fn underdamped_spring_overshoots_critically_damped_does_not() {
        let mut bouncy = SpringValue::new(0.0, SpringConfig::new(300.0, 10.0, 1.0));
        bouncy.set_target(100.0);
        assert!(run(&mut bouncy, 2.0).1 > 100.5);
        // Critical damping: c = 2*sqrt(k*m).
        let mut stiff = SpringValue::new(0.0, SpringConfig::new(400.0, 40.0, 1.0));
        stiff.set_target(100.0);
        assert!(run(&mut stiff, 2.0).1 <= 100.0 + 1e-3);
    }

    #[test]
    fn retarget_keeps_velocity() {
        let mut s = SpringValue::new(0.0, SpringConfig::SNAPPY);
        s.set_target(100.0);
        for _ in 0..6 {
            s.step(1.0 / 60.0);
        }
        let (v, vel) = (s.value(), s.velocity());
        assert!(vel > 0.0);
        s.set_target(0.0);
        // Value is continuous and momentum carries it forward one more frame.
        assert_eq!(s.value(), v);
        s.step(1.0 / 120.0);
        assert!(s.value() > v);
        run(&mut s, 3.0);
        assert_eq!(s.value(), 0.0);
    }

    #[test]
    fn large_dt_is_stable() {
        let mut s = SpringValue::new(0.0, SpringConfig::STIFF);
        s.set_target(1.0e4);
        for _ in 0..100 {
            s.step(1.0);
        }
        assert!(s.value().is_finite());
        assert_eq!(s.value(), 1.0e4);
    }

    #[test]
    fn easing_curves() {
        for e in [
            Easing::Linear,
            Easing::EASE,
            Easing::EASE_IN_OUT,
            Easing::KIRI,
        ] {
            assert!((e.apply(0.0)).abs() < 1e-4);
            assert!((e.apply(1.0) - 1.0).abs() < 1e-4);
            let mut prev = 0.0;
            for i in 1..=20 {
                let v = e.apply(i as f32 / 20.0);
                assert!(v + 1e-4 >= prev, "{e:?} not monotonic");
                prev = v;
            }
        }
        assert!((Easing::EASE_IN_OUT.apply(0.5) - 0.5).abs() < 1e-3);
        assert!(Easing::KIRI.apply(0.25) > 0.5);
    }

    #[test]
    fn kiri_springs_do_not_bounce() {
        for c in [
            SpringConfig::SNAPPY,
            SpringConfig::GENTLE,
            SpringConfig::STIFF,
            SpringConfig::SETTLE,
            SpringConfig::SETTLE_FAST,
        ] {
            assert!(c.is_critically_damped(), "{c:?}");
            let mut s = SpringValue::new(0.0, c);
            s.set_target(100.0);
            assert!(run(&mut s, 2.0).1 <= 100.0 + 1e-3, "{c:?} overshoots");
        }
    }

    #[test]
    fn rune_tokens_match_the_engine() {
        assert_eq!(
            motion::SETTLE,
            rune::Spring::from_stiffness_damping(400.0, 40.0, 1.0)
        );
        assert_eq!(motion::dur::MENU.as_secs_f32(), 0.2);
    }

    #[test]
    fn tween_retargets_from_current_value() {
        let mut t = Tween::new(0.0, Duration::from_millis(200), Easing::Linear);
        assert!(t.is_settled());
        t.set_target(100.0);
        t.step(0.1);
        assert!((t.value() - 50.0).abs() < 1e-3);
        t.set_target(0.0);
        assert!((t.value() - 50.0).abs() < 1e-3);
        t.step(0.1);
        assert!((t.value() - 25.0).abs() < 1e-3);
        assert!(!t.step(0.2));
        assert_eq!(t.value(), 0.0);
    }

    #[test]
    fn spring_rect_moves_all_axes() {
        let mut r = SpringRect::new(0.0, 0.0, 10.0, 10.0, SpringConfig::SNAPPY);
        r.set_target(5.0, 5.0, 100.0, 40.0);
        let mut n = 0;
        while r.step(1.0 / 60.0) {
            n += 1;
            assert!(n < 600);
        }
        assert_eq!(r.value(), (5.0, 5.0, 100.0, 40.0));
    }
}
