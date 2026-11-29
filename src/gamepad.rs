#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};

use bevy::input::ButtonInput;
use bevy::input::keyboard::KeyCode;
use bevy::input::touch::Touches;
use bevy::math::Vec2;
use bevy::prelude::*;

use crate::gui::GuiState;
use crate::gui::keybinds::{Action, Bound};
use crate::gui::painter::Painter;
use crate::gui::render::GuiInput;
use crate::renderer::input::{CameraAngles, CameraView, HOTBAR_SLOTS, apply_look};
use crate::renderer::systems::Shared;
use crate::session::{DropRequest, Gamemode};

pub(crate) mod settings;

use settings::{PadAction, Profile, STORE};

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

    fn with_sticks_of(self, profile: &Profile) -> Axes {
        if !profile.swap_sticks {
            return self;
        }
        Axes {
            left: self.right,
            right: self.left,
            ..self
        }
    }
}

static AXES: Mutex<Axes> = Mutex::new(Axes::REST);
static KEYS: AtomicU32 = AtomicU32::new(0);
static TAPS: AtomicU32 = AtomicU32::new(0);
static IN_USE: AtomicBool = AtomicBool::new(false);
static DEVICE: AtomicI32 = AtomicI32::new(0);
static ANALOG_DEVICE: AtomicI32 = AtomicI32::new(NO_DEVICE);

const NO_DEVICE: i32 = i32::MIN;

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

const A: u32 = 1 << 0;
const B: u32 = 1 << 1;
const X: u32 = 1 << 2;
const Y: u32 = 1 << 3;
const L1: u32 = 1 << 4;
const R1: u32 = 1 << 5;
const L2: u32 = 1 << 6;
const R2: u32 = 1 << 7;
const THUMBL: u32 = 1 << 8;
const THUMBR: u32 = 1 << 9;
const START: u32 = 1 << 10;
const SELECT: u32 = 1 << 11;
const UP: u32 = 1 << 12;
const DOWN: u32 = 1 << 13;
const LEFT: u32 = 1 << 14;
const RIGHT: u32 = 1 << 15;
const FORWARD: u32 = 1 << 16;
const BACK: u32 = 1 << 17;
const STRAFE_LEFT: u32 = 1 << 18;
const STRAFE_RIGHT: u32 = 1 << 19;
const STICK: u32 = FORWARD | BACK | STRAFE_LEFT | STRAFE_RIGHT;

const ANDROID_KEYS: [(u32, u32); 16] = [
    (19, UP),
    (20, DOWN),
    (21, LEFT),
    (22, RIGHT),
    (96, A),
    (97, B),
    (99, X),
    (100, Y),
    (102, L1),
    (103, R1),
    (104, L2),
    (105, R2),
    (106, THUMBL),
    (107, THUMBR),
    (108, START),
    (109, SELECT),
];

const HAT_PRESSED: f32 = 0.5;
const DIAGONAL: f32 = 0.383;
const LOOK_DEGREES_PER_SEC: Vec2 = Vec2::new(220.0, 140.0);
const CURSOR_HEIGHTS_PER_SEC: f32 = 0.9;
const CURSOR_STEP: f32 = 18.0;
const STEP_REPEAT_DELAY: f32 = 0.35;
const STEP_REPEAT: f32 = 0.09;
const SCROLL_NOTCHES_PER_SEC: f32 = 14.0;

