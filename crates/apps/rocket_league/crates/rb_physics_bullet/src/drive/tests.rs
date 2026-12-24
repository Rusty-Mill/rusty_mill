use super::air::*;
use super::boost::*;
use super::ground::*;
use super::jump::*;
use super::wheels::resting_contacts;
use super::*;
use crate::body::{StaticPlane, CAR_HALF_EXTENTS};
use crate::integrate;
use rb_domain::Quat;

fn wheels_for(car: &RigidBody, on_ground: bool) -> WheelContacts {
    if on_ground {
        resting_contacts(car)
    } else {
        NO_WHEEL_CONTACTS
    }
}

/// Vertical speed a ground jump's press tick leaves: the `JUMP_SPEED`
/// impulse plus its first tick of hold force (`RB-PHYSICS-001-FR-091`).
fn press_tick_jump_speed(dt: f32) -> f32 {
    JUMP_SPEED + JUMP_HOLD_ACCELERATION * dt
}

fn car() -> RigidBody {
    RigidBody::standard_car(Vec3::ZERO)
}

fn step_with_input(
    car: &mut RigidBody,
    input: &ControllerInput,
    on_ground: bool,
    boost_amount: &mut f32,
    dt: f32,
) {
    let mut jump_held = false;
    step_with_input_and_jump_state(car, input, on_ground, boost_amount, &mut jump_held, dt);
}

fn step_with_input_and_jump_state(
    car: &mut RigidBody,
    input: &ControllerInput,
    on_ground: bool,
    boost_amount: &mut f32,
    jump_held: &mut bool,
    dt: f32,
) {
    let mut double_jump_available = true;
    step_with_input_and_double_jump_state(
        car,
        input,
        on_ground,
        boost_amount,
        jump_held,
        &mut double_jump_available,
        dt,
    );
}

fn step_with_input_and_double_jump_state(
    car: &mut RigidBody,
    input: &ControllerInput,
    on_ground: bool,
    boost_amount: &mut f32,
    jump_held: &mut bool,
    double_jump_available: &mut bool,
    dt: f32,
) {
    step_with_input_and_wall(
        car,
        input,
        on_ground,
        None,
        boost_amount,
        jump_held,
        double_jump_available,
        dt,
    );
}

#[allow(clippy::too_many_arguments)]
fn step_with_input_and_wall(
    car: &mut RigidBody,
    input: &ControllerInput,
    on_ground: bool,
    wall_normal: Option<Vec3>,
    boost_amount: &mut f32,
    jump_held: &mut bool,
    double_jump_available: &mut bool,
    dt: f32,
) {
    let mut jump_hold_time_remaining = 0.0;
    step_with_input_and_hold(
        car,
        input,
        on_ground,
        wall_normal,
        boost_amount,
        jump_held,
        double_jump_available,
        &mut jump_hold_time_remaining,
        dt,
    );
}

#[allow(clippy::too_many_arguments)]
fn step_with_input_and_hold(
    car: &mut RigidBody,
    input: &ControllerInput,
    on_ground: bool,
    wall_normal: Option<Vec3>,
    boost_amount: &mut f32,
    jump_held: &mut bool,
    double_jump_available: &mut bool,
    jump_hold_time_remaining: &mut f32,
    dt: f32,
) {
    let mut flip = None;
    step_with_input_and_dodge_flip(
        car,
        input,
        on_ground,
        wall_normal,
        boost_amount,
        jump_held,
        double_jump_available,
        jump_hold_time_remaining,
        &mut flip,
        dt,
    );
}

#[allow(clippy::too_many_arguments)]
fn step_with_input_and_dodge_flip(
    car: &mut RigidBody,
    input: &ControllerInput,
    on_ground: bool,
    wall_normal: Option<Vec3>,
    boost_amount: &mut f32,
    jump_held: &mut bool,
    double_jump_available: &mut bool,
    jump_hold_time_remaining: &mut f32,
    flip: &mut Option<FlipState>,
    dt: f32,
) {
    // The helper chain above threads each field separately so older tests
    // keep their narrow signatures; pack them into one DriveState for the
    // call and unpack afterward.
    let mut state = DriveState {
        boost_amount: *boost_amount,
        boosting: false,
        boosting_time: 0.0,
        jump_held: *jump_held,
        double_jump_available: *double_jump_available,
        jump_hold_time_remaining: *jump_hold_time_remaining,
        jump_clock: super::JumpClock::default(),
        flip: *flip,
        handbrake_amount: 0.0,
        sticky_surface_up: None,
        was_on_ground: false,
        boost_used_per_second: BOOST_USED_PER_SECOND,
        dodge_forward_from_throttle: false,
        world_contact_normal: None,
        auto_flip: None,
    };
    car.clear_forces();
    apply_driven_forces(
        car,
        input,
        &wheels_for(car, on_ground),
        wall_normal,
        &mut state,
        dt,
    );
    *boost_amount = state.boost_amount;
    *jump_held = state.jump_held;
    *double_jump_available = state.double_jump_available;
    *jump_hold_time_remaining = state.jump_hold_time_remaining;
    *flip = state.flip;
    integrate::integrate_velocities(car, dt);
    clamp_velocity(car);
}

fn full_throttle() -> ControllerInput {
    ControllerInput {
        throttle: 1.0,
        ..Default::default()
    }
}

fn full_steer() -> ControllerInput {
    ControllerInput {
        steer: 1.0,
        ..Default::default()
    }
}

fn full_boost() -> ControllerInput {
    ControllerInput {
        boost: true,
        ..Default::default()
    }
}

fn full_handbrake() -> ControllerInput {
    ControllerInput {
        handbrake: true,
        ..Default::default()
    }
}

fn full_jump() -> ControllerInput {
    ControllerInput {
        jump: true,
        ..Default::default()
    }
}

fn full_pitch() -> ControllerInput {
    ControllerInput {
        pitch: Some(-1.0),
        ..Default::default()
    }
}

fn full_yaw() -> ControllerInput {
    ControllerInput {
        yaw: Some(1.0),
        ..Default::default()
    }
}

fn full_roll() -> ControllerInput {
    ControllerInput {
        roll: Some(1.0),
        ..Default::default()
    }
}

#[test]
fn neutral_input_applies_no_force_or_torque() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    step_with_input(
        &mut c,
        &ControllerInput::default(),
        true,
        &mut boost,
        1.0 / 60.0,
    );
    assert_eq!(c.linear_velocity, Vec3::ZERO);
    assert_eq!(c.angular_velocity, Vec3::ZERO);
    assert_eq!(boost, MAX_BOOST, "unused boost shouldn't drain");
}

#[test]
fn throttle_accelerates_a_grounded_car_forward() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    for _ in 0..60 {
        step_with_input(&mut c, &full_throttle(), true, &mut boost, 1.0 / 60.0);
    }
    assert!(
        c.linear_velocity.x > 0.0,
        "expected forward speed to increase, got {}",
        c.linear_velocity.x
    );
    assert!((c.linear_velocity.y).abs() < 1e-4);
    assert!((c.linear_velocity.z).abs() < 1e-4);
}

#[test]
fn throttle_stops_accelerating_at_unboosted_max_speed() {
    // RB-PHYSICS-001-FR-031: throttle's own cap is UNBOOSTED_MAX_CAR_SPEED
    // (1410 uu/s), not the boosted MAX_CAR_SPEED (2300) — see
    // UNBOOSTED_MAX_CAR_SPEED's own doc comment for why these are now
    // two separate constants.
    let mut c = car();
    let mut boost = MAX_BOOST;
    c.linear_velocity = Vec3::new(UNBOOSTED_MAX_CAR_SPEED, 0.0, 0.0);
    step_with_input(&mut c, &full_throttle(), true, &mut boost, 1.0 / 60.0);
    assert!(
        (c.linear_velocity.x - UNBOOSTED_MAX_CAR_SPEED).abs() < 1e-4,
        "expected throttle to stop pushing past UNBOOSTED_MAX_CAR_SPEED, got {}",
        c.linear_velocity.x
    );
}

#[test]
fn throttle_alone_cannot_reach_the_boosted_top_speed() {
    // The real bug RB-PHYSICS-001-FR-031 fixed: before the audit,
    // throttle shared MAX_CAR_SPEED (2300, the *boosted* cap) as its
    // own ceiling, letting a car reach boosted top speed on throttle
    // alone. Held throttle for a generous 20 simulated seconds (no
    // drag to fight against) should now plateau at UNBOOSTED_MAX_CAR_SPEED,
    // well short of MAX_CAR_SPEED.
    let mut c = car();
    let mut boost = MAX_BOOST;
    let dt = 1.0 / 60.0;
    for _ in 0..(20.0 / dt) as u32 {
        step_with_input(&mut c, &full_throttle(), true, &mut boost, dt);
    }
    assert!(
        // Since RB-PHYSICS-001-FR-058, this is a genuine taper rather
        // than a hard per-step cutoff — acceleration tapers smoothly to
        // zero over the last 10 uu/s below UNBOOSTED_MAX_CAR_SPEED, so
        // overshoot here should in practice be far smaller than a full
        // THROTTLE_ACCELERATION*dt step; the generous +30.0 margin is
        // kept only to avoid a brittle exact-value assertion.
        c.linear_velocity.x <= UNBOOSTED_MAX_CAR_SPEED + 30.0,
        "expected throttle alone to cap out at UNBOOSTED_MAX_CAR_SPEED, got {}",
        c.linear_velocity.x
    );
    assert!(
        c.linear_velocity.x < MAX_CAR_SPEED - 1.0,
        "expected throttle alone to stay well short of the boosted MAX_CAR_SPEED, got {}",
        c.linear_velocity.x
    );
}

#[test]
fn drive_speed_taper_matches_the_real_curve_breakpoints_exactly() {
    // RB-PHYSICS-001-FR-058: RocketSim's own DRIVE_SPEED_TORQUE_FACTOR_CURVE
    // is (0, 1.0), (1400, 0.1), (1410, 0.0) — confirmed exact against
    // its own RLConst.h.
    assert_eq!(drive_speed_taper(0.0), 1.0);
    assert!(
        (drive_speed_taper(1400.0) - 0.1).abs() < 1e-6,
        "expected the 1400 uu/s breakpoint to be 0.1, got {}",
        drive_speed_taper(1400.0)
    );
    assert_eq!(drive_speed_taper(UNBOOSTED_MAX_CAR_SPEED), 0.0);
    // Linear interpolation partway along each segment.
    assert!(
        (drive_speed_taper(700.0) - 0.55).abs() < 1e-4,
        "expected the midpoint of the first segment (0, 1.0)-(1400, 0.1) \
         to interpolate to 0.55, got {}",
        drive_speed_taper(700.0)
    );
    assert!(
        (drive_speed_taper(1405.0) - 0.05).abs() < 1e-4,
        "expected the midpoint of the final segment (1400, 0.1)-(1410, 0.0) \
         to interpolate to 0.05, got {}",
        drive_speed_taper(1405.0)
    );
    // Clamped outside the curve's own domain in both directions.
    assert_eq!(
        drive_speed_taper(-100.0),
        1.0,
        "expected a negative (not-yet-moving-this-way) input to clamp to full torque"
    );
    assert_eq!(
        drive_speed_taper(2000.0),
        0.0,
        "expected a speed past the curve's own domain to clamp to zero"
    );
}

#[test]
fn throttle_acceleration_tapers_well_before_reaching_unboosted_max_speed() {
    // RB-PHYSICS-001-FR-058: before this requirement, throttle applied
    // THROTTLE_ACCELERATION at full strength right up to a hard cutoff
    // at UNBOOSTED_MAX_CAR_SPEED. Real Rocket League's own curve is
    // already down to 10% strength at 1400 uu/s (10 short of the cap)
    // — this test would fail (see a ~1600 uu/s^2-scale delta instead)
    // without the taper.
    let mut c = car();
    let mut boost = MAX_BOOST;
    let dt = 1.0 / 60.0;
    c.linear_velocity = Vec3::new(1400.0, 0.0, 0.0);
    step_with_input(&mut c, &full_throttle(), true, &mut boost, dt);
    let delta = c.linear_velocity.x - 1400.0;
    let expected_full_strength_delta = THROTTLE_ACCELERATION * dt;
    assert!(
        (delta - 0.1 * expected_full_strength_delta).abs() < 1e-3,
        "expected the delta at 1400 uu/s to be ~10% of a full-strength step \
         ({}), got {}",
        0.1 * expected_full_strength_delta,
        delta
    );
}

#[test]
fn reverse_throttle_accelerates_backward() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let input = ControllerInput {
        throttle: -1.0,
        ..Default::default()
    };
    for _ in 0..60 {
        step_with_input(&mut c, &input, true, &mut boost, 1.0 / 60.0);
    }
    assert!(
        c.linear_velocity.x < 0.0,
        "expected reverse throttle to push backward, got {}",
        c.linear_velocity.x
    );
}

#[test]
fn steer_has_no_effect_on_a_stationary_car() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    step_with_input(&mut c, &full_steer(), true, &mut boost, 1.0 / 60.0);
    assert_eq!(
        c.angular_velocity,
        Vec3::ZERO,
        "a parked car shouldn't be able to turn in place"
    );
}

#[test]
fn steer_yaws_a_moving_car() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    c.linear_velocity = Vec3::new(1000.0, 0.0, 0.0);
    step_with_input(&mut c, &full_steer(), true, &mut boost, 1.0 / 60.0);
    assert!(
        c.angular_velocity.z.abs() > 0.0,
        "expected a moving car to yaw under full steer, got {:?}",
        c.angular_velocity
    );
}

#[test]
fn opposite_steer_yaws_the_opposite_way() {
    let mut left = car();
    let mut left_boost = MAX_BOOST;
    left.linear_velocity = Vec3::new(1000.0, 0.0, 0.0);
    step_with_input(&mut left, &full_steer(), true, &mut left_boost, 1.0 / 60.0);

    let mut right = car();
    let mut right_boost = MAX_BOOST;
    right.linear_velocity = Vec3::new(1000.0, 0.0, 0.0);
    let opposite = ControllerInput {
        steer: -1.0,
        ..Default::default()
    };
    step_with_input(&mut right, &opposite, true, &mut right_boost, 1.0 / 60.0);

    assert!(left.angular_velocity.z * right.angular_velocity.z < 0.0);
}

#[test]
fn boost_accelerates_a_car_regardless_of_ground_contact() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    for _ in 0..60 {
        step_with_input(&mut c, &full_boost(), false, &mut boost, 1.0 / 60.0);
    }
    assert!(
        c.linear_velocity.x > 0.0,
        "expected boost to accelerate an airborne car, got {}",
        c.linear_velocity.x
    );
}

#[test]
fn boost_accelerates_an_airborne_car_faster_than_a_grounded_one() {
    // RB-PHYSICS-001-FR-056: real Rocket League's own boost
    // acceleration is genuinely higher airborne than grounded
    // (RocketSim's own RLConst.h: BOOST_ACCEL_AIR = 3175/3 vs
    // BOOST_ACCEL_GROUND = 2975/3) -- this port's own earlier single
    // flat BOOST_ACCELERATION constant collapsed both into the
    // grounded number, understating airborne boost. One step's worth
    // of full boost from a dead stop produces a velocity delta of
    // exactly `boost_acceleration * dt` regardless of mass (force is
    // `boost_acceleration * mass`, so it cancels on integration),
    // making the exact ratio between the two directly checkable.
    let mut grounded = car();
    let mut grounded_boost = MAX_BOOST;
    step_with_input(
        &mut grounded,
        &full_boost(),
        true,
        &mut grounded_boost,
        1.0 / 60.0,
    );

    let mut airborne = car();
    let mut airborne_boost = MAX_BOOST;
    step_with_input(
        &mut airborne,
        &full_boost(),
        false,
        &mut airborne_boost,
        1.0 / 60.0,
    );

    // RB-PHYSICS-001-FR-081: grounded boost also forces full throttle (as
    // in RocketSim), so take the engine's share out to compare boost alone.
    let grounded_boost_only = grounded.linear_velocity.x - THROTTLE_ACCELERATION / 60.0;
    assert!(
        airborne.linear_velocity.x > grounded_boost_only,
        "expected airborne boost ({}) to accelerate faster than grounded boost ({})",
        airborne.linear_velocity.x,
        grounded_boost_only
    );
    let ratio = airborne.linear_velocity.x / grounded_boost_only;
    let expected_ratio = BOOST_ACCELERATION_AIR / BOOST_ACCELERATION_GROUND;
    assert!(
        (ratio - expected_ratio).abs() < 1e-4,
        "expected the airborne/grounded ratio to match RocketSim's own \
         BOOST_ACCEL_AIR/BOOST_ACCEL_GROUND ratio ({expected_ratio}), got {ratio}"
    );
}

#[test]
fn boost_drains_the_tank_over_time_and_clamps_at_zero() {
    let mut c = car();
    let mut state = DriveState::new();
    for _ in 0..600 {
        c.clear_forces();
        apply_driven_forces(
            &mut c,
            &full_boost(),
            &NO_WHEEL_CONTACTS,
            None,
            &mut state,
            1.0 / 60.0,
        );
        integrate::integrate_velocities(&mut c, 1.0 / 60.0);
        clamp_velocity(&mut c);
    }
    assert_eq!(
        state.boost_amount, 0.0,
        "expected a full tank to run out within 10s"
    );
}

