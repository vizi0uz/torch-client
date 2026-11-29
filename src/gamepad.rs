#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use bevy::input::ButtonInput;
use bevy::input::keyboard::{KeyCode, NativeKeyCode};
use bevy::input::touch::Touches;
use bevy::math::Vec2;
use bevy::prelude::*;

use crate::gui::GuiState;
use crate::gui::keybinds::{Action, Bound};
use crate::gui::painter::Painter;
use crate::gui::render::GuiInput;
use crate::renderer::input::{CameraAngles, CameraView, apply_look};
use crate::renderer::systems::Shared;
use crate::session::{DropRequest, Gamemode};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Axes {
    left: Vec2,
    right: Vec2,
    l2: f32,
    r2: f32,
    hat: Vec2,
}

impl Axes {
    const REST: Axes = Axes {
        left: Vec2::ZERO,
        right: Vec2::ZERO,
        l2: 0.0,
        r2: 0.0,
        hat: Vec2::ZERO,
    };
}

static AXES: Mutex<Axes> = Mutex::new(Axes::REST);
static IN_USE: AtomicBool = AtomicBool::new(false);
static DEVICE: AtomicI32 = AtomicI32::new(0);

const DEVICE_PROBE_SECS: f32 = 0.5;

fn device_gone() -> bool {
    #[cfg(target_os = "android")]
    return android::device_gone(DEVICE.load(Ordering::Relaxed));
    #[cfg(not(target_os = "android"))]
    false
}

pub(crate) fn in_use() -> bool {
    IN_USE.load(Ordering::Relaxed)
}

const CROSS: u32 = 1 << 0;
const CIRCLE: u32 = 1 << 1;
const SQUARE: u32 = 1 << 2;
const TRIANGLE: u32 = 1 << 3;
const L1: u32 = 1 << 4;
const R1: u32 = 1 << 5;
const L2: u32 = 1 << 6;
const R2: u32 = 1 << 7;
const L3: u32 = 1 << 8;
const R3: u32 = 1 << 9;
const OPTIONS: u32 = 1 << 10;
const CREATE: u32 = 1 << 11;
const UP: u32 = 1 << 12;
const DOWN: u32 = 1 << 13;
const LEFT: u32 = 1 << 14;
const RIGHT: u32 = 1 << 15;
const FORWARD: u32 = 1 << 16;
const BACK: u32 = 1 << 17;
const STRAFE_LEFT: u32 = 1 << 18;
const STRAFE_RIGHT: u32 = 1 << 19;
const STICK: u32 = FORWARD | BACK | STRAFE_LEFT | STRAFE_RIGHT;

const ANDROID_KEYS: [(u32, u32); 12] = [
    (96, CROSS),
    (97, CIRCLE),
    (99, SQUARE),
    (100, TRIANGLE),
    (102, L1),
    (103, R1),
    (104, L2),
    (105, R2),
    (106, L3),
    (107, R3),
    (108, OPTIONS),
    (109, CREATE),
];

const MOVE_DEADZONE: f32 = 0.3;
const LOOK_DEADZONE: f32 = 0.12;
const AXIS_PRESSED: f32 = 0.5;
const DIAGONAL: f32 = 0.383;
const LOOK_DEGREES_PER_SEC: Vec2 = Vec2::new(220.0, 140.0);
const CURSOR_HEIGHTS_PER_SEC: f32 = 0.9;
const CURSOR_STEP: f32 = 18.0;
const STEP_REPEAT_DELAY: f32 = 0.35;
const STEP_REPEAT: f32 = 0.09;
const SCROLL_NOTCHES_PER_SEC: f32 = 14.0;
const HOTBAR_SLOTS: i32 = 9;
const JUMP_HOLD_SECS: f32 = 0.1;

fn stick_bits(stick: Vec2) -> u32 {
    let len = stick.length();
    if len < MOVE_DEADZONE {
        return 0;
    }
    let dir = stick / len;
    let mut bits = 0;
    if dir.y < -DIAGONAL {
        bits |= FORWARD;
    } else if dir.y > DIAGONAL {
        bits |= BACK;
    }
    if dir.x < -DIAGONAL {
        bits |= STRAFE_LEFT;
    } else if dir.x > DIAGONAL {
        bits |= STRAFE_RIGHT;
    }
    bits
}

