//! Rigid body types: `RigidBody` (dynamic, either sphere- or box-shaped)
//! and `StaticPlane` (immovable). A single `RigidBody` type serves both
//! the ball (sphere) and car (box) — matching Bullet's own architecture,
//! where one `btRigidBody` class carries a polymorphic `btCollisionShape`
//! rather than a separate rigid-body type per shape (see `Shape`). This
//! only became necessary once a second shape (the car box,
//! `RB-PHYSICS-001-FR-004`) existed: v0's sphere-only scope got away with
//! a scalar inverse inertia because a sphere's inertia is isotropic; a
//! box's isn't, so `RigidBody` carries a general 3x3 inverse inertia
//! tensor (`Mat3`) instead — see `update_inertia_tensor`.
//!
//! World convention: +Z is up, matching Unreal Engine (which Rocket League
//! runs on) rather than the +Y-up convention common in some other engines.

use crate::mat3::Mat3;
use rb_domain::{Quat, Vec3};

/// The local-frame collision geometry a `RigidBody` carries — just enough
/// to compute a local inertia tensor (`local_inertia`) and narrow-phase
/// contacts (see `collision.rs`). Sphere and box are the only two shapes
/// any recorded Rocket League match needs (ball, car).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Sphere {
        radius: f32,
    },
    /// `half_extents` are the box's half-widths along its own local X/Y/Z
    /// axes — matching `btBoxShape`'s convention (its constructor also
    /// takes half-extents, not full dimensions).
    Box {
        half_extents: Vec3,
    },
}

impl Shape {
    /// The diagonal of the local-frame inertia tensor (off-diagonal terms
    /// are zero for both shapes about their own center of mass, by
    /// symmetry) — port of `btSphereShape::calculateLocalInertia` /
    /// `btBoxShape::calculateLocalInertia`. `RB-PHYSICS-001-FR-046` fetched
    /// and read both reference functions directly (`btSphereShape.cpp`/
    /// `btBoxShape.cpp`) and confirmed both formulas byte-for-byte,
    /// including axis ordering: real Bullet's box inertia divides
    /// `mass / 12` into `ly^2 + lz^2` for x, `lx^2 + lz^2` for y, and
    /// `lx^2 + ly^2` for z, exactly matching this port's own ordering
    /// below.
    fn local_inertia(&self, mass: f32) -> Vec3 {
        match *self {
            Shape::Sphere { radius } => {
                // I = 2/5 m r^2 for a solid sphere, same for all three axes.
                let i = 0.4 * mass * radius * radius;
                Vec3::new(i, i, i)
            }
            Shape::Box { half_extents } => {
                // I = m/12 * (full_dimension_a^2 + full_dimension_b^2) per
                // axis, for a solid box — btBoxShape uses `2 * halfExtents`
                // as the full dimensions.
                let lx2 = (2.0 * half_extents.x).powi(2);
                let ly2 = (2.0 * half_extents.y).powi(2);
                let lz2 = (2.0 * half_extents.z).powi(2);
                Vec3::new(
                    mass / 12.0 * (ly2 + lz2),
                    mass / 12.0 * (lx2 + lz2),
                    mass / 12.0 * (lx2 + ly2),
                )
            }
        }
    }
}

/// Sleeping (`RB-PHYSICS-001-FR-037`) — a body whose linear and angular
/// speed both stay below these thresholds for `SLEEP_TIME_THRESHOLD`
/// consecutive seconds has its velocity forcibly zeroed every step
/// thereafter (`RigidBody::update_sleep_state`), freezing its position
/// instead of leaving it to a fresh per-frame gravity-vs-restitution
/// recomputation that never quite lands on exactly zero — this is what
/// actually fixes this crate's own documented "a bouncy resting contact
/// never settles" limitation (see `solver`'s own module doc comment and
/// `RB-PHYSICS-001-FR-035`'s entry, which explicitly deferred this fix to
/// sleeping): restitution keeps re-triggering off one frame's worth of
/// fresh gravity-induced closing velocity regardless of where the solver's
/// own iteration starts, so nothing about warm-starting or split impulse
/// could ever stop the residual bounce — only refusing to integrate it at
/// all, once it's small and old enough to call "at rest," does. Mirrors
/// real Bullet's own deactivation mechanism
/// (`btRigidBody::updateDeactivation`/`wantsSleeping`), simplified: no
/// separate "island" of mutually-touching bodies sleeps together (each
/// `RigidBody` tracks its own state independently, matching how this
/// crate's solver already treats each body rather than Bullet's own
/// persistent-island architecture — see `solver`'s own module doc
/// comment), and no kinematic/deactivation-disabled body concept exists to
/// exempt (this crate has no kinematic bodies at all).
///
/// The three values are Bullet's defaults at 50 uu per metre (0.8 m/s,
/// 1.0 rad/s, `gDeactivationTime` 2.0 s), fitted to the game's
/// `probe_ball_rest_*` captures (`fixture_checks.py ball-rest`): a ball
/// rolling without sliding at 10, 20 or 40 uu/s (spin up to 0.44 rad/s) is
/// frozen 2.017 s in, every one on the same tick, so the game times it
/// rather than cutting off at a speed, and the thresholds lie above
/// 39.98 uu/s and 0.438 rad/s. One at 80 uu/s is never frozen: its slowest
/// 2 s window peaks at 72.95 uu/s and 0.80 rad/s, so the linear threshold is
/// at most 72.95 or the angular one at most 0.80, not a linear bound alone.
/// `probe_ball_rest_50`/`_60` (spin 0.55 and 0.66 rad/s) test the linear
/// one further. The game's cars are assumed to share them, as
/// Bullet's bodies do by default; no car capture measures it yet.
pub const LINEAR_SLEEP_VELOCITY_THRESHOLD: f32 = 40.0;
/// See `LINEAR_SLEEP_VELOCITY_THRESHOLD`'s own doc comment.
pub const ANGULAR_SLEEP_VELOCITY_THRESHOLD: f32 = 1.0;
/// See `LINEAR_SLEEP_VELOCITY_THRESHOLD`'s own doc comment.
pub const SLEEP_TIME_THRESHOLD: f32 = 2.0;

/// Real Rocket League's own ball radius, as already confirmed by
/// `RB-PHYSICS-001-FR-036` (reused here, not re-derived) — see
/// `standard_ball`'s own doc comment.
pub const BALL_RADIUS: f32 = 93.15;

/// RocketSim's ball sphere (`BALL_COLLISION_RADIUS_SOCCAR`, uu). Its
/// world contacts open `BALL_RADIUS - BALL_COLLISION_RADIUS` (1.9 uu)
/// before this sphere touches, which is where the ball rests; only what
/// passes this sphere counts as penetration for position correction
/// (`RB-PHYSICS-001-FR-118`). The recorded corner bounce (`hitjump.jsonl`
/// 97.892 s) is pushed out 5.2 uu from 8.3 uu inside `BALL_RADIUS`:
/// 0.8 x (8.3 - 1.9), not 0.8 x 8.3.
pub const BALL_COLLISION_RADIUS: f32 = 91.25;

/// Bullet's contact breaking threshold for the ball (uu),
/// `RB-PHYSICS-001-FR-127`: 0.02 times its angular motion disc, the 91.25
/// sphere plus the 0.08 BT (4 uu) `getBoundingSphere` pads it by
/// (ADR-0041). It folds, drops and admits the ball's mesh contacts.
pub const BALL_BREAKING_THRESHOLD: f32 = 0.02 * (BALL_COLLISION_RADIUS + 4.0);

/// How far past the `BALL_RADIUS` contact sphere a ball's mesh contact is
/// made and kept (uu), `RB-PHYSICS-001-FR-127`: Bullet's threshold less the
/// 1.9 uu the contact sphere already stands off the 91.25 sphere, 0.005 uu.
/// The port took the 0.01 processing tolerance to make a contact and 1.86 uu
/// (0.02 x 93.15) to keep one: 1.86 uu longer than Bullet keeps it.
pub const BALL_CONTACT_SLACK: f32 = BALL_BREAKING_THRESHOLD - (BALL_RADIUS - BALL_COLLISION_RADIUS);

/// Bullet's `CONVEX_DISTANCE_MARGIN` (0.04 BT) on a car's hitbox, uu
/// (`RB-PHYSICS-001-FR-124`). `btBoxShape` keeps a core box this much
/// smaller on every axis and pads it back out radially, so the box is its
/// nominal size face-on but rounded at the corners: a corner's gap to a
/// surface grows by this times (|n|_1 - 1) for the surface normal `n` in
/// the box's frame. The recorded wall ride (`test2.jsonl` 14.283 s) has the
/// nose corner 1.35 uu clear of the next ramp facet by the sharp box,
/// inside the 2.06 uu breaking threshold, but 2.18 uu clear rounded, and
/// the game touches one tick later.
pub const BOX_COLLISION_MARGIN: f32 = 2.0;
/// Real Rocket League's own ball mass, fetched from RocketSim's own real
/// source (`src/RLConst.h`: `BALL_MASS_BT = CAR_MASS_BT / 6.f`) — see
/// `standard_ball`'s own doc comment for the full citation and why this
/// deliberately differs from this crate's own long-standing test
/// placeholder (`1.0`).
pub const BALL_MASS: f32 = 30.0;