#[test]
fn boost_has_no_effect_when_the_tank_is_empty() {
    let mut c = car();
    let mut boost = 0.0;
    step_with_input(&mut c, &full_boost(), false, &mut boost, 1.0 / 60.0);
    assert_eq!(c.linear_velocity, Vec3::ZERO);
    assert_eq!(boost, 0.0);
}

#[test]
fn boost_still_drains_at_max_speed_even_though_it_stops_accelerating() {
    let mut c = car();
    // A burn already running (the activation tick is free).
    let mut state = DriveState::new();
    state.boosting = true;
    c.linear_velocity = Vec3::new(MAX_CAR_SPEED, 0.0, 0.0);
    c.clear_forces();
    apply_driven_forces(
        &mut c,
        &full_boost(),
        &NO_WHEEL_CONTACTS,
        None,
        &mut state,
        1.0 / 60.0,
    );
    integrate::integrate_velocities(&mut c, 1.0 / 60.0);
    assert!(
        (c.linear_velocity.x - MAX_CAR_SPEED).abs() < 1e-4,
        "expected boost to stop pushing past MAX_CAR_SPEED, got {}",
        c.linear_velocity.x
    );
    assert!(
        state.boost_amount < MAX_BOOST,
        "expected held boost to still drain even at max speed"
    );
}

const TICK: f32 = 1.0 / 120.0;

/// One airborne 120 Hz drive tick with `state` carried between calls.
fn boost_tick(car: &mut RigidBody, state: &mut DriveState, held: bool) {
    let input = ControllerInput {
        boost: held,
        ..Default::default()
    };
    car.clear_forces();
    apply_driven_forces(car, &input, &NO_WHEEL_CONTACTS, None, state, TICK);
    integrate::integrate_velocities(car, TICK);
}

/// The activation tick applies its force with no drain, and drain starts the
/// next tick, before that tick's force. Captures agree: across 20 airborne
/// press edges forward acceleration starts one tick before the first tank drop.
#[test]
fn the_boost_activation_tick_pushes_without_draining() {
    let mut c = car();
    let mut state = DriveState::new();
    boost_tick(&mut c, &mut state, true);
    assert_eq!(state.boost_amount, MAX_BOOST, "no drain on activation");
    assert_close(
        c.linear_velocity.x,
        BOOST_ACCELERATION_AIR * TICK,
        "activation tick force",
    );
}

#[test]
fn boost_drains_from_the_second_tick_before_that_ticks_push() {
    let mut c = car();
    let mut state = DriveState::new();
    boost_tick(&mut c, &mut state, true);
    boost_tick(&mut c, &mut state, true);
    assert_close(
        state.boost_amount,
        MAX_BOOST - BOOST_USED_PER_SECOND * TICK,
        "one drain after two active ticks",
    );
    assert_close(
        c.linear_velocity.x,
        2.0 * BOOST_ACCELERATION_AIR * TICK,
        "both ticks push",
    );
}

#[test]
fn a_full_tank_burns_for_361_pushing_ticks_at_120_hz() {
    let mut c = car();
    let mut state = DriveState::new();
    let mut pushing = 0;
    for _ in 0..500 {
        boost_tick(&mut c, &mut state, true);
        c.linear_velocity = Vec3::ZERO;
        if state.boosting {
            pushing += 1;
        }
    }
    assert_eq!(state.boost_amount, 0.0);
    assert_eq!(pushing, 361, "activation tick plus 360 drained ticks");
}

#[test]
fn the_tick_that_empties_the_tank_does_not_push() {
    let mut c = car();
    let mut state = DriveState::new();
    state.boost_amount = BOOST_USED_PER_SECOND * TICK * 1.5;
    boost_tick(&mut c, &mut state, true);
    boost_tick(&mut c, &mut state, true);
    let after_two = c.linear_velocity.x;
    assert_close(
        after_two,
        2.0 * BOOST_ACCELERATION_AIR * TICK,
        "two pushing ticks",
    );
    boost_tick(&mut c, &mut state, true);
    assert_eq!(state.boost_amount, 0.0);
    assert!(!state.boosting, "deactivated before this tick's force");
    assert_close(
        c.linear_velocity.x,
        after_two,
        "no push on the emptying tick",
    );
}

/// Air throttle is suppressed only while boost actually pushes, so the
/// emptying tick has it back.
#[test]
fn air_throttle_returns_on_the_tick_that_empties_the_tank() {
    let mut c = car();
    let mut state = DriveState::new();
    state.boost_amount = BOOST_USED_PER_SECOND * TICK * 1.5;
    let input = ControllerInput {
        boost: true,
        throttle: 1.0,
        ..Default::default()
    };
    for _ in 0..3 {
        c.clear_forces();
        apply_driven_forces(&mut c, &input, &NO_WHEEL_CONTACTS, None, &mut state, TICK);
        integrate::integrate_velocities(&mut c, TICK);
    }
    let boosted = 2.0 * BOOST_ACCELERATION_AIR * TICK;
    let air_throttle = THROTTLE_AIR_ACCELERATION * TICK;
    assert_close(
        c.linear_velocity.x,
        boosted + air_throttle,
        "boost on ticks 1 and 2, air throttle alone on the emptying tick 3",
    );
}

/// Angular velocity after a dodge press tick at 120 Hz: the flip torque
/// acts on the press tick itself, with air control already off
/// (RB-PHYSICS-001-FR-085).
fn flip_spin_after_press_tick(input: &ControllerInput) -> Vec3 {
    let mut c = car();
    let mut state = DriveState::new();
    c.clear_forces();
    apply_driven_forces(&mut c, input, &NO_WHEEL_CONTACTS, None, &mut state, TICK);
    integrate::integrate_velocities(&mut c, TICK);
    c.angular_velocity
}

/// The press tick's spin from a flip spin of `flip_spin`, starting at rest:
/// air control with pitch locked, which stays on through a flip
/// (`RB-PHYSICS-001-FR-093`), then the flip torque, which its damping never
/// sees (`RB-PHYSICS-001-FR-097`).
fn press_tick_spin(flip_spin: Vec3, input: &ControllerInput) -> Vec3 {
    let mut c = car();
    apply_air_control(&mut c, input, 0.0, TICK);
    c.angular_velocity + flip_spin
}

/// One grounded `apply_ground_control` tick on a car facing +X (right is
/// +Y), with `throttle` as the effective throttle.
fn ground_tick(velocity: Vec3, throttle: f32, handbrake_amount: f32) -> Vec3 {
    let mut c = car();
    c.linear_velocity = velocity;
    let input = ControllerInput {
        throttle,
        handbrake: handbrake_amount > 0.0,
        ..Default::default()
    };
    let wheels = resting_contacts(&c);
    apply_ground_control(
        &mut c,
        &wheels,
        &input,
        throttle,
        Vec3::new(1.0, 0.0, 0.0),
        handbrake_amount,
        TICK,
    );
    c.linear_velocity
}

fn assert_close(got: f32, expected: f32, what: &str) {
    assert!(
        (got - expected).abs() < 1e-3,
        "{what}: got {got}, expected {expected}"
    );
}

#[test]
fn slip_ratio_is_zero_at_the_lateral_threshold_and_one_when_purely_sideways() {
    assert_eq!(slip_ratio(1000.0, SLIP_LATERAL_SPEED_THRESHOLD), 0.0);
    assert_eq!(slip_ratio(0.0, -300.0), 1.0);
    assert_close(slip_ratio(-300.0, 100.0), 0.25, "mixed slip");
}

/// `|throttle| <= 0.01` coasts (inputs are 1/127-quantized, so 0.0079 is the
/// smallest nonzero value and 0.0157 the next); RocketSim's 0.001 would drive
/// on 0.0079.
#[test]
fn throttle_inside_one_percent_coasts_like_the_game() {
    let coast = (0.0, COASTING_BRAKE_FACTOR);
    for t in [0.0079, -0.0079, 0.01, -0.01] {
        assert_eq!(pedals(t, 1000.0, false), coast, "throttle {t} coasts");
    }
    assert_eq!(pedals(0.0157, 1000.0, false), (0.0157, 0.0), "drives");
    assert_eq!(pedals(-0.0157, 1000.0, false), (0.0, 1.0), "reverse brakes");
}

/// The game round-trips every analog input through a byte before the car
/// sees it: `f = v < 0 ? max(v * 128, -128) : min(v * 127, 127)`,
/// `byte = floor(f + 128 + 0.5)`, decoded `(byte - 128) / 128` below 128 and
/// `/ 127` from 128 up. Confirmed on 18 captures: the spin from +0.5 over the
/// spin from -0.5 is 1.0079 on roll.
#[test]
fn analog_inputs_round_trip_through_a_byte_like_the_game() {
    assert_eq!(quantize_analog(0.0), 0.0);
    assert_eq!(quantize_analog(1.0), 1.0);
    assert_eq!(quantize_analog(-1.0), -1.0);
    assert_close(quantize_analog(0.5), 64.0 / 127.0, "+0.5 reads 64/127");
    assert_eq!(quantize_analog(-0.5), -0.5, "-0.5 is exact");
    assert_close(
        quantize_analog(1.0 / 127.0),
        1.0 / 127.0,
        "one positive step",
    );
    assert_close(
        quantize_analog(-1.0 / 128.0),
        -1.0 / 128.0,
        "one negative step",
    );
    assert_eq!(
        quantize_analog(0.001),
        0.0,
        "below half a step rounds to zero"
    );
    assert_eq!(quantize_analog(-0.003), 0.0);
}

#[test]
fn quantizing_clamps_out_of_range_inputs_and_survives_nan() {
    assert_eq!(quantize_analog(3.0), 1.0);
    assert_eq!(quantize_analog(-3.0), -1.0);
    assert_eq!(quantize_analog(f32::NAN), 0.0);
}

#[test]
fn quantizing_a_controller_input_leaves_buttons_and_missing_sticks_alone() {
    let input = ControllerInput {
        throttle: 0.5,
        steer: -0.5,
        pitch: Some(0.5),
        yaw: None,
        roll: Some(-1.0),
        jump: true,
        boost: true,
        handbrake: true,
    };
    let q = quantize_input(input);
    assert_close(q.throttle, 64.0 / 127.0, "throttle");
    assert_eq!(q.steer, -0.5);
    assert_close(q.pitch.unwrap_or(f32::NAN), 64.0 / 127.0, "pitch");
    assert_eq!(
        q.yaw, None,
        "a stick the source cannot recover stays missing"
    );
    assert_eq!(q.roll, Some(-1.0));
    assert!(q.jump && q.boost && q.handbrake);
}

#[test]
fn pedals_follow_rocketsims_throttle_and_brake_rules() {
    assert_eq!(pedals(1.0, 1000.0, false), (1.0, 0.0), "driving");
    assert_eq!(
        pedals(0.0, 1000.0, false),
        (0.0, COASTING_BRAKE_FACTOR),
        "coasting"
    );
    assert_eq!(pedals(0.0, 20.0, false), (0.0, 1.0), "slow coast stops");
    assert_eq!(pedals(-1.0, 1000.0, false), (0.0, 1.0), "reverse brakes");
    assert_eq!(
        pedals(-1.0, 20.0, false),
        (-1.0, 0.0),
        "slow reverse drives"
    );
    assert_eq!(pedals(0.0, 1000.0, true), (0.0, 0.0), "handbrake: no brake");
    assert_eq!(
        pedals(-1.0, 1000.0, true),
        (-1.0, 0.0),
        "handbrake: no brake"
    );
}

/// `RB-PHYSICS-001-FR-144`: under the handbrake (no brake) a reverse throttle
/// pushes against a forward-moving car with the engine, and the engine fades
/// with the car's speed in either direction, so at 1400 uu/s it barely
/// slows the car (the game: 1400 -> 1309 uu/s over 0.75 s) and at 600 uu/s it
/// slows it clearly.
#[test]
fn a_reverse_throttle_under_the_handbrake_fades_with_speed_like_a_forward_one() {
    let drop_at = |speed: f32| speed - ground_tick(Vec3::new(speed, 0.0, 0.0), -1.0, 1.0).x;
    assert!(drop_at(1400.0) < 2.0, "1400 uu/s: {}", drop_at(1400.0));
    assert!(drop_at(600.0) > 4.0, "600 uu/s: {}", drop_at(600.0));
}

/// `RB-PHYSICS-001-FR-145`: a short boost press gives no air throttle for the
/// whole `BOOST_MIN_TIME` burn.
#[test]
fn a_short_boost_press_gives_no_air_throttle_but_the_wheels_see_the_real_throttle() {
    let released = ControllerInput {
        throttle: -1.0,
        ..Default::default()
    };
    let mut state = DriveState::new();
    assert_eq!(air_throttle(&released, &state), -1.0, "not boosting");
    state.boosting = true;
    state.boosting_time = BOOST_MIN_TIME / 2.0;
    assert_eq!(
        air_throttle(&released, &state),
        0.0,
        "burning: no air throttle"
    );
    // FR-148: the wheels see the real throttle during the minimum burn (a
    // reverse press brakes while the boost keeps pushing, fuzz_103).
    assert_eq!(effective_throttle(&released, &state), -1.0, "burning");
    let held = ControllerInput {
        boost: true,
        ..released
    };
    assert_eq!(effective_throttle(&held, &state), 1.0, "button held");
    state.boosting_time = BOOST_MIN_TIME;
    assert_eq!(air_throttle(&released, &state), -1.0, "burn over");
    state.boosting_time = BOOST_MIN_TIME / 2.0;
    state.boost_amount = 0.0;
    assert_eq!(air_throttle(&released, &state), -1.0, "empty tank");
}

#[test]
fn tire_grip_follows_the_slip_curve_and_blends_in_the_handbrake() {
    assert_eq!(tire_grip(0.0, 0.0), (1.0, 1.0));
    assert_close(tire_grip(1.0, 0.0).0, 0.2, "full slide lateral");
    let (lateral, longitudinal) = tire_grip(0.0, 1.0);
    assert_close(lateral, HANDBRAKE_LAT_FRICTION_FACTOR, "handbrake lateral");
    assert_close(longitudinal, 0.5, "handbrake longitudinal");
    assert_close(tire_grip(0.0, 0.5).0, 0.55, "half handbrake lateral");
}

#[test]
fn handbrake_ramps_up_at_the_rise_rate_and_down_at_the_fall_rate() {
    assert_close(ramp_handbrake(0.0, true, TICK), 5.0 * TICK, "rise");
    assert_eq!(ramp_handbrake(0.99, true, TICK), 1.0, "clamped at full");
    assert_close(ramp_handbrake(1.0, false, TICK), 1.0 - 2.0 * TICK, "fall");
    assert_eq!(ramp_handbrake(0.0, false, TICK), 0.0, "clamped at zero");
}

#[test]
fn rolling_tires_cancel_lateral_velocity_at_rocketsims_rate() {
    // 4 uu/s sideways is at the slip threshold: full grip. Four wheels at
    // 0.2 * CAR_MASS_BT / 3 = 12/s each through the centre of mass would
    // remove 48/s; spin at the contact points takes some of that.
    let v = ground_tick(Vec3::new(1000.0, 4.0, 0.0), 1.0, 0.0);
    let removed_per_second = (4.0 - v.y) / 4.0 / TICK;
    assert!(
        removed_per_second > 10.0 && removed_per_second < 48.0,
        "rate {removed_per_second}"
    );
}

#[test]
fn a_full_slide_loses_a_fifth_of_the_lateral_speed_a_rolling_car_does() {
    // LAT_FRICTION_CURVE: grip 1 rolling, 0.2 sliding fully sideways.
    let rolling = ground_tick(Vec3::new(1000.0, 4.0, 0.0), 1.0, 0.0);
    let sliding = ground_tick(Vec3::new(0.0, 500.0, 0.0), 1.0, 0.0);
    let rolling_share = (4.0 - rolling.y) / 4.0;
    let sliding_share = (500.0 - sliding.y) / 500.0;
    assert_close(sliding_share / rolling_share, 0.2, "grip ratio");
}

#[test]
fn a_coasting_car_decelerates_at_the_coasting_rate_both_ways() {
    let coast = BRAKE_DECELERATION * COASTING_BRAKE_FACTOR * TICK;
    let forward = ground_tick(Vec3::new(1000.0, 0.0, 0.0), 0.0, 0.0);
    assert_close(forward.x, 1000.0 - coast, "forward coast");
    let reverse = ground_tick(Vec3::new(-1000.0, 0.0, 0.0), 0.0, 0.0);
    assert_close(reverse.x, -1000.0 + coast, "reverse coast");
}

#[test]
fn opposing_throttle_brakes_at_full_brake_deceleration() {
    let v = ground_tick(Vec3::new(1000.0, 0.0, 0.0), -1.0, 0.0);
    assert_close(v.x, 1000.0 - BRAKE_DECELERATION * TICK, "braking");
}

