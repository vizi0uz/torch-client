use std::sync::{LazyLock, Mutex};

use serde_json::{Map, Value, json};

use super::{A, B, DOWN, L1, L2, LEFT, R1, R2, RIGHT, SELECT, START, THUMBL, THUMBR, UP, X, Y};
use crate::gui::keybinds::{Action, BINDS};
use crate::lang::{Key, tr};
use crate::platform::storage::GAMEPAD;

pub(crate) const PROFILES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    PlayStation,
    Xbox,
}

impl Layout {
    const ALL: [Layout; 2] = [Layout::PlayStation, Layout::Xbox];

    fn id(self) -> &'static str {
        match self {
            Layout::PlayStation => "playstation",
            Layout::Xbox => "xbox",
        }
    }

    fn from_id(id: &str) -> Option<Layout> {
        Layout::ALL.into_iter().find(|layout| layout.id() == id)
    }

    pub(crate) fn next(self) -> Layout {
        Layout::ALL[(self as usize + 1) % Layout::ALL.len()]
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            Layout::PlayStation => tr!("gamepad.layout.playstation"),
            Layout::Xbox => tr!("gamepad.layout.xbox"),
        }
    }
}

struct ButtonDef {
    bit: u32,
    id: &'static str,
    names: [Key; Layout::ALL.len()],
}

const fn button(bit: u32, id: &'static str, playstation: &str, xbox: &str) -> ButtonDef {
    ButtonDef {
        bit,
        id,
        names: [Key::of(playstation), Key::of(xbox)],
    }
}

const fn shared(bit: u32, id: &'static str, name: &str) -> ButtonDef {
    button(bit, id, name, name)
}

const BUTTONS: [ButtonDef; 16] = [
    button(A, "a", "gamepad.playstation.a", "gamepad.xbox.a"),
    button(B, "b", "gamepad.playstation.b", "gamepad.xbox.b"),
    button(X, "x", "gamepad.playstation.x", "gamepad.xbox.x"),
    button(Y, "y", "gamepad.playstation.y", "gamepad.xbox.y"),
    button(L1, "l1", "gamepad.playstation.l1", "gamepad.xbox.l1"),
    button(R1, "r1", "gamepad.playstation.r1", "gamepad.xbox.r1"),
    button(L2, "l2", "gamepad.playstation.l2", "gamepad.xbox.l2"),
    button(R2, "r2", "gamepad.playstation.r2", "gamepad.xbox.r2"),
    button(
        THUMBL,
        "thumbl",
        "gamepad.playstation.thumbl",
        "gamepad.xbox.thumbl",
    ),
    button(
        THUMBR,
        "thumbr",
        "gamepad.playstation.thumbr",
        "gamepad.xbox.thumbr",
    ),
    button(
        START,
        "start",
        "gamepad.playstation.start",
        "gamepad.xbox.start",
    ),
    button(
        SELECT,
        "select",
        "gamepad.playstation.select",
        "gamepad.xbox.select",
    ),
    shared(UP, "dpad_up", "gamepad.dpad_up"),
    shared(DOWN, "dpad_down", "gamepad.dpad_down"),
    shared(LEFT, "dpad_left", "gamepad.dpad_left"),
    shared(RIGHT, "dpad_right", "gamepad.dpad_right"),
];

fn button_def(bit: u32) -> Option<&'static ButtonDef> {
    BUTTONS.iter().find(|def| def.bit == bit)
}

pub(crate) fn button_name(bit: u32, layout: Layout) -> &'static str {
    button_def(bit).map_or("", |def| def.names[layout as usize].get())
}

fn button_id(bit: u32) -> &'static str {
    button_def(bit).map_or("", |def| def.id)
}

fn button_from_id(id: &str) -> Option<u32> {
    BUTTONS.iter().find(|def| def.id == id).map(|def| def.bit)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadAction {
    Jump,
    Sneak,
    Sprint,
    Attack,
    Use,
    PickBlock,
    Inventory,
    SwapOffhand,
    Drop,
    HotbarPrevious,
    HotbarNext,
    Perspective,
    Chat,
    PlayerList,
    Pause,
}

pub(crate) struct ActionDef {
    pub action: PadAction,
    pub id: &'static str,
    pub default: u32,
}

impl ActionDef {
    pub(crate) fn label(&self) -> &'static str {
        let bind = match self.action {
            PadAction::Jump => Action::Jump,
            PadAction::Sneak => Action::Sneak,
            PadAction::Sprint => Action::Sprint,
            PadAction::Attack => Action::Attack,
            PadAction::Use => Action::Use,
            PadAction::PickBlock => Action::PickItem,
            PadAction::Inventory => Action::Inventory,
            PadAction::SwapOffhand => Action::SwapOffhand,
            PadAction::Drop => Action::Drop,
            PadAction::HotbarPrevious => return tr!("gamepad.hotbar_previous"),
            PadAction::HotbarNext => return tr!("gamepad.hotbar_next"),
            PadAction::Perspective => Action::TogglePerspective,
            PadAction::Chat => Action::Chat,
            PadAction::PlayerList => Action::PlayerList,
            PadAction::Pause => return tr!("keybinds.pause"),
        };
        BINDS[bind as usize].label()
    }
}