/// Real Rocket League's own car mass, fetched from RocketSim's own real
/// source (`src/RLConst.h`: `CAR_MASS_BT = 180.f`) — see `standard_car`'s
/// own doc comment for the full citation and why this is exposed here
/// rather than only inline.
pub const CAR_MASS: f32 = 180.0;
/// Real Rocket League's own Octane hitbox half-extents, fetched from
/// RocketSim's own real source (`src/Sim/Car/CarConfig/CarConfig.cpp`:
/// `CAR_CONFIG_OCTANE`'s `hitboxSize = { 120.507f, 86.6994f, 38.6591f }`,
/// halved here since that field is the full size, not half-extents) — see
/// `standard_car`'s own doc comment for the full citation. Originally
/// (`RB-PHYSICS-001-FR-076`) this deliberately differed from this crate's
/// own long-standing `car_box` test placeholder (`Vec3::new(60.0, 30.0,
/// 18.0)`, whose width was off Octane's real `86.6994` half-extent by
/// ~44%); `RB-PHYSICS-001-FR-078` retuned every one of those existing test
/// call sites to this constant instead of the old placeholder.
pub const CAR_HALF_EXTENTS: Vec3 = Vec3::new(60.2535, 43.3497, 19.32955);
/// Octane hitbox centre relative to the car origin (uu), RocketSim
/// `CarConfig.cpp`'s `hitboxPosOffset` (`RB-PHYSICS-001-FR-090`). RocketSim
/// adds the hitbox as an offset child of a compound shape, so the box sits
/// forward of and above the centre of mass while the inertia stays the
/// box's own, about the origin.
pub const CAR_HITBOX_OFFSET: Vec3 = Vec3::new(13.8757, 0.0, 20.755);

/// A dynamic rigid body: either a sphere (the ball) or a box (a car).
/// Mirrors the subset of `bullet3/src/BulletDynamics/Dynamics/btRigidBody.h`'s
/// fields this crate's integration and solver code actually needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RigidBody {
    pub shape: Shape,
    pub position: Vec3,
    pub orientation: Quat,
    pub linear_velocity: Vec3,
    pub angular_velocity: Vec3,

    /// 0 disables damping — matches Bullet's default `m_linearDamping = 0`.
    pub linear_damping: f32,
    pub angular_damping: f32,

    /// Bullet's `m_restitution`/`m_friction`, combined at contact time via
    /// `btManifoldPoint::m_combinedRestitution`/`m_combinedFriction` — this
    /// port's own combine mode is average, not Bullet's real default
    /// (an unclamped product); see `solver::combine_restitution`'s own doc
    /// comment for why (`RB-PHYSICS-001-FR-043`).
    pub restitution: f32,
    pub friction: f32,

    inv_mass: f32,
    /// Diagonal principal moments' inverses, in the body's own local
    /// frame — constant for the body's lifetime (shape/mass don't change).
    inv_inertia_local: Vec3,
    /// `R * diag(inv_inertia_local) * R^T` for the body's current
    /// orientation — recomputed by `update_inertia_tensor` whenever
    /// `orientation` changes (matches Bullet's `updateInertiaTensor`,
    /// called once per step after the transform integrates).
    inv_inertia_world: Mat3,

    total_force: Vec3,
    total_torque: Vec3,

    /// `RB-PHYSICS-001-FR-037` — set by `update_sleep_state` once this
    /// body's velocity has stayed below both sleep thresholds for
    /// `SLEEP_TIME_THRESHOLD` seconds; cleared by `wake`. Public so a
    /// caller (or a test) can inspect it directly, matching this crate's
    /// convention of exposing simulation state as plain fields rather than
    /// getters where nothing needs guarding.
    pub is_sleeping: bool,
    /// Collision shape centre relative to `position`, in the body's local
    /// frame — Bullet's compound child transform (`RB-PHYSICS-001-FR-090`).
    /// Zero except for `standard_car`. Moves where the shape collides, not
    /// the centre of mass or the inertia.
    pub shape_offset: Vec3,
    /// Consecutive seconds this body's velocity has stayed below both
    /// sleep thresholds — private scratch state `update_sleep_state`/`wake`
    /// alone manage, not meaningful to a caller the way `is_sleeping` is.
    sleep_timer: f32,
    /// The velocity this tick's gravity added (`gravity * dt`); zero for a body gravity
    /// has not acted on. The game bounces a ball off what it was doing *before* gravity
    /// (`restitution_curve` reads `velocity - gravity_dv`): a ball hitting the floor at
    /// 1602.73 uu/s leaves at 0.6 times that, not 0.6 times 1608.15.
    pub gravity_dv: Vec3,
}

impl RigidBody {
    /// Sets the private sleep timer, for the hidden-state hash tests.
    #[cfg(test)]
    pub(crate) fn sleep_timer_for_test(&mut self, secs: f32) {
        self.sleep_timer = secs;
    }

    /// `mass` must be positive — a zero/negative mass body isn't a
    /// meaningful dynamic body in this scope (Bullet handles mass == 0 as
    /// "static", but that's what `StaticPlane` is for here). Panics if
    /// `shape`'s own dimensions (radius, half-extents) aren't positive.
    pub fn new(shape: Shape, mass: f32, position: Vec3) -> RigidBody {
        assert!(
            mass > 0.0,
            "RigidBody mass must be positive; use a static body for immovable objects"
        );
        match shape {
            Shape::Sphere { radius } => assert!(radius > 0.0, "Sphere radius must be positive"),
            Shape::Box { half_extents } => assert!(
                half_extents.x > 0.0 && half_extents.y > 0.0 && half_extents.z > 0.0,
                "Box half_extents must all be positive"
            ),
        }

        let local_inertia = shape.local_inertia(mass);
        let inv_inertia_local = Vec3::new(
            1.0 / local_inertia.x,
            1.0 / local_inertia.y,
            1.0 / local_inertia.z,
        );

        let mut body = RigidBody {
            shape,
            position,
            orientation: Quat::IDENTITY,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            linear_damping: 0.0,
            angular_damping: 0.0,
            restitution: 0.5,
            friction: 0.5,
            inv_mass: 1.0 / mass,
            inv_inertia_local,
            inv_inertia_world: Mat3::IDENTITY,
            total_force: Vec3::ZERO,
            total_torque: Vec3::ZERO,
            is_sleeping: false,
            gravity_dv: Vec3::ZERO,
            shape_offset: Vec3::ZERO,
            sleep_timer: 0.0,
        };
        body.update_inertia_tensor();
        body
    }

    pub fn sphere(radius: f32, mass: f32, position: Vec3) -> RigidBody {
        RigidBody::new(Shape::Sphere { radius }, mass, position)
    }

    /// A sphere with real Rocket League's own confirmed ball material
    /// properties, instead of `sphere`'s generic `0.5`/`0.5`/`0.0`
    /// placeholders — `RB-PHYSICS-001-FR-062` fetched RocketSim's own
    /// `RLConst.h` (matching `RB-PHYSICS-001-FR-057`/`FR-060`/`FR-061`'s
    /// own method) and confirmed `BALL_RESTITUTION = 0.6f` ("Bounce
    /// factor"), `BALL_FRICTION = 0.35f`, and `BALL_DRAG = 0.03f`
    /// ("Net-velocity drag multiplier") — the same constant
    /// `RB-PHYSICS-001-FR-061`'s own Non-goals had explicitly deferred
    /// adopting for lack of a dedicated ball-construction API, since
    /// `sphere` alone gives every caller (ball or otherwise) an identical
    /// generic placeholder with no way to say "this one is a real ball."
    /// This constructor is that API: `radius`/`mass`/`position` behave
    /// identically to `sphere`, but `restitution`, `friction`, and
    /// `linear_damping` are set to these three confirmed real values
    /// instead of the generic defaults. Unlike `BALL_MAX_SPEED`/
    /// `BALL_MAX_ANG_SPEED` (`RB-PHYSICS-001-FR-061`, pure velocity caps
    /// that transfer regardless of body calibration), these three are
    /// dimensionless material coefficients read and combined at contact
    /// time (`solver::combine_restitution`/`combine_friction`) or as a
    /// pure per-second decay rate (`integrate::apply_damping`) — none is
    /// a torque or force calibrated against a specific mass/inertia the
    /// way `RB-PHYSICS-001-FR-031`'s "false precision" findings ruled
    /// out, so all three transfer cleanly the same way the speed caps do.
    /// `sphere` itself is unchanged (still generic, still used by every
    /// existing test's own non-ball spheres and by tests that
    /// deliberately want a non-real ball, e.g. an inelastic
    /// `restitution = 0.0` one) — this is new, additive API surface, not
    /// a changed default.
    pub fn ball(radius: f32, mass: f32, position: Vec3) -> RigidBody {
        let mut body = RigidBody::sphere(radius, mass, position);
        body.restitution = 0.6;
        body.friction = 0.35;
        body.linear_damping = 0.03;
        body
    }

    /// A real ball: `ball(BALL_RADIUS, BALL_MASS, position)`. Added for
    /// `RB-PHYSICS-001-FR-076`'s candidate-engine seeding, mirroring
    /// `standard_car`'s own pattern (see that constructor's doc comment).
    /// `BALL_RADIUS` (`93.15`) is `RB-PHYSICS-001-FR-036`'s own already-
    /// confirmed value — reused here, not re-derived — and already the
    /// radius every existing test in this crate uses via `sphere`/`ball`
    /// directly. `BALL_MASS` (`30.0`) is a genuinely new finding, fetched
    /// directly from RocketSim's own real source (`src/RLConst.h`:
    /// `BALL_MASS_BT = CAR_MASS_BT / 6.f`, i.e. `180.0 / 6.0 = 30.0`) —
    /// `RB-PHYSICS-001-FR-062` deliberately left `ball`'s own `mass`
    /// parameter free rather than adopting a real value, and every
    /// existing test across this crate instead uses a `1.0` placeholder.
    /// Deliberately **not** corrected at those existing call sites, for
    /// the identical reason `standard_car`'s own doc comment gives for the
    /// car's hitbox: retuning every mass-dependent test's own expectations
    /// is a dedicated calibration FR of its own, out of `FR-076`'s scope.
    ///
    /// Its inertia is RocketSim's 91.25 uu sphere's (`BALL_COLLISION_RADIUS`,
    /// `btSphereShape::calculateLocalInertia`), not the `BALL_RADIUS` contact
    /// sphere's (`RB-PHYSICS-001-FR-161`): with the 91.25 lever its world
    /// contacts use, a sliding ball spins up as the game's does.
    pub fn standard_ball(position: Vec3) -> RigidBody {
        let mut ball = RigidBody::ball(BALL_RADIUS, BALL_MASS, position);
        let inertia = Shape::Sphere {
            radius: BALL_COLLISION_RADIUS,
        }
        .local_inertia(BALL_MASS);
        ball.inv_inertia_local = Vec3::new(1.0 / inertia.x, 1.0 / inertia.y, 1.0 / inertia.z);
        ball.update_inertia_tensor();
        ball
    }