/// The real game's brake has no effective-mass term: each wheel removes
/// `113.73963 * 60 * dt * v` of impulse below its clamp, so four wheels on a
/// 180-mass car remove `1 - 4 * 113.73963 * 60 * dt / 180 = -0.2638` of the
/// speed per 120 Hz tick: a slow coasting car overshoots zero and rings.
/// Measured on the owner's captures: mean -0.2632 over 227 ticks (flat
/// grounded coasting, 5 < |v| <= 10 uu/s).
#[test]
fn a_slow_coasting_car_overshoots_zero_by_a_quarter_each_tick() {
    for speed in [6.0_f32, 8.0, 10.0] {
        let ratio = ground_tick(Vec3::new(speed, 0.0, 0.0), 0.0, 0.0).x / speed;
        assert!(
            (ratio - -0.2638).abs() < 0.01,
            "speed {speed}: v(k+1)/v(k) = {ratio}, expected about -0.2638"
        );
    }
}

#[test]
fn a_handbraking_car_does_not_coast_brake() {
    let v = ground_tick(Vec3::new(1000.0, 0.0, 0.0), 0.0, 1.0);
    assert_eq!(v.x, 1000.0);
}

#[test]
fn releasing_steer_lets_a_grounded_cars_turn_die_away() {
    // Straight wheels with grip resist a released turn's yaw: it decays
    // over ticks rather than stopping at once (RB-PHYSICS-001-FR-086).
    let mut c = car();
    c.linear_velocity = Vec3::new(1000.0, 0.0, 0.0);
    c.angular_velocity = Vec3::new(0.0, 0.0, 2.0);
    let mut boost = MAX_BOOST;
    step_with_input(&mut c, &full_throttle(), true, &mut boost, TICK);
    let after_one = c.angular_velocity.z;
    assert!(
        after_one > 0.0 && after_one < 2.0,
        "yaw after one tick {after_one}"
    );
    for _ in 0..60 {
        step_with_input(&mut c, &full_throttle(), true, &mut boost, TICK);
    }
    assert!(
        c.angular_velocity.z.abs() < 0.2,
        "yaw after 0.5 s {}",
        c.angular_velocity.z
    );
}

#[test]
fn bicycle_yaw_rate_blends_halfway_at_half_handbrake() {
    let normal = bicycle_yaw_rate_for_tests(1000.0, 1.0, 0.0);
    let powerslide = bicycle_yaw_rate_for_tests(1000.0, 1.0, 1.0);
    let half = bicycle_yaw_rate_for_tests(1000.0, 1.0, 0.5);
    assert!(
        (half - normal).abs() < (powerslide - normal).abs(),
        "half {half} should sit between {normal} and {powerslide}"
    );
    assert!((half - powerslide).abs() < (powerslide - normal).abs());
}

#[test]
fn tire_grip_does_not_act_on_an_airborne_car() {
    let mut c = car();
    c.linear_velocity = Vec3::new(0.0, 500.0, 0.0);
    let mut boost = MAX_BOOST;
    step_with_input(&mut c, &full_handbrake(), false, &mut boost, 1.0 / 120.0);
    assert_eq!(c.linear_velocity.y, 500.0);
}

#[test]
fn jump_gives_a_grounded_car_upward_velocity() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    step_with_input(&mut c, &full_jump(), true, &mut boost, 1.0 / 60.0);
    assert!(
        (c.linear_velocity.z - press_tick_jump_speed(1.0 / 60.0)).abs() < 1.0,
        "expected roughly JUMP_SPEED plus one tick of hold, got {}",
        c.linear_velocity.z
    );
}

#[test]
fn holding_jump_does_not_refire_every_step() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    step_with_input_and_jump_state(
        &mut c,
        &full_jump(),
        true,
        &mut boost,
        &mut jump_held,
        1.0 / 60.0,
    );
    let velocity_after_first_press = c.linear_velocity.z;
    // Still held, still (nominally) grounded — a second call with the
    // same jump_held state must not add a second impulse.
    step_with_input_and_jump_state(
        &mut c,
        &full_jump(),
        true,
        &mut boost,
        &mut jump_held,
        1.0 / 60.0,
    );
    assert!(
        c.linear_velocity.z <= velocity_after_first_press + 1.0,
        "expected holding jump to not re-fire a second impulse, \
         velocity after first press={velocity_after_first_press}, after second={}",
        c.linear_velocity.z
    );
}

#[test]
fn releasing_and_repressing_jump_fires_again() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    step_with_input_and_jump_state(
        &mut c,
        &full_jump(),
        true,
        &mut boost,
        &mut jump_held,
        1.0 / 60.0,
    );
    let velocity_after_first_press = c.linear_velocity.z;
    // Release, then press again — this must fire a second impulse.
    step_with_input_and_jump_state(
        &mut c,
        &ControllerInput::default(),
        true,
        &mut boost,
        &mut jump_held,
        1.0 / 60.0,
    );
    step_with_input_and_jump_state(
        &mut c,
        &full_jump(),
        true,
        &mut boost,
        &mut jump_held,
        1.0 / 60.0,
    );
    assert!(
        c.linear_velocity.z > velocity_after_first_press,
        "expected releasing then re-pressing jump to fire again, \
         velocity after first press={velocity_after_first_press}, after second press={}",
        c.linear_velocity.z
    );
}

#[test]
fn double_jump_gives_an_airborne_car_upward_velocity_when_available() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    // step_with_input's throwaway jump_held/double_jump_available both
    // start fresh (unheld, available), so a single airborne jump press
    // here is exactly the "double jump available" case.
    step_with_input(&mut c, &full_jump(), false, &mut boost, 1.0 / 60.0);
    assert!(
        (c.linear_velocity.z - JUMP_SPEED).abs() < 1.0,
        "expected roughly JUMP_SPEED upward velocity from an available double jump, got {}",
        c.linear_velocity.z
    );
}

#[test]
fn double_jump_has_no_effect_when_unavailable() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = false;
    step_with_input_and_double_jump_state(
        &mut c,
        &full_jump(),
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert_eq!(
        c.linear_velocity.z, 0.0,
        "expected an unavailable double jump to add no upward velocity"
    );
}

#[test]
fn double_jump_is_consumed_after_use_and_does_not_refire() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    step_with_input_and_double_jump_state(
        &mut c,
        &full_jump(),
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    let velocity_after_double_jump = c.linear_velocity.z;
    assert!(
        !double_jump_available,
        "expected using the double jump to consume it"
    );

    // Release, then press again while still airborne — must not fire a
    // second impulse now that the double jump is spent.
    step_with_input_and_double_jump_state(
        &mut c,
        &ControllerInput::default(),
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    step_with_input_and_double_jump_state(
        &mut c,
        &full_jump(),
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        (c.linear_velocity.z - velocity_after_double_jump).abs() < 1.0,
        "expected a spent double jump to not refire, velocity after first use=\
         {velocity_after_double_jump}, after second press={}",
        c.linear_velocity.z
    );
}

#[test]
fn landing_restores_double_jump_availability() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = false;
    step_with_input_and_double_jump_state(
        &mut c,
        &ControllerInput::default(),
        true,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        double_jump_available,
        "expected touching the ground to restore the double jump"
    );
}

#[test]
fn wall_jump_pushes_an_airborne_car_outward_and_upward() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let wall_normal = Vec3::new(1.0, 0.0, 0.0);
    step_with_input_and_wall(
        &mut c,
        &full_jump(),
        false,
        Some(wall_normal),
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        (c.linear_velocity.x - WALL_JUMP_HORIZONTAL_SPEED).abs() < 1.0,
        "expected roughly WALL_JUMP_HORIZONTAL_SPEED outward velocity along the wall normal, \
         got {}",
        c.linear_velocity.x
    );
    assert!(
        (c.linear_velocity.z - JUMP_SPEED).abs() < 1.0,
        "expected roughly JUMP_SPEED upward velocity, got {}",
        c.linear_velocity.z
    );
}

#[test]
fn wall_jump_has_no_effect_while_grounded() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    step_with_input_and_wall(
        &mut c,
        &full_jump(),
        true,
        Some(Vec3::new(1.0, 0.0, 0.0)),
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        (c.linear_velocity.z - press_tick_jump_speed(1.0 / 60.0)).abs() < 1.0,
        "expected the ordinary ground jump, not a wall-jump push-off, got {:?}",
        c.linear_velocity
    );
    assert_eq!(
        c.linear_velocity.x, 0.0,
        "grounded jump shouldn't apply any wall push-off even if wall_normal is Some"
    );
}

#[test]
fn wall_jump_takes_priority_over_double_jump_without_consuming_it() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    step_with_input_and_wall(
        &mut c,
        &full_jump(),
        false,
        Some(Vec3::new(1.0, 0.0, 0.0)),
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        c.linear_velocity.x > 0.0,
        "expected a wall jump (outward velocity), not a plain double jump, got {:?}",
        c.linear_velocity
    );
    assert!(
        double_jump_available,
        "expected a wall jump to leave the double jump available (not consume it)"
    );
}

#[test]
fn wall_contact_restores_double_jump_availability() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = false;
    step_with_input_and_wall(
        &mut c,
        &ControllerInput::default(),
        false,
        Some(Vec3::new(1.0, 0.0, 0.0)),
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        double_jump_available,
        "expected touching a wall to restore the double jump, matching real Rocket \
         League's any-surface-contact-refills-your-second-jump rule"
    );
}

#[test]
fn dodge_gives_forward_velocity_and_spin_when_pitched_in_the_air() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut c,
        &input,
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        (c.linear_velocity.x - DODGE_SPEED).abs() < 1.0,
        "expected roughly DODGE_SPEED forward velocity, got {}",
        c.linear_velocity.x
    );
    // The flip spins the car nose down from the press tick (RB-PHYSICS-001-FR-085).
    // The flip noses the car down on the press tick.
    let spin = flip_spin_after_press_tick(&input);
    let expected = press_tick_spin(Vec3::new(0.0, FLIP_TORQUE_FORWARD / 120.0, 0.0), &input);
    assert_close(spin.y, expected.y, "pitch spin");
}

#[test]
fn dodge_gives_lateral_velocity_and_spin_when_rolled_in_the_air() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        roll: Some(1.0),
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut c,
        &input,
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        (c.linear_velocity.y - DODGE_SPEED).abs() < 1.0,
        "expected roughly DODGE_SPEED lateral velocity, got {}",
        c.linear_velocity.y
    );
    // A dodge to the right rolls the right side down on the press tick.
    let spin = flip_spin_after_press_tick(&input);
    let expected = press_tick_spin(Vec3::new(-FLIP_TORQUE_SIDE / 120.0, 0.0, 0.0), &input);
    assert_close(spin.x, expected.x, "roll spin");
}

#[test]
fn small_stick_deflection_below_deadzone_still_gives_a_plain_double_jump() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        pitch: Some(0.05), // below DODGE_DEADZONE (0.1)
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut c,
        &input,
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert_eq!(
        c.linear_velocity.x, 0.0,
        "expected no dodge push-off from a below-deadzone stick deflection"
    );
    assert!(
        (c.linear_velocity.z - JUMP_SPEED).abs() < 1.0,
        "expected a plain double jump instead, got {}",
        c.linear_velocity.z
    );
}

#[test]
fn dodge_consumes_the_double_jump_same_as_a_plain_one() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut c,
        &input,
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        !double_jump_available,
        "expected a dodge to spend the double jump, same as a plain one"
    );
}

#[test]
fn opposite_pitch_dodges_the_opposite_direction() {
    let mut left = car();
    let mut left_boost = MAX_BOOST;
    let mut left_jump_held = false;
    let mut left_double_jump_available = true;
    let forward_input = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut left,
        &forward_input,
        false,
        &mut left_boost,
        &mut left_jump_held,
        &mut left_double_jump_available,
        1.0 / 60.0,
    );

    let mut right = car();
    let mut right_boost = MAX_BOOST;
    let mut right_jump_held = false;
    let mut right_double_jump_available = true;
    let backward_input = ControllerInput {
        jump: true,
        pitch: Some(1.0),
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut right,
        &backward_input,
        false,
        &mut right_boost,
        &mut right_jump_held,
        &mut right_double_jump_available,
        1.0 / 60.0,
    );

    assert!(left.linear_velocity.x * right.linear_velocity.x < 0.0);
    assert!(left.angular_velocity.y * right.angular_velocity.y < 0.0);
}

#[test]
fn a_diagonal_dodge_combines_pitch_and_roll() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        roll: Some(1.0),
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut c,
        &input,
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    // RB-PHYSICS-001-FR-072: a diagonal dodge's combined (pitch, roll)
    // direction is normalized to unit length before scaling by
    // DODGE_SPEED, matching RocketSim's own confirmed real
    // `dodgeDir.safeNormalized()` step — so each axis gets
    // DODGE_SPEED / sqrt(2), not a full DODGE_SPEED each (which would
    // make a diagonal dodge sqrt(2) times faster than an
    // axis-aligned one).
    let expected = DODGE_SPEED / std::f32::consts::SQRT_2;
    assert!(
        (c.linear_velocity.x - expected).abs() < 1.0,
        "expected the forward component of a diagonal dodge, got {}",
        c.linear_velocity.x
    );
    assert!(
        (c.linear_velocity.y - expected).abs() < 1.0,
        "expected the lateral component of a diagonal dodge, got {}",
        c.linear_velocity.y
    );
    let total_magnitude = (c.linear_velocity.x.powi(2) + c.linear_velocity.y.powi(2)).sqrt();
    assert!(
        (total_magnitude - DODGE_SPEED).abs() < 1.0,
        "expected a diagonal dodge's total magnitude to match an \
         axis-aligned one's DODGE_SPEED, got {total_magnitude}"
    );
}

#[test]
fn a_yaw_only_press_fires_a_sideways_dodge_like_roll() {
    // RB-PHYSICS-001-FR-073: real Rocket League's dodgeDir.y combines
    // yaw + roll, so a pure yaw stick nudge (no roll held) fires the
    // same sideways dodge a roll-only press would.
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        yaw: Some(1.0),
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut c,
        &input,
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        (c.linear_velocity.y - DODGE_SPEED).abs() < 1.0,
        "expected roughly DODGE_SPEED lateral velocity from yaw alone, got {}",
        c.linear_velocity.y
    );
    // Yaw folds into the dodge's side direction: the same roll spin.
    let spin = flip_spin_after_press_tick(&input);
    let expected = press_tick_spin(Vec3::new(-FLIP_TORQUE_SIDE / 120.0, 0.0, 0.0), &input);
    assert_close(spin.x, expected.x, "roll spin");
}

#[test]
fn yaw_against_air_roll_is_a_stall_not_a_double_jump() {
    // RB-PHYSICS-001-FR-104: yaw and roll feed one side value (FR-073), so
    // equal and opposite they cancel the flip's direction; the stick's
    // total deflection (2.0) still makes the press a flip (RocketSim's
    // `dodgeDeadzone`). A stall: no impulse, and the flip is spent.
    // test2.jsonl 15.617 s.
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        roll: Some(1.0),
        yaw: Some(-1.0),
        ..Default::default()
    };
    assert_eq!(dodge_direction(&input, false), Some((0.0, 0.0)));
    step_with_input_and_double_jump_state(
        &mut c,
        &input,
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert_eq!(c.linear_velocity.y, 0.0);
    assert!(
        c.linear_velocity.z.abs() < 1.0,
        "expected no double jump, got vz {}",
        c.linear_velocity.z
    );
    assert!(!double_jump_available, "a stall spends the flip");
}

#[test]
fn a_small_stick_deflection_double_jumps() {
    // Under FLIP_INPUT_DEADZONE in total: a double jump, not a flip.
    let input = ControllerInput {
        jump: true,
        pitch: Some(-0.2),
        yaw: Some(0.2),
        ..Default::default()
    };
    assert_eq!(dodge_direction(&input, false), None);
}

#[test]
fn normalize_dodge_direction_preserves_a_single_axis() {
    // A pure axis-aligned dodge (the other axis exactly zero) is
    // unaffected: normalizing (1.0, 0.0) or (0.0, 1.0) yields the same
    // unit value back.
    assert_eq!(normalize_dodge_direction(1.0, 0.0), (1.0, 0.0));
    assert_eq!(normalize_dodge_direction(0.0, 1.0), (0.0, 1.0));
    assert_eq!(normalize_dodge_direction(-1.0, 0.0), (-1.0, 0.0));
}

#[test]
fn normalize_dodge_direction_normalizes_a_diagonal_to_unit_length() {
    let (pitch, roll) = normalize_dodge_direction(1.0, 1.0);
    let magnitude = (pitch * pitch + roll * roll).sqrt();
    assert!(
        (magnitude - 1.0).abs() < 1e-6,
        "expected a diagonal direction to normalize to unit length, got {magnitude}"
    );
    assert!(
        (pitch - roll).abs() < 1e-6,
        "expected an equal 45-degree split"
    );
}

