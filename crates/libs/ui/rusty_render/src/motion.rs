//! Motion and accessibility guardrails for glass: an interruptible spring and
//! the three flags that tame it. Pure math, no clock and no OS access: the
//! host reads its settings, builds [`Flags`] and passes the frame's `dt`.

use crate::scene::Material;

/// Below this distance from the target, and this speed, a spring is at rest.
const REST: f32 = 1e-3;

/// What the user asked of the interface. The host fills it from the OS
/// settings and its own override, so this crate stays free of I/O.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    /// Animations jump to their end instead of travelling.
    pub reduce_motion: bool,
    /// Glass is drawn as an opaque surface.
    pub reduce_transparency: bool,
    /// Glass is drawn as an opaque surface (contrast needs a known backdrop).
    pub high_contrast: bool,
}

impl Flags {
    /// Whether glass must be opaque.
    pub fn opaque(self) -> bool {
        self.reduce_transparency || self.high_contrast
    }
}

impl Material {
    /// This material as the flags allow it: opaque tint, no blur and no
    /// refraction when transparency is reduced or contrast is increased.
    pub fn resolved(self, flags: Flags) -> Material {
        if !flags.opaque() {
            return self;
        }
        Material {
            opacity: 1.0,
            blur: 0.0,
            refraction: 0.0,
            ..self
        }
    }
}

/// A critically damped spring on one value. Each step is the exact solution
/// of the spring's motion, so splitting a span of time into different frames
/// gives the same value up to floating-point rounding and the snap to rest
/// (`REST`), which is applied per step.
///
/// The only no-overshoot guarantee is for a fixed target approached from
/// rest: the value then approaches the target and never passes it. A retarget
/// keeps both position and velocity (no jump), so with a spring already
/// moving, a target just ahead can be crossed once, after which the spring
/// returns without crossing again. This holds even when the target stays
/// fixed after the retarget. Callers that need a hard bound clamp the value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pos: f32,
    vel: f32,
    /// Angular frequency, rad/s: about `4 / settle time`.
    omega: f32,
}

impl Spring {
    /// A spring at rest at `at` that settles in about `settle` seconds.
    pub fn new(at: f32, settle: f32) -> Spring {
        Spring {
            pos: at,
            vel: 0.0,
            omega: 4.0 / settle.max(1e-3),
        }
    }

    /// The current value.
    pub fn value(&self) -> f32 {
        self.pos
    }

    /// Advance by `dt` seconds towards `target`; returns the new value. With
    /// reduced motion it lands on `target` at once.
    pub fn step(&mut self, dt: f32, target: f32, flags: Flags) -> f32 {
        if flags.reduce_motion || !dt.is_finite() {
            return self.snap(target);
        }
        let dt = dt.max(0.0);
        let (x0, v0) = (self.pos - target, self.vel);
        let decay = (-self.omega * dt).exp();
        let c = v0 + self.omega * x0;
        self.pos = target + (x0 + c * dt) * decay;
        self.vel = (v0 - self.omega * c * dt) * decay;
        if (self.pos - target).abs() < REST && self.vel.abs() < REST {
            return self.snap(target);
        }
        self.pos
    }

    fn snap(&mut self, target: f32) -> f32 {
        self.pos = target;
        self.vel = 0.0;
        self.pos
    }