    pub fn car_box(half_extents: Vec3, mass: f32, position: Vec3) -> RigidBody {
        RigidBody::new(Shape::Box { half_extents }, mass, position)
    }

    /// A box with real Rocket League's own confirmed car mass and Octane
    /// hitbox half-extents baked in, instead of `car_box`'s fully generic
    /// parameters — mirrors `ball`'s own pattern (`RB-PHYSICS-001-FR-062`),
    /// added for `RB-PHYSICS-001-FR-076`'s candidate-engine seeding, which
    /// needs "a realistically shaped/massed car" without repeating magic
    /// numbers.
    ///
    /// Both values fetched directly from RocketSim's own real source:
    /// `src/RLConst.h`'s `CAR_MASS_BT = 180.f`, and
    /// `src/Sim/Car/CarConfig/CarConfig.cpp`'s `CAR_CONFIG_OCTANE` entry,
    /// `hitboxSize = { 120.507f, 86.6994f, 38.6591f }` (full size, not
    /// half-extents — see `CAR_HALF_EXTENTS`). `CAR_MASS_BT` already
    /// exactly matches this crate's own long-standing test placeholder
    /// (`180.0`, unwittingly correct); the hitbox was a genuinely new
    /// finding when `RB-PHYSICS-001-FR-076` introduced this constructor —
    /// every existing `car_box` call site across this crate's own tests
    /// (`body.rs`/`collision.rs`/`drive.rs`/`net.rs`/`solver.rs`/`world.rs`)
    /// used `Vec3::new(60.0, 30.0, 18.0)` at the time, whose width (`30.0`
    /// half-extent, `60.0` full) was off Octane's real `86.6994` by ~44%.
    /// `RB-PHYSICS-001-FR-078` retuned every one of those existing call
    /// sites that model a real car to `CAR_HALF_EXTENTS` (recomputing any
    /// downstream test assertion that depended on the exact old literal);
    /// an arbitrary invented shape unrelated to a real car (a unit cube, a
    /// symmetric pair of identical boxes, etc.) was deliberately left
    /// alone, since it was never modeling this hitbox in the first place.
    ///
    /// Restitution/friction stay at `RigidBody::new`'s generic `0.5`/`0.5`
    /// placeholders, unlike `ball`'s confirmed `0.6`/`0.35` — deliberately,
    /// since `RB-PHYSICS-001-FR-063` already found real Rocket League has
    /// no single generic car restitution/friction at all: it hardcodes
    /// distinct overrides per contact-pair type (car-vs-ball, car-vs-world,
    /// ...), which this crate's own one-restitution-one-friction-per-body
    /// architecture has no way to represent. Inventing a single number
    /// here would be exactly the "false precision"
    /// `RB-PHYSICS-001-FR-031`/`FR-040` already refused to do.
    ///
    /// The box is offset by `CAR_HITBOX_OFFSET` (`RB-PHYSICS-001-FR-090`),
    /// so a standard car rides on its wheel suspension rather than on its box.
    pub fn standard_car(position: Vec3) -> RigidBody {
        let mut car = RigidBody::car_box(CAR_HALF_EXTENTS, CAR_MASS, position);
        car.shape_offset = CAR_HITBOX_OFFSET;
        car
    }

    /// World-space centre of the collision shape: `position` plus
    /// `shape_offset` rotated into the world frame.
    pub fn shape_center(&self) -> Vec3 {
        self.position + self.orientation.rotate(&self.shape_offset)
    }

    /// Recomputes `inv_inertia_world` from the body's current `orientation`
    /// — port of `btRigidBody::updateInertiaTensor`
    /// (`m_invInertiaTensorWorld = basis.scaled(invInertiaLocal) * basis.transpose()`),
    /// confirmed byte-for-byte against the real fetched source by
    /// `RB-PHYSICS-001-FR-046`. Must be called after `orientation` changes;
    /// `PhysicsWorld::step` does this once per step, right after
    /// integrating the transform (see that function's own doc comment for
    /// why `Mat3::from_quat`'s own reliance on an already-unit-length
    /// `orientation` is safe here specifically).
    pub fn update_inertia_tensor(&mut self) {
        let basis = Mat3::from_quat(&self.orientation);
        self.inv_inertia_world = basis
            .scaled_columns(&self.inv_inertia_local)
            .mul_mat3(&basis.transpose());
    }

    pub fn inv_mass(&self) -> f32 {
        self.inv_mass
    }

    pub fn inv_inertia_world(&self) -> Mat3 {
        self.inv_inertia_world
    }

    pub fn mass(&self) -> f32 {
        1.0 / self.inv_mass
    }

    /// Velocity of the point on the body at world-space offset `rel_pos`
    /// from its center — matches `btRigidBody::getVelocityInLocalPoint`.
    pub fn velocity_at_point(&self, rel_pos: &Vec3) -> Vec3 {
        self.linear_velocity + self.angular_velocity.cross(rel_pos)
    }

    pub fn apply_central_force(&mut self, force: Vec3) {
        self.total_force += force;
    }

    pub fn apply_torque(&mut self, torque: Vec3) {
        self.total_torque += torque;
    }

    pub fn apply_impulse(&mut self, impulse: Vec3, rel_pos: Vec3) {
        self.linear_velocity += impulse * self.inv_mass;
        self.angular_velocity += self.inv_inertia_world.mul_vec3(&rel_pos.cross(&impulse));
    }

    pub fn clear_forces(&mut self) {
        self.total_force = Vec3::ZERO;
        self.total_torque = Vec3::ZERO;
    }

    pub fn total_force(&self) -> Vec3 {
        self.total_force
    }

    pub fn total_torque(&self) -> Vec3 {
        self.total_torque
    }

    /// `RB-PHYSICS-001-FR-037` — call once per step, after this body's
    /// velocity is otherwise final for the step (every contact resolved)
    /// but before its transform integrates, so a frame that puts it to
    /// sleep also freezes its position that same frame instead of one
    /// frame later. If both `linear_velocity.length()` and
    /// `angular_velocity.length()` stay below `LINEAR_SLEEP_VELOCITY_THRESHOLD`/
    /// `ANGULAR_SLEEP_VELOCITY_THRESHOLD` for `SLEEP_TIME_THRESHOLD`
    /// consecutive calls' worth of `dt`, `is_sleeping` becomes `true` and
    /// both velocities are zeroed (repeated on every subsequent call while
    /// still under threshold, since gravity/restitution keep recomputing a
    /// nonzero value each step otherwise — see this type's own module-level
    /// sleeping doc comment for why that's the actual bug this fixes).
    /// Crossing either threshold — from a real contact impulse, a driven
    /// force, or simply falling — clears `is_sleeping` and resets the
    /// timer immediately; see `wake` for waking independent of velocity
    /// (e.g. `drive::apply_driven_forces` waking a car the instant it
    /// receives active input, before that input's own force has had a
    /// chance to move it).
    pub fn update_sleep_state(&mut self, dt: f32) {
        let under_threshold = self.linear_velocity.length() < LINEAR_SLEEP_VELOCITY_THRESHOLD
            && self.angular_velocity.length() < ANGULAR_SLEEP_VELOCITY_THRESHOLD;
        if under_threshold {
            self.sleep_timer += dt;
            if self.sleep_timer >= SLEEP_TIME_THRESHOLD {
                self.is_sleeping = true;
            }
        } else {
            self.sleep_timer = 0.0;
            self.is_sleeping = false;
        }
        if self.is_sleeping {
            self.linear_velocity = Vec3::ZERO;
            self.angular_velocity = Vec3::ZERO;
        }
    }

    /// Clears `is_sleeping` and resets the sleep timer, independent of the
    /// body's current velocity — see `update_sleep_state`'s own doc comment
    /// for why a velocity-only check isn't enough to wake a body a small
    /// per-frame driving force is trying to accelerate from rest (that
    /// force's own one-frame delta could itself be smaller than
    /// `LINEAR_SLEEP_VELOCITY_THRESHOLD`, in which case a velocity-only
    /// check would zero it right back out every frame, permanently stuck).
    pub fn wake(&mut self) {
        self.is_sleeping = false;
        self.sleep_timer = 0.0;
    }
}

/// An immovable plane, defined as `{ p : dot(normal, p) == offset }`.
/// `normal` must be a unit vector (the ground plane is
/// `StaticPlane { normal: Vec3::new(0.0, 0.0, 1.0), offset: 0.0 }`).
///
/// Static bodies don't get their own `btRigidBody` in this port — Bullet
/// represents them as a zero-mass rigid body, but a plane has no
/// orientation/velocity state worth carrying, so a plain struct is the
/// smaller, equally-faithful representation for the one static shape this
/// crate needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaticPlane {
    pub normal: Vec3,
    pub offset: f32,
    pub restitution: f32,
    pub friction: f32,
}