#[test]
fn normalize_dodge_direction_snaps_a_near_axis_aligned_input_to_a_pure_axis() {
    // RB-PHYSICS-001-FR-074: RocketSim's own post-normalization
    // small-component zeroing snaps a near-axis-aligned diagonal (e.g.
    // a stick nudged almost, but not quite, purely forward) to a pure
    // single-axis dodge instead of leaving a tiny perpendicular
    // component. pitch=1.0, roll=0.05 normalizes to roll ~= 0.05,
    // well below DODGE_DIRECTION_SNAP_THRESHOLD (0.1).
    let (pitch, roll) = normalize_dodge_direction(1.0, 0.05);
    assert_eq!(
        roll, 0.0,
        "expected the tiny roll component to snap to zero"
    );
    assert!(
        pitch > 0.9,
        "expected the pitch component to stay close to its full unit magnitude, got {pitch}"
    );
}

#[test]
fn normalize_dodge_direction_does_not_snap_a_clearly_diagonal_input() {
    // A genuinely diagonal input (both axes well above the snap
    // threshold once normalized) is unaffected by the snap.
    let (pitch, roll) = normalize_dodge_direction(1.0, 0.5);
    assert!(
        pitch.abs() >= DODGE_DIRECTION_SNAP_THRESHOLD
            && roll.abs() >= DODGE_DIRECTION_SNAP_THRESHOLD,
        "expected neither component to snap to zero, got ({pitch}, {roll})"
    );
    assert!(roll > 0.0, "expected the roll component to stay nonzero");
}

#[test]
fn normalize_dodge_direction_is_zero_for_zero_input() {
    assert_eq!(normalize_dodge_direction(0.0, 0.0), (0.0, 0.0));
}

#[test]
fn dodge_speed_scale_matches_the_real_curve() {
    // RB-PHYSICS-001-FR-059: RocketSim's own
    // FLIP_BACKWARD_IMPULSE_MAX_SPEED_SCALE (2.5) and
    // FLIP_SIDE_IMPULSE_MAX_SPEED_SCALE (1.9) confirmed exact against
    // its own RLConst.h.
    assert_eq!(dodge_speed_scale(0.0, 2.5), 1.0);
    assert_eq!(dodge_speed_scale(MAX_CAR_SPEED, 2.5), 2.5);
    assert!(
        (dodge_speed_scale(MAX_CAR_SPEED / 2.0, 2.5) - 1.75).abs() < 1e-4,
        "expected the midpoint to interpolate to 1.75, got {}",
        dodge_speed_scale(MAX_CAR_SPEED / 2.0, 2.5)
    );
    assert_eq!(
        dodge_speed_scale(MAX_CAR_SPEED * 2.0, 2.5),
        2.5,
        "expected speed past MAX_CAR_SPEED to clamp"
    );
    assert_eq!(
        dodge_speed_scale(-MAX_CAR_SPEED, 1.9),
        1.9,
        "expected the scale to use the speed's magnitude, not its sign"
    );
}

#[test]
fn dodge_pitch_is_backward_matches_the_real_classification() {
    // Below DODGE_BACKWARD_CLASSIFICATION_SPEED_THRESHOLD, classification
    // falls back to stick direction alone.
    assert!(dodge_pitch_is_backward(-1.0, 0.0));
    assert!(!dodge_pitch_is_backward(1.0, 0.0));
    // At speed, classification compares dodge direction to current
    // motion: opposing directions count as "backward" (a real backward
    // dodge, or a forward dodge while already moving backward).
    assert!(dodge_pitch_is_backward(-1.0, MAX_CAR_SPEED));
    assert!(dodge_pitch_is_backward(1.0, -MAX_CAR_SPEED));
    assert!(!dodge_pitch_is_backward(1.0, MAX_CAR_SPEED));
    assert!(!dodge_pitch_is_backward(-1.0, -MAX_CAR_SPEED));
}

#[test]
fn a_backward_dodge_scales_up_with_current_forward_speed() {
    // RB-PHYSICS-001-FR-059: a dodge opposing the car's own current
    // motion now scales up toward DODGE_BACKWARD_SPEED_SCALE as speed
    // rises, matching RocketSim's own confirmed
    // FLIP_BACKWARD_IMPULSE_MAX_SPEED_SCALE — this test would see a
    // plain DODGE_SPEED-sized delta instead, without the scale.
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    c.linear_velocity = Vec3::new(MAX_CAR_SPEED, 0.0, 0.0);
    let before = c.linear_velocity.x;
    let input = ControllerInput {
        jump: true,
        pitch: Some(1.0),
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut c,
        &input,
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    let delta = c.linear_velocity.x - before;
    assert!(
        (delta - (-DODGE_SPEED * DODGE_BACKWARD_SPEED_SCALE * DODGE_BACKWARD_SCALE_X)).abs() < 1.0,
        "expected a backward dodge at max speed to scale to DODGE_SPEED \
         * DODGE_BACKWARD_SPEED_SCALE * DODGE_BACKWARD_SCALE_X, got delta {}",
        delta
    );
}

#[test]
fn a_forward_dodge_does_not_scale_with_current_forward_speed() {
    // The real forward-dodge scale is exactly 1.0 (RocketSim's own
    // FLIP_FORWARD_IMPULSE_MAX_SPEED_SCALE) — a forward dodge stays at
    // DODGE_SPEED regardless of current speed, unlike a backward or
    // side dodge.
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    // Half speed, so the result stays under the MAX_CAR_SPEED cap
    // (RB-PHYSICS-001-FR-103).
    c.linear_velocity = Vec3::new(MAX_CAR_SPEED * 0.5, 0.0, 0.0);
    let before = c.linear_velocity.x;
    let input = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut c,
        &input,
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    let delta = c.linear_velocity.x - before;
    assert!(
        (delta - DODGE_SPEED).abs() < 1.0,
        "expected a forward dodge to stay at plain DODGE_SPEED \
         regardless of current speed, got delta {}",
        delta
    );
}

#[test]
fn a_side_dodge_scales_up_with_current_forward_speed() {
    // RB-PHYSICS-001-FR-059: a side (roll) dodge scales up toward
    // DODGE_SIDE_SPEED_SCALE as current forward speed rises, regardless
    // of direction, matching RocketSim's own confirmed
    // FLIP_SIDE_IMPULSE_MAX_SPEED_SCALE.
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    // Half speed, so the result stays under the MAX_CAR_SPEED cap
    // (RB-PHYSICS-001-FR-103).
    c.linear_velocity = Vec3::new(MAX_CAR_SPEED * 0.5, 0.0, 0.0);
    let input = ControllerInput {
        jump: true,
        roll: Some(1.0),
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut c,
        &input,
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        (c.linear_velocity.y - DODGE_SPEED * (1.0 + (DODGE_SIDE_SPEED_SCALE - 1.0) * 0.5)).abs()
            < 1.0,
        "expected a side dodge at half max speed to scale halfway to \
         DODGE_SIDE_SPEED_SCALE, got {}",
        c.linear_velocity.y
    );
}

#[test]
fn dodge_has_no_effect_while_grounded() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut c,
        &input,
        true,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert_eq!(
        c.linear_velocity.x, 0.0,
        "expected no dodge push-off from a grounded jump, regardless of stick input"
    );
    assert!(
        (c.linear_velocity.z - press_tick_jump_speed(1.0 / 60.0)).abs() < 1.0,
        "expected the ordinary ground jump instead, got {}",
        c.linear_velocity.z
    );
}

#[test]
fn a_wall_jump_dodges_outward_and_upward_with_a_flip_when_touching_a_wall_with_stick_input() {
    // Regression guard for the *reversed* premise: a wall jump used to
    // always ignore stick input; now directional stick input at or
    // above DODGE_DEADZONE fires a wall-jump dodge instead, combining
    // the wall's own push-off with a DODGE_SPEED horizontal component
    // and a visible spin.
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        ..Default::default()
    };
    step_with_input_and_wall(
        &mut c,
        &input,
        false,
        Some(Vec3::new(1.0, 0.0, 0.0)),
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        (c.linear_velocity.x - (WALL_JUMP_HORIZONTAL_SPEED + DODGE_SPEED)).abs() < 1.0,
        "expected the wall push-off plus the forward dodge component, got {}",
        c.linear_velocity.x
    );
    assert!(
        (c.linear_velocity.z - JUMP_SPEED).abs() < 1.0,
        "expected the wall jump's upward component, got {}",
        c.linear_velocity.z
    );
    assert!(
        c.angular_velocity.length() > 0.0,
        "expected the wall-jump dodge to give the car a visible flip, got {:?}",
        c.angular_velocity
    );
}

#[test]
fn a_wall_jump_dodge_consumes_the_double_jump_unlike_a_plain_wall_jump() {
    let dt = 1.0 / 60.0;

    let mut dodging = car();
    let mut dodging_boost = MAX_BOOST;
    let mut dodging_jump_held = false;
    let mut dodging_double_jump_available = true;
    let dodge_input = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        ..Default::default()
    };
    step_with_input_and_wall(
        &mut dodging,
        &dodge_input,
        false,
        Some(Vec3::new(1.0, 0.0, 0.0)),
        &mut dodging_boost,
        &mut dodging_jump_held,
        &mut dodging_double_jump_available,
        dt,
    );
    assert!(
        !dodging_double_jump_available,
        "expected a wall-jump dodge to consume the double jump, unlike a plain wall jump"
    );

    let mut plain = car();
    let mut plain_boost = MAX_BOOST;
    let mut plain_jump_held = false;
    let mut plain_double_jump_available = true;
    step_with_input_and_wall(
        &mut plain,
        &full_jump(),
        false,
        Some(Vec3::new(1.0, 0.0, 0.0)),
        &mut plain_boost,
        &mut plain_jump_held,
        &mut plain_double_jump_available,
        dt,
    );
    assert!(
        plain_double_jump_available,
        "expected a plain wall jump (no stick input) to leave the double jump available"
    );
}

#[test]
fn below_deadzone_stick_input_at_a_wall_still_gives_a_plain_wall_jump() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        pitch: Some(0.05), // below DODGE_DEADZONE (0.1)
        ..Default::default()
    };
    step_with_input_and_wall(
        &mut c,
        &input,
        false,
        Some(Vec3::new(1.0, 0.0, 0.0)),
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        (c.linear_velocity.x - WALL_JUMP_HORIZONTAL_SPEED).abs() < 1.0,
        "expected a plain wall jump from a below-deadzone stick deflection, got {}",
        c.linear_velocity.x
    );
    // A small additional contribution from air control's own
    // continuous pitch torque (applied unconditionally while airborne,
    // same as ever) is expected and tolerated here — only a flip's own
    // spin must be absent.
    assert!(
        c.angular_velocity.length() < 1.0,
        "expected no dodge-scale flip from a below-deadzone stick deflection, got {:?}",
        c.angular_velocity
    );
    assert!(
        double_jump_available,
        "expected a plain wall jump to leave the double jump available"
    );
}

#[test]
fn opposite_pitch_wall_jump_dodges_the_opposite_direction() {
    let wall_normal = Vec3::new(1.0, 0.0, 0.0);

    let mut left = car();
    let mut left_boost = MAX_BOOST;
    let mut left_jump_held = false;
    let mut left_double_jump_available = true;
    let forward_input = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        ..Default::default()
    };
    step_with_input_and_wall(
        &mut left,
        &forward_input,
        false,
        Some(wall_normal),
        &mut left_boost,
        &mut left_jump_held,
        &mut left_double_jump_available,
        1.0 / 60.0,
    );

    let mut right = car();
    let mut right_boost = MAX_BOOST;
    let mut right_jump_held = false;
    let mut right_double_jump_available = true;
    let backward_input = ControllerInput {
        jump: true,
        pitch: Some(1.0),
        ..Default::default()
    };
    step_with_input_and_wall(
        &mut right,
        &backward_input,
        false,
        Some(wall_normal),
        &mut right_boost,
        &mut right_jump_held,
        &mut right_double_jump_available,
        1.0 / 60.0,
    );

    // Both still get the same fixed wall push-off along wall_normal;
    // only the dodge's own forward-axis contribution should differ in
    // sign, so compare velocity relative to the fixed WALL_JUMP_HORIZONTAL_SPEED
    // baseline rather than raw velocity.
    assert!(
        (left.linear_velocity.x - WALL_JUMP_HORIZONTAL_SPEED)
            > (right.linear_velocity.x - WALL_JUMP_HORIZONTAL_SPEED)
    );
    assert!(left.angular_velocity.y * right.angular_velocity.y < 0.0);
}

#[test]
fn a_diagonal_wall_jump_dodge_combines_pitch_and_roll() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        roll: Some(1.0),
        ..Default::default()
    };
    step_with_input_and_wall(
        &mut c,
        &input,
        false,
        Some(Vec3::new(1.0, 0.0, 0.0)),
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    // RB-PHYSICS-001-FR-072: the dodge's own (pitch, roll) direction is
    // normalized before scaling — see
    // `a_diagonal_dodge_combines_pitch_and_roll`'s own comment — so
    // each dodge component is DODGE_SPEED / sqrt(2), on top of the
    // unaffected wall push-off.
    let expected_dodge_component = DODGE_SPEED / std::f32::consts::SQRT_2;
    assert!(
        (c.linear_velocity.x - (WALL_JUMP_HORIZONTAL_SPEED + expected_dodge_component)).abs() < 1.0,
        "expected the wall push-off plus the forward dodge component, got {}",
        c.linear_velocity.x
    );
    assert!(
        (c.linear_velocity.y - expected_dodge_component).abs() < 1.0,
        "expected the lateral dodge component, got {}",
        c.linear_velocity.y
    );
}

#[test]
fn a_yaw_only_press_fires_a_sideways_wall_jump_dodge_like_roll() {
    // RB-PHYSICS-001-FR-073: the wall-jump-dodge path folds yaw into
    // the same combined roll-axis stick value as the ground dodge.
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        yaw: Some(1.0),
        ..Default::default()
    };
    step_with_input_and_wall(
        &mut c,
        &input,
        false,
        Some(Vec3::new(1.0, 0.0, 0.0)),
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 60.0,
    );
    assert!(
        (c.linear_velocity.y - DODGE_SPEED).abs() < 1.0,
        "expected roughly DODGE_SPEED lateral dodge velocity from yaw alone, got {}",
        c.linear_velocity.y
    );
}

#[test]
fn air_control_has_no_effect_while_grounded() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    let input = ControllerInput {
        pitch: Some(-1.0),
        yaw: Some(1.0),
        roll: Some(1.0),
        ..Default::default()
    };
    step_with_input(&mut c, &input, true, &mut boost, 1.0 / 60.0);
    assert_eq!(
        c.angular_velocity,
        Vec3::ZERO,
        "grounded air control shouldn't spin the car — steering already owns yaw on the ground"
    );
}

#[test]
fn a_stationary_airborne_car_can_pitch_yaw_and_roll() {
    // Unlike ground steering, air control isn't speed-scaled — a car
    // with zero velocity should still spin freely.
    let mut c = car();
    let mut boost = MAX_BOOST;
    step_with_input(&mut c, &full_pitch(), false, &mut boost, 1.0 / 60.0);
    assert!(
        c.angular_velocity.y.abs() > 0.0,
        "expected pitch to produce angular velocity about the local right (Y) axis, got {:?}",
        c.angular_velocity
    );

    let mut c = car();
    step_with_input(&mut c, &full_yaw(), false, &mut boost, 1.0 / 60.0);
    assert!(
        c.angular_velocity.z.abs() > 0.0,
        "expected yaw to produce angular velocity about the local up (Z) axis, got {:?}",
        c.angular_velocity
    );

    let mut c = car();
    step_with_input(&mut c, &full_roll(), false, &mut boost, 1.0 / 60.0);
    assert!(
        c.angular_velocity.x.abs() > 0.0,
        "expected roll to produce angular velocity about the local forward (X) axis, got {:?}",
        c.angular_velocity
    );
}

#[test]
fn no_analog_value_is_treated_as_neutral_air_control() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    step_with_input(
        &mut c,
        &ControllerInput::default(),
        false,
        &mut boost,
        1.0 / 60.0,
    );
    assert_eq!(
        c.angular_velocity,
        Vec3::ZERO,
        "pitch/yaw/roll all None (e.g. replay-derived input) should behave like neutral input"
    );
}

#[test]
fn opposite_yaw_spins_the_opposite_way_in_the_air() {
    let mut left = car();
    let mut left_boost = MAX_BOOST;
    step_with_input(&mut left, &full_yaw(), false, &mut left_boost, 1.0 / 60.0);

    let mut right = car();
    let mut right_boost = MAX_BOOST;
    let opposite = ControllerInput {
        yaw: Some(-1.0),
        ..Default::default()
    };
    step_with_input(&mut right, &opposite, false, &mut right_boost, 1.0 / 60.0);

    assert!(left.angular_velocity.z * right.angular_velocity.z < 0.0);
}

