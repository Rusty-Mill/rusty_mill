//! Stable state hashing (`RB-SIM-001-FR-001`): FNV-1a 64-bit over little-endian bytes. Chosen over
//! `DefaultHasher` because that is not stable across Rust releases or processes. Floats go in as
//! their bits, so `0.0` and `-0.0` differ and a NaN equals only the same payload.
//!
//! The byte layout of [`frame_hash`] is frozen by its test vector: changing it is a spec change.

use crate::{BallState, CarState, ControllerInput, PhysicsFrame, Quat, Vec3};

const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const PRIME: u64 = 0x0000_0100_0000_01b3;

/// An FNV-1a 64-bit accumulator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Fnv {
        Fnv(OFFSET)
    }
}

impl Fnv {
    pub fn bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(PRIME);
        }
    }

    pub fn u8(&mut self, v: u8) {
        self.bytes(&[v]);
    }

    pub fn u32(&mut self, v: u32) {
        self.bytes(&v.to_le_bytes());
    }

    pub fn u64(&mut self, v: u64) {
        self.bytes(&v.to_le_bytes());
    }

    pub fn f32(&mut self, v: f32) {
        self.u32(v.to_bits());
    }

    pub fn vec3(&mut self, v: Vec3) {
        [v.x, v.y, v.z].into_iter().for_each(|c| self.f32(c));
    }

    pub fn quat(&mut self, q: Quat) {
        [q.x, q.y, q.z, q.w].into_iter().for_each(|c| self.f32(c));
    }

    pub fn finish(&self) -> u64 {
        self.0
    }

    fn axis(&mut self, a: Option<f32>) {
        match a {
            None => self.u8(0),
            Some(a) => {
                self.u8(1);
                self.f32(a);
            }
        }
    }

    fn input(&mut self, input: Option<ControllerInput>) {
        let Some(i) = input else {
            return self.u8(0);
        };
        self.u8(1);
        self.f32(i.throttle);
        self.f32(i.steer);
        self.axis(i.pitch);
        self.axis(i.yaw);
        self.axis(i.roll);
        [i.jump, i.boost, i.handbrake]
            .into_iter()
            .for_each(|b| self.u8(u8::from(b)));
    }

    /// The ball: position, rotation, velocity, angular velocity.
    pub fn ball(&mut self, ball: &BallState) {
        self.vec3(ball.position);
        self.quat(ball.rotation);
        self.vec3(ball.velocity);
        self.vec3(ball.angular_velocity);
    }

    /// One car: id, position, rotation, velocity, angular velocity, boost, input.
    pub fn car(&mut self, car: &CarState) {
        self.u32(car.player_id);
        self.vec3(car.position);
        self.quat(car.rotation);
        self.vec3(car.velocity);
        self.vec3(car.angular_velocity);
        self.f32(car.boost_amount);
        self.input(car.input);
    }
}

/// The hash of one value written by `write`, on a fresh accumulator.
fn section(write: impl FnOnce(&mut Fnv)) -> u64 {
    let mut h = Fnv::default();
    write(&mut h);
    h.finish()
}

/// Hash of the ball alone, for divergence reports (`RB-SIM-001-FR-011`).
pub fn ball_hash(ball: &BallState) -> u64 {
    section(|h| h.ball(ball))
}

/// Hash of one car alone, for divergence reports.
pub fn car_hash(car: &CarState) -> u64 {
    section(|h| h.car(car))
}