fn stick_bits(stick: Vec2, deadzone: f32) -> u32 {
    let len = stick.length();
    if len < deadzone {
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

fn axis_bits(axes: &Axes, profile: &Profile) -> u32 {
    let mut bits = stick_bits(axes.left, profile.move_deadzone());
    let mut set = |on: bool, bit: u32| {
        if on {
            bits |= bit;
        }
    };
    set(axes.l2 > profile.trigger_point(), L2);
    set(axes.r2 > profile.trigger_point(), R2);
    set(axes.hat.x < -HAT_PRESSED, LEFT);
    set(axes.hat.x > HAT_PRESSED, RIGHT);
    set(axes.hat.y < -HAT_PRESSED, UP);
    set(axes.hat.y > HAT_PRESSED, DOWN);
    bits
}

fn has_analog_triggers(axes: &Axes, device: i32) -> bool {
    if axes.l2 > 0.0 || axes.r2 > 0.0 {
        ANALOG_DEVICE.store(device, Ordering::Relaxed);
    }
    ANALOG_DEVICE.load(Ordering::Relaxed) == device
}

fn held_keys() -> u32 {
    KEYS.load(Ordering::Relaxed) | TAPS.swap(0, Ordering::Relaxed)
}

fn release_keys() {
    KEYS.store(0, Ordering::Relaxed);
    TAPS.store(0, Ordering::Relaxed);
}

fn key_bits(held: u32, analog_triggers: bool) -> u32 {
    if analog_triggers {
        held & !(L2 | R2)
    } else {
        held
    }
}

fn curve(stick: Vec2, profile: &Profile) -> Vec2 {
    let deadzone = profile.look_deadzone();
    let len = stick.length();
    if len <= deadzone {
        return Vec2::ZERO;
    }
    let t = ((len - deadzone) / (1.0 - deadzone)).min(1.0);
    stick / len * t.powf(profile.look_exponent())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Want {
    Bind(Action),
    Escape,
}

#[derive(Clone, Copy)]
struct Modes {
    flying: bool,
    toggle_sprint: bool,
    hold_sneak: bool,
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

    fn capture(&mut self) -> Option<u32> {
        let fresh = self.now & !self.prev & !STICK;
        if fresh == 0 {
            return None;
        }
        self.blocked |= fresh;
        self.now &= !fresh;
        Some(1 << fresh.trailing_zeros())
    }

    fn wants(&mut self, modes: Modes, map: &Profile) -> Vec<Want> {
        let mut wants = Vec::new();
        let mut want = |on: bool, w: Want| {
            if on {
                wants.push(w);
            }
        };
        if !self.in_world {
            self.sprint = false;
            want(self.down(B | START), Want::Escape);
            return wants;
        }

        let sneak_button = map.button(PadAction::Sneak);
        let sprint_button = map.button(PadAction::Sprint);
        let hold_sneak = modes.flying || modes.hold_sneak;
        if hold_sneak {
            self.sneak = false;
        } else if self.just(sneak_button) {
            self.sneak = !self.sneak;
        }
        let sneak = if hold_sneak {
            self.down(sneak_button)
        } else {
            self.sneak
        };

        let sprint = if modes.toggle_sprint {
            self.down(sprint_button)
        } else {
            if self.just(sprint_button) {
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
        let down = |action: PadAction| self.down(map.button(action));
        want(down(PadAction::Jump), Want::Bind(Action::Jump));
        want(sneak, Want::Bind(Action::Sneak));
        want(sprint, Want::Bind(Action::Sprint));
        want(down(PadAction::Inventory), Want::Bind(Action::Inventory));
        want(
            down(PadAction::SwapOffhand),
            Want::Bind(Action::SwapOffhand),
        );
        want(
            down(PadAction::Perspective),
            Want::Bind(Action::TogglePerspective),
        );
        want(down(PadAction::Chat), Want::Bind(Action::Chat));
        want(down(PadAction::PlayerList), Want::Bind(Action::PlayerList));
        want(down(PadAction::Pause), Want::Escape);
        wants
    }

    fn point(&mut self, axes: &Axes, size: Vec2, dt: f32, now: f32, profile: &Profile) -> Vec2 {
        let mut at = self.cursor.unwrap_or(size / 2.0);
        at += curve(axes.left, profile) * size.y * CURSOR_HEIGHTS_PER_SEC * dt;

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

    fn scroll(&mut self, axes: &Axes, dt: f32, profile: &Profile) -> f32 {
        self.scroll -= curve(axes.right, profile).y * SCROLL_NOTCHES_PER_SEC * dt;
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
        release_keys();
        STORE.lock().unwrap().flush();
    }
    let now = time.elapsed_secs();
    let active = *AXES.lock().unwrap() != Axes::REST || KEYS.load(Ordering::Relaxed) != 0;
    if active && now >= pad.next_probe {
        pad.next_probe = now + DEVICE_PROBE_SECS;
        if device_gone() {
            *AXES.lock().unwrap() = Axes::REST;
            release_keys();
            IN_USE.store(false, Ordering::Relaxed);
            ANALOG_DEVICE.store(NO_DEVICE, Ordering::Relaxed);
        }
    }
    #[cfg(target_os = "android")]
    let on_settings = state.screen == crate::gui::Screen::GamepadSettings;
    #[cfg(not(target_os = "android"))]
    let on_settings = false;
    let (profile, capturing) = {
        let mut store = STORE.lock().unwrap();
        if !on_settings {
            store.capturing = None;
            store.flush();
        }
        (*store.profile(), store.capturing.is_some())
    };
    let axes = AXES.lock().unwrap().with_sticks_of(&profile);
    let analog_triggers = has_analog_triggers(&axes, DEVICE.load(Ordering::Relaxed));
    let raw = key_bits(held_keys(), analog_triggers) | axis_bits(&axes, &profile);
    if raw != 0 || axes.right.length() > profile.look_deadzone() {
        IN_USE.store(true, Ordering::Relaxed);
    } else if touches.is_some_and(|t| t.any_just_pressed()) {
        IN_USE.store(false, Ordering::Relaxed);
    }

    let pad = &mut *pad;
    pad.advance(raw, !state.screen.is_open());
    if capturing && let Some(button) = pad.capture() {
        let mut store = STORE.lock().unwrap();
        if let Some(action) = store.capturing.take() {
            store.profile_mut().bind(action, button);
            store.save();
        }
    }
    let modes = Modes {
        flying: pad.in_world && shared.0.lock().unwrap().session.flying,
        toggle_sprint: state.options.toggle_sprint,
        hold_sneak: state.options.touch_sneak == crate::gui::TouchSneak::Hold,
    };
    let wanted: Vec<KeyCode> = pad
        .wants(modes, &profile)
        .into_iter()
        .filter_map(|want| match want {
            Want::Escape => Some(KeyCode::Escape),
            Want::Bind(action) => match state.keybinds.bound(action) {
                Bound::Key(key) => Some(key),
                _ => None,
            },
        })
        .collect();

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
    let profile = *STORE.lock().unwrap().profile();
    let axes = AXES.lock().unwrap().with_sticks_of(&profile);
    let dt = time.delta_secs();

    if !in_world {
        let at = pad.point(&axes, input.size, dt, time.elapsed_secs(), &profile);
        let left = A | Y;
        crate::gui::render::point_with_pad(
            &mut input,
            at,
            [pad.just(left), pad.down(left), pad.released(left)],
            [pad.just(X), pad.down(X), pad.released(X)],
            pad.down(Y) || pad.released(Y),
            pad.scroll(&axes, dt, &profile),
        );
        return;
    }
    pad.cursor = None;
    pad.scroll = 0.0;

    let mut turn = curve(axes.right, &profile)
        * LOOK_DEGREES_PER_SEC
        * dt
        * crate::renderer::input::look_multiplier()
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

    let attack = profile.button(PadAction::Attack);
    let use_item = profile.button(PadAction::Use);
    intent.hold(pad.down(attack), pad.down(use_item));
    intent.click(pad.just(attack), pad.just(use_item));
    if pad.just(profile.button(PadAction::PickBlock)) {
        intent.pick(false);
    }

    let step = pad.just(profile.button(PadAction::HotbarNext)) as i32
        - pad.just(profile.button(PadAction::HotbarPrevious)) as i32;
    let drop = pad.just(profile.button(PadAction::Drop));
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
    use bevy::android::android_activity::input::{
        Axis, InputEvent, KeyAction, KeyEvent, MotionEvent,
    };
    use bevy::math::Vec2;

    use jni::{JValue, jni_sig, jni_str};

    use super::{ANDROID_KEYS, AXES, Axes, DEVICE, KEYS, Ordering, TAPS};

    pub(super) fn install() {
        winit::platform::android::set_gamepad_hook(on_event);
    }

    fn on_event(event: &InputEvent<'_>) -> bool {
        match event {
            InputEvent::MotionEvent(motion) => {
                on_motion(motion);
                true
            }
            InputEvent::KeyEvent(key) => on_key(key),
            _ => false,
        }
    }

    fn on_key(event: &KeyEvent<'_>) -> bool {
        let code = u32::from(event.key_code());
        let Some((_, bit)) = ANDROID_KEYS.iter().find(|(key, _)| *key == code) else {
            return false;
        };
        DEVICE.store(event.device_id(), Ordering::Relaxed);
        match event.action() {
            KeyAction::Down => {
                KEYS.fetch_or(*bit, Ordering::Relaxed);
                TAPS.fetch_or(*bit, Ordering::Relaxed);
            }
            KeyAction::Up => {
                KEYS.fetch_and(!*bit, Ordering::Relaxed);
            }
            _ => {}
        }
        true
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

    const DEFAULT: &Profile = &Profile::DEFAULT;
    const MOVE: f32 = 0.3;
    const ON_FOOT: Modes = Modes {
        flying: false,
        toggle_sprint: false,
        hold_sneak: false,
    };
    const FLYING: Modes = Modes {
        flying: true,
        ..ON_FOOT
    };

    #[test]
    fn the_sneak_button_holds_when_the_sneak_option_says_hold() {
        let hold = Modes {
            hold_sneak: true,
            ..ON_FOOT
        };
        let mut pad = pad_in_world();
        pad.advance(THUMBR, true);
        assert_eq!(binds(&pad.wants(hold, DEFAULT)), [Action::Sneak]);
        pad.advance(0, true);
        assert!(pad.wants(hold, DEFAULT).is_empty());
    }

    #[test]
    fn an_analog_trigger_ignores_its_key() {
        assert_eq!(key_bits(R2 | A, false), R2 | A);
        assert_eq!(key_bits(R2 | A, true), A);
    }

    #[test]
    fn only_the_gamepad_that_moved_a_trigger_axis_has_analog_triggers() {
        let pulled = Axes {
            r2: 0.2,
            ..Axes::REST
        };
        assert!(!has_analog_triggers(&Axes::REST, 7));
        assert!(has_analog_triggers(&pulled, 7));
        assert!(has_analog_triggers(&Axes::REST, 7));
        assert!(!has_analog_triggers(&Axes::REST, 8));
    }

    #[test]
    fn a_resting_stick_moves_nothing() {
        assert_eq!(stick_bits(Vec2::new(0.1, -0.2), MOVE), 0);
        assert_eq!(curve(Vec2::new(0.05, 0.05), DEFAULT), Vec2::ZERO);
    }

    #[test]
    fn the_stick_walks_in_eight_directions() {
        assert_eq!(stick_bits(Vec2::new(0.0, -1.0), MOVE), FORWARD);
        assert_eq!(stick_bits(Vec2::new(0.0, 1.0), MOVE), BACK);
        assert_eq!(stick_bits(Vec2::new(-1.0, 0.0), MOVE), STRAFE_LEFT);
        assert_eq!(
            stick_bits(Vec2::new(0.7, -0.7), MOVE),
            FORWARD | STRAFE_RIGHT
        );
        assert_eq!(stick_bits(Vec2::new(0.2, -0.9), MOVE), FORWARD);
    }

    #[test]
    fn the_look_curve_is_slow_near_the_centre_and_full_at_the_edge() {
        let half = curve(Vec2::new(0.56, 0.0), DEFAULT);
        assert!((half.x - 0.25).abs() < 1e-4);
        assert_eq!(curve(Vec2::new(0.0, -1.0), DEFAULT), Vec2::new(0.0, -1.0));
        let corner = curve(Vec2::new(1.0, 1.0), DEFAULT).length();
        assert!((corner - 1.0).abs() < 1e-4);
    }

    #[test]
    fn the_look_curve_follows_the_profile() {
        let linear = Profile {
            look_curve_tenths: 10,
            look_deadzone_pct: 20,
            ..Profile::DEFAULT
        };
        assert_eq!(curve(Vec2::new(0.15, 0.0), &linear), Vec2::ZERO);
        let half = curve(Vec2::new(0.6, 0.0), &linear);
        assert!((half.x - 0.5).abs() < 1e-4);

        let cubic = Profile {
            look_curve_tenths: 30,
            ..linear
        };
        let half = curve(Vec2::new(0.6, 0.0), &cubic);
        assert!((half.x - 0.125).abs() < 1e-4);
    }

    #[test]
    fn triggers_and_hat_read_as_buttons() {
        let axes = Axes {
            r2: 0.9,
            hat: Vec2::new(-1.0, 1.0),
            ..Axes::REST
        };
        assert_eq!(axis_bits(&axes, DEFAULT), R2 | LEFT | DOWN);
    }

    #[test]
    fn the_deadzones_follow_the_profile() {
        let axes = Axes {
            left: Vec2::new(0.0, -0.4),
            l2: 0.3,
            ..Axes::REST
        };
        assert_eq!(axis_bits(&axes, DEFAULT), FORWARD);
        let profile = Profile {
            move_deadzone_pct: 60,
            trigger_point_pct: 20,
            ..Profile::DEFAULT
        };
        assert_eq!(axis_bits(&axes, &profile), L2);
    }

    #[test]
    fn swapped_sticks_trade_places() {
        let axes = Axes {
            left: Vec2::new(0.0, -1.0),
            right: Vec2::new(1.0, 0.0),
            ..Axes::REST
        };
        assert_eq!(axes.with_sticks_of(DEFAULT), axes);
        let profile = Profile {
            swap_sticks: true,
            ..Profile::DEFAULT
        };
        let held = axes.with_sticks_of(&profile);
        assert_eq!((held.left, held.right), (axes.right, axes.left));
    }

    #[test]
    fn a_rebound_action_follows_its_button() {
        let mut profile = Profile::DEFAULT;
        profile.bind(PadAction::Jump, B);
        profile.bind(PadAction::Sneak, L1);
        let mut pad = pad_in_world();
        pad.advance(B, true);
        assert_eq!(binds(&pad.wants(ON_FOOT, &profile)), [Action::Jump]);
        pad.advance(A | THUMBR, true);
        assert!(pad.wants(ON_FOOT, &profile).is_empty());
        pad.advance(L1, true);
        assert_eq!(binds(&pad.wants(ON_FOOT, &profile)), [Action::Sneak]);
    }

    #[test]
    fn a_captured_button_does_nothing_until_it_is_let_go() {
        let mut pad = Pad::default();
        pad.advance(0, false);
        assert_eq!(pad.capture(), None);
        pad.advance(FORWARD, false);
        assert_eq!(pad.capture(), None);

        pad.advance(B, false);
        assert_eq!(pad.capture(), Some(B));
        assert!(pad.wants(ON_FOOT, DEFAULT).is_empty());
        pad.advance(B, false);
        assert!(!pad.down(B) && pad.capture().is_none());
        pad.advance(0, false);
        assert!(!pad.released(B));
        pad.advance(B, false);
        assert_eq!(pad.wants(ON_FOOT, DEFAULT), [Want::Escape]);
    }

    #[test]
    fn a_button_held_across_a_screen_change_waits_for_its_release() {
        let mut pad = Pad::default();
        pad.advance(B, false);
        pad.advance(B, true);
        assert!(!pad.down(B) && !pad.just(B) && !pad.released(B));
        pad.advance(0, true);
        assert!(!pad.released(B));
        pad.advance(B, true);
        assert!(pad.just(B));
    }

    #[test]
    fn the_stick_carries_across_a_screen_change() {
        let mut pad = Pad::default();
        pad.advance(FORWARD | A, false);
        pad.advance(FORWARD | A, true);
        assert_eq!(
            binds(&pad.wants(ON_FOOT, &Profile::DEFAULT)),
            [Action::Forward]
        );
    }

    #[test]
    fn the_right_stick_click_toggles_sneak_on_foot_and_holds_it_in_flight() {
        let mut pad = pad_in_world();
        pad.advance(THUMBR, true);
        assert_eq!(
            binds(&pad.wants(ON_FOOT, &Profile::DEFAULT)),
            [Action::Sneak]
        );
        pad.advance(0, true);
        assert_eq!(
            binds(&pad.wants(ON_FOOT, &Profile::DEFAULT)),
            [Action::Sneak]
        );
        pad.advance(THUMBR, true);
        assert!(pad.wants(ON_FOOT, &Profile::DEFAULT).is_empty());

        pad.advance(0, true);
        pad.advance(THUMBR, true);
        assert_eq!(
            binds(&pad.wants(FLYING, &Profile::DEFAULT)),
            [Action::Sneak]
        );
        pad.advance(0, true);
        assert!(pad.wants(FLYING, &Profile::DEFAULT).is_empty());
    }

    #[test]
    fn the_left_stick_click_sprints_until_the_stick_lets_go() {
        let mut pad = pad_in_world();
        pad.advance(FORWARD | THUMBL, true);
        assert_eq!(
            binds(&pad.wants(ON_FOOT, &Profile::DEFAULT)),
            [Action::Forward, Action::Sprint]
        );
        pad.advance(FORWARD, true);
        assert_eq!(
            binds(&pad.wants(ON_FOOT, &Profile::DEFAULT)),
            [Action::Forward, Action::Sprint]
        );
        pad.advance(0, true);
        assert!(pad.wants(ON_FOOT, &Profile::DEFAULT).is_empty());
        pad.advance(FORWARD, true);
        assert_eq!(
            binds(&pad.wants(ON_FOOT, &Profile::DEFAULT)),
            [Action::Forward]
        );
    }

    #[test]
    fn in_a_screen_only_escape_reaches_the_keyboard() {
        let mut pad = Pad::default();
        pad.advance(0, false);
        pad.advance(A | Y | FORWARD, false);
        assert!(pad.wants(ON_FOOT, &Profile::DEFAULT).is_empty());
        pad.advance(B, false);
        assert_eq!(pad.wants(ON_FOOT, &Profile::DEFAULT), [Want::Escape]);
    }

    #[test]
    fn the_cursor_starts_centred_steps_by_a_slot_and_stays_on_screen() {
        let size = Vec2::new(400.0, 200.0);
        let mut pad = Pad::default();
        pad.advance(0, false);
        assert_eq!(
            pad.point(&Axes::REST, size, 0.016, 0.0, DEFAULT),
            size / 2.0
        );

        pad.advance(RIGHT, false);
        let stepped = pad.point(&Axes::REST, size, 0.016, 1.0, DEFAULT);
        assert_eq!(stepped, size / 2.0 + Vec2::new(CURSOR_STEP, 0.0));
        pad.advance(RIGHT, false);
        assert_eq!(pad.point(&Axes::REST, size, 0.016, 1.1, DEFAULT), stepped);
        assert_eq!(
            pad.point(&Axes::REST, size, 0.016, 1.0 + STEP_REPEAT_DELAY, DEFAULT),
            stepped + Vec2::new(CURSOR_STEP, 0.0)
        );

        let push = Axes {
            left: Vec2::new(1.0, 1.0),
            ..Axes::REST
        };
        for _ in 0..600 {
            pad.point(&push, size, 0.016, 5.0, DEFAULT);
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
        let total: f32 = (0..60).map(|_| pad.scroll(&up, 1.0 / 60.0, DEFAULT)).sum();
        assert!((total - SCROLL_NOTCHES_PER_SEC).abs() <= 1.0);
        assert!(total > 0.0);
    }

    #[test]
    fn the_bumpers_cycle_the_hotbar_around_its_ends() {
        assert_eq!(hotbar_step(8, 1), 0);
        assert_eq!(hotbar_step(0, -1), 8);
        assert_eq!(hotbar_step(3, 1), 4);
    }
}