fn axis_bits(axes: &Axes) -> u32 {
    let mut bits = stick_bits(axes.left);
    let mut set = |on: bool, bit: u32| {
        if on {
            bits |= bit;
        }
    };
    set(axes.l2 > AXIS_PRESSED, L2);
    set(axes.r2 > AXIS_PRESSED, R2);
    set(axes.hat.x < -AXIS_PRESSED, LEFT);
    set(axes.hat.x > AXIS_PRESSED, RIGHT);
    set(axes.hat.y < -AXIS_PRESSED, UP);
    set(axes.hat.y > AXIS_PRESSED, DOWN);
    bits
}

fn key_bits(keys: &ButtonInput<KeyCode>) -> u32 {
    let mut bits = 0;
    for (code, bit) in ANDROID_KEYS {
        let key = KeyCode::Unidentified(NativeKeyCode::Android(code));
        if keys.pressed(key) || keys.just_pressed(key) {
            bits |= bit;
        }
    }
    bits
}

fn curve(stick: Vec2, deadzone: f32) -> Vec2 {
    let len = stick.length();
    if len <= deadzone {
        return Vec2::ZERO;
    }
    let t = ((len - deadzone) / (1.0 - deadzone)).min(1.0);
    stick / len * (t * t)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Want {
    Bind(Action),
    Escape,
}

#[derive(Resource, Default)]
pub(crate) struct Pad {
    now: u32,
    prev: u32,
    blocked: u32,
    in_world: bool,
    sneak: bool,
    sprint: bool,
    held: Vec<KeyCode>,
    cursor: Option<Vec2>,
    next_step: f32,
    scroll: f32,
    next_probe: f32,
    jump_until: f32,
}

impl Pad {
    fn down(&self, bits: u32) -> bool {
        self.now & bits != 0
    }

    fn just(&self, bits: u32) -> bool {
        self.now & !self.prev & bits != 0
    }

    fn released(&self, bits: u32) -> bool {
        self.prev & !self.now & bits != 0
    }

    fn advance(&mut self, raw: u32, in_world: bool) {
        let switched = in_world != self.in_world;
        if switched {
            self.in_world = in_world;
            self.blocked = raw & !STICK;
        }
        self.blocked &= raw;
        self.prev = if switched { 0 } else { self.now };
        self.now = raw & !self.blocked;
    }

    /// The client samples the jump key once per tick, so a press shorter than a tick can fall
    /// between two samples. A press of Cross counts as held for at least `JUMP_HOLD_SECS`.
    fn jump_held(&mut self, now: f32) -> bool {
        if self.in_world && self.just(CROSS) {
            self.jump_until = now + JUMP_HOLD_SECS;
        }
        self.in_world && now < self.jump_until
    }

    fn wants(&mut self, flying: bool, toggle_sprint: bool) -> Vec<Want> {
        let mut wants = Vec::new();
        let mut want = |on: bool, w: Want| {
            if on {
                wants.push(w);
            }
        };
        if !self.in_world {
            self.sprint = false;
            want(self.down(CIRCLE | OPTIONS), Want::Escape);
            return wants;
        }

        if flying {
            self.sneak = false;
        } else if self.just(R3) {
            self.sneak = !self.sneak;
        }
        let sneak = if flying { self.down(R3) } else { self.sneak };

        let sprint = if toggle_sprint {
            self.down(L3)
        } else {
            if self.just(L3) {
                self.sprint = true;
            }
            if !self.down(FORWARD) {
                self.sprint = false;
            }
            self.sprint
        };

        want(self.down(FORWARD), Want::Bind(Action::Forward));
        want(self.down(BACK), Want::Bind(Action::Back));
        want(self.down(STRAFE_LEFT), Want::Bind(Action::Left));
        want(self.down(STRAFE_RIGHT), Want::Bind(Action::Right));
        want(self.down(CROSS), Want::Bind(Action::Jump));
        want(sneak, Want::Bind(Action::Sneak));
        want(sprint, Want::Bind(Action::Sprint));
        want(self.down(TRIANGLE), Want::Bind(Action::Inventory));
        want(self.down(SQUARE), Want::Bind(Action::SwapOffhand));
        want(self.down(UP), Want::Bind(Action::TogglePerspective));
        want(self.down(RIGHT), Want::Bind(Action::Chat));
        want(self.down(CREATE), Want::Bind(Action::PlayerList));
        want(self.down(OPTIONS), Want::Escape);
        wants
    }

    fn point(&mut self, axes: &Axes, size: Vec2, dt: f32, now: f32) -> Vec2 {
        let mut at = self.cursor.unwrap_or(size / 2.0);
        at += curve(axes.left, LOOK_DEADZONE) * size.y * CURSOR_HEIGHTS_PER_SEC * dt;

        let axis = |minus: u32, plus: u32| self.down(plus) as i32 - self.down(minus) as i32;
        let step = Vec2::new(axis(LEFT, RIGHT) as f32, axis(UP, DOWN) as f32);
        let first = self.just(UP | DOWN | LEFT | RIGHT);
        if step != Vec2::ZERO && (first || now >= self.next_step) {
            at += step * CURSOR_STEP;
            let wait = if first {
                STEP_REPEAT_DELAY
            } else {
                STEP_REPEAT
            };
            self.next_step = now + wait;
        }

        let at = at.clamp(Vec2::ZERO, (size - 1.0).max(Vec2::ZERO));
        self.cursor = Some(at);
        at
    }

    fn scroll(&mut self, axes: &Axes, dt: f32) -> f32 {
        self.scroll -= curve(axes.right, LOOK_DEADZONE).y * SCROLL_NOTCHES_PER_SEC * dt;
        let notches = self.scroll.trunc();
        self.scroll -= notches;
        notches
    }
}

fn hotbar_step(current: u8, step: i32) -> u8 {
    (current as i32 + step).rem_euclid(HOTBAR_SLOTS) as u8
}

pub(crate) fn register(app: &mut App) {
    #[cfg(target_os = "android")]
    android::install();
    app.init_resource::<Pad>()
        .add_systems(PreUpdate, pad_keys.after(bevy::input::InputSystems))
        .add_systems(
            Update,
            pad_play
                .before(crate::renderer::intent::publish)
                .before(crate::renderer::FrameViewSystems)
                .after(crate::gui::render::collect_input)
                .before(crate::gui::render::draw_gui),
        );
}

fn pad_keys(
    mut keys: ResMut<ButtonInput<KeyCode>>,
    touches: Option<Res<Touches>>,
    mut lifecycle: bevy::ecs::message::MessageReader<bevy::window::AppLifecycle>,
    state: Res<GuiState>,
    shared: Res<Shared>,
    mut pad: ResMut<Pad>,
    time: Res<Time>,
) {
    if lifecycle
        .read()
        .any(|e| *e == bevy::window::AppLifecycle::Suspended)
    {
        *AXES.lock().unwrap() = Axes::REST;
    }
    // A gamepad that disconnects sends no event that centres its axes.
    let now = time.elapsed_secs();
    if *AXES.lock().unwrap() != Axes::REST && now >= pad.next_probe {
        pad.next_probe = now + DEVICE_PROBE_SECS;
        if device_gone() {
            *AXES.lock().unwrap() = Axes::REST;
            IN_USE.store(false, Ordering::Relaxed);
        }
    }
    let axes = *AXES.lock().unwrap();
    let raw = key_bits(&keys) | axis_bits(&axes);
    if raw != 0 || axes.right.length() > LOOK_DEADZONE {
        IN_USE.store(true, Ordering::Relaxed);
    } else if touches.is_some_and(|t| t.any_just_pressed()) {
        IN_USE.store(false, Ordering::Relaxed);
    }

    let pad = &mut *pad;
    pad.advance(raw, !state.screen.is_open());
    let flying = pad.in_world && shared.0.lock().unwrap().session.flying;
    let mut wanted: Vec<KeyCode> = pad
        .wants(flying, state.options.toggle_sprint)
        .into_iter()
        .filter_map(|want| match want {
            Want::Escape => Some(KeyCode::Escape),
            Want::Bind(action) => match state.keybinds.bound(action) {
                Bound::Key(key) => Some(key),
                _ => None,
            },
        })
        .collect();
    if pad.jump_held(now)
        && let Bound::Key(key) = state.keybinds.bound(Action::Jump)
        && !wanted.contains(&key)
    {
        wanted.push(key);
    }

    pad.held.retain(|key| {
        let keep = wanted.contains(key);
        if !keep {
            keys.release(*key);
        }
        keep
    });
    for key in wanted {
        if !pad.held.contains(&key) {
            keys.press(key);
            pad.held.push(key);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn pad_play(
    time: Res<Time>,
    state: Res<GuiState>,
    shared: Res<Shared>,
    camera: Res<CameraView>,
    mut pad: ResMut<Pad>,
    mut angles: ResMut<CameraAngles>,
    mut intent: ResMut<crate::renderer::intent::Intent>,
    mut input: ResMut<GuiInput>,
) {
    let in_world = !state.screen.is_open();
    if in_world != pad.in_world || !in_use() {
        return;
    }
    let axes = *AXES.lock().unwrap();
    let dt = time.delta_secs();

    if !in_world {
        let at = pad.point(&axes, input.size, dt, time.elapsed_secs());
        let left = CROSS | TRIANGLE;
        crate::gui::render::point_with_pad(
            &mut input,
            at,
            [pad.just(left), pad.down(left), pad.released(left)],
            [pad.just(SQUARE), pad.down(SQUARE), pad.released(SQUARE)],
            pad.down(TRIANGLE) || pad.released(TRIANGLE),
            pad.scroll(&axes, dt),
        );
        return;
    }
    pad.cursor = None;
    pad.scroll = 0.0;

    let mut turn = curve(axes.right, LOOK_DEADZONE)
        * LOOK_DEGREES_PER_SEC
        * dt
        * crate::renderer::input::look_sensitivity()
        * crate::modules::zoom::look_ratio();
    if state.options.invert_mouse_x {
        turn.x = -turn.x;
    }
    if state.options.invert_mouse_y {
        turn.y = -turn.y;
    }
    if turn != Vec2::ZERO {
        apply_look(turn.x, turn.y, &mut angles, &shared, camera.free(), dt);
    }

    intent.hold(pad.down(R2), pad.down(L2));
    intent.click(pad.just(R2), pad.just(L2));
    if pad.just(DOWN) {
        intent.pick(false);
    }

    let step = pad.just(R1) as i32 - pad.just(L1) as i32;
    let drop = pad.just(CIRCLE);
    if step == 0 && !drop {
        return;
    }
    let mut s = shared.0.lock().unwrap();
    if step != 0 && s.session.gamemode != Gamemode::Spectator {
        let current = s.session.hotbar_target.unwrap_or(s.session.hotbar_selected);
        s.session.hotbar_target = Some(hotbar_step(current, step));
    }
    if drop {
        s.session.pending_drops.push(DropRequest::HeldItem);
    }
}

pub(crate) fn draw_cursor(p: &mut Painter, at: Vec2) {
    const EDGE: u32 = 0xFF00_0000;
    const INK: u32 = 0xFFFF_FFFF;
    let (x, y) = (at.x.round(), at.y.round());
    p.fill(x - 5.0, y - 1.0, 11.0, 3.0, EDGE);
    p.fill(x - 1.0, y - 5.0, 3.0, 11.0, EDGE);
    p.fill(x - 4.0, y, 9.0, 1.0, INK);
    p.fill(x, y - 4.0, 1.0, 9.0, INK);
}

#[cfg(target_os = "android")]
mod android {
    use bevy::android::android_activity::input::{Axis, MotionEvent};
    use bevy::math::Vec2;

    use jni::{JValue, jni_sig, jni_str};

    use super::{AXES, Axes, DEVICE, Ordering};

    pub(super) fn install() {
        bevy::android::android_activity::set_joystick_hook(on_motion);
    }

    pub(super) fn device_gone(id: i32) -> bool {
        let gone = crate::platform::java::with_activity(|env, _| {
            let device = env
                .call_static_method(
                    jni_str!("android/view/InputDevice"),
                    jni_str!("getDevice"),
                    jni_sig!("(I)Landroid/view/InputDevice;"),
                    &[JValue::Int(id)],
                )?
                .l()?;
            Ok(device.is_null())
        });
        matches!(gone, Some(Ok(true)))
    }

    fn on_motion(event: &MotionEvent<'_>) {
        if event.pointer_count() == 0 {
            return;
        }
        DEVICE.store(event.device_id(), Ordering::Relaxed);
        let pointer = event.pointer_at_index(0);
        let axis = |axis: Axis| pointer.axis_value(axis);
        *AXES.lock().unwrap() = Axes {
            left: Vec2::new(axis(Axis::X), axis(Axis::Y)),
            right: Vec2::new(axis(Axis::Z), axis(Axis::Rz)),
            l2: axis(Axis::Ltrigger).max(axis(Axis::Brake)),
            r2: axis(Axis::Rtrigger).max(axis(Axis::Gas)),
            hat: Vec2::new(axis(Axis::HatX), axis(Axis::HatY)),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad_in_world() -> Pad {
        let mut pad = Pad::default();
        pad.advance(0, true);
        pad
    }

    fn binds(wants: &[Want]) -> Vec<Action> {
        wants
            .iter()
            .filter_map(|w| match w {
                Want::Bind(action) => Some(*action),
                Want::Escape => None,
            })
            .collect()
    }

    #[test]
    fn a_resting_stick_moves_nothing() {
        assert_eq!(stick_bits(Vec2::new(0.1, -0.2)), 0);
        assert_eq!(curve(Vec2::new(0.05, 0.05), LOOK_DEADZONE), Vec2::ZERO);
    }

    #[test]
    fn the_stick_walks_in_eight_directions() {
        assert_eq!(stick_bits(Vec2::new(0.0, -1.0)), FORWARD);
        assert_eq!(stick_bits(Vec2::new(0.0, 1.0)), BACK);
        assert_eq!(stick_bits(Vec2::new(-1.0, 0.0)), STRAFE_LEFT);
        assert_eq!(stick_bits(Vec2::new(0.7, -0.7)), FORWARD | STRAFE_RIGHT);
        assert_eq!(stick_bits(Vec2::new(0.2, -0.9)), FORWARD);
    }

    #[test]
    fn the_look_curve_is_slow_near_the_centre_and_full_at_the_edge() {
        let half = curve(Vec2::new(0.56, 0.0), LOOK_DEADZONE);
        assert!((half.x - 0.25).abs() < 1e-4);
        assert_eq!(
            curve(Vec2::new(0.0, -1.0), LOOK_DEADZONE),
            Vec2::new(0.0, -1.0)
        );
        let corner = curve(Vec2::new(1.0, 1.0), LOOK_DEADZONE).length();
        assert!((corner - 1.0).abs() < 1e-4);
    }

    #[test]
    fn triggers_and_hat_read_as_buttons() {
        let axes = Axes {
            r2: 0.9,
            hat: Vec2::new(-1.0, 1.0),
            ..Axes::REST
        };
        assert_eq!(axis_bits(&axes), R2 | LEFT | DOWN);
    }

    #[test]
    fn a_button_held_across_a_screen_change_waits_for_its_release() {
        let mut pad = Pad::default();
        pad.advance(CIRCLE, false);
        pad.advance(CIRCLE, true);
        assert!(!pad.down(CIRCLE) && !pad.just(CIRCLE) && !pad.released(CIRCLE));
        pad.advance(0, true);
        assert!(!pad.released(CIRCLE));
        pad.advance(CIRCLE, true);
        assert!(pad.just(CIRCLE));
    }

    #[test]
    fn the_stick_carries_across_a_screen_change() {
        let mut pad = Pad::default();
        pad.advance(FORWARD | CROSS, false);
        pad.advance(FORWARD | CROSS, true);
        assert_eq!(binds(&pad.wants(false, false)), [Action::Forward]);
    }

    #[test]
    fn the_right_stick_click_toggles_sneak_on_foot_and_holds_it_in_flight() {
        let mut pad = pad_in_world();
        pad.advance(R3, true);
        assert_eq!(binds(&pad.wants(false, false)), [Action::Sneak]);
        pad.advance(0, true);
        assert_eq!(binds(&pad.wants(false, false)), [Action::Sneak]);
        pad.advance(R3, true);
        assert!(pad.wants(false, false).is_empty());

        pad.advance(0, true);
        pad.advance(R3, true);
        assert_eq!(binds(&pad.wants(true, false)), [Action::Sneak]);
        pad.advance(0, true);
        assert!(pad.wants(true, false).is_empty());
    }

    #[test]
    fn the_left_stick_click_sprints_until_the_stick_lets_go() {
        let mut pad = pad_in_world();
        pad.advance(FORWARD | L3, true);
        assert_eq!(
            binds(&pad.wants(false, false)),
            [Action::Forward, Action::Sprint]
        );
        pad.advance(FORWARD, true);
        assert_eq!(
            binds(&pad.wants(false, false)),
            [Action::Forward, Action::Sprint]
        );
        pad.advance(0, true);
        assert!(pad.wants(false, false).is_empty());
        pad.advance(FORWARD, true);
        assert_eq!(binds(&pad.wants(false, false)), [Action::Forward]);
    }

    #[test]
    fn in_a_screen_only_escape_reaches_the_keyboard() {
        let mut pad = Pad::default();
        pad.advance(0, false);
        pad.advance(CROSS | TRIANGLE | FORWARD, false);
        assert!(pad.wants(false, false).is_empty());
        pad.advance(CIRCLE, false);
        assert_eq!(pad.wants(false, false), [Want::Escape]);
    }

    #[test]
    fn the_cursor_starts_centred_steps_by_a_slot_and_stays_on_screen() {
        let size = Vec2::new(400.0, 200.0);
        let mut pad = Pad::default();
        pad.advance(0, false);
        assert_eq!(pad.point(&Axes::REST, size, 0.016, 0.0), size / 2.0);

        pad.advance(RIGHT, false);
        let stepped = pad.point(&Axes::REST, size, 0.016, 1.0);
        assert_eq!(stepped, size / 2.0 + Vec2::new(CURSOR_STEP, 0.0));
        pad.advance(RIGHT, false);
        assert_eq!(pad.point(&Axes::REST, size, 0.016, 1.1), stepped);
        assert_eq!(
            pad.point(&Axes::REST, size, 0.016, 1.0 + STEP_REPEAT_DELAY),
            stepped + Vec2::new(CURSOR_STEP, 0.0)
        );

        let push = Axes {
            left: Vec2::new(1.0, 1.0),
            ..Axes::REST
        };
        for _ in 0..600 {
            pad.point(&push, size, 0.016, 5.0);
        }
        assert_eq!(pad.cursor, Some(size - 1.0));
    }

    #[test]
    fn the_right_stick_scrolls_in_whole_notches() {
        let mut pad = Pad::default();
        let up = Axes {
            right: Vec2::new(0.0, -1.0),
            ..Axes::REST
        };
        let total: f32 = (0..60).map(|_| pad.scroll(&up, 1.0 / 60.0)).sum();
        assert!((total - SCROLL_NOTCHES_PER_SEC).abs() <= 1.0);
        assert!(total > 0.0);
    }

    #[test]
    fn the_bumpers_cycle_the_hotbar_around_its_ends() {
        assert_eq!(hotbar_step(8, 1), 0);
        assert_eq!(hotbar_step(0, -1), 8);
        assert_eq!(hotbar_step(3, 1), 4);
    }

    #[test]
    fn a_short_press_of_cross_holds_the_jump_for_a_tenth_of_a_second() {
        let mut pad = pad_in_world();
        pad.advance(CROSS, true);
        assert!(pad.jump_held(1.0));
        pad.advance(0, true);
        assert!(pad.jump_held(1.05));
        assert!(!pad.jump_held(1.0 + JUMP_HOLD_SECS));

        pad.advance(0, false);
        pad.advance(CROSS, false);
        assert!(!pad.jump_held(2.0));
    }
}