const fn def(action: PadAction, id: &'static str, default: u32) -> ActionDef {
    ActionDef {
        action,
        id,
        default,
    }
}

pub(crate) const ACTIONS: [ActionDef; 15] = [
    def(PadAction::Jump, "jump", A),
    def(PadAction::Sneak, "sneak", THUMBR),
    def(PadAction::Sprint, "sprint", THUMBL),
    def(PadAction::Attack, "attack", R2),
    def(PadAction::Use, "use", L2),
    def(PadAction::PickBlock, "pickBlock", DOWN),
    def(PadAction::Inventory, "inventory", Y),
    def(PadAction::SwapOffhand, "swapOffhand", X),
    def(PadAction::Drop, "drop", B),
    def(PadAction::HotbarPrevious, "hotbarPrevious", L1),
    def(PadAction::HotbarNext, "hotbarNext", R1),
    def(PadAction::Perspective, "perspective", UP),
    def(PadAction::Chat, "chat", RIGHT),
    def(PadAction::PlayerList, "playerList", SELECT),
    def(PadAction::Pause, "pause", START),
];

pub(crate) const MOVE_DEADZONE: (i32, i32) = (5, 90);
const LOOK_DEADZONE_MAX: i32 = 50;
const SAFE_LOOK_DEADZONE_MIN: i32 = 2;
pub(crate) const TRIGGER_POINT: (i32, i32) = (5, 95);
pub(crate) const LOOK_CURVE: (i32, i32) = (10, 30);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Profile {
    pub(super) binds: [u32; ACTIONS.len()],
    pub move_deadzone_pct: u32,
    pub look_deadzone_pct: u32,
    pub safe_deadzone: bool,
    pub trigger_point_pct: u32,
    pub look_curve_tenths: u32,
    pub swap_sticks: bool,
}

impl Profile {
    pub(crate) const DEFAULT: Profile = {
        let mut binds = [0; ACTIONS.len()];
        let mut i = 0;
        while i < ACTIONS.len() {
            binds[i] = ACTIONS[i].default;
            i += 1;
        }
        Profile {
            binds,
            move_deadzone_pct: 30,
            look_deadzone_pct: 12,
            safe_deadzone: true,
            trigger_point_pct: 50,
            look_curve_tenths: 20,
            swap_sticks: false,
        }
    };

    pub(crate) fn button(&self, action: PadAction) -> u32 {
        self.binds[action as usize]
    }

    pub(crate) fn bind(&mut self, action: PadAction, button: u32) {
        let given_up = self.binds[action as usize];
        if let Some(holder) = self.binds.iter().position(|b| *b == button) {
            self.binds[holder] = given_up;
        }
        self.binds[action as usize] = button;
    }

    pub(crate) fn look_deadzone_range(&self) -> (i32, i32) {
        let min = if self.safe_deadzone {
            SAFE_LOOK_DEADZONE_MIN
        } else {
            0
        };
        (min, LOOK_DEADZONE_MAX)
    }

    pub(crate) fn set_safe_deadzone(&mut self, safe: bool) {
        self.safe_deadzone = safe;
        let (min, _) = self.look_deadzone_range();
        self.look_deadzone_pct = self.look_deadzone_pct.max(min as u32);
    }

    pub(crate) fn move_deadzone(&self) -> f32 {
        self.move_deadzone_pct as f32 / 100.0
    }

    pub(crate) fn look_deadzone(&self) -> f32 {
        self.look_deadzone_pct as f32 / 100.0
    }

    pub(crate) fn trigger_point(&self) -> f32 {
        self.trigger_point_pct as f32 / 100.0
    }

    pub(crate) fn look_exponent(&self) -> f32 {
        self.look_curve_tenths as f32 / 10.0
    }