    /// Whether the spring has arrived at `target` and stopped.
    pub fn at_rest(&self, target: f32) -> bool {
        self.pos == target && self.vel == 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREE: Flags = Flags {
        reduce_motion: false,
        reduce_transparency: false,
        high_contrast: false,
    };

    fn run(mut s: Spring, target: f32, frames: u32, dt: f32) -> Spring {
        for _ in 0..frames {
            s.step(dt, target, FREE);
        }
        s
    }

    #[test]
    fn it_arrives_and_stops() {
        let mut s = run(Spring::new(0.0, 0.3), 1.0, 120, 1.0 / 60.0);
        assert!(s.at_rest(1.0), "{s:?}");
        assert_eq!(s.step(0.016, 1.0, FREE), 1.0);
    }

    #[test]
    fn a_retarget_just_ahead_of_a_moving_spring_crosses_once_and_returns() {
        let mut s = run(Spring::new(0.0, 0.4), 1.0, 10, 1.0 / 60.0);
        let target = s.value() + 0.01;
        let mut crossed = false;
        let mut back = false;
        for _ in 0..240 {
            let v = s.step(1.0 / 60.0, target, FREE);
            crossed |= v > target;
            // Once back at or under the target it stays there.
            back |= crossed && v <= target;
            assert!(!back || v <= target, "crossed twice");
        }
        assert!(crossed && s.at_rest(target));
    }

    #[test]
    fn many_moving_retargets_stay_finite_and_settle() {
        let mut s = Spring::new(0.0, 0.3);
        for i in 0..600 {
            let target = ((i / 7) % 5) as f32;
            assert!(s.step(1.0 / 60.0, target, FREE).is_finite());
        }
        for _ in 0..240 {
            s.step(1.0 / 60.0, 2.0, FREE);
        }
        assert!(s.at_rest(2.0));
        let f = Flags {
            reduce_motion: true,
            ..FREE
        };
        assert_eq!(s.step(1.0 / 60.0, 9.0, f), 9.0);
    }

    #[test]
    fn it_never_overshoots() {
        let mut s = Spring::new(0.0, 0.3);
        for _ in 0..200 {
            assert!(s.step(1.0 / 60.0, 1.0, FREE) <= 1.0);
        }
    }

    #[test]
    fn the_same_time_gives_the_same_value_at_any_frame_rate() {
        let a = run(Spring::new(0.0, 0.4), 1.0, 30, 1.0 / 60.0);
        let b = run(Spring::new(0.0, 0.4), 1.0, 60, 1.0 / 120.0);
        let c = run(Spring::new(0.0, 0.4), 1.0, 1, 0.5);
        assert!((a.value() - b.value()).abs() < 1e-4);
        assert!((a.value() - c.value()).abs() < 1e-4);
    }

    #[test]
    fn retargeting_keeps_position_and_velocity() {
        let mut s = run(Spring::new(0.0, 0.4), 1.0, 10, 1.0 / 60.0);
        let (before, vel) = (s.value(), s.vel);
        assert!(vel > 0.0);
        // The next step towards a new target starts where the last one ended.
        let after = s.step(0.0, -1.0, FREE);
        assert!((after - before).abs() < 1e-6);
        assert!((s.vel - vel).abs() < 1e-5);
        // And it carries on the same way before turning round.
        assert!(s.step(1.0 / 60.0, -1.0, FREE) > before - 0.05);
    }

    #[test]
    fn reduced_motion_lands_on_the_target_at_once() {
        let mut s = Spring::new(0.0, 0.4);
        let f = Flags {
            reduce_motion: true,
            ..FREE
        };
        assert_eq!(s.step(1.0 / 60.0, 1.0, f), 1.0);
        assert!(s.at_rest(1.0));
    }

    #[test]
    fn a_bad_dt_is_not_a_jump_to_nan() {
        let mut s = Spring::new(0.0, 0.4);
        assert_eq!(s.step(f32::NAN, 1.0, FREE), 1.0);
        let mut s = Spring::new(0.5, 0.4);
        assert_eq!(s.step(-1.0, 1.0, FREE), 0.5);
    }

    fn glass() -> Material {
        Material {
            tint: 0x4F8CFF,
            opacity: 0.4,
            rim: 0xFFFFFF,
            blur: 12.0,
            refraction: 8.0,
        }
    }

    #[test]
    fn free_flags_leave_the_material_alone() {
        assert_eq!(glass().resolved(FREE), glass());
    }

    #[test]
    fn reduced_transparency_and_contrast_each_force_it_opaque() {
        for f in [
            Flags {
                reduce_transparency: true,
                ..FREE
            },
            Flags {
                high_contrast: true,
                ..FREE
            },
        ] {
            let m = glass().resolved(f);
            assert_eq!((m.opacity, m.blur, m.refraction), (1.0, 0.0, 0.0));
            assert_eq!((m.tint, m.rim), (glass().tint, glass().rim));
        }
    }

    #[test]
    fn reduced_motion_alone_keeps_the_look() {
        let f = Flags {
            reduce_motion: true,
            ..FREE
        };
        assert_eq!(glass().resolved(f), glass());
    }
}