/// The state hash of an observation (`RB-SIM-001-FR-001`): timestamp, ball, car count, each car in
/// `Vec` order. Pure and total.
pub fn frame_hash(frame: &PhysicsFrame) -> u64 {
    section(|h| {
        h.f32(frame.timestamp_secs);
        h.ball(&frame.ball);
        h.u32(frame.cars.len() as u32);
        frame.cars.iter().for_each(|car| h.car(car));
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const VECTOR: u64 = 0x12e8_2e8e_0909_7926;

    fn frame() -> PhysicsFrame {
        let v = |x: f32| Vec3::new(x, x + 1.0, x + 2.0);
        let q = |x: f32| Quat {
            x,
            y: 0.0,
            z: 0.0,
            w: 1.0,
        };
        let input = ControllerInput {
            throttle: 1.0,
            steer: -0.5,
            pitch: Some(0.25),
            yaw: None,
            roll: Some(-1.0),
            jump: true,
            boost: false,
            handbrake: true,
        };
        let car = |id: u32, x: f32, input| CarState {
            player_id: id,
            position: v(x),
            rotation: q(0.5),
            velocity: v(x * 2.0),
            angular_velocity: v(-x),
            boost_amount: 33.3,
            input,
        };
        PhysicsFrame {
            timestamp_secs: 1.5,
            ball: BallState {
                position: v(10.0),
                rotation: q(0.125),
                velocity: v(20.0),
                angular_velocity: v(30.0),
            },
            cars: vec![car(0, 1.0, Some(input)), car(1, 2.0, None)],
        }
    }

    #[test]
    fn fnv1a_matches_the_published_vectors() {
        let hash = |s: &str| {
            let mut h = Fnv::default();
            h.bytes(s.as_bytes());
            h.finish()
        };
        assert_eq!(hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(hash("a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(hash("foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn frame_hash_is_frozen_by_a_hand_computed_vector() {
        // Computed by an independent implementation (python, struct.pack '<f' per field).
        assert_eq!(frame_hash(&frame()), VECTOR);
    }

    #[test]
    fn same_frame_same_hash() {
        assert_eq!(frame_hash(&frame()), frame_hash(&frame()));
    }

    fn bump(x: f32) -> f32 {
        f32::from_bits(x.to_bits() + 1)
    }

    #[test]
    fn one_ulp_in_any_field_changes_the_hash() {
        let base = frame_hash(&frame());
        type Edit = fn(&mut PhysicsFrame);
        let edits: [(&str, Edit); 14] = [
            ("timestamp", |f| f.timestamp_secs = bump(f.timestamp_secs)),
            ("ball position", |f| {
                f.ball.position.z = bump(f.ball.position.z)
            }),
            ("ball rotation", |f| {
                f.ball.rotation.w = bump(f.ball.rotation.w)
            }),
            ("ball velocity", |f| {
                f.ball.velocity.x = bump(f.ball.velocity.x)
            }),
            ("ball spin", |f| {
                f.ball.angular_velocity.y = bump(f.ball.angular_velocity.y)
            }),
            ("player id", |f| f.cars[0].player_id += 1),
            ("car position", |f| {
                f.cars[1].position.x = bump(f.cars[1].position.x)
            }),
            ("car rotation", |f| {
                f.cars[1].rotation.x = bump(f.cars[1].rotation.x)
            }),
            ("car velocity", |f| {
                f.cars[0].velocity.z = bump(f.cars[0].velocity.z)
            }),
            ("car spin", |f| {
                f.cars[0].angular_velocity.x = bump(f.cars[0].angular_velocity.x)
            }),
            ("boost", |f| {
                f.cars[0].boost_amount = bump(f.cars[0].boost_amount)
            }),
            ("input steer", |f| {
                if let Some(i) = f.cars[0].input.as_mut() {
                    i.steer = bump(i.steer);
                }
            }),
            ("input axis presence", |f| {
                if let Some(i) = f.cars[0].input.as_mut() {
                    i.yaw = Some(0.0);
                }
            }),
            ("input button", |f| {
                if let Some(i) = f.cars[0].input.as_mut() {
                    i.boost = true;
                }
            }),
        ];
        for (name, edit) in edits {
            let mut f = frame();
            edit(&mut f);
            assert_ne!(frame_hash(&f), base, "{name}");
        }
    }

    #[test]
    fn car_order_and_count_matter() {
        let base = frame_hash(&frame());
        let mut swapped = frame();
        swapped.cars.swap(0, 1);
        assert_ne!(frame_hash(&swapped), base);
        let mut fewer = frame();
        fewer.cars.pop();
        assert_ne!(frame_hash(&fewer), base);
    }

    #[test]
    fn negative_zero_differs_from_zero() {
        let mut f = frame();
        f.ball.position.x = 0.0;
        let zero = frame_hash(&f);
        f.ball.position.x = -0.0;
        assert_ne!(frame_hash(&f), zero);
    }

    #[test]
    fn sections_differ_from_each_other() {
        let f = frame();
        assert_ne!(ball_hash(&f.ball), car_hash(&f.cars[0]));
        assert_ne!(car_hash(&f.cars[0]), car_hash(&f.cars[1]));
    }
}
