use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::input::ButtonInput;
use bevy::input::gamepad::{Gamepad, GamepadButton};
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

#[cfg(any(target_os = "android", test))]
mod android;
pub(crate) mod settings;

use settings::{PadAction, Profile, STORE};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Axes {
    left: Vec2,
    right: Vec2,
}

impl Axes {
    fn with_sticks_of(self, profile: &Profile) -> Axes {
        if !profile.swap_sticks {
            return self;
        }
        Axes {
            left: self.right,
            right: self.left,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Walk {
    forward: bool,
    back: bool,
    left: bool,
    right: bool,
}

static IN_USE: AtomicBool = AtomicBool::new(false);

pub(crate) fn in_use() -> bool {
    IN_USE.load(Ordering::Relaxed)
}

const CLICK: [GamepadButton; 2] = [GamepadButton::South, GamepadButton::North];
const RIGHT_CLICK: [GamepadButton; 1] = [GamepadButton::West];
const SHIFT: [GamepadButton; 1] = [GamepadButton::North];
const CLOSE: [GamepadButton; 2] = [GamepadButton::East, GamepadButton::Start];
const DPAD: [GamepadButton; 4] = [
    GamepadButton::DPadUp,
    GamepadButton::DPadDown,
    GamepadButton::DPadLeft,
    GamepadButton::DPadRight,
];

const DIAGONAL: f32 = 0.383;
const LOOK_DEGREES_PER_SEC: Vec2 = Vec2::new(220.0, 140.0);
const CURSOR_HEIGHTS_PER_SEC: f32 = 0.9;
const CURSOR_STEP: f32 = 18.0;
const STEP_REPEAT_DELAY: f32 = 0.35;
const STEP_REPEAT: f32 = 0.09;
const SCROLL_NOTCHES_PER_SEC: f32 = 14.0;

fn read_pads<'a>(
    gamepads: impl IntoIterator<Item = &'a Gamepad>,
    profile: &Profile,
) -> (Vec<GamepadButton>, Axes) {
    let screen = |stick: Vec2| Vec2::new(stick.x, -stick.y);
    let stronger = |held: Vec2, stick: Vec2| {
        if stick.length() > held.length() {
            stick
        } else {
            held
        }
    };
    let mut pressed = Vec::new();
    let mut axes = Axes::default();
    for gamepad in gamepads {
        for button in GamepadButton::all() {
            if !pressed.contains(&button) && button_down(gamepad, button, profile) {
                pressed.push(button);
            }
        }
        axes.left = stronger(axes.left, screen(gamepad.left_stick()));
        axes.right = stronger(axes.right, screen(gamepad.right_stick()));
    }
    (pressed, axes.with_sticks_of(profile))
}

fn button_down(gamepad: &Gamepad, button: GamepadButton, profile: &Profile) -> bool {
    let tapped = gamepad.just_pressed(button);
    match button {
        GamepadButton::LeftTrigger2 | GamepadButton::RightTrigger2 => {
            let pulled = gamepad.get(button).unwrap_or(0.0) > profile.trigger_point();
            pulled || (tapped && !gamepad.pressed(button))
        }
        _ => gamepad.pressed(button) || tapped,
    }
}

fn stick_walk(stick: Vec2, deadzone: f32) -> Walk {
    let len = stick.length();
    if len < deadzone {
        return Walk::default();
    }
    let dir = stick / len;
    Walk {
        forward: dir.y < -DIAGONAL,
        back: dir.y > DIAGONAL,
        left: dir.x < -DIAGONAL,
        right: dir.x > DIAGONAL,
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
    buttons: ButtonInput<GamepadButton>,
    blocked: HashSet<GamepadButton>,
    walk: Walk,
    axes: Axes,
    in_world: bool,
    sneak: bool,
    sprint: bool,
    held: Vec<KeyCode>,
    cursor: Option<Vec2>,
    next_step: f32,
    scroll: f32,
}

impl Pad {
    fn down(&self, buttons: impl IntoIterator<Item = GamepadButton>) -> bool {
        self.buttons.any_pressed(buttons)
    }

    fn just(&self, buttons: impl IntoIterator<Item = GamepadButton>) -> bool {
        self.buttons.any_just_pressed(buttons)
    }

    fn released(&self, buttons: impl IntoIterator<Item = GamepadButton>) -> bool {
        self.buttons.any_just_released(buttons)
    }

    fn advance(
        &mut self,
        pressed: impl IntoIterator<Item = GamepadButton>,
        walk: Walk,
        in_world: bool,
    ) {
        let pressed: HashSet<GamepadButton> = pressed.into_iter().collect();
        if in_world != self.in_world {
            self.in_world = in_world;
            self.blocked = pressed.clone();
            self.buttons.reset_all();
        }
        self.blocked.retain(|button| pressed.contains(button));
        self.buttons.clear();
        let let_go: Vec<GamepadButton> = self
            .buttons
            .get_pressed()
            .filter(|button| !pressed.contains(button))
            .copied()
            .collect();
        for button in let_go {
            self.buttons.release(button);
        }
        for button in pressed {
            if !self.blocked.contains(&button) {
                self.buttons.press(button);
            }
        }
        self.walk = walk;
    }

    fn capture(&mut self) -> Option<GamepadButton> {
        let captured = settings::bindable().find(|button| self.buttons.just_pressed(*button))?;
        let fresh: Vec<GamepadButton> = self.buttons.get_just_pressed().copied().collect();
        for button in fresh {
            self.blocked.insert(button);
            self.buttons.reset(button);
        }
        Some(captured)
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
            want(self.down(CLOSE), Want::Escape);
            return wants;
        }

        let sneak_button = [map.button(PadAction::Sneak)];
        let sprint_button = [map.button(PadAction::Sprint)];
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
            if !self.walk.forward {
                self.sprint = false;
            }
            self.sprint
        };

        want(self.walk.forward, Want::Bind(Action::Forward));
        want(self.walk.back, Want::Bind(Action::Back));
        want(self.walk.left, Want::Bind(Action::Left));
        want(self.walk.right, Want::Bind(Action::Right));
        let down = |action: PadAction| self.down([map.button(action)]);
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

        let axis = |minus: GamepadButton, plus: GamepadButton| {
            self.down([plus]) as i32 - self.down([minus]) as i32
        };
        let step = Vec2::new(
            axis(GamepadButton::DPadLeft, GamepadButton::DPadRight) as f32,
            axis(GamepadButton::DPadUp, GamepadButton::DPadDown) as f32,
        );
        let first = self.just(DPAD);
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
    android::install(app);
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
    gamepads: Query<&Gamepad>,
    touches: Option<Res<Touches>>,
    mut lifecycle: bevy::ecs::message::MessageReader<bevy::window::AppLifecycle>,
    state: Res<GuiState>,
    shared: Res<Shared>,
    mut pad: ResMut<Pad>,
) {
    if lifecycle
        .read()
        .any(|e| *e == bevy::window::AppLifecycle::Suspended)
    {
        STORE.lock().unwrap().flush();
    }
    let on_settings = state.screen == crate::gui::Screen::GamepadSettings;
    let (profile, capturing) = {
        let mut store = STORE.lock().unwrap();
        if !on_settings {
            store.capturing = None;
            store.flush();
        }
        (*store.profile(), store.capturing.is_some())
    };
    let (pressed, axes) = read_pads(gamepads.iter(), &profile);
    let walk = stick_walk(axes.left, profile.move_deadzone());
    if !pressed.is_empty()
        || walk != Walk::default()
        || axes.right.length() > profile.look_deadzone()
    {
        IN_USE.store(true, Ordering::Relaxed);
    } else if gamepads.is_empty() || touches.is_some_and(|t| t.any_just_pressed()) {
        IN_USE.store(false, Ordering::Relaxed);
    }

    let pad = &mut *pad;
    pad.axes = axes;
    pad.advance(pressed, walk, !state.screen.is_open());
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
    let axes = pad.axes;
    let dt = time.delta_secs();

    if !in_world {
        let at = pad.point(&axes, input.size, dt, time.elapsed_secs(), &profile);
        crate::gui::gamepad_menu::point_with_pad(
            &mut input,
            at,
            [pad.just(CLICK), pad.down(CLICK), pad.released(CLICK)],
            [
                pad.just(RIGHT_CLICK),
                pad.down(RIGHT_CLICK),
                pad.released(RIGHT_CLICK),
            ],
            pad.down(SHIFT) || pad.released(SHIFT),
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

    let attack = [profile.button(PadAction::Attack)];
    let use_item = [profile.button(PadAction::Use)];
    intent.hold(pad.down(attack), pad.down(use_item));
    intent.click(pad.just(attack), pad.just(use_item));
    if pad.just([profile.button(PadAction::PickBlock)]) {
        intent.pick(false);
    }

    let step = pad.just([profile.button(PadAction::HotbarNext)]) as i32
        - pad.just([profile.button(PadAction::HotbarPrevious)]) as i32;
    let drop = pad.just([profile.button(PadAction::Drop)]);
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

#[cfg(test)]
mod tests {
    use super::*;
    use GamepadButton::{
        DPadRight, East, LeftThumb, LeftTrigger, LeftTrigger2, North, RightThumb, RightTrigger2,
        South,
    };
    use bevy::input::gamepad::GamepadAxis;

    fn pad_in_world() -> Pad {
        let mut pad = Pad::default();
        pad.advance([], STILL, true);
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
    const STILL: Walk = Walk {
        forward: false,
        back: false,
        left: false,
        right: false,
    };
    const FORWARD: Walk = Walk {
        forward: true,
        ..STILL
    };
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
    fn two_gamepads_fold_into_one_set_of_buttons_and_sticks() {
        let mut first = Gamepad::default();
        first.digital_mut().press(South);
        first.analog_mut().set(GamepadAxis::LeftStickY, 1.0);
        first.analog_mut().set(GamepadAxis::RightStickX, 0.2);
        let mut second = Gamepad::default();
        second.digital_mut().press(East);
        second.digital_mut().release(East);
        second.analog_mut().set(GamepadAxis::LeftStickX, 0.3);
        second.analog_mut().set(GamepadAxis::RightStickX, -0.8);

        let (pressed, axes) = read_pads([&first, &second], DEFAULT);
        assert_eq!(pressed.len(), 2);
        assert!(pressed.contains(&South) && pressed.contains(&East));
        assert_eq!(axes.left, Vec2::new(0.0, -1.0));
        assert_eq!(axes.right, Vec2::new(-0.8, 0.0));

        let swapped = Profile {
            swap_sticks: true,
            ..Profile::DEFAULT
        };
        let (_, axes) = read_pads([&first, &second], &swapped);
        assert_eq!(axes.right, Vec2::new(0.0, -1.0));
    }

    #[test]
    fn the_sneak_button_holds_when_the_sneak_option_says_hold() {
        let hold = Modes {
            hold_sneak: true,
            ..ON_FOOT
        };
        let mut pad = pad_in_world();
        pad.advance([RightThumb], STILL, true);
        assert_eq!(binds(&pad.wants(hold, DEFAULT)), [Action::Sneak]);
        pad.advance([], STILL, true);
        assert!(pad.wants(hold, DEFAULT).is_empty());
    }

    #[test]
    fn a_resting_stick_moves_nothing() {
        assert_eq!(stick_walk(Vec2::new(0.1, -0.2), MOVE), STILL);
        assert_eq!(curve(Vec2::new(0.05, 0.05), DEFAULT), Vec2::ZERO);
    }

    #[test]
    fn the_stick_walks_in_eight_directions() {
        assert_eq!(stick_walk(Vec2::new(0.0, -1.0), MOVE), FORWARD);
        assert_eq!(
            stick_walk(Vec2::new(0.0, 1.0), MOVE),
            Walk {
                back: true,
                ..STILL
            }
        );
        assert_eq!(
            stick_walk(Vec2::new(-1.0, 0.0), MOVE),
            Walk {
                left: true,
                ..STILL
            }
        );
        assert_eq!(
            stick_walk(Vec2::new(0.7, -0.7), MOVE),
            Walk {
                right: true,
                ..FORWARD
            }
        );
        assert_eq!(stick_walk(Vec2::new(0.2, -0.9), MOVE), FORWARD);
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
    fn a_trigger_reads_by_its_analog_value_or_a_tap() {
        let mut gamepad = Gamepad::default();
        gamepad.analog_mut().set(RightTrigger2, 0.9);
        gamepad.digital_mut().press(LeftTrigger2);
        gamepad.digital_mut().release(LeftTrigger2);
        let (pressed, _) = read_pads([&gamepad], DEFAULT);
        assert_eq!(
            HashSet::from_iter(pressed),
            HashSet::from([LeftTrigger2, RightTrigger2])
        );
    }

    #[test]
    fn the_deadzones_follow_the_profile() {
        let mut gamepad = Gamepad::default();
        gamepad.analog_mut().set(GamepadAxis::LeftStickY, 0.4);
        gamepad.analog_mut().set(LeftTrigger2, 0.3);
        let read = |profile: &Profile| {
            let (pressed, axes) = read_pads([&gamepad], profile);
            (pressed, stick_walk(axes.left, profile.move_deadzone()))
        };
        assert_eq!(read(DEFAULT), (vec![], FORWARD));
        let profile = Profile {
            move_deadzone_pct: 60,
            trigger_point_pct: 20,
            ..Profile::DEFAULT
        };
        assert_eq!(read(&profile), (vec![LeftTrigger2], STILL));
    }

    #[test]
    fn swapped_sticks_trade_places() {
        let axes = Axes {
            left: Vec2::new(0.0, -1.0),
            right: Vec2::new(1.0, 0.0),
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
        profile.bind(PadAction::Jump, East);
        profile.bind(PadAction::Sneak, LeftTrigger);
        let mut pad = pad_in_world();
        pad.advance([East], STILL, true);
        assert_eq!(binds(&pad.wants(ON_FOOT, &profile)), [Action::Jump]);
        pad.advance([South, RightThumb], STILL, true);
        assert!(pad.wants(ON_FOOT, &profile).is_empty());
        pad.advance([LeftTrigger], STILL, true);
        assert_eq!(binds(&pad.wants(ON_FOOT, &profile)), [Action::Sneak]);
    }

    #[test]
    fn a_captured_button_does_nothing_until_it_is_let_go() {
        let mut pad = Pad::default();
        pad.advance([], STILL, false);
        assert_eq!(pad.capture(), None);
        pad.advance([], FORWARD, false);
        assert_eq!(pad.capture(), None);

        pad.advance([East], STILL, false);
        assert_eq!(pad.capture(), Some(East));
        assert!(pad.wants(ON_FOOT, DEFAULT).is_empty());
        pad.advance([East], STILL, false);
        assert!(!pad.down([East]) && pad.capture().is_none());
        pad.advance([], STILL, false);
        assert!(!pad.released([East]));
        pad.advance([East], STILL, false);
        assert_eq!(pad.wants(ON_FOOT, DEFAULT), [Want::Escape]);
    }

    #[test]
    fn a_button_held_across_a_screen_change_waits_for_its_release() {
        let mut pad = Pad::default();
        pad.advance([East], STILL, false);
        pad.advance([East], STILL, true);
        assert!(!pad.down([East]) && !pad.just([East]) && !pad.released([East]));
        pad.advance([], STILL, true);
        assert!(!pad.released([East]));
        pad.advance([East], STILL, true);
        assert!(pad.just([East]));
    }

    #[test]
    fn the_stick_carries_across_a_screen_change() {
        let mut pad = Pad::default();
        pad.advance([South], FORWARD, false);
        pad.advance([South], FORWARD, true);
        assert_eq!(
            binds(&pad.wants(ON_FOOT, &Profile::DEFAULT)),
            [Action::Forward]
        );
    }

    #[test]
    fn the_right_stick_click_toggles_sneak_on_foot_and_holds_it_in_flight() {
        let mut pad = pad_in_world();
        pad.advance([RightThumb], STILL, true);
        assert_eq!(
            binds(&pad.wants(ON_FOOT, &Profile::DEFAULT)),
            [Action::Sneak]
        );
        pad.advance([], STILL, true);
        assert_eq!(
            binds(&pad.wants(ON_FOOT, &Profile::DEFAULT)),
            [Action::Sneak]
        );
        pad.advance([RightThumb], STILL, true);
        assert!(pad.wants(ON_FOOT, &Profile::DEFAULT).is_empty());

        pad.advance([], STILL, true);
        pad.advance([RightThumb], STILL, true);
        assert_eq!(
            binds(&pad.wants(FLYING, &Profile::DEFAULT)),
            [Action::Sneak]
        );
        pad.advance([], STILL, true);
        assert!(pad.wants(FLYING, &Profile::DEFAULT).is_empty());
    }

    #[test]
    fn the_left_stick_click_sprints_until_the_stick_lets_go() {
        let mut pad = pad_in_world();
        pad.advance([LeftThumb], FORWARD, true);
        assert_eq!(
            binds(&pad.wants(ON_FOOT, &Profile::DEFAULT)),
            [Action::Forward, Action::Sprint]
        );
        pad.advance([], FORWARD, true);
        assert_eq!(
            binds(&pad.wants(ON_FOOT, &Profile::DEFAULT)),
            [Action::Forward, Action::Sprint]
        );
        pad.advance([], STILL, true);
        assert!(pad.wants(ON_FOOT, &Profile::DEFAULT).is_empty());
        pad.advance([], FORWARD, true);
        assert_eq!(
            binds(&pad.wants(ON_FOOT, &Profile::DEFAULT)),
            [Action::Forward]
        );
    }

    #[test]
    fn in_a_screen_only_escape_reaches_the_keyboard() {
        let mut pad = Pad::default();
        pad.advance([], STILL, false);
        pad.advance([South, North], FORWARD, false);
        assert!(pad.wants(ON_FOOT, &Profile::DEFAULT).is_empty());
        pad.advance([East], STILL, false);
        assert_eq!(pad.wants(ON_FOOT, &Profile::DEFAULT), [Want::Escape]);
    }

    #[test]
    fn the_cursor_starts_centred_steps_by_a_slot_and_stays_on_screen() {
        let size = Vec2::new(400.0, 200.0);
        let rest = Axes::default();
        let mut pad = Pad::default();
        pad.advance([], STILL, false);
        assert_eq!(pad.point(&rest, size, 0.016, 0.0, DEFAULT), size / 2.0);

        pad.advance([DPadRight], STILL, false);
        let stepped = pad.point(&rest, size, 0.016, 1.0, DEFAULT);
        assert_eq!(stepped, size / 2.0 + Vec2::new(CURSOR_STEP, 0.0));
        pad.advance([DPadRight], STILL, false);
        assert_eq!(pad.point(&rest, size, 0.016, 1.1, DEFAULT), stepped);
        assert_eq!(
            pad.point(&rest, size, 0.016, 1.0 + STEP_REPEAT_DELAY, DEFAULT),
            stepped + Vec2::new(CURSOR_STEP, 0.0)
        );

        let push = Axes {
            left: Vec2::new(1.0, 1.0),
            ..rest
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
            ..Axes::default()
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