#[test]
fn holding_jump_after_a_ground_jump_adds_more_upward_velocity_than_a_tap() {
    let dt = 1.0 / 120.0;

    let mut tapped = car();
    let mut tapped_boost = MAX_BOOST;
    let mut tapped_jump_held = false;
    let mut tapped_double_jump_available = true;
    let mut tapped_hold_remaining = 0.0;
    step_with_input_and_hold(
        &mut tapped,
        &full_jump(),
        true,
        None,
        &mut tapped_boost,
        &mut tapped_jump_held,
        &mut tapped_double_jump_available,
        &mut tapped_hold_remaining,
        dt,
    );
    for _ in 0..12 {
        step_with_input_and_hold(
            &mut tapped,
            &ControllerInput::default(),
            true,
            None,
            &mut tapped_boost,
            &mut tapped_jump_held,
            &mut tapped_double_jump_available,
            &mut tapped_hold_remaining,
            dt,
        );
    }

    let mut held = car();
    let mut held_boost = MAX_BOOST;
    let mut held_jump_held = false;
    let mut held_double_jump_available = true;
    let mut held_hold_remaining = 0.0;
    for _ in 0..13 {
        step_with_input_and_hold(
            &mut held,
            &full_jump(),
            true,
            None,
            &mut held_boost,
            &mut held_jump_held,
            &mut held_double_jump_available,
            &mut held_hold_remaining,
            dt,
        );
    }

    assert!(
        held.linear_velocity.z > tapped.linear_velocity.z + 1.0,
        "expected holding jump to accrue more upward velocity than tapping it, \
         tapped={}, held={}",
        tapped.linear_velocity.z,
        held.linear_velocity.z
    );
}

#[test]
fn releasing_jump_early_stops_the_extra_acceleration_from_a_held_ground_jump() {
    let dt = 1.0 / 120.0;
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let mut hold_remaining = 0.0;

    // Press, hold for a few steps (well short of JUMP_HOLD_MAX_DURATION),
    // then release.
    for _ in 0..5 {
        step_with_input_and_hold(
            &mut c,
            &full_jump(),
            true,
            None,
            &mut boost,
            &mut jump_held,
            &mut double_jump_available,
            &mut hold_remaining,
            dt,
        );
    }
    assert!(
        hold_remaining > 0.0,
        "expected the hold window to still have time left at this point"
    );
    step_with_input_and_hold(
        &mut c,
        &ControllerInput::default(),
        true,
        None,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        &mut hold_remaining,
        dt,
    );
    assert_eq!(
        hold_remaining, 0.0,
        "expected releasing jump to immediately end the hold window"
    );
    let velocity_at_release = c.linear_velocity.z;

    // Continue with jump released for several more steps — no further
    // gain expected even though the hold window had time remaining.
    for _ in 0..10 {
        step_with_input_and_hold(
            &mut c,
            &ControllerInput::default(),
            true,
            None,
            &mut boost,
            &mut jump_held,
            &mut double_jump_available,
            &mut hold_remaining,
            dt,
        );
    }
    assert!(
        (c.linear_velocity.z - velocity_at_release).abs() < 1e-3,
        "expected no further upward velocity gain after releasing jump early, \
         velocity at release={velocity_at_release}, after={}",
        c.linear_velocity.z
    );
}

#[test]
fn jump_hold_acceleration_applies_at_full_strength_inside_the_mandatory_window() {
    // RB-PHYSICS-001-FR-064/FR-091: the hold acceleration applies for the
    // first `JUMP_MIN_TIME` seconds after a ground-jump press regardless of
    // whether `jump` is still held, at full strength (no RocketSim
    // `JUMP_PRE_MIN_ACCEL_SCALE`, per the owner's capture).
    let dt = 1.0 / 120.0;
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let mut hold_remaining = 0.0;

    // Press: arms the window, fires the JUMP_SPEED impulse and the first
    // tick of hold force.
    step_with_input_and_hold(
        &mut c,
        &full_jump(),
        true,
        None,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        &mut hold_remaining,
        dt,
    );
    let velocity_after_press = c.linear_velocity.z;

    // The very next step is still well within JUMP_MIN_TIME (0.025s = 3
    // steps at this dt).
    step_with_input_and_hold(
        &mut c,
        &full_jump(),
        true,
        None,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        &mut hold_remaining,
        dt,
    );

    let expected_gain = JUMP_HOLD_ACCELERATION * dt;
    assert!(
        (c.linear_velocity.z - (velocity_after_press + expected_gain)).abs() < 1e-2,
        "expected the mandatory window's full acceleration, \
         got a gain of {}, expected {}",
        c.linear_velocity.z - velocity_after_press,
        expected_gain
    );
}

#[test]
fn releasing_jump_within_the_mandatory_pre_min_time_window_does_not_immediately_stop_the_extra_acceleration(
) {
    // Unlike releasing jump after JUMP_MIN_TIME has already elapsed (see
    // releasing_jump_early_stops_the_extra_acceleration_from_a_held_ground_jump,
    // which releases well past it), releasing within the mandatory
    // window doesn't end it early — real Rocket League's own engine
    // keeps applying the acceleration regardless of `jump`.
    let dt = 1.0 / 120.0;
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let mut hold_remaining = 0.0;

    step_with_input_and_hold(
        &mut c,
        &full_jump(),
        true,
        None,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        &mut hold_remaining,
        dt,
    );
    let velocity_after_press = c.linear_velocity.z;

    // Release immediately (a tap) — still within JUMP_MIN_TIME.
    step_with_input_and_hold(
        &mut c,
        &ControllerInput::default(),
        true,
        None,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        &mut hold_remaining,
        dt,
    );

    let expected_gain = JUMP_HOLD_ACCELERATION * dt;
    assert!(
        (c.linear_velocity.z - (velocity_after_press + expected_gain)).abs() < 1e-2,
        "expected a tap to still gain the mandatory window's acceleration \
         despite releasing jump immediately, got a gain of {}, expected {}",
        c.linear_velocity.z - velocity_after_press,
        expected_gain
    );
    assert!(
        hold_remaining > 0.0,
        "expected the mandatory window to still have time left, not yet closed"
    );
}

#[test]
fn mandatory_pre_min_time_window_closes_on_schedule_even_when_jump_is_never_held() {
    let dt = 1.0 / 120.0;
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let mut hold_remaining = 0.0;

    step_with_input_and_hold(
        &mut c,
        &full_jump(),
        true,
        None,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        &mut hold_remaining,
        dt,
    );

    // Release immediately and stay released well past JUMP_MIN_TIME
    // (0.025s = 3 steps at this dt) — the mandatory window must still
    // close on its own schedule even though jump was never held past
    // the press.
    for _ in 0..6 {
        step_with_input_and_hold(
            &mut c,
            &ControllerInput::default(),
            true,
            None,
            &mut boost,
            &mut jump_held,
            &mut double_jump_available,
            &mut hold_remaining,
            dt,
        );
    }
    assert_eq!(
        hold_remaining, 0.0,
        "expected the mandatory window to have closed by now"
    );
    let velocity_after_window_closes = c.linear_velocity.z;

    for _ in 0..5 {
        step_with_input_and_hold(
            &mut c,
            &ControllerInput::default(),
            true,
            None,
            &mut boost,
            &mut jump_held,
            &mut double_jump_available,
            &mut hold_remaining,
            dt,
        );
    }
    assert!(
        (c.linear_velocity.z - velocity_after_window_closes).abs() < 1e-3,
        "expected no further upward velocity gain once the mandatory window has closed, \
         velocity at window close={velocity_after_window_closes}, after={}",
        c.linear_velocity.z
    );
}

#[test]
fn held_jump_stops_gaining_extra_velocity_once_the_hold_window_expires() {
    let dt = 1.0 / 120.0;
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let mut hold_remaining = 0.0;

    // Press, then hold well past JUMP_HOLD_MAX_DURATION (0.2s = 24
    // steps at this dt).
    for _ in 0..30 {
        step_with_input_and_hold(
            &mut c,
            &full_jump(),
            true,
            None,
            &mut boost,
            &mut jump_held,
            &mut double_jump_available,
            &mut hold_remaining,
            dt,
        );
    }
    let velocity_at_30_steps = c.linear_velocity.z;
    assert_eq!(
        hold_remaining, 0.0,
        "expected the hold window to have fully expired by now"
    );

    // Continue holding for several more steps — no further gain
    // expected, since the window has already run out.
    for _ in 0..10 {
        step_with_input_and_hold(
            &mut c,
            &full_jump(),
            true,
            None,
            &mut boost,
            &mut jump_held,
            &mut double_jump_available,
            &mut hold_remaining,
            dt,
        );
    }
    assert!(
        (c.linear_velocity.z - velocity_at_30_steps).abs() < 1e-3,
        "expected no further upward velocity gain once the hold window has expired, \
         velocity at 30 steps={velocity_at_30_steps}, after 10 more={}",
        c.linear_velocity.z
    );
}

#[test]
fn double_jump_after_a_held_ground_jump_is_not_boosted_by_the_hold_window() {
    // Regression guard: variable jump height is scoped to the ground
    // jump alone — holding jump through the ground jump's whole hold
    // window must not leak any extra acceleration into a later double
    // jump.
    let dt = 1.0 / 120.0;
    let mut c = car();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let mut hold_remaining = 0.0;

    for _ in 0..24 {
        step_with_input_and_hold(
            &mut c,
            &full_jump(),
            true,
            None,
            &mut boost,
            &mut jump_held,
            &mut double_jump_available,
            &mut hold_remaining,
            dt,
        );
    }
    let velocity_after_held_ground_jump = c.linear_velocity.z;

    // Release, then press again while airborne — a plain double jump.
    step_with_input_and_hold(
        &mut c,
        &ControllerInput::default(),
        false,
        None,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        &mut hold_remaining,
        dt,
    );
    step_with_input_and_hold(
        &mut c,
        &full_jump(),
        false,
        None,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        &mut hold_remaining,
        dt,
    );

    assert!(
        (c.linear_velocity.z - (velocity_after_held_ground_jump + JUMP_SPEED)).abs() < 1.0,
        "expected the double jump to add exactly one more JUMP_SPEED kick, not an extra \
         variable-height boost left over from holding the ground jump, after held ground \
         jump={velocity_after_held_ground_jump}, after double jump={}",
        c.linear_velocity.z
    );
}

#[test]
fn landing_assistance_does_not_apply_while_grounded() {
    let mut c = tilted_car();
    let mut boost = MAX_BOOST;
    step_with_input(
        &mut c,
        &ControllerInput::default(),
        true,
        &mut boost,
        1.0 / 60.0,
    );
    assert_eq!(
        c.angular_velocity,
        Vec3::ZERO,
        "expected no air control while grounded, got {:?}",
        c.angular_velocity
    );
}

#[test]
fn clamp_velocity_is_a_no_op_below_the_cap() {
    let mut c = car();
    c.angular_velocity = Vec3::new(1.0, 2.0, 0.0);
    clamp_velocity(&mut c);
    assert_eq!(
        c.angular_velocity,
        Vec3::new(1.0, 2.0, 0.0),
        "expected an already-under-cap angular velocity to pass through unchanged, got {:?}",
        c.angular_velocity
    );
}

#[test]
fn clamp_velocity_scales_an_over_cap_velocity_down_to_the_cap_preserving_direction() {
    let mut c = car();
    c.angular_velocity = Vec3::new(0.0, 0.0, 20.0);
    clamp_velocity(&mut c);
    assert!(
        (c.angular_velocity.length() - MAX_CAR_ANGULAR_SPEED).abs() < 1e-4,
        "expected the clamp to scale magnitude down to exactly MAX_CAR_ANGULAR_SPEED, got \
         {:?}",
        c.angular_velocity
    );
    assert_eq!(
        c.angular_velocity.x, 0.0,
        "expected the clamp to preserve direction (x), got {:?}",
        c.angular_velocity
    );
    assert_eq!(
        c.angular_velocity.y, 0.0,
        "expected the clamp to preserve direction (y), got {:?}",
        c.angular_velocity
    );
    assert!(
        c.angular_velocity.z > 0.0,
        "expected the clamp to preserve direction (z), got {:?}",
        c.angular_velocity
    );
}

#[test]
fn sustained_full_roll_input_never_exceeds_the_hard_angular_speed_cap() {
    // RB-PHYSICS-001-FR-057: before this cap existed, nothing bounded
    // the continuous AIR_CONTROL_TORQUE contribution air control adds
    // every step, so holding full roll input indefinitely spun a car
    // arbitrarily fast. Two real seconds of full roll at this car's own
    // mass/inertia gains far more than MAX_CAR_ANGULAR_SPEED (5.5
    // rad/s) worth of angular velocity if nothing clamps it, so this
    // test would fail without `clamp_velocity` in `step_with_input`'s
    // own step helper.
    let mut c = car();
    let mut boost = MAX_BOOST;
    let dt = 1.0 / 60.0;
    for _ in 0..(2.0 / dt) as u32 {
        step_with_input(&mut c, &full_roll(), false, &mut boost, dt);
    }
    assert!(
        c.angular_velocity.length() <= MAX_CAR_ANGULAR_SPEED + 1e-3,
        "expected sustained full roll input to cap out at MAX_CAR_ANGULAR_SPEED, got {:?} \
         (length {})",
        c.angular_velocity,
        c.angular_velocity.length()
    );
    assert!(
        c.angular_velocity.length() > MAX_CAR_ANGULAR_SPEED - 0.5,
        "expected sustained full roll input to actually reach the cap, not merely stay under \
         it, got {:?}",
        c.angular_velocity
    );
}

#[test]
fn drive_state_new_starts_full_boost_released_with_double_jump_available() {
    let state = DriveState::new();
    assert_eq!(
        state,
        DriveState {
            boost_amount: MAX_BOOST,
            boosting: false,
            boosting_time: 0.0,
            jump_held: false,
            double_jump_available: true,
            jump_hold_time_remaining: 0.0,
            jump_clock: super::JumpClock::default(),
            flip: None,
            handbrake_amount: 0.0,
            sticky_surface_up: None,
            was_on_ground: false,
            boost_used_per_second: BOOST_USED_PER_SECOND,
            dodge_forward_from_throttle: false,
            world_contact_normal: None,
            auto_flip: None,
        }
    );
}

#[test]
fn apply_driven_forces_updates_every_drive_state_field_it_owns() {
    // One grounded step with jump + boost pressed: jump_held latches, the
    // hold window arms, and a running boost burn drains.
    let mut car = car();
    let mut state = DriveState::new();
    state.boosting = true;
    state.double_jump_available = false;
    let input = ControllerInput {
        jump: true,
        boost: true,
        ..Default::default()
    };
    let dt = 1.0 / 120.0;
    let wheels = resting_contacts(&car);
    apply_driven_forces(&mut car, &input, &wheels, None, &mut state, dt);
    assert!(state.jump_held);
    assert!(state.double_jump_available);
    // The press tick spends its own tick of the hold window (FR-091).
    assert_eq!(state.jump_hold_time_remaining, JUMP_HOLD_MAX_DURATION - dt);
    assert!(state.boost_amount < MAX_BOOST);
}

#[test]
fn bicycle_yaw_rate_follows_the_bicycle_model_on_the_real_steer_curve() {
    // 500 uu/s sits exactly on a curve point (0.31930 rad).
    let expected = 500.0 * 0.31930_f32.tan() / (FRONT_AXLE_X - REAR_AXLE_X);
    let got = bicycle_yaw_rate_for_tests(500.0, 1.0, 0.0);
    assert!(
        (got - expected).abs() < 1e-4,
        "got {got}, expected {expected}"
    );
    assert!(
        (expected - 1.95).abs() < 0.01,
        "sanity: ~1.95 rad/s, got {expected}"
    );
}

#[test]
fn bicycle_yaw_rate_is_zero_at_a_standstill_and_flips_in_reverse() {
    assert_eq!(bicycle_yaw_rate_for_tests(0.0, 1.0, 0.0), 0.0);
    let forward = bicycle_yaw_rate_for_tests(500.0, 1.0, 0.0);
    let reverse = bicycle_yaw_rate_for_tests(-500.0, 1.0, 0.0);
    assert!(forward > 0.0);
    assert!(
        (reverse + forward).abs() < 1e-6,
        "reverse should mirror forward"
    );
}

#[test]
fn bicycle_yaw_rate_uses_the_powerslide_curve_while_handbraking() {
    // At 2500 uu/s the powerslide curve (0.12610 rad) steers more than the
    // normal one (interpolated between 1750 and 3000, ~0.0547 rad).
    let normal = bicycle_yaw_rate_for_tests(2500.0, 1.0, 0.0);
    let powerslide = bicycle_yaw_rate_for_tests(2500.0, 1.0, 1.0);
    let expected = 2500.0 * 0.12610_f32.tan() / (FRONT_AXLE_X - REAR_AXLE_X);
    assert!((powerslide - expected).abs() < 1e-3);
    assert!(powerslide > normal);
}

#[test]
fn curve_clamps_outside_its_range_and_interpolates_inside() {
    let points = [(0.0, 1.0), (10.0, 0.0)];
    assert_eq!(curve(&points, -5.0), 1.0);
    assert_eq!(curve(&points, 5.0), 0.5);
    assert_eq!(curve(&points, 50.0), 0.0);
    assert_eq!(curve(&[], 1.0), 0.0);
}

#[test]
fn steer_does_not_yaw_an_airborne_car() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    c.linear_velocity = Vec3::new(1000.0, 0.0, 0.0);
    let input = ControllerInput {
        steer: 1.0,
        ..Default::default()
    };
    step_with_input(&mut c, &input, false, &mut boost, 1.0 / 60.0);
    // Airborne, steer alone does nothing (yaw comes from `input.yaw` air
    // control, which is unset here).
    assert!(
        c.angular_velocity.z.abs() < 1e-3,
        "expected no yaw from steer while airborne, got {:?}",
        c.angular_velocity
    );
}