impl StaticPlane {
    pub fn new(normal: Vec3, offset: f32) -> StaticPlane {
        StaticPlane {
            normal,
            offset,
            restitution: 0.5,
            friction: 0.5,
        }
    }

    /// Signed distance from `point` to the plane, positive on the side
    /// `normal` points toward.
    pub fn signed_distance(&self, point: &Vec3) -> f32 {
        self.normal.dot(point) - self.offset
    }
}

/// An immovable partial-cylinder fillet connecting two flat planes (a wall
/// and the floor, a wall and the ceiling, or — since
/// `RB-PHYSICS-001-FR-022` — two walls meeting at a corner that isn't a
/// right angle) — `RB-PHYSICS-001-FR-020`, Rocket League's real curved
/// wall-to-floor and wall-to-ceiling transitions. Like `StaticPlane`,
/// infinite along its own axis (`axis_direction`) — this crate doesn't
/// model a finite wall length any more for the curve than it already does
/// for the flat walls themselves.
///
/// The playable side is the *inside* of the partial cylinder (like riding
/// the concave face of a skateboard quarter-pipe, which is exactly what
/// this shape is named after, even though — since FR-022 — its own sector
/// isn't always literally a quarter-circle) — a point is only governed by
/// this fillet at all when its direction from `axis_point` (projected
/// perpendicular to `axis_direction`) falls within the sector from
/// `sector_start` to `sector_end` (whatever angle, always at most 180
/// degrees, those two vectors happen to subtend — see `between_planes`);
/// outside that sector, whichever flat plane the fillet bridges takes over
/// instead (this shape doesn't know or care about that — see
/// `PhysicsWorld::step`, which resolves the flat planes and this fillet as
/// independent, additive contact sources, same as it already does for the
/// ground and every wall).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaticQuarterPipe {
    pub axis_point: Vec3,
    /// Unit vector; the fillet is infinite along this direction. Its sign
    /// matters (see `sector_start`/`sector_end`), not just its line: this
    /// is a genuine 3D direction, not merely "the axis's orientation."
    pub axis_direction: Vec3,
    pub radius: f32,
    /// Unit vector, perpendicular to `axis_direction`: the direction from
    /// `axis_point` toward the fillet's tangent point on the first flat
    /// plane it bridges.
    pub sector_start: Vec3,
    /// Unit vector, perpendicular to `axis_direction`: the direction from
    /// `axis_point` toward the fillet's tangent point on the second flat
    /// plane it bridges. Together with `sector_start` and `axis_direction`,
    /// defines the sector: sweeping from `sector_start` toward `sector_end`
    /// via a *positive* (right-hand-rule) rotation about `axis_direction`
    /// must cover the fillet's own (at most 180-degree) angle — see
    /// `between_planes`, which guarantees this by construction.
    pub sector_end: Vec3,
    /// How far along `axis_direction`, from `axis_point`, the fillet
    /// reaches (`RB-PHYSICS-001-FR-112`): infinite by default; a back-wall
    /// floor seam stops at the goal mouth (`with_span`).
    pub span: (f32, f32),
    pub restitution: f32,
    pub friction: f32,
}

impl StaticQuarterPipe {
    pub fn new(
        axis_point: Vec3,
        axis_direction: Vec3,
        radius: f32,
        sector_start: Vec3,
        sector_end: Vec3,
    ) -> StaticQuarterPipe {
        StaticQuarterPipe {
            axis_point,
            axis_direction,
            radius,
            sector_start,
            sector_end,
            span: (f32::NEG_INFINITY, f32::INFINITY),
            restitution: 0.5,
            friction: 0.5,
        }
    }

    /// This fillet limited to the stretch of its axis between the world
    /// points `from` and `to` (each projected onto the axis).
    pub fn with_span(mut self, from: Vec3, to: Vec3) -> StaticQuarterPipe {
        let a = (from - self.axis_point).dot(&self.axis_direction);
        let b = (to - self.axis_point).dot(&self.axis_direction);
        self.span = (a.min(b), a.max(b));
        self
    }

    /// Derives a fillet of the given `radius` connecting two flat
    /// `StaticPlane`s meeting along a line — e.g. the floor and a side
    /// wall, or (since `RB-PHYSICS-001-FR-022`) a diagonal corner wall and
    /// its neighboring side wall, which meet at a shallower angle than a
    /// right angle — given a direction along that shared line
    /// (`axis_direction`, perpendicular to both planes' normals; for an
    /// axis-aligned arena wall meeting the floor/ceiling, this is simply
    /// "along the wall," e.g. `(0, 1, 0)` for a wall running along Y).
    ///
    /// Works for *any* two non-parallel planes, not just perpendicular
    /// ones: the fillet's own sector angle always comes out to exactly the
    /// angle between `plane_a.normal` and `plane_b.normal` (which is always
    /// in `[0, 180]` degrees by construction, so there's never an ambiguous
    /// "long way around" to worry about) — a right angle for two
    /// perpendicular planes (every cardinal or diagonal-corner wall's own
    /// floor/ceiling seam, `RB-PHYSICS-001-FR-020`/`FR-021`), or some other
    /// angle for two walls meeting at an actual corner (`FR-022`).
    /// `axis_direction`'s own sign doesn't matter — either of the two
    /// opposite directions along the shared line works — this constructor
    /// detects and corrects it internally so `sector_start`/`sector_end`
    /// always sweep the fillet's own short arc, never the reflex one.
    ///
    /// The axis point sits `radius` units inward from *both* planes along
    /// their own normals (so the fillet's surface is tangent to each plane
    /// exactly `radius` units from where they'd otherwise meet at a sharp
    /// edge) — found by solving two equations, `dot(plane_a.normal, axis)`
    /// equals `plane_a.offset` plus `radius`, and likewise for `plane_b`,
    /// as a 2x2 linear system, expressing `axis` in the (generally
    /// non-orthogonal) basis formed by the two normals themselves. This
    /// reduces to the simpler "just add the two scaled normals together"
    /// shortcut exactly when the normals are perpendicular, but that
    /// shortcut silently gives the wrong point otherwise, which is why this
    /// solves the system directly instead of assuming orthogonality.
    /// `sector_start`/`sector_end` are simply the negation of each plane's
    /// own normal (the direction from the axis back toward that plane's
    /// tangent point) — true regardless of the angle between the planes.
    pub fn between_planes(
        plane_a: &StaticPlane,
        plane_b: &StaticPlane,
        radius: f32,
        axis_direction: Vec3,
    ) -> StaticQuarterPipe {
        let target_a = plane_a.offset + radius;
        let target_b = plane_b.offset + radius;
        let cos_angle = plane_a.normal.dot(&plane_b.normal);
        let denom = 1.0 - cos_angle * cos_angle;
        let coeff_a = (target_a - target_b * cos_angle) / denom;
        let coeff_b = (target_b - target_a * cos_angle) / denom;
        let axis_point = plane_a.normal * coeff_a + plane_b.normal * coeff_b;

        let sector_start = -plane_a.normal;
        let sector_end = -plane_b.normal;
        // Ensure sector_start -> sector_end sweeps the short arc in the
        // *positive* (right-hand-rule) sense about axis_direction, flipping
        // it if the caller happened to pass the opposite of the two
        // directions along the shared line — see the struct's own doc
        // comment on why axis_direction's sign matters for this.
        let axis_direction = if sector_start.cross(&sector_end).dot(&axis_direction) < 0.0 {
            -axis_direction
        } else {
            axis_direction
        };

        StaticQuarterPipe::new(axis_point, axis_direction, radius, sector_start, sector_end)
    }
}

/// An immovable sphere fillet blending three flat planes at a single
/// vertex — `RB-PHYSICS-001-FR-023` — the compound corner left over where
/// two `StaticQuarterPipe` edge fillets meet (e.g. a corner wall's own
/// floor-seam fillet and its vertical-edge fillet, both converging at the
/// point where the corner wall, its neighboring side wall, and the floor
/// all meet). A single `StaticQuarterPipe` can only round one edge (two
/// planes, infinite along a shared line); rounding all three edges meeting
/// at a shared vertex the same way this port already rounds each edge
/// individually needs a genuinely different shape — a sphere, not another
/// partial cylinder — for exactly the same reason a real rounded box has
/// spherical corners where its rounded edges meet, not sharp cylinder
/// intersections.
///
/// Like `StaticQuarterPipe`, the playable side is the *inside* of the
/// sphere (a direct 3D generalization of "ride the concave face"): a point
/// is only governed by this fillet when its direction from `center` falls
/// within the spherical triangle bounded by `bounds` — outside that
/// region, whichever edge fillet or flat plane actually borders that
/// direction takes over instead (again, this shape doesn't know or care
/// about that; see `PhysicsWorld::step`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaticCornerFillet {
    pub center: Vec3,
    pub radius: f32,
    /// Three vectors (not necessarily unit length — only their *sign* in a
    /// dot product matters, see `sphere_vs_corner_fillet`), each defining
    /// one of the three half-space conditions bounding this fillet's own
    /// spherical triangle: a direction `dir` from `center` is inside the
    /// triangle exactly when `dir.dot(b) >= 0.0` for every `b` in `bounds`.
    /// See `between_three_planes` for how each one is derived.
    pub bounds: [Vec3; 3],
    pub restitution: f32,
    pub friction: f32,
}

impl StaticCornerFillet {
    pub fn new(center: Vec3, radius: f32, bounds: [Vec3; 3]) -> StaticCornerFillet {
        StaticCornerFillet {
            center,
            radius,
            bounds,
            restitution: 0.5,
            friction: 0.5,
        }
    }