    fn to_json(self) -> Value {
        let binds: Map<String, Value> = ACTIONS
            .iter()
            .zip(self.binds)
            .map(|(action, button)| (action.id.to_string(), button_id(button).into()))
            .collect();
        json!({
            "binds": binds,
            "moveDeadzone": self.move_deadzone_pct,
            "lookDeadzone": self.look_deadzone_pct,
            "safeDeadzone": self.safe_deadzone,
            "triggerPoint": self.trigger_point_pct,
            "lookCurve": self.look_curve_tenths,
            "swapSticks": self.swap_sticks,
        })
    }

    fn from_json(json: &Value) -> Profile {
        let mut profile = Profile::DEFAULT;
        for def in &ACTIONS {
            let stored = json
                .get("binds")
                .and_then(|binds| binds.get(def.id))
                .and_then(Value::as_str)
                .and_then(button_from_id);
            if let Some(button) = stored {
                profile.bind(def.action, button);
            }
        }
        let number = |key: &str, (min, max): (i32, i32), default: u32| {
            json.get(key)
                .and_then(Value::as_i64)
                .map_or(default, |n| n.clamp(min.into(), max.into()) as u32)
        };
        let flag =
            |key: &str, default: bool| json.get(key).and_then(Value::as_bool).unwrap_or(default);
        profile.safe_deadzone = flag("safeDeadzone", profile.safe_deadzone);
        profile.move_deadzone_pct =
            number("moveDeadzone", MOVE_DEADZONE, profile.move_deadzone_pct);
        profile.look_deadzone_pct = number(
            "lookDeadzone",
            profile.look_deadzone_range(),
            profile.look_deadzone_pct,
        );
        profile.trigger_point_pct =
            number("triggerPoint", TRIGGER_POINT, profile.trigger_point_pct);
        profile.look_curve_tenths = number("lookCurve", LOOK_CURVE, profile.look_curve_tenths);
        profile.swap_sticks = flag("swapSticks", profile.swap_sticks);
        profile
    }
}

pub(crate) struct Store {
    pub active: usize,
    pub layout: Layout,
    pub profiles: [Profile; PROFILES],
    pub capturing: Option<PadAction>,
    unsaved: bool,
}

impl Store {
    const DEFAULT: Store = Store {
        active: 0,
        layout: Layout::PlayStation,
        profiles: [Profile::DEFAULT; PROFILES],
        capturing: None,
        unsaved: false,
    };

    pub(crate) fn profile(&self) -> &Profile {
        &self.profiles[self.active]
    }

    pub(crate) fn profile_mut(&mut self) -> &mut Profile {
        &mut self.profiles[self.active]
    }

    pub(crate) fn mark_unsaved(&mut self) {
        self.unsaved = true;
    }

    pub(crate) fn flush(&mut self) {
        if self.unsaved {
            self.save();
        }
    }

    pub(crate) fn save(&mut self) {
        self.unsaved = false;
        GAMEPAD.store(&self.serialize());
    }

    fn serialize(&self) -> String {
        let profiles: Vec<Value> = self.profiles.iter().map(|p| p.to_json()).collect();
        json!({
            "active": self.active,
            "layout": self.layout.id(),
            "profiles": profiles,
        })
        .to_string()
    }

    fn parse(text: &str) -> Store {
        let mut store = Store::DEFAULT;
        let Ok(json) = serde_json::from_str::<Value>(text) else {
            return store;
        };
        store.active = json
            .get("active")
            .and_then(Value::as_u64)
            .map_or(0, |n| (n as usize).min(PROFILES - 1));
        store.layout = json
            .get("layout")
            .and_then(Value::as_str)
            .and_then(Layout::from_id)
            .unwrap_or(store.layout);
        let stored = json.get("profiles").and_then(Value::as_array);
        for (profile, json) in store.profiles.iter_mut().zip(stored.into_iter().flatten()) {
            *profile = Profile::from_json(json);
        }
        store
    }
}