#[test]
fn stick_forward_and_left_dodges_forward_and_left_with_rocketsims_impulse() {
    // RB-PHYSICS-001-FR-082, from the owner's capture at 4.317 s: pitch -1
    // (stick forward) and roll -1 at ~1200 uu/s dodged forward-left, not
    // backward. RocketSim: dodgeDir = (-pitch, yaw + roll) normalized, times
    // 500, side scaled by 1 + 0.9 * speed / 2300; forward unscaled.
    let mut c = car();
    c.linear_velocity = Vec3::new(1200.0, 0.0, 0.0);
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        roll: Some(-1.0),
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut c,
        &input,
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 120.0,
    );
    let component = 500.0 * std::f32::consts::FRAC_1_SQRT_2;
    let side_scale = 1.0 + 0.9 * 1200.0 / MAX_CAR_SPEED;
    assert_close(c.linear_velocity.x - 1200.0, component, "forward delta");
    assert_close(c.linear_velocity.y, -component * side_scale, "side delta");
}

#[test]
fn stick_forward_noses_a_car_down_in_the_air() {
    // RocketSim pitch torque is about -right: pitch -1 (stick forward)
    // rotates the nose down, a positive spin about the car's +Y axis.
    let mut c = car();
    let mut boost = MAX_BOOST;
    let input = ControllerInput {
        pitch: Some(-1.0),
        ..Default::default()
    };
    step_with_input(&mut c, &input, false, &mut boost, 1.0 / 120.0);
    assert!(c.angular_velocity.y > 0.0, "spin {:?}", c.angular_velocity);
}

#[test]
fn a_tilted_cars_dodge_stays_horizontal() {
    // RocketSim dodges along the heading flattened to the ground plane:
    // a nose-up car's forward dodge adds no vertical speed (owner's capture,
    // 4.325 s: recorded vz held while a 3D push dropped it ~47 uu/s).
    let mut c = car();
    // Pitched nose-up 0.5 rad about +Y (negative rotation raises the nose).
    c.orientation = rb_domain::Quat::new(0.0, (-0.25_f32).sin(), 0.0, (-0.25_f32).cos());
    c.update_inertia_tensor();
    let mut boost = MAX_BOOST;
    let mut jump_held = false;
    let mut double_jump_available = true;
    let input = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        ..Default::default()
    };
    step_with_input_and_double_jump_state(
        &mut c,
        &input,
        false,
        &mut boost,
        &mut jump_held,
        &mut double_jump_available,
        1.0 / 120.0,
    );
    assert_close(c.linear_velocity.x, DODGE_SPEED, "horizontal dodge");
    // Only gravity (650 uu/s^2 over one tick) changes vz.
    assert!(
        c.linear_velocity.z.abs() < 10.0,
        "vz {}",
        c.linear_velocity.z
    );
}

/// A car tilted 90 degrees about its local forward axis — up_axis
/// becomes (0, -1, 0) instead of world up (0, 0, 1). Drive.rs's test
/// helpers only call `integrate::integrate_velocities`, never
/// `integrate::integrate_transform`, so a car's `orientation` never
/// actually changes step to step here — the only way to exercise the
/// landing-assistance torque's dependence on orientation in isolation
/// is to set it directly like this.
fn tilted_car() -> RigidBody {
    let mut c = car();
    c.orientation = rb_domain::Quat::new(
        std::f32::consts::FRAC_1_SQRT_2,
        0.0,
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
    );
    c.update_inertia_tensor();
    c
}

fn flip_at(time: f32, direction: (f32, f32)) -> Option<FlipState> {
    Some(FlipState { time, direction })
}

#[test]
fn a_flip_locks_air_control_pitch_and_spins_the_car_while_its_torque_lasts() {
    let mut c = car();
    apply_flip_torque(
        &mut c,
        &ControllerInput::default(),
        flip_at(0.1, (1.0, 0.0)),
    );
    assert_eq!(
        flip_pitch_scale(flip_at(0.1, (1.0, 0.0))),
        0.0,
        "pitch torque locked during a flip"
    );
    assert_close(
        c.angular_velocity.y,
        FLIP_TORQUE_FORWARD / 120.0,
        "pitch spin",
    );
}

#[test]
fn a_flips_torque_ends_at_flip_torque_time_and_pitch_unlocks_after_the_extra_time() {
    let mut c = car();
    apply_flip_torque(
        &mut c,
        &ControllerInput::default(),
        flip_at(0.7, (1.0, 0.0)),
    );
    assert_eq!(c.angular_velocity, Vec3::ZERO, "no torque after 0.65 s");
    assert_eq!(
        flip_pitch_scale(flip_at(0.7, (1.0, 0.0))),
        0.0,
        "pitch locked until 0.95 s"
    );
    assert_eq!(flip_pitch_scale(flip_at(1.0, (1.0, 0.0))), 1.0);
    assert_eq!(flip_pitch_scale(None), 1.0);
}

#[test]
fn holding_pitch_against_a_flip_cancels_its_pitch_spin() {
    // A forward flip (forward component +1) is cancelled by pitch +1
    // (stick back), RocketSim's flip cancel.
    let mut c = car();
    let input = ControllerInput {
        pitch: Some(1.0),
        ..Default::default()
    };
    apply_flip_torque(&mut c, &input, flip_at(0.1, (1.0, 0.0)));
    assert_eq!(
        c.angular_velocity.y, 0.0,
        "full cancel removes the pitch spin"
    );
}

#[test]
fn a_stall_applies_no_flip_torque() {
    let mut c = car();
    apply_flip_torque(
        &mut c,
        &ControllerInput::default(),
        flip_at(0.1, (0.0, 0.0)),
    );
    assert_eq!(c.angular_velocity, Vec3::ZERO);
}

#[test]
fn a_flip_damps_vertical_speed_inside_its_window_only() {
    let damp = 1.0 - FLIP_Z_DAMP_120;
    // Falling at 0.2 s: damped.
    let mut c = car();
    c.linear_velocity.z = -100.0;
    let mut flip = flip_at(0.2, (1.0, 0.0));
    advance_flip(&mut c, &mut flip, TICK);
    assert_close(c.linear_velocity.z, -100.0 * damp, "falling, in window");
    // Rising at 0.18 s (before FLIP_Z_DAMP_END): damped too.
    c.linear_velocity.z = 100.0;
    let mut flip = flip_at(0.18, (1.0, 0.0));
    advance_flip(&mut c, &mut flip, TICK);
    assert_close(c.linear_velocity.z, 100.0 * damp, "rising, early window");
    // Rising at 0.3 s: untouched. Before 0.15 s: untouched.
    for start in [0.3, 0.05] {
        c.linear_velocity.z = 100.0;
        let mut flip = flip_at(start, (1.0, 0.0));
        advance_flip(&mut c, &mut flip, TICK);
        assert_eq!(c.linear_velocity.z, 100.0, "start {start}");
    }
}

#[test]
fn a_dodge_starts_a_flip_and_landing_clears_it() {
    let mut c = car();
    let mut state = DriveState::new();
    let dodge = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        ..Default::default()
    };
    apply_driven_forces(&mut c, &dodge, &NO_WHEEL_CONTACTS, None, &mut state, TICK);
    // The press tick's torque is extra; the clock starts on the next tick
    // (RB-PHYSICS-001-FR-094).
    assert_eq!(
        state.flip,
        Some(FlipState {
            time: 0.0,
            direction: (1.0, 0.0),
        }),
        "a dodge starts a flip"
    );
    let wheels = resting_contacts(&c);
    apply_driven_forces(
        &mut c,
        &ControllerInput::default(),
        &wheels,
        None,
        &mut state,
        TICK,
    );
    assert_eq!(state.flip, None);
}

#[test]
fn full_stick_air_control_accelerates_each_axis_at_rocketsims_rate() {
    // From rest there is no damping: one tick adds torque * CAR_TORQUE_SCALE
    // * dt about RocketSim's axes (pitch -right, yaw up, roll -forward).
    let step = CAR_TORQUE_SCALE * TICK;
    for (input, expected) in [
        (
            ControllerInput {
                pitch: Some(1.0),
                ..Default::default()
            },
            Vec3::new(0.0, -AIR_CONTROL_TORQUE.x * step, 0.0),
        ),
        (
            ControllerInput {
                yaw: Some(1.0),
                ..Default::default()
            },
            Vec3::new(0.0, 0.0, AIR_CONTROL_TORQUE.y * step),
        ),
        (
            ControllerInput {
                roll: Some(1.0),
                ..Default::default()
            },
            Vec3::new(-AIR_CONTROL_TORQUE.z * step, 0.0, 0.0),
        ),
    ] {
        let mut c = car();
        apply_air_control(&mut c, &input, 1.0, TICK);
        assert!(
            (c.angular_velocity - expected).length() < 1e-5,
            "got {:?}, expected {expected:?}",
            c.angular_velocity
        );
    }
}

#[test]
fn air_control_damps_free_spin_and_held_pitch_turns_its_damping_off() {
    let step = CAR_TORQUE_SCALE * TICK;
    // Rolling at 1 rad/s with the stick centered: roll damping slows it.
    let mut c = car();
    c.angular_velocity = Vec3::new(1.0, 0.0, 0.0);
    apply_air_control(&mut c, &ControllerInput::default(), 1.0, TICK);
    assert_close(
        c.angular_velocity.x,
        1.0 - AIR_CONTROL_DAMPING.z * step,
        "roll damping",
    );
    // Pitching at 1 rad/s about -right (-Y) with full pitch held: the
    // stick's torque adds and its damping is off.
    let mut c = car();
    c.angular_velocity = Vec3::new(0.0, -1.0, 0.0);
    let input = ControllerInput {
        pitch: Some(1.0),
        ..Default::default()
    };
    apply_air_control(&mut c, &input, 1.0, TICK);
    assert_close(
        c.angular_velocity.y,
        -1.0 - AIR_CONTROL_TORQUE.x * step,
        "pitch held, no damping",
    );
}

#[test]
fn a_locked_pitch_gives_no_pitch_torque_but_full_pitch_damping() {
    let step = CAR_TORQUE_SCALE * TICK;
    let mut c = car();
    c.angular_velocity = Vec3::new(0.0, -1.0, 0.0);
    let input = ControllerInput {
        pitch: Some(1.0),
        ..Default::default()
    };
    apply_air_control(&mut c, &input, 0.0, TICK);
    assert_close(
        c.angular_velocity.y,
        -1.0 + AIR_CONTROL_DAMPING.x * step,
        "locked pitch",
    );
}

#[test]
fn throttle_pushes_an_airborne_car_forward_gently() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    step_with_input(&mut c, &full_throttle(), false, &mut boost, TICK);
    assert_close(
        c.linear_velocity.x,
        THROTTLE_AIR_ACCELERATION * TICK,
        "air throttle",
    );
}

fn floor() -> StaticPlane {
    StaticPlane::new(Vec3::new(0.0, 0.0, 1.0), 0.0)
}

fn wheels_on_ground(car: &RigidBody, plane: &StaticPlane) -> bool {
    is_on_ground(&cast_wheels(car, plane_contact(plane), TICK))
}

/// The ray `cast_wheels` takes, for a scene of just `plane`.
fn plane_contact(
    plane: &StaticPlane,
) -> impl Fn(Vec3, Vec3, f32) -> Option<crate::collision::RayHit> + '_ {
    move |origin, direction, length| {
        crate::collision::raycast(
            |point| crate::collision::sphere_vs_plane(point, 0.0, plane),
            origin,
            direction,
            length,
        )
    }
}

fn level_car_at_height(z: f32) -> RigidBody {
    RigidBody::standard_car(Vec3::new(0.0, 0.0, z))
}

#[test]
fn wheel_rays_ground_a_car_hovering_within_their_reach() {
    // Front rays start 20.755 uu up and reach 51.255 uu (FR-092), so a
    // level car is grounded up to an origin height of 30.5 uu, box off the
    // floor or not.
    assert!(wheels_on_ground(
        &level_car_at_height(CAR_HALF_EXTENTS.z),
        &floor()
    ));
    assert!(wheels_on_ground(&level_car_at_height(30.4), &floor()));
}

#[test]
fn wheel_rays_do_not_ground_a_car_just_beyond_their_reach() {
    // At 31.0 uu only the two longer back rays (reach 31.3) still touch.
    assert!(!wheels_on_ground(&level_car_at_height(31.0), &floor()));
}

#[test]
fn wheel_rays_do_not_ground_a_car_lying_on_its_roof() {
    let mut car = level_car_at_height(CAR_HALF_EXTENTS.z);
    car.orientation = Quat::new(1.0, 0.0, 0.0, 0.0);
    assert!(!wheels_on_ground(&car, &floor()));
}

#[test]
fn wheel_rays_do_not_ground_a_car_on_its_side() {
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let mut car = level_car_at_height(CAR_HALF_EXTENTS.y);
    car.orientation = Quat::new(half, 0.0, 0.0, half);
    assert!(!wheels_on_ground(&car, &floor()));
}

/// Steady yaw rate after 0.5 s of full steer with `throttle`, the car's
/// speed held at `speed` so the pedals only act through where they push.
fn held_speed_turn_yaw_rate(speed: f32, throttle: f32) -> f32 {
    let mut car = RigidBody::standard_car(Vec3::new(0.0, 0.0, CAR_HALF_EXTENTS.z));
    car.linear_velocity = Vec3::new(speed, 0.0, 0.0);
    let mut state = DriveState::new();
    let input = ControllerInput {
        throttle,
        steer: 1.0,
        ..Default::default()
    };
    let dt = 1.0 / 120.0;
    for _ in 0..60 {
        let wheels = resting_contacts(&car);
        apply_driven_forces(&mut car, &input, &wheels, None, &mut state, dt);
        integrate::integrate_velocities(&mut car, dt);
        car.clear_forces();
        car.linear_velocity = car.linear_velocity * (speed / car.linear_velocity.length());
        let (position, orientation) = integrate::integrate_transform(
            car.position,
            car.orientation,
            car.linear_velocity,
            car.angular_velocity,
            dt,
        );
        car.position = position;
        car.orientation = orientation;
        car.update_inertia_tensor();
    }
    car.angular_velocity.z
}

#[test]
fn throttle_through_steered_front_wheels_tightens_a_turn() {
    // RB-PHYSICS-001-FR-089: RocketSim pushes each wheel along its own
    // heading, so the steered front wheels' engine force turns the car too.
    // The owner's capture turns ~5% faster under throttle (2.40 rad/s at
    // ~945 uu/s) than this port did with the engine at the centre of mass.
    let coasting = held_speed_turn_yaw_rate(950.0, 0.0);
    let driving = held_speed_turn_yaw_rate(950.0, 1.0);
    assert!(
        driving > coasting * 1.03,
        "expected throttle to tighten the turn, coasting {coasting}, driving {driving}"
    );
}

#[test]
fn throttle_with_steer_starts_turning_a_car_from_rest() {
    let mut steered = car();
    let mut boost = MAX_BOOST;
    let input = ControllerInput {
        throttle: 1.0,
        steer: 1.0,
        ..Default::default()
    };
    step_with_input(&mut steered, &input, true, &mut boost, 1.0 / 120.0);
    let mut moving = car();
    moving.linear_velocity = Vec3::new(1000.0, 0.0, 0.0);
    step_with_input(&mut moving, &full_steer(), true, &mut boost, 1.0 / 120.0);
    assert!(
        steered.angular_velocity.z * moving.angular_velocity.z > 0.0,
        "expected the steered wheels' push to yaw the same way steering does, got {:?}",
        steered.angular_velocity
    );
}

#[test]
fn straight_throttle_from_rest_does_not_yaw() {
    let mut c = car();
    let mut boost = MAX_BOOST;
    step_with_input(&mut c, &full_throttle(), true, &mut boost, 1.0 / 120.0);
    assert!(
        c.angular_velocity.length() < 1e-6,
        "got {:?}",
        c.angular_velocity
    );
    assert!(c.linear_velocity.x > 0.0);
}

#[test]
fn a_resting_car_on_flat_ground_gets_half_gravity_of_sticky_force() {
    // RB-PHYSICS-001-FR-090: RocketSim's `_UpdateWheels` pushes a car whose
    // wheels touch into the surface at half of default gravity; the slope
    // share is zero on flat ground. FR-092: the step after they touched.
    let mut c = car();
    let wheels = resting_contacts(&c);
    let mut state = DriveState::new();
    state.sticky_surface_up = Some(Vec3::new(0.0, 0.0, 1.0));
    let before = c.linear_velocity;
    apply_wheel_forces(
        &mut c,
        &ControllerInput::default(),
        &wheels,
        &mut state,
        TICK,
    );
    assert_eq!(
        c.linear_velocity, before,
        "a suspension at rest gives no impulse"
    );
    integrate::integrate_velocities(&mut c, TICK);
    assert_close(c.linear_velocity.z, -0.5 * 650.0 * TICK, "sticky force");
}