    /// Derives a corner fillet of the given `radius` blending three flat
    /// `StaticPlane`s that meet at a single vertex (e.g. a floor, a side
    /// wall, and a diagonal corner wall, all three mutually non-parallel —
    /// the only real requirement, exactly like `StaticQuarterPipe::
    /// between_planes`' own "not parallel" requirement generalized to a
    /// third plane).
    ///
    /// `center` sits `radius` units inward from *all three* planes along
    /// their own normals — the unique point solving `dot(plane.normal,
    /// center) = plane.offset + radius` for each of the three planes at
    /// once, found via the standard three-plane-intersection formula
    /// (Cramer's rule expressed with cross products: each plane's target
    /// value scales the cross product of the *other two* planes' normals,
    /// summed and divided by the scalar triple product of all three
    /// normals). This point is exactly the common intersection of all
    /// three pairwise edge fillets' own axis lines: `between_planes(plane_a,
    /// plane_b, radius, _).axis_point` already satisfies the `plane_a`/
    /// `plane_b` conditions for any position along its axis, and `center`
    /// here is simply the specific point along that same line where the
    /// third plane's condition is *also* satisfied — so this fillet always
    /// meets its three adjoining edge fillets exactly where their axes
    /// cross, with no gap or overlap.
    ///
    /// Each of `bounds`' three vectors corresponds to one of the three
    /// *pairs* of planes (`plane_a`/`plane_b`, `plane_a`/`plane_d`,
    /// `plane_b`/`plane_d`) — the raw (unnormalized — sign is all that
    /// matters here) cross product of that pair's normals, i.e. the same
    /// direction that pair's own `between_planes` fillet would use as its
    /// `axis_direction`. Its sign is chosen so that moving away from
    /// `center` in that direction moves *toward* the third plane (the one
    /// not in the pair) — checked via that plane's own normal dotted
    /// against the raw cross product, without needing to actually move
    /// and re-measure: the derivative of the third plane's signed distance
    /// along the candidate direction is exactly that dot product, so its
    /// sign alone says which way distance to the third plane shrinks.
    pub fn between_three_planes(
        plane_a: &StaticPlane,
        plane_b: &StaticPlane,
        plane_d: &StaticPlane,
        radius: f32,
    ) -> StaticCornerFillet {
        let target_a = plane_a.offset + radius;
        let target_b = plane_b.offset + radius;
        let target_d = plane_d.offset + radius;

        let cross_bd = plane_b.normal.cross(&plane_d.normal);
        let cross_da = plane_d.normal.cross(&plane_a.normal);
        let cross_ab = plane_a.normal.cross(&plane_b.normal);

        let det = plane_a.normal.dot(&cross_bd);
        let center =
            (cross_bd * target_a + cross_da * target_b + cross_ab * target_d) * (1.0 / det);

        let bounds = [
            signed_pair_axis(cross_ab, plane_d.normal),
            signed_pair_axis(cross_da, plane_b.normal),
            signed_pair_axis(cross_bd, plane_a.normal),
        ];

        StaticCornerFillet::new(center, radius, bounds)
    }
}

/// Picks the sign of `raw_axis` (the cross product of one pair of planes'
/// normals) so that it points toward decreasing signed distance from the
/// third plane's own normal `third_normal` — see `between_three_planes`'
/// own doc comment for why this is exactly the right condition, and why
/// only the sign (not the magnitude) of `raw_axis` matters afterward.
fn signed_pair_axis(raw_axis: Vec3, third_normal: Vec3) -> Vec3 {
    if third_normal.dot(&raw_axis) < 0.0 {
        raw_axis
    } else {
        -raw_axis
    }
}

/// An immovable flat `StaticPlane` with a rectangular window cut out of
/// it (`RB-PHYSICS-001-FR-024`) — a back wall with the goal mouth actually
/// open, rather than the solid full-width plane every prior increment
/// used. Everywhere outside the window this behaves exactly like the
/// `plane` it wraps; inside it, `collision::contacts_vs_goal_wall`
/// generates no contact at all for a sphere (the ball), letting it pass
/// straight through into the goal — and, since `RB-PHYSICS-001-FR-028`,
/// the same per-corner for a box (car), so a car can drive into the goal
/// too. This struct carries no separate `restitution`/`friction` of its
/// own; `plane`'s already do the job both inside and outside the window,
/// for either shape.
///
/// The window itself is defined in the plane's own local 2D coordinate
/// system (`u_axis`/`v_axis`, both unit vectors perpendicular to `plane.
/// normal` and to each other) rather than assuming any particular world
/// axis — the same "derive, don't hardcode an axis" discipline
/// `StaticQuarterPipe::between_planes`'s `axis_direction` generalization
/// (`FR-022`) established, even though every arena wall this port builds
/// today happens to be axis-aligned.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaticGoalWall {
    pub plane: StaticPlane,
    pub window_center: Vec3,
    pub u_axis: Vec3,
    pub v_axis: Vec3,
    pub half_width: f32,
    pub half_height: f32,
}

impl StaticGoalWall {
    pub fn new(
        plane: StaticPlane,
        window_center: Vec3,
        u_axis: Vec3,
        v_axis: Vec3,
        half_width: f32,
        half_height: f32,
    ) -> StaticGoalWall {
        StaticGoalWall {
            plane,
            window_center,
            u_axis,
            v_axis,
            half_width,
            half_height,
        }
    }

    /// Whether `point` falls within the window's rectangle, projected onto
    /// the plane's own `u_axis`/`v_axis` — `point`'s own distance from the
    /// plane along `plane.normal` is irrelevant here (`u_axis`/`v_axis` are
    /// both perpendicular to it by construction), so this is exactly as
    /// correct for a point sitting right on the plane as for one still
    /// approaching it, without needing to project onto the plane first.
    pub fn contains_in_window(&self, point: &Vec3) -> bool {
        let rel = *point - self.window_center;
        rel.dot(&self.u_axis).abs() <= self.half_width
            && rel.dot(&self.v_axis).abs() <= self.half_height
    }
}

/// An immovable flat `StaticPlane` that only collides *within* a
/// rectangular bound in the plane's own local 2D frame (`u_axis`/`v_axis`)
/// — the opposite convention from `StaticGoalWall`'s window, which
/// collides everywhere *except* inside a rectangle (`RB-PHYSICS-001-FR-029`).
/// Used to build the goal box's own side walls and roof: each only needs
/// to be solid within the goal's own depth/height footprint immediately
/// behind the goal-mouth window, not across the entire infinite plane a
/// plain `StaticPlane` would otherwise be — an unbounded plane at, say,
/// `x = arena::GOAL_HALF_WIDTH` would incorrectly wall off the *entire*
/// main field at that x coordinate, the same problem `arena::
/// goal_post_plane`'s own doc comment already documents for a different
/// purely-geometric plane. See `arena::goal_side_wall`/`goal_roof` for the
/// real standard-arena numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaticBoundedWall {
    pub plane: StaticPlane,
    pub bound_center: Vec3,
    pub u_axis: Vec3,
    pub v_axis: Vec3,
    pub half_u: f32,
    pub half_v: f32,
}

impl StaticBoundedWall {
    pub fn new(
        plane: StaticPlane,
        bound_center: Vec3,
        u_axis: Vec3,
        v_axis: Vec3,
        half_u: f32,
        half_v: f32,
    ) -> StaticBoundedWall {
        StaticBoundedWall {
            plane,
            bound_center,
            u_axis,
            v_axis,
            half_u,
            half_v,
        }
    }