pub(crate) static STORE: LazyLock<Mutex<Store>> = LazyLock::new(|| {
    let store = GAMEPAD
        .load()
        .map_or(Store::DEFAULT, |text| Store::parse(&text));
    Mutex::new(store)
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_starts_on_its_own_button() {
        let profile = Profile::DEFAULT;
        for (i, a) in ACTIONS.iter().enumerate() {
            assert_eq!(a.action as usize, i, "{}", a.id);
            assert_eq!(profile.button(a.action), a.default);
            for layout in Layout::ALL {
                assert!(!button_name(a.default, layout).is_empty(), "{}", a.id);
            }
            for b in &ACTIONS[i + 1..] {
                assert_ne!(a.default, b.default, "{} and {}", a.id, b.id);
            }
        }
    }

    #[test]
    fn binding_a_taken_button_swaps_the_two_actions() {
        let mut profile = Profile::DEFAULT;
        profile.bind(PadAction::Jump, B);
        assert_eq!(profile.button(PadAction::Jump), B);
        assert_eq!(profile.button(PadAction::Drop), A);

        profile.bind(PadAction::Chat, LEFT);
        assert_eq!(profile.button(PadAction::Chat), LEFT);

        profile.bind(PadAction::Pause, START);
        assert_eq!(profile.button(PadAction::Pause), START);
    }

    #[test]
    fn a_saved_store_loads_back_the_same() {
        let mut store = Store::DEFAULT;
        store.active = 2;
        store.profiles[2].bind(PadAction::Jump, B);
        store.profiles[2].bind(PadAction::Attack, LEFT);
        store.profiles[2].look_curve_tenths = 14;
        store.profiles[2].swap_sticks = true;
        store.profiles[3].move_deadzone_pct = 45;
        store.profiles[3].trigger_point_pct = 70;
        store.profiles[3].set_safe_deadzone(false);
        store.profiles[3].look_deadzone_pct = 0;

        let loaded = Store::parse(&store.serialize());
        assert_eq!(loaded.active, 2);
        assert_eq!(loaded.profiles, store.profiles);
    }

    #[test]
    fn each_layout_names_the_buttons_its_own_way() {
        let names = |bit: u32| Layout::ALL.map(|layout| button_name(bit, layout));
        assert_eq!(names(A), ["Cross", "A"]);
        assert_eq!(names(Y), ["Triangle", "Y"]);
        assert_eq!(names(R1), ["R1", "RB"]);
        assert_eq!(names(L2), ["L2", "LT"]);
        assert_eq!(names(THUMBL), ["L3", "LS"]);
        assert_eq!(names(START), ["Options", "Menu"]);
        assert_eq!(names(SELECT), ["Create", "View"]);
        assert_eq!(names(UP), ["D-pad Up", "D-pad Up"]);
        for def in &BUTTONS {
            assert!(
                names(def.bit).iter().all(|name| !name.is_empty()),
                "{}",
                def.id
            );
        }
    }

    #[test]
    fn the_layout_survives_a_save_and_a_load() {
        let mut store = Store::DEFAULT;
        assert_eq!(store.layout, Layout::PlayStation);
        assert_eq!(Store::parse(&store.serialize()).layout, Layout::PlayStation);
        store.layout = store.layout.next();
        assert_eq!(store.layout, Layout::Xbox);
        assert_eq!(Store::parse(&store.serialize()).layout, Layout::Xbox);
        assert_eq!(store.layout.next(), Layout::PlayStation);
        assert_eq!(
            Store::parse(r#"{"layout": "nonsense"}"#).layout,
            Layout::PlayStation
        );
    }

    #[test]
    fn a_damaged_file_falls_back_to_the_defaults_within_range() {
        assert_eq!(Store::parse("not json").profiles[0], Profile::DEFAULT);

        let text = r#"{"active": 9, "profiles": [
            {"moveDeadzone": 400, "lookCurve": -3, "binds": {"jump": "nonsense", "drop": "a"}}
        ]}"#;
        let store = Store::parse(text);
        assert_eq!(store.active, PROFILES - 1);
        let first = store.profiles[0];
        assert_eq!(first.move_deadzone_pct, MOVE_DEADZONE.1 as u32);
        assert_eq!(first.look_curve_tenths, LOOK_CURVE.0 as u32);
        assert_eq!(first.button(PadAction::Drop), A);
        assert_eq!(first.button(PadAction::Jump), B);
        assert_eq!(store.profiles[1], Profile::DEFAULT);
    }

    #[test]
    fn the_safe_deadzone_keeps_the_look_deadzone_off_zero() {
        let mut profile = Profile::DEFAULT;
        assert_eq!(profile.look_deadzone_range().0, SAFE_LOOK_DEADZONE_MIN);

        profile.set_safe_deadzone(false);
        assert_eq!(profile.look_deadzone_range().0, 0);
        assert_eq!(profile.look_deadzone_pct, 12);
        profile.look_deadzone_pct = 0;
        profile.set_safe_deadzone(true);
        assert_eq!(profile.look_deadzone_pct, SAFE_LOOK_DEADZONE_MIN as u32);

        let stored = |safe: bool| {
            let text =
                format!(r#"{{"profiles": [{{"lookDeadzone": 0, "safeDeadzone": {safe}}}]}}"#);
            Store::parse(&text).profiles[0].look_deadzone_pct
        };
        assert_eq!(stored(true), SAFE_LOOK_DEADZONE_MIN as u32);
        assert_eq!(stored(false), 0);
    }
}