#[test]
fn an_airborne_car_gets_no_wheel_forces() {
    let mut c = car();
    let mut state = DriveState::new();
    apply_wheel_forces(
        &mut c,
        &full_throttle(),
        &NO_WHEEL_CONTACTS,
        &mut state,
        TICK,
    );
    integrate::integrate_velocities(&mut c, TICK);
    assert_eq!(c.linear_velocity, Vec3::ZERO);
    assert_eq!(c.angular_velocity, Vec3::ZERO);
    assert_eq!(state.sticky_surface_up, None);
}

#[test]
fn the_sticky_force_acts_the_step_after_the_wheels_touch() {
    // RB-PHYSICS-001-FR-092: the owner's capture keeps the sticky force one
    // tick past the wheels' last grip after a jump.
    let mut c = car();
    let mut state = DriveState::new();
    let wheels = resting_contacts(&c);
    apply_wheel_forces(
        &mut c,
        &ControllerInput::default(),
        &wheels,
        &mut state,
        TICK,
    );
    integrate::integrate_velocities(&mut c, TICK);
    assert_eq!(
        c.linear_velocity,
        Vec3::ZERO,
        "first touching step: no sticky force yet"
    );
    assert_eq!(state.sticky_surface_up, Some(Vec3::new(0.0, 0.0, 1.0)));

    c.clear_forces();
    apply_wheel_forces(
        &mut c,
        &ControllerInput::default(),
        &NO_WHEEL_CONTACTS,
        &mut state,
        TICK,
    );
    integrate::integrate_velocities(&mut c, TICK);
    assert_close(
        c.linear_velocity.z,
        -0.5 * 650.0 * TICK,
        "one step after the last touch",
    );
    assert_eq!(state.sticky_surface_up, None);
}

#[test]
fn wheel_rays_reach_the_fully_extended_wheel() {
    // RB-PHYSICS-001-FR-092: no RocketSim `SUSPENSION_SUBTRACTION` on the
    // reach, which ended at origin height 28.0 (front) / 28.8 (back).
    let floor = floor();
    let at_old_limit = cast_wheels(&level_car_at_height(29.7), plane_contact(&floor), TICK);
    assert_eq!(at_old_limit.iter().flatten().count(), 4);
    let back_only = cast_wheels(&level_car_at_height(31.0), plane_contact(&floor), TICK);
    assert_eq!(back_only.iter().flatten().count(), 2);
}

#[test]
fn a_compressed_suspension_pushes_up_and_an_extended_one_never_pulls() {
    let floor = floor();
    let mut low = level_car_at_height(14.0);
    let low_wheels = cast_wheels(&low, plane_contact(&floor), TICK);
    apply_wheel_forces(
        &mut low,
        &ControllerInput::default(),
        &low_wheels,
        &mut DriveState::new(),
        TICK,
    );
    assert!(
        low.linear_velocity.z > 0.0,
        "compressed: {:?}",
        low.linear_velocity
    );

    let mut high = level_car_at_height(27.0);
    let high_wheels = cast_wheels(&high, plane_contact(&floor), TICK);
    assert!(is_on_ground(&high_wheels));
    apply_wheel_forces(
        &mut high,
        &ControllerInput::default(),
        &high_wheels,
        &mut DriveState::new(),
        TICK,
    );
    assert_eq!(
        high.linear_velocity,
        Vec3::ZERO,
        "extended past rest: no pull"
    );
}

/// Car-frame `(roll, pitch)` rate magnitudes of a diagonal flip after
/// `ticks` mid-flip ticks with `input` held, spin clamped each tick as in
/// the world.
fn diagonal_flip_roll_and_pitch(input: &ControllerInput, ticks: usize) -> (f32, f32) {
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let mut c = car();
    let mut state = DriveState::new();
    state.flip = flip_at(0.2, (half, -half));
    for _ in 0..ticks {
        c.clear_forces();
        apply_driven_forces(&mut c, input, &NO_WHEEL_CONTACTS, None, &mut state, TICK);
        integrate::integrate_velocities(&mut c, TICK);
        let (position, orientation) = integrate::integrate_transform(
            c.position,
            c.orientation,
            c.linear_velocity,
            c.angular_velocity,
            TICK,
        );
        c.position = position;
        c.orientation = orientation;
        c.update_inertia_tensor();
        clamp_velocity(&mut c);
    }
    (
        c.angular_velocity.dot(&forward_axis(&c)).abs(),
        c.angular_velocity.dot(&right_axis(&c)).abs(),
    )
}

#[test]
fn air_control_shapes_a_diagonal_flip_as_the_real_capture_does() {
    // RB-PHYSICS-001-FR-093: the owner's 4.317 s diagonal flip spins at
    // (roll 4.42, pitch 3.27) in the car frame while roll -1 is held and
    // settles at (4.10, 3.66) once released; the flip torque alone would
    // hold (4.17, 3.59).
    let held_roll = ControllerInput {
        roll: Some(-1.0),
        ..Default::default()
    };
    let (roll, pitch) = diagonal_flip_roll_and_pitch(&held_roll, 40);
    assert!(
        (roll - 4.42).abs() < 0.1 && (pitch - 3.27).abs() < 0.1,
        "held: {roll}, {pitch}"
    );
    let (roll, pitch) = diagonal_flip_roll_and_pitch(&ControllerInput::default(), 40);
    assert!(
        (roll - 4.10).abs() < 0.1 && (pitch - 3.66).abs() < 0.1,
        "released: {roll}, {pitch}"
    );
}

#[test]
fn a_flips_torque_lasts_the_press_tick_plus_rocketsims_78_ticks() {
    // RB-PHYSICS-001-FR-094: the owner's capture's 4.317 s flip torque acts
    // for 79 ticks at 120 Hz: the press tick (FR-085) and RocketSim's 78.
    let mut c = car();
    let mut state = DriveState::new();
    let dodge = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        ..Default::default()
    };
    let dt = 1.0 / 120.0;
    apply_driven_forces(&mut c, &dodge, &NO_WHEEL_CONTACTS, None, &mut state, dt);
    let mut torque_ticks = 1;
    for _ in 0..200 {
        let flipping = state.flip.is_some_and(|flip| flip.is_flipping());
        if !flipping {
            break;
        }
        torque_ticks += 1;
        apply_driven_forces(
            &mut c,
            &ControllerInput::default(),
            &NO_WHEEL_CONTACTS,
            None,
            &mut state,
            dt,
        );
    }
    assert_eq!(torque_ticks, 79);
}

#[test]
fn air_control_waits_one_step_after_the_wheels_let_go() {
    // RB-PHYSICS-001-FR-095: after the capture's 4.142 s jump, the step
    // from 4.183 s has no grip and no air control; air control starts the
    // step after.
    let mut c = car();
    let mut state = DriveState::new();
    let yaw = ControllerInput {
        yaw: Some(-1.0),
        ..Default::default()
    };
    let wheels = resting_contacts(&c);
    apply_driven_forces(
        &mut c,
        &ControllerInput::default(),
        &wheels,
        None,
        &mut state,
        TICK,
    );
    let before = c.angular_velocity;
    apply_driven_forces(&mut c, &yaw, &NO_WHEEL_CONTACTS, None, &mut state, TICK);
    assert_eq!(
        c.angular_velocity, before,
        "first airborne step: no air control"
    );
    apply_driven_forces(&mut c, &yaw, &NO_WHEEL_CONTACTS, None, &mut state, TICK);
    assert!(
        c.angular_velocity.z < before.z,
        "second airborne step: air control yaws"
    );
}

#[test]
fn boosting_in_the_air_ignores_the_throttle_stick() {
    // RB-PHYSICS-001-FR-096: BOOST_ACCEL_AIR already includes a full air
    // throttle, so throttle -1 while boosting changes nothing; without
    // boost the stick still pushes.
    let airborne_step = |throttle: f32, boost: bool| {
        let mut c = car();
        let mut state = DriveState::new();
        state.was_on_ground = false;
        let input = ControllerInput {
            throttle,
            boost,
            ..Default::default()
        };
        apply_driven_forces(&mut c, &input, &NO_WHEEL_CONTACTS, None, &mut state, TICK);
        c.total_force()
    };
    assert_eq!(airborne_step(-1.0, true), airborne_step(0.0, true));
    assert!(airborne_step(-1.0, false).x < airborne_step(0.0, false).x);
}

#[test]
fn air_damping_reads_the_spin_before_the_flip_torque() {
    // RB-PHYSICS-001-FR-097: the owner's front flip (front.jsonl, 17.800 s)
    // turns 2.08 -> 3.89 rad/s on its first tick, flip torque minus damping
    // of the 2.08 rad/s the step started with, not of the 3.85 the flip
    // torque had already reached.
    let mut c = car();
    let mut state = DriveState::new();
    state.flip = flip_at(0.1, (1.0, 0.0));
    let right = right_axis(&c);
    c.angular_velocity = right * 2.0;
    apply_driven_forces(
        &mut c,
        &ControllerInput::default(),
        &NO_WHEEL_CONTACTS,
        None,
        &mut state,
        TICK,
    );
    let damping = AIR_CONTROL_DAMPING.x * 2.0 * CAR_TORQUE_SCALE * TICK;
    assert_close(
        c.angular_velocity.dot(&right),
        2.0 + FLIP_TORQUE_FORWARD * TICK - damping,
        "pitch spin after one flip tick",
    );
}

#[test]
fn two_touching_wheels_brake_at_half_strength_without_air_control() {
    // RB-PHYSICS-001-FR-099: the owner's front flip lands nose first
    // (front.jsonl, 19.058 s) and, coasting on its two front wheels, loses
    // 2.2 uu/s per tick: half the four-wheel coasting brake, as RocketSim
    // brakes per touching wheel. Air control stays off meanwhile.
    let mut c = car();
    c.linear_velocity = Vec3::new(520.0, 0.0, 0.0);
    let mut wheels = resting_contacts(&c);
    for (contact, &(_, _, front)) in wheels.iter_mut().zip(super::wheels::WHEELS.iter()) {
        if !front {
            *contact = None;
        }
    }
    let mut state = DriveState::new();
    let input = ControllerInput {
        yaw: Some(-1.0),
        ..Default::default()
    };
    apply_driven_forces(&mut c, &input, &wheels, None, &mut state, TICK);
    let coasting = COASTING_BRAKE_FACTOR * BRAKE_DECELERATION * TICK;
    assert_close(c.linear_velocity.x, 520.0 - coasting / 2.0, "forward speed");
    assert!(
        c.angular_velocity.length() < 1e-4,
        "no air control: {:?}",
        c.angular_velocity
    );
}

#[test]
fn two_touching_wheels_coast_even_with_boost_held_and_no_throttle() {
    // RB-PHYSICS-001-FR-154: `fuzz_513` lands nose first on its front wheels, boosting with
    // the throttle at 0: the game brakes it at half the coasting brake (as the same landing
    // without boost, FR-099), where the port let the held boost force the wheels' throttle to 1
    // and drove it (a steady 4.2 uu/s per tick of error for 14 ticks).
    let mut c = car();
    c.linear_velocity = Vec3::new(400.0, 0.0, 0.0);
    let mut wheels = resting_contacts(&c);
    for (contact, &(_, _, front)) in wheels.iter_mut().zip(super::wheels::WHEELS.iter()) {
        if !front {
            *contact = None;
        }
    }
    let run = |boost: bool| {
        let mut car = c;
        let mut state = DriveState::new();
        let input = ControllerInput {
            boost,
            ..Default::default()
        };
        apply_driven_forces(&mut car, &input, &wheels, None, &mut state, TICK);
        car.linear_velocity.x
    };
    let coasting = COASTING_BRAKE_FACTOR * BRAKE_DECELERATION * TICK;
    assert_close(run(false), 400.0 - coasting / 2.0, "coasting on two wheels");
    // The boost's own push is applied elsewhere; the ground control must not change with the
    // button (before FR-154 the held boost forced throttle 1: engine drive instead of the
    // coasting brake, 4.6 uu/s more in one tick).
    let difference = run(true) - run(false);
    assert!(
        difference.abs() < 0.01,
        "ground control differs by {difference}"
    );
}

#[test]
fn boost_with_any_wheel_down_is_the_ground_acceleration() {
    // RB-PHYSICS-001-FR-157: with one or two wheels touching, the fuzz drives' boosted ticks
    // were 0.5 to 0.7 uu/s per tick short forward in the game against the port, which gave
    // them the airborne boost (3175/3); the game uses the ground value (2975/3).
    let mut c = car();
    c.linear_velocity = Vec3::new(400.0, 0.0, 0.0);
    let mut wheels = resting_contacts(&c);
    for (contact, &(_, _, front)) in wheels.iter_mut().zip(super::wheels::WHEELS.iter()) {
        if !front {
            *contact = None;
        }
    }
    let mut state = DriveState::new();
    let input = ControllerInput {
        boost: true,
        ..Default::default()
    };
    apply_driven_forces(&mut c, &input, &wheels, None, &mut state, TICK);
    let boost_force = c.total_force().x;
    assert_close(
        boost_force,
        BOOST_ACCELERATION_GROUND * c.mass(),
        "boost force on two wheels",
    );
}

#[test]
fn a_car_with_a_wheel_down_gets_no_air_throttle() {
    // RB-PHYSICS-001-FR-156: on 1 or 2 wheels the one-step forward error of the fuzz drives was
    // 0.56 uu/s per tick, the air throttle's 200/3 uu/s^2, in the direction of the throttle:
    // the game drives such a car through its wheels only. `was_on_ground` (the step before)
    // must not matter for the throttle then.
    let mut c = car();
    c.linear_velocity = Vec3::new(400.0, 0.0, 0.0);
    let mut wheels = resting_contacts(&c);
    for (contact, &(_, _, front)) in wheels.iter_mut().zip(super::wheels::WHEELS.iter()) {
        if !front {
            *contact = None;
        }
    }
    let run = |was_on_ground: bool| {
        let mut car = c;
        let mut state = DriveState::new();
        state.was_on_ground = was_on_ground;
        apply_driven_forces(&mut car, &full_throttle(), &wheels, None, &mut state, TICK);
        // The air throttle is a force; the wheels' drive acts on the velocity directly.
        (car.total_force().x, car.linear_velocity.x)
    };
    let (air_force, _) = run(false);
    assert_eq!(air_force, 0.0, "air throttle force with two wheels down");
    assert_eq!(run(false), run(true));
}

#[test]
fn a_ground_jump_pushes_along_the_cars_up_axis() {
    // RB-PHYSICS-001-FR-101: RocketSim's `_UpdateJump` pushes along
    // `GetUpDir()`; a car pitched on its suspension jumps slightly forward.
    let mut c = car();
    let half = 0.05_f32;
    c.orientation = rb_domain::Quat::new(0.0, half.sin(), 0.0, half.cos());
    c.update_inertia_tensor();
    let up = up_axis(&c);
    let mut remaining = 0.0;
    ground_jump(&mut c, &mut remaining, TICK);
    assert_close(c.linear_velocity.dot(&up), JUMP_SPEED, "speed along up");
    assert!(c.linear_velocity.x > 1.0, "{:?}", c.linear_velocity);
    let force_along_up = c.total_force().dot(&up) / c.mass();
    assert_close(force_along_up, JUMP_HOLD_ACCELERATION, "hold along up");
}

fn stick_input(throttle: f32, pitch: f32, yaw: f32) -> ControllerInput {
    ControllerInput {
        throttle,
        steer: yaw,
        pitch: Some(pitch),
        yaw: Some(yaw),
        roll: Some(0.0),
        jump: true,
        boost: false,
        handbrake: false,
    }
}

#[test]
fn a_side_dodge_with_throttle_held_goes_diagonally_forward_for_keyboard_captures() {
    // RB-PHYSICS-001-FR-103: test2.jsonl 6.058 s and 12.55 s; only with the
    // keyboard-capture flag (FR-147).
    assert_eq!(
        dodge_direction(&stick_input(1.0, 0.0, 1.0), true),
        Some((1.0, 1.0))
    );
    assert_eq!(
        dodge_direction(&stick_input(0.0, 0.0, -1.0), true),
        Some((0.0, -1.0))
    );
    assert_eq!(
        dodge_direction(&stick_input(-1.0, 0.0, 1.0), true),
        Some((-1.0, 1.0))
    );
}

#[test]
fn a_side_dodge_goes_purely_sideways_whatever_the_throttle_as_rocketsim() {
    // RB-PHYSICS-001-FR-147: a bot's yaw-only dodge with throttle held
    // (`fuzz_23`: the game's impulse is all along the car's flat right).
    for throttle in [1.0, 0.0, -1.0] {
        assert_eq!(
            dodge_direction(&stick_input(throttle, 0.0, 1.0), false),
            Some((0.0, 1.0)),
            "throttle {throttle}"
        );
    }
}

#[test]
fn pitch_still_sets_the_dodge_and_throttle_alone_never_starts_one() {
    for from_throttle in [false, true] {
        assert_eq!(
            dodge_direction(&stick_input(-1.0, -1.0, 0.0), from_throttle),
            Some((1.0, 0.0))
        );
        assert_eq!(
            dodge_direction(&stick_input(1.0, 0.0, 0.0), from_throttle),
            None
        );
    }
}