    /// Whether `point` falls within the bound's rectangle, projected onto
    /// the plane's own `u_axis`/`v_axis` — same distance-along-normal-
    /// independent test as `StaticGoalWall::contains_in_window`, just with
    /// the opposite meaning once used to gate a contact (see this struct's
    /// own doc comment).
    pub fn contains_in_bound(&self, point: &Vec3) -> bool {
        let rel = *point - self.bound_center;
        rel.dot(&self.u_axis).abs() <= self.half_u && rel.dot(&self.v_axis).abs() <= self.half_v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sphere_inertia_matches_solid_sphere_formula() {
        let s = RigidBody::sphere(1.0, 2.0, Vec3::ZERO);
        // I = 2/5 * m * r^2 = 0.4 * 2.0 * 1.0 = 0.8
        let v = s.inv_inertia_world().mul_vec3(&Vec3::new(1.0, 0.0, 0.0));
        assert!((v.x - 1.0 / 0.8).abs() < 1e-6);
    }

    #[test]
    fn ball_sets_confirmed_real_material_properties() {
        let b = RigidBody::ball(93.15, 1.0, Vec3::ZERO);
        assert_eq!(
            b.restitution, 0.6,
            "expected RigidBody::ball to set the confirmed real BALL_RESTITUTION, got {}",
            b.restitution
        );
        assert_eq!(
            b.friction, 0.35,
            "expected RigidBody::ball to set the confirmed real BALL_FRICTION, got {}",
            b.friction
        );
        assert_eq!(
            b.linear_damping, 0.03,
            "expected RigidBody::ball to set the confirmed real BALL_DRAG as linear_damping, got {}",
            b.linear_damping
        );
        assert_eq!(
            b.angular_damping, 0.0,
            "expected RigidBody::ball to leave angular_damping at the generic default (no real \
             angular-drag constant was adopted), got {}",
            b.angular_damping
        );
    }

    #[test]
    fn standard_ball_uses_confirmed_real_radius_and_mass() {
        let position = Vec3::new(1.0, 2.0, 3.0);
        let ball = RigidBody::standard_ball(position);
        assert_eq!(
            ball.shape,
            Shape::Sphere {
                radius: BALL_RADIUS
            }
        );
        assert_eq!(ball.position, position);
        assert!(
            (ball.mass() - BALL_MASS).abs() < 1e-4,
            "expected RigidBody::standard_ball to use the confirmed real BALL_MASS_BT ({}), got {}",
            BALL_MASS,
            ball.mass()
        );
    }

    #[test]
    fn standard_ball_still_sets_confirmed_real_material_properties() {
        let ball = RigidBody::standard_ball(Vec3::ZERO);
        assert_eq!(ball.restitution, 0.6);
        assert_eq!(ball.friction, 0.35);
        assert_eq!(ball.linear_damping, 0.03);
    }

    #[test]
    fn ball_mass_deliberately_differs_from_the_crates_own_test_placeholder() {
        // Confirms this new constant is the corrected real value, not an
        // accidental restatement of the existing uncorrected `1.0`
        // placeholder scattered across this crate's own other tests -- see
        // standard_ball's own doc comment.
        assert_ne!(BALL_MASS, 1.0);
    }

    #[test]
    fn ball_otherwise_behaves_identically_to_sphere() {
        let position = Vec3::new(1.0, 2.0, 3.0);
        let ball = RigidBody::ball(93.15, 5.0, position);
        let sphere = RigidBody::sphere(93.15, 5.0, position);
        assert_eq!(ball.shape, sphere.shape);
        assert_eq!(ball.position, sphere.position);
        assert_eq!(ball.mass(), sphere.mass());
        assert_eq!(ball.inv_inertia_world(), sphere.inv_inertia_world());
    }

    #[test]
    fn sphere_still_defaults_to_the_generic_placeholder_material_properties() {
        // RigidBody::ball is new, additive API surface -- sphere's own
        // generic default must stay unchanged for every existing caller
        // that isn't asking for a real ball (RB-PHYSICS-001-FR-062).
        let s = RigidBody::sphere(1.0, 1.0, Vec3::ZERO);
        assert_eq!(s.restitution, 0.5);
        assert_eq!(s.friction, 0.5);
        assert_eq!(s.linear_damping, 0.0);
    }

    #[test]
    fn standard_car_uses_confirmed_real_mass_and_octane_half_extents() {
        let position = Vec3::new(1.0, 2.0, 3.0);
        let car = RigidBody::standard_car(position);
        assert_eq!(
            car.shape,
            Shape::Box {
                half_extents: CAR_HALF_EXTENTS
            }
        );
        assert_eq!(car.position, position);
        assert_eq!(
            car.mass(),
            CAR_MASS,
            "expected RigidBody::standard_car to use the confirmed real CAR_MASS_BT, got {}",
            car.mass()
        );
    }

    #[test]
    fn standard_car_leaves_material_properties_at_the_generic_placeholder() {
        // Unlike RigidBody::ball, no single real restitution/friction exists
        // to adopt here (RB-PHYSICS-001-FR-063) -- standard_car must not
        // invent one.
        let car = RigidBody::standard_car(Vec3::ZERO);
        assert_eq!(car.restitution, 0.5);
        assert_eq!(car.friction, 0.5);
    }

    #[test]
    fn car_half_extents_deliberately_differs_from_the_crates_own_test_placeholder() {
        // Confirms this new constant is the corrected real value, not an
        // accidental restatement of the existing uncorrected placeholder
        // (Vec3::new(60.0, 30.0, 18.0)) scattered across this crate's own
        // other tests -- see standard_car's own doc comment.
        let old_placeholder = Vec3::new(60.0, 30.0, 18.0);
        assert_ne!(CAR_HALF_EXTENTS, old_placeholder);
    }

    #[test]
    fn box_inertia_matches_solid_cuboid_formula() {
        // A 2x4x6 box (half-extents 1x2x3), mass 12: I = m/12*(b^2+c^2) per
        // axis using full dimensions (2,4,6).
        let half_extents = Vec3::new(1.0, 2.0, 3.0);
        let b = RigidBody::car_box(half_extents, 12.0, Vec3::ZERO);
        let expected = Vec3::new(
            12.0 / 12.0 * (16.0 + 36.0), // Ixx = m/12*(ly^2+lz^2) = 1*(16+36)=52
            12.0 / 12.0 * (4.0 + 36.0),  // Iyy = 1*(4+36)=40
            12.0 / 12.0 * (4.0 + 16.0),  // Izz = 1*(4+16)=20
        );
        let inv = b.inv_inertia_world();
        assert!((inv.mul_vec3(&Vec3::new(1.0, 0.0, 0.0)).x - 1.0 / expected.x).abs() < 1e-5);
        assert!((inv.mul_vec3(&Vec3::new(0.0, 1.0, 0.0)).y - 1.0 / expected.y).abs() < 1e-5);
        assert!((inv.mul_vec3(&Vec3::new(0.0, 0.0, 1.0)).z - 1.0 / expected.z).abs() < 1e-5);
    }

    #[test]
    #[should_panic(expected = "mass must be positive")]
    fn zero_mass_sphere_panics() {
        RigidBody::sphere(1.0, 0.0, Vec3::ZERO);
    }

    #[test]
    #[should_panic(expected = "half_extents must all be positive")]
    fn zero_extent_box_panics() {
        RigidBody::car_box(Vec3::new(1.0, 0.0, 1.0), 1.0, Vec3::ZERO);
    }

    #[test]
    fn velocity_at_point_includes_rotational_contribution() {
        let mut s = RigidBody::sphere(1.0, 1.0, Vec3::ZERO);
        s.angular_velocity = Vec3::new(0.0, 0.0, 1.0); // spinning about +Z
        let rel_pos = Vec3::new(1.0, 0.0, 0.0); // point on +X of the surface
                                                // omega x r = (0,0,1) x (1,0,0) = (0,1,0)
        let v = s.velocity_at_point(&rel_pos);
        assert!((v - Vec3::new(0.0, 1.0, 0.0)).length() < 1e-6);
    }

    #[test]
    fn sphere_inertia_tensor_is_orientation_independent() {
        // A sphere's isotropic inertia shouldn't change under rotation —
        // confirms the Mat3 generalization doesn't alter v0's sphere
        // behavior.
        let mut s = RigidBody::sphere(1.0, 2.0, Vec3::ZERO);
        let before = s.inv_inertia_world().mul_vec3(&Vec3::new(1.0, 2.0, 3.0));
        let half = std::f32::consts::FRAC_PI_4;
        s.orientation = Quat::new(0.0, 0.0, half.sin(), half.cos());
        s.update_inertia_tensor();
        let after = s.inv_inertia_world().mul_vec3(&Vec3::new(1.0, 2.0, 3.0));
        assert!((before - after).length() < 1e-5);
    }

    #[test]
    fn box_inertia_tensor_changes_with_orientation() {
        // Unlike a sphere, a box's anisotropic inertia tensor genuinely
        // depends on orientation — this is exactly why Mat3 (not a scalar)
        // is needed once box bodies exist.
        let mut b = RigidBody::car_box(Vec3::new(1.0, 2.0, 3.0), 12.0, Vec3::ZERO);
        let probe = Vec3::new(1.0, 0.0, 0.0);
        let before = b.inv_inertia_world().mul_vec3(&probe);
        let half = std::f32::consts::FRAC_PI_4;
        b.orientation = Quat::new(0.0, 0.0, half.sin(), half.cos());
        b.update_inertia_tensor();
        let after = b.inv_inertia_world().mul_vec3(&probe);
        assert!(
            (before - after).length() > 1e-3,
            "expected the box's inertia response to change with orientation"
        );
    }

    #[test]
    fn plane_signed_distance_is_zero_on_the_plane() {
        let ground = StaticPlane::new(Vec3::new(0.0, 0.0, 1.0), 0.0);
        assert_eq!(ground.signed_distance(&Vec3::new(5.0, -3.0, 0.0)), 0.0);
    }

    #[test]
    fn plane_signed_distance_is_positive_above() {
        let ground = StaticPlane::new(Vec3::new(0.0, 0.0, 1.0), 0.0);
        assert_eq!(ground.signed_distance(&Vec3::new(0.0, 0.0, 4.0)), 4.0);
    }

    /// A floor (z=0) meeting a +X side wall at x=100, as if a wall-jump
    /// test wall — used to check `between_planes`' derived geometry against
    /// hand-computed expectations.
    fn floor_and_side_wall() -> (StaticPlane, StaticPlane) {
        let floor = StaticPlane::new(Vec3::new(0.0, 0.0, 1.0), 0.0);
        let wall = StaticPlane::new(Vec3::new(-1.0, 0.0, 0.0), -100.0);
        (floor, wall)
    }

    #[test]
    fn quarter_pipe_axis_sits_radius_units_in_from_both_planes() {
        let (floor, wall) = floor_and_side_wall();
        let pipe = StaticQuarterPipe::between_planes(&floor, &wall, 20.0, Vec3::new(0.0, 1.0, 0.0));
        // radius=20: axis at z=20 (in from the floor) and x=100-20=80 (in
        // from the wall at x=100).
        assert!((pipe.axis_point.x - 80.0).abs() < 1e-4);
        assert!((pipe.axis_point.z - 20.0).abs() < 1e-4);
    }

    #[test]
    fn quarter_pipe_sector_vectors_point_toward_each_planes_tangent_point() {
        let (floor, wall) = floor_and_side_wall();
        let pipe = StaticQuarterPipe::between_planes(&floor, &wall, 20.0, Vec3::new(0.0, 1.0, 0.0));
        // sector_start (toward the floor's tangent point) should point
        // down (-Z); sector_end (toward the wall's tangent point) should
        // point toward the wall (+X).
        assert!((pipe.sector_start - Vec3::new(0.0, 0.0, -1.0)).length() < 1e-5);
        assert!((pipe.sector_end - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-5);
    }

    #[test]
    fn quarter_pipe_tangent_points_lie_exactly_on_each_plane() {
        let (floor, wall) = floor_and_side_wall();
        let radius = 20.0;
        let pipe =
            StaticQuarterPipe::between_planes(&floor, &wall, radius, Vec3::new(0.0, 1.0, 0.0));
        let floor_tangent = pipe.axis_point + pipe.sector_start * radius;
        let wall_tangent = pipe.axis_point + pipe.sector_end * radius;
        assert!(floor.signed_distance(&floor_tangent).abs() < 1e-4);
        assert!(wall.signed_distance(&wall_tangent).abs() < 1e-4);
    }

    #[test]
    fn quarter_pipe_sector_vectors_are_perpendicular_unit_vectors() {
        let (floor, wall) = floor_and_side_wall();
        let pipe = StaticQuarterPipe::between_planes(&floor, &wall, 20.0, Vec3::new(0.0, 1.0, 0.0));
        assert!((pipe.sector_start.length() - 1.0).abs() < 1e-5);
        assert!((pipe.sector_end.length() - 1.0).abs() < 1e-5);
        assert!(pipe.sector_start.dot(&pipe.sector_end).abs() < 1e-5);
    }

    /// A wall at `x = 0` meeting a second wall through the origin at 45
    /// degrees -- a *non-perpendicular* pair (unlike `floor_and_side_wall`),
    /// the same angle a diagonal corner wall's own vertical edge meets its
    /// neighboring side/back wall at (`RB-PHYSICS-001-FR-022`). Used to
    /// check `between_planes`' generalization to any two non-parallel
    /// planes, not just perpendicular ones.
    fn non_perpendicular_walls() -> (StaticPlane, StaticPlane) {
        let wall = StaticPlane::new(Vec3::new(-1.0, 0.0, 0.0), 0.0);
        let diagonal = StaticPlane::new(
            Vec3::new(-1.0, -1.0, 0.0) * std::f32::consts::FRAC_1_SQRT_2,
            0.0,
        );
        (wall, diagonal)
    }

    #[test]
    fn between_non_perpendicular_planes_still_sits_the_axis_radius_in_from_both() {
        let (wall, diagonal) = non_perpendicular_walls();
        let radius = 20.0;
        let pipe =
            StaticQuarterPipe::between_planes(&wall, &diagonal, radius, Vec3::new(0.0, 0.0, 1.0));
        assert!((wall.signed_distance(&pipe.axis_point) - radius).abs() < 1e-3);
        assert!((diagonal.signed_distance(&pipe.axis_point) - radius).abs() < 1e-3);
    }

    #[test]
    fn between_non_perpendicular_planes_tangent_points_lie_exactly_on_each_plane() {
        let (wall, diagonal) = non_perpendicular_walls();
        let radius = 20.0;
        let pipe =
            StaticQuarterPipe::between_planes(&wall, &diagonal, radius, Vec3::new(0.0, 0.0, 1.0));
        let wall_tangent = pipe.axis_point + pipe.sector_start * radius;
        let diagonal_tangent = pipe.axis_point + pipe.sector_end * radius;
        assert!(wall.signed_distance(&wall_tangent).abs() < 1e-3);
        assert!(diagonal.signed_distance(&diagonal_tangent).abs() < 1e-3);
    }

    #[test]
    fn between_non_perpendicular_planes_sector_angle_matches_the_angle_between_normals() {
        // Not literally a "quarter" pipe here: the two planes meet at 45
        // degrees (not 90), so the fillet's own sector -- the angle between
        // sector_start and sector_end -- comes out to 45 degrees too, not
        // 90. This is the real proof `between_planes` derives whatever
        // sector angle actually results, rather than assuming a right angle.
        let (wall, diagonal) = non_perpendicular_walls();
        let pipe =
            StaticQuarterPipe::between_planes(&wall, &diagonal, 1.0, Vec3::new(0.0, 0.0, 1.0));
        let angle = pipe.sector_start.dot(&pipe.sector_end).acos();
        assert!(
            (angle - std::f32::consts::FRAC_PI_4).abs() < 1e-3,
            "expected a 45-degree sector, got {} radians",
            angle
        );
    }

    #[test]
    fn between_non_perpendicular_planes_sector_faces_the_sharp_corner_it_replaces() {
        // The real proof the generalized sector orientation is correct: the
        // sharp corner this fillet rounds off (where the two flat planes
        // would otherwise meet exactly, both passing through the origin
        // here) must sit outside the fillet's own radius (the fillet cuts
        // the corner off, not past it) and within its sector (the fillet
        // actually faces the missing material it's replacing, not away from
        // it) -- using the same containment test `collision::
        // sphere_vs_quarter_pipe` uses.
        let (wall, diagonal) = non_perpendicular_walls();
        let radius = 1.0;
        let pipe =
            StaticQuarterPipe::between_planes(&wall, &diagonal, radius, Vec3::new(0.0, 0.0, 1.0));

        let corner = Vec3::ZERO;
        let rel = corner - pipe.axis_point;
        let dist = rel.length();
        let dir = rel * (1.0 / dist);

        assert!(
            dist > radius,
            "expected the sharp corner to sit outside the fillet's own radius, got dist={dist}"
        );
        assert!(
            pipe.sector_start.cross(&dir).dot(&pipe.axis_direction) >= 0.0
                && dir.cross(&pipe.sector_end).dot(&pipe.axis_direction) >= 0.0,
            "expected the fillet's sector to face the sharp corner it replaces"
        );
    }

    #[test]
    fn between_planes_self_corrects_a_backwards_axis_direction() {
        // Regardless of which of the two opposite directions along the
        // shared edge line the caller passes in, sector_start -> sector_end
        // must sweep the short arc in the *positive* sense around the
        // resulting axis_direction -- between_planes flips a backwards input
        // internally to guarantee this (see its own doc comment).
        let (wall, diagonal) = non_perpendicular_walls();
        let forward =
            StaticQuarterPipe::between_planes(&wall, &diagonal, 1.0, Vec3::new(0.0, 0.0, 1.0));
        let backward =
            StaticQuarterPipe::between_planes(&wall, &diagonal, 1.0, Vec3::new(0.0, 0.0, -1.0));
        for pipe in [forward, backward] {
            assert!(
                pipe.sector_start.cross(&pipe.sector_end).dot(&pipe.axis_direction) >= 0.0,
                "expected sector_start -> sector_end to sweep the positive way around axis_direction, got {pipe:?}"
            );
        }
    }

    /// A floor meeting the same two walls `non_perpendicular_walls` uses,
    /// all three passing through the origin -- the compound corner where a
    /// `RB-PHYSICS-001-FR-022` vertical-edge fillet (between `wall` and
    /// `diagonal`) would meet two `FR-020`/`FR-021` floor-seam fillets
    /// (floor-vs-`wall`, floor-vs-`diagonal`), exactly like a real corner
    /// wall's own floor-level vertex: two perpendicular pairs
    /// (floor/`wall`, floor/`diagonal`) and one non-perpendicular pair
    /// (`wall`/`diagonal`, 45 degrees).
    fn non_perpendicular_corner() -> (StaticPlane, StaticPlane, StaticPlane) {
        let (wall, diagonal) = non_perpendicular_walls();
        let floor = StaticPlane::new(Vec3::new(0.0, 0.0, 1.0), 0.0);
        (floor, wall, diagonal)
    }

    #[test]
    fn between_three_planes_sits_the_center_radius_in_from_all_three_planes() {
        let (floor, wall, diagonal) = non_perpendicular_corner();
        let radius = 20.0;
        let fillet = StaticCornerFillet::between_three_planes(&floor, &wall, &diagonal, radius);
        assert!((floor.signed_distance(&fillet.center) - radius).abs() < 1e-3);
        assert!((wall.signed_distance(&fillet.center) - radius).abs() < 1e-3);
        assert!((diagonal.signed_distance(&fillet.center) - radius).abs() < 1e-3);
    }

    #[test]
    fn between_three_planes_tangent_points_lie_exactly_on_each_plane() {
        let (floor, wall, diagonal) = non_perpendicular_corner();
        let radius = 20.0;
        let fillet = StaticCornerFillet::between_three_planes(&floor, &wall, &diagonal, radius);
        let floor_tangent = fillet.center + (-floor.normal) * radius;
        let wall_tangent = fillet.center + (-wall.normal) * radius;
        let diagonal_tangent = fillet.center + (-diagonal.normal) * radius;
        assert!(floor.signed_distance(&floor_tangent).abs() < 1e-3);
        assert!(wall.signed_distance(&wall_tangent).abs() < 1e-3);
        assert!(diagonal.signed_distance(&diagonal_tangent).abs() < 1e-3);
    }

    #[test]
    fn between_three_planes_faces_the_sharp_corner_it_replaces() {
        // The real proof the generalized 3D containment region is correct:
        // the sharp corner this fillet rounds off (where all three flat
        // planes would otherwise meet exactly, all passing through the
        // origin here) must sit outside the fillet's own radius (it cuts
        // the corner off, not past it) and within all three of its
        // bounds (it actually faces the missing material it's replacing).
        let (floor, wall, diagonal) = non_perpendicular_corner();
        let radius = 1.0;
        let fillet = StaticCornerFillet::between_three_planes(&floor, &wall, &diagonal, radius);

        let corner = Vec3::ZERO;
        let rel = corner - fillet.center;
        let dist = rel.length();
        let dir = rel * (1.0 / dist);

        assert!(
            dist > radius,
            "expected the sharp corner to sit outside the fillet's own radius, got dist={dist}"
        );
        assert!(
            fillet.bounds.iter().all(|b| dir.dot(b) >= 0.0),
            "expected the fillet to face the sharp corner it replaces, dir={dir:?} bounds={:?}",
            fillet.bounds
        );
    }

    #[test]
    fn between_three_planes_excludes_the_direction_opposite_the_sharp_corner() {
        // Confirms the bounds are actually load-bearing, not vacuously
        // satisfied by everything: the direction deep in open space, away
        // from this vertex entirely (the exact opposite of the direction
        // toward the sharp corner this fillet replaces), must fail at
        // least one bound.
        let (floor, wall, diagonal) = non_perpendicular_corner();
        let radius = 1.0;
        let fillet = StaticCornerFillet::between_three_planes(&floor, &wall, &diagonal, radius);

        let corner = Vec3::ZERO;
        let rel = corner - fillet.center;
        let toward_corner = rel * (1.0 / rel.length());
        let away_from_corner = -toward_corner;

        assert!(
            fillet.bounds.iter().any(|b| away_from_corner.dot(b) < 0.0),
            "expected the direction opposite the sharp corner to fail at least one bound"
        );
    }

    /// A back wall at y=100 (normal (0,-1,0), matching `StaticPlane::new`'s
    /// convention), with a 20-wide, 30-tall goal-mouth window centered at
    /// (0, 100, 30) -- vaguely proportioned like `arena`'s own real goal
    /// window, just at a convenient round scale for these unit tests.
    fn goal_wall_with_window() -> StaticGoalWall {
        let plane = StaticPlane::new(Vec3::new(0.0, -1.0, 0.0), -100.0);
        StaticGoalWall::new(
            plane,
            Vec3::new(0.0, 100.0, 30.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            20.0,
            30.0,
        )
    }

    #[test]
    fn contains_in_window_is_true_for_the_windows_own_center() {
        let wall = goal_wall_with_window();
        assert!(wall.contains_in_window(&wall.window_center));
    }

    #[test]
    fn contains_in_window_is_true_just_inside_each_edge() {
        let wall = goal_wall_with_window();
        let just_inside = [
            wall.window_center + Vec3::new(19.0, 0.0, 0.0),
            wall.window_center + Vec3::new(-19.0, 0.0, 0.0),
            wall.window_center + Vec3::new(0.0, 0.0, 29.0),
            wall.window_center + Vec3::new(0.0, 0.0, -29.0),
        ];
        for point in just_inside {
            assert!(
                wall.contains_in_window(&point),
                "expected {point:?} to be inside the window"
            );
        }
    }

    #[test]
    fn contains_in_window_is_false_just_outside_each_edge() {
        let wall = goal_wall_with_window();
        let just_outside = [
            wall.window_center + Vec3::new(21.0, 0.0, 0.0),
            wall.window_center + Vec3::new(-21.0, 0.0, 0.0),
            wall.window_center + Vec3::new(0.0, 0.0, 31.0),
            wall.window_center + Vec3::new(0.0, 0.0, -31.0),
        ];
        for point in just_outside {
            assert!(
                !wall.contains_in_window(&point),
                "expected {point:?} to be outside the window"
            );
        }
    }

    #[test]
    fn contains_in_window_ignores_distance_from_the_plane_itself() {
        // The window test only looks at the u/v projection, not how far
        // the point is from the plane along its own normal -- a point far
        // out in front of (or behind) the wall, but laterally/vertically
        // within the window's footprint, still counts as "in the window".
        let wall = goal_wall_with_window();
        let far_in_front = wall.window_center + Vec3::new(0.0, -5000.0, 0.0);
        assert!(wall.contains_in_window(&far_in_front));
    }

    /// A goal side wall at x=20 (normal (-1,0,0), pointing back into the
    /// goal box), bounded to a 10-wide (y), 30-tall (z) rectangle centered
    /// at (20, 110, 30) -- vaguely proportioned like `arena`'s own real
    /// goal side wall, just at a convenient round scale for these tests.
    fn bounded_wall() -> StaticBoundedWall {
        let plane = StaticPlane::new(Vec3::new(-1.0, 0.0, 0.0), -20.0);
        StaticBoundedWall::new(
            plane,
            Vec3::new(20.0, 110.0, 30.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 0.0, 1.0),
            10.0,
            30.0,
        )
    }

    #[test]
    fn contains_in_bound_is_true_for_the_bounds_own_center() {
        let wall = bounded_wall();
        assert!(wall.contains_in_bound(&wall.bound_center));
    }

    #[test]
    fn contains_in_bound_is_true_just_inside_each_edge() {
        let wall = bounded_wall();
        let just_inside = [
            wall.bound_center + Vec3::new(0.0, 9.0, 0.0),
            wall.bound_center + Vec3::new(0.0, -9.0, 0.0),
            wall.bound_center + Vec3::new(0.0, 0.0, 29.0),
            wall.bound_center + Vec3::new(0.0, 0.0, -29.0),
        ];
        for point in just_inside {
            assert!(
                wall.contains_in_bound(&point),
                "expected {point:?} to be inside the bound"
            );
        }
    }

    #[test]
    fn contains_in_bound_is_false_just_outside_each_edge() {
        let wall = bounded_wall();
        let just_outside = [
            wall.bound_center + Vec3::new(0.0, 11.0, 0.0),
            wall.bound_center + Vec3::new(0.0, -11.0, 0.0),
            wall.bound_center + Vec3::new(0.0, 0.0, 31.0),
            wall.bound_center + Vec3::new(0.0, 0.0, -31.0),
        ];
        for point in just_outside {
            assert!(
                !wall.contains_in_bound(&point),
                "expected {point:?} to be outside the bound"
            );
        }
    }

    #[test]
    fn contains_in_bound_ignores_distance_from_the_plane_itself() {
        let wall = bounded_wall();
        let far_in_front = wall.bound_center + Vec3::new(-5000.0, 0.0, 0.0);
        assert!(wall.contains_in_bound(&far_in_front));
    }

    // RB-PHYSICS-001-FR-037: sleeping.

    #[test]
    fn a_body_under_threshold_does_not_sleep_before_the_time_threshold_elapses() {
        let mut b = RigidBody::sphere(1.0, 1.0, Vec3::ZERO);
        b.linear_velocity = Vec3::new(LINEAR_SLEEP_VELOCITY_THRESHOLD * 0.5, 0.0, 0.0);
        // One call short of SLEEP_TIME_THRESHOLD's worth of dt.
        let dt = SLEEP_TIME_THRESHOLD / 10.0;
        for _ in 0..9 {
            b.update_sleep_state(dt);
        }
        assert!(
            !b.is_sleeping,
            "should not sleep before the time threshold elapses"
        );
        assert_ne!(
            b.linear_velocity,
            Vec3::ZERO,
            "still-awake velocity shouldn't be forcibly zeroed"
        );
    }

    #[test]
    fn a_body_sustained_under_threshold_falls_asleep_and_its_velocity_is_zeroed() {
        let mut b = RigidBody::sphere(1.0, 1.0, Vec3::ZERO);
        b.linear_velocity = Vec3::new(LINEAR_SLEEP_VELOCITY_THRESHOLD * 0.5, 0.0, 0.0);
        b.angular_velocity = Vec3::new(0.0, 0.0, ANGULAR_SLEEP_VELOCITY_THRESHOLD * 0.5);
        let dt = SLEEP_TIME_THRESHOLD / 10.0;
        for _ in 0..11 {
            b.update_sleep_state(dt);
        }
        assert!(b.is_sleeping);
        assert_eq!(b.linear_velocity, Vec3::ZERO);
        assert_eq!(b.angular_velocity, Vec3::ZERO);
    }

    #[test]
    fn a_body_above_either_threshold_never_sleeps() {
        let mut fast_linear = RigidBody::sphere(1.0, 1.0, Vec3::ZERO);
        fast_linear.linear_velocity = Vec3::new(LINEAR_SLEEP_VELOCITY_THRESHOLD * 2.0, 0.0, 0.0);
        let mut fast_angular = RigidBody::sphere(1.0, 1.0, Vec3::ZERO);
        fast_angular.angular_velocity = Vec3::new(0.0, 0.0, ANGULAR_SLEEP_VELOCITY_THRESHOLD * 2.0);
        for b in [&mut fast_linear, &mut fast_angular] {
            for _ in 0..100 {
                b.update_sleep_state(SLEEP_TIME_THRESHOLD);
            }
            assert!(!b.is_sleeping);
        }
    }

    #[test]
    fn a_sleeping_body_that_regains_speed_above_threshold_wakes_immediately() {
        let mut b = RigidBody::sphere(1.0, 1.0, Vec3::ZERO);
        for _ in 0..10 {
            b.update_sleep_state(SLEEP_TIME_THRESHOLD);
        }
        assert!(
            b.is_sleeping,
            "a body at rest the whole time should be asleep by now"
        );
        b.linear_velocity = Vec3::new(LINEAR_SLEEP_VELOCITY_THRESHOLD * 2.0, 0.0, 0.0);
        b.update_sleep_state(0.001);
        assert!(!b.is_sleeping);
        assert_eq!(
            b.linear_velocity,
            Vec3::new(LINEAR_SLEEP_VELOCITY_THRESHOLD * 2.0, 0.0, 0.0),
            "waking shouldn't itself alter the velocity that caused it"
        );
    }

    #[test]
    fn wake_clears_sleeping_and_the_timer_regardless_of_velocity() {
        let mut b = RigidBody::sphere(1.0, 1.0, Vec3::ZERO);
        for _ in 0..10 {
            b.update_sleep_state(SLEEP_TIME_THRESHOLD);
        }
        assert!(b.is_sleeping);
        b.wake();
        assert!(!b.is_sleeping);
        // A single dt right after waking shouldn't be enough on its own to
        // re-sleep — the timer must have actually reset to zero, not just
        // `is_sleeping`.
        b.update_sleep_state(SLEEP_TIME_THRESHOLD * 0.99);
        assert!(!b.is_sleeping);
    }
}