#[test]
fn clamp_velocity_scales_an_over_cap_linear_velocity_back_along_its_direction() {
    // RB-PHYSICS-001-FR-103: test2.jsonl 12.55 s, a dodge past 2300 uu/s.
    let mut c = car();
    c.linear_velocity = Vec3::new(-2062.0, 1319.0, 308.0);
    clamp_velocity(&mut c);
    assert!((c.linear_velocity.length() - MAX_CAR_SPEED).abs() < 1e-2);
    assert!((c.linear_velocity.x / c.linear_velocity.y + 2062.0 / 1319.0).abs() < 1e-4);
    c.linear_velocity = Vec3::new(1000.0, 0.0, 0.0);
    clamp_velocity(&mut c);
    assert_eq!(c.linear_velocity, Vec3::new(1000.0, 0.0, 0.0));
}

/// A level car rolled `angle` rad about its forward axis, lowered until its
/// low-side wheels reach the floor.
fn rolled_car_on_the_floor(angle: f32) -> RigidBody {
    let mut car = level_car_at_height(60.0);
    car.orientation = Quat::new((angle * 0.5).sin(), 0.0, 0.0, (angle * 0.5).cos());
    car.update_inertia_tensor();
    let mut height = 60.0;
    while height > 0.0
        && cast_wheels(&car, plane_contact(&floor()), TICK)
            .iter()
            .flatten()
            .count()
            == 0
    {
        height -= 0.5;
        car.position.z = height;
    }
    car
}

/// RB-PHYSICS-001-FR-131: on throttle with one to three wheels down, a car
/// is pressed toward the surface at 100 uu/s^2 and turned to lie flat on it.
#[test]
fn a_rolled_car_on_throttle_is_pressed_down_and_turned_flat() {
    let car = rolled_car_on_the_floor(0.5);
    let wheels = cast_wheels(&car, plane_contact(&floor()), TICK);
    let touching = wheels.iter().flatten().count();
    assert!((1..4).contains(&touching), "{touching} wheels down");
    let mut rolled = car;
    rolled.clear_forces();
    super::roll::auto_roll(&mut rolled, &wheels, &DriveState::new(), 1.0, TICK);
    assert!(
        (rolled.total_force().z / rolled.mass() + 100.0).abs() < 1.0,
        "force {:?}",
        rolled.total_force()
    );
    // The car's up axis swings toward the surface normal.
    let up = up_axis(&rolled);
    let turning = rolled
        .angular_velocity
        .cross(&up)
        .dot(&Vec3::new(0.0, 0.0, 1.0));
    assert!(turning > 0.0, "turning {turning}");
    assert!(rolled.angular_velocity.length() > 0.01);
}

/// RB-PHYSICS-001-FR-131: no throttle, four wheels down with no body
/// contact, or nothing touching: no auto-roll.
#[test]
fn auto_roll_needs_throttle_and_a_partial_contact() {
    let car = rolled_car_on_the_floor(0.5);
    let wheels = cast_wheels(&car, plane_contact(&floor()), TICK);
    let apply = |car: &RigidBody, wheels: &WheelContacts, throttle: f32| {
        let mut out = *car;
        out.clear_forces();
        super::roll::auto_roll(&mut out, wheels, &DriveState::new(), throttle, TICK);
        out
    };
    assert_eq!(apply(&car, &wheels, 0.0).angular_velocity, Vec3::ZERO);
    assert_eq!(
        apply(&car, &NO_WHEEL_CONTACTS, 1.0).angular_velocity,
        Vec3::ZERO
    );
    let level = level_car_at_height(17.0);
    let all = cast_wheels(&level, plane_contact(&floor()), TICK);
    assert_eq!(all.iter().flatten().count(), 4);
    assert_eq!(apply(&level, &all, 1.0).angular_velocity, Vec3::ZERO);
}

/// RB-PHYSICS-001-FR-131: with no wheel down, a body contact from the last
/// tick supplies the surface.
#[test]
fn a_car_touching_with_its_body_alone_rolls_toward_that_surface() {
    let mut car = level_car_at_height(60.0);
    car.orientation = Quat::new((0.5f32 * 0.5).sin(), 0.0, 0.0, (0.5f32 * 0.5).cos());
    car.update_inertia_tensor();
    let mut state = DriveState::new();
    state.world_contact_normal = Some(Vec3::new(0.0, 0.0, 1.0));
    car.clear_forces();
    super::roll::auto_roll(&mut car, &NO_WHEEL_CONTACTS, &state, 1.0, TICK);
    assert!(car.angular_velocity.length() > 0.01);
    assert!(car.total_force().z < 0.0);
}

/// RB-PHYSICS-001-FR-132: a tilted car's tire sideways force acts along the
/// car's own right axis, not along that axis flattened onto the floor, so it
/// has the vertical part the recording shows (`test2.jsonl` 5.77-5.92 s).
#[test]
fn tire_side_force_follows_the_cars_own_right_axis() {
    let mut car = rolled_car_on_the_floor(0.5);
    let wheels = cast_wheels(&car, plane_contact(&floor()), TICK);
    let right = right_axis(&car);
    assert!(right.z.abs() > 0.3, "right axis {right:?} should be tilted");
    car.linear_velocity = right * 100.0;
    car.clear_forces();
    let before = car.linear_velocity;
    let forward = forward_axis(&car);
    apply_ground_control(
        &mut car,
        &wheels,
        &ControllerInput::default(),
        0.0,
        forward,
        0.0,
        TICK,
    );
    let change = car.linear_velocity - before;
    assert!(change.dot(&right) < 0.0, "side force opposes the slide");
    assert!(
        change.z * right.z < 0.0,
        "vertical part {} follows the tilted axis {}",
        change.z,
        right.z
    );
}

/// RB-PHYSICS-001-FR-133: a boost tap burns for `BOOST_MIN_TIME` (0.1 s)
/// however briefly it was held; with the tank empty it never starts, and a
/// held button keeps it going.
#[test]
fn a_boost_tap_burns_for_the_minimum_time() {
    let (mut boosting, mut time) = (false, 0.0);
    let dt = 1.0 / 120.0;
    let mut burned = 0;
    for tick in 0..40 {
        let held = tick == 0;
        if super::boost::update_boosting(held, true, &mut boosting, &mut time, dt) {
            burned += 1;
        }
    }
    // The 0.1 s minimum is 12 ticks (the f32 timer may close one late).
    assert!((12..=13).contains(&burned), "burned {burned} ticks");
}

#[test]
fn boost_needs_fuel_and_a_held_button_keeps_it_going() {
    let dt = 1.0 / 120.0;
    let (mut boosting, mut time) = (false, 0.0);
    assert!(!super::boost::update_boosting(
        true,
        false,
        &mut boosting,
        &mut time,
        dt
    ));
    assert!(!super::boost::update_boosting(
        false,
        true,
        &mut boosting,
        &mut time,
        dt
    ));
    for _ in 0..60 {
        assert!(super::boost::update_boosting(
            true,
            true,
            &mut boosting,
            &mut time,
            dt
        ));
    }
    // Running dry stops it at once, even inside the minimum time.
    assert!(!super::boost::update_boosting(
        true,
        false,
        &mut boosting,
        &mut time,
        dt
    ));
    assert_eq!(time, 0.0);
}

/// RB-PHYSICS-001-FR-134: with no throttle a tire's side grip scales with
/// how level its surface is (0.5 at a 0.7075 normal), with throttle it is
/// unscaled, and on a level surface the two are the same.
#[test]
fn coasting_on_a_steep_surface_grips_less_than_driving() {
    let slide = |normal_z: f32, throttle: f32| {
        let mut car = level_car_at_height(17.0);
        let mut wheels = cast_wheels(&car, plane_contact(&floor()), TICK);
        let tilted = Vec3::new(0.0, (1.0 - normal_z * normal_z).sqrt(), normal_z);
        for contact in wheels.iter_mut().flatten() {
            contact.normal = tilted;
        }
        car.linear_velocity = right_axis(&car) * 100.0;
        let forward = forward_axis(&car);
        apply_ground_control(
            &mut car,
            &wheels,
            &ControllerInput::default(),
            throttle,
            forward,
            0.0,
            TICK,
        );
        100.0 - car.linear_velocity.dot(&right_axis(&car))
    };
    let driving = slide(0.7075, 1.0);
    let coasting = slide(0.7075, 0.0);
    assert!(driving > 0.0 && coasting > 0.0);
    assert!(
        (coasting / driving - 0.5).abs() < 0.05,
        "coasting {coasting} against driving {driving}"
    );
    assert!((slide(1.0, 0.0) - slide(1.0, 1.0)).abs() < 1e-3);
}

/// RB-PHYSICS-001-FR-136: the second jump or dodge expires 1.25 s after the
/// first jump's hold ends; a car that never jumped keeps it (RocketSim's
/// `airTimeSinceJump` only runs after a jump).
#[test]
fn the_second_jump_expires_after_the_double_jump_window() {
    let dt = 1.0 / 120.0;
    let dodge_after = |jumped: bool, wait: f32| -> f32 {
        let mut car = car();
        let mut state = DriveState::new();
        let mut step = |car: &mut RigidBody, input: &ControllerInput, on_ground: bool| {
            car.clear_forces();
            apply_driven_forces(
                car,
                input,
                &wheels_for(car, on_ground),
                None,
                &mut state,
                dt,
            );
            integrate::integrate_velocities(car, dt);
        };
        if jumped {
            let press = ControllerInput {
                jump: true,
                ..Default::default()
            };
            step(&mut car, &press, true);
        }
        let idle = ControllerInput::default();
        for _ in 0..(wait / dt) as usize {
            step(&mut car, &idle, false);
        }
        car.linear_velocity = Vec3::ZERO;
        let dodge = ControllerInput {
            jump: true,
            pitch: Some(-1.0),
            ..Default::default()
        };
        step(&mut car, &dodge, false);
        car.linear_velocity.x
    };
    // The hold ends 0.2 s after the press, so the window runs to about 1.45 s.
    assert!(dodge_after(true, 1.0) > 100.0, "inside the window");
    assert!(dodge_after(true, 1.6).abs() < 1.0, "past the window");
    assert!(dodge_after(false, 3.0) > 100.0, "never jumped: no expiry");
}

/// Finding J (`onewheellanding06`, 4.575 s): the game flips on the 150th airborne tick after
/// the first jump's hold ended, where the port's clock reads exactly 1.25 s and refused it.
/// A binary-exact tick (0.125 s, ten of them) puts the clock on the limit deterministically.
#[test]
fn the_second_jump_window_includes_a_clock_exactly_on_its_limit() {
    let window_after = |ticks: usize| {
        let mut clock = jump::JumpClock::default();
        clock.update(true, true, 0.125);
        for _ in 0..ticks {
            clock.update(false, false, 0.125);
        }
        clock.window_open()
    };
    assert!(
        window_after(10),
        "a clock exactly on 1.25 s must still flip"
    );
    assert!(!window_after(11), "a whole tick later must not");
}

/// RB-PHYSICS-001-FR-139: the game ignores a jump press in the first ticks
/// after a jump (28 `jumpgap` captures: a press 1 to 6 ticks after the first
/// is ignored, 7 or more flips). While the wheels still touch, a second press
/// must not start a second ground jump; the step after they let go still
/// counts as grounded, so a dodge press then is ignored too, and the next
/// one flips.
#[test]
fn a_press_just_after_a_jump_is_ignored_until_the_car_is_airborne() {
    let dt = 1.0 / 120.0;
    let press = ControllerInput {
        jump: true,
        ..Default::default()
    };
    let dodge = ControllerInput {
        jump: true,
        pitch: Some(-1.0),
        ..Default::default()
    };
    let idle = ControllerInput::default();
    let mut car = car();
    let mut state = DriveState::new();
    let mut step = |car: &mut RigidBody, input: &ControllerInput, on_ground: bool| {
        car.clear_forces();
        apply_driven_forces(
            car,
            input,
            &wheels_for(car, on_ground),
            None,
            &mut state,
            dt,
        );
        integrate::integrate_velocities(car, dt);
    };
    step(&mut car, &press, true);
    step(&mut car, &idle, true);
    let after_first_jump = car.linear_velocity;
    // Wheels still touching: no second jump (that would add JUMP_SPEED; the
    // few uu/s here are the first jump's own hold force).
    step(&mut car, &press, true);
    assert!(
        (car.linear_velocity.z - after_first_jump.z).abs() < JUMP_SPEED / 4.0,
        "a second ground press added {} uu/s",
        car.linear_velocity.z - after_first_jump.z
    );
    step(&mut car, &idle, true);
    // The wheels let go this step: the press is still ignored.
    car.linear_velocity.x = 0.0;
    step(&mut car, &dodge, false);
    assert!(
        car.linear_velocity.x.abs() < 1.0,
        "flipped on the first airborne step"
    );
    // One airborne step later a fresh press flips.
    step(&mut car, &idle, false);
    step(&mut car, &dodge, false);
    assert!(car.linear_velocity.x > 100.0, "no flip once airborne");
}

/// A wheel's ray hits the ball: `RB-PHYSICS-001-FR-150`. The pushback reads the car's
/// approach speed relative to the ball at the hit (FR-138 ignored the ball's own
/// velocity, which sent a car at 2000 uu/s off a ball leaving at 1700 uu/s, and gave
/// no pushback at all, which left a car resting on a ball sagging).
fn ball_hit_with_velocity<'a>(
    floor: &'a crate::body::StaticPlane,
    velocity: Vec3,
) -> impl Fn(Vec3, Vec3, f32) -> Option<crate::collision::RayHit> + 'a {
    move |origin, direction, length| {
        plane_contact(floor)(origin, direction, length).map(|hit| crate::collision::RayHit {
            dynamic: true,
            velocity,
            ..hit
        })
    }
}

#[test]
fn a_wheel_on_a_still_ball_gets_the_pushback_of_a_still_surface_with_the_same_spring() {
    let car = level_car_at_height(15.0);
    let floor = floor();
    let on_floor = cast_wheels(&car, plane_contact(&floor), TICK);
    let on_ball = cast_wheels(&car, ball_hit_with_velocity(&floor, Vec3::ZERO), TICK);
    let (floor_wheel, ball_wheel) = (on_floor[0].unwrap(), on_ball[0].unwrap());
    assert!(floor_wheel.pushback > 0.0, "the floor pushes the car back");
    assert_eq!(ball_wheel.pushback, floor_wheel.pushback);
    assert_eq!(
        ball_wheel.suspension_length, floor_wheel.suspension_length,
        "the spring is the same"
    );
}

#[test]
fn a_wheel_on_a_ball_leaving_as_fast_as_the_car_closes_gets_no_pushback() {
    let mut car = level_car_at_height(15.0);
    car.linear_velocity = Vec3::new(0.0, 0.0, -1500.0);
    let floor = floor();
    let static_hit = cast_wheels(&car, plane_contact(&floor), TICK)[0].unwrap();
    let leaving = cast_wheels(
        &car,
        ball_hit_with_velocity(&floor, Vec3::new(0.0, 0.0, -1500.0)),
        TICK,
    )[0]
    .unwrap();
    assert!(
        static_hit.pushback > 0.0,
        "against a still surface the car is stopped"
    );
    assert!(
        leaving.pushback < static_hit.pushback * 0.2,
        "moving with the ball: {} against {}",
        leaving.pushback,
        static_hit.pushback
    );
}

#[test]
fn a_wheel_on_a_ball_rising_into_it_gets_more_pushback_than_on_a_still_one() {
    let car = level_car_at_height(15.0);
    let floor = floor();
    let still = cast_wheels(&car, ball_hit_with_velocity(&floor, Vec3::ZERO), TICK)[0].unwrap();
    let rising = cast_wheels(
        &car,
        ball_hit_with_velocity(&floor, Vec3::new(0.0, 0.0, 500.0)),
        TICK,
    )[0]
    .unwrap();
    assert!(rising.pushback > still.pushback);
}

/// Cards #1906/#208: a jump press that fires the roof auto-flip is the
/// whole press. The game shows no dodge on top of it: in the
/// `probe_cornerin_bounce_*` captures (car on its roof, one corner within
/// the box margin of the floor, yaw -1 and steer -1 held) the velocity
/// change on the press is the auto-flip's 200 uu/s away from the roof and
/// no horizontal change at all, where the port added a ~540 uu/s dodge.
#[test]
fn an_auto_flip_press_does_not_also_dodge() {
    let mut car = level_car_at_height(46.0);
    car.orientation = Quat::new(1.0, 0.0, 0.0, 0.0);
    car.update_inertia_tensor();
    let mut state = DriveState::new();
    state.world_contact_normal = Some(Vec3::new(0.0, 0.0, 1.0));
    let input = ControllerInput {
        jump: true,
        steer: -1.0,
        yaw: Some(-1.0),
        ..Default::default()
    };
    let before = car.linear_velocity;
    car.clear_forces();
    apply_driven_forces(&mut car, &input, &NO_WHEEL_CONTACTS, None, &mut state, TICK);
    let change = car.linear_velocity - before;
    assert!(state.flip.is_none(), "dodge started: {:?}", state.flip);
    assert!(
        change.x.abs() < 1.0 && change.y.abs() < 1.0,
        "dodge impulse {change:?}"
    );
    assert!((change.z - AUTO_FLIP_SPEED).abs() < 1.0, "{change:?}");
}
