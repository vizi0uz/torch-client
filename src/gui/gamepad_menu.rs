use std::sync::Mutex;

use crate::gamepad::settings::{
    self, ACTIONS, LOOK_CURVE, MOVE_DEADZONE, PROFILES, Profile, STORE, TRIGGER_POINT,
};
use crate::gui::options::{
    BIG_W, COLUMN_STEP, COLUMN_W, GRID_LEFT_OFFSET, LAYOUT, ROW_H, ROW_INSET, draw_scrollbar,
    draw_title, masked_input, row_visible, scroll_input,
};
use crate::gui::painter::Painter;
use crate::gui::widgets::{Button, FOOTER_GAP, FOOTER_W, Slider, WIDGET_HEIGHT, centered_row_x};
use crate::gui::{GuiState, Screen, ScreenCtx};
use crate::text::LINE_HEIGHT;

const TITLE: &str = "Gamepad Settings";
const OPEN: &str = "Gamepad Settings...";

const MOVE_DEADZONE_SLIDER_ID: u32 = 0x5000;
const LOOK_DEADZONE_SLIDER_ID: u32 = 0x5001;
const TRIGGER_POINT_SLIDER_ID: u32 = 0x5002;
const LOOK_CURVE_SLIDER_ID: u32 = 0x5003;

const Y_ROW_0: f32 = 0.0;
const Y_ROW_1: f32 = Y_ROW_0 + ROW_H;
const Y_ROW_2: f32 = Y_ROW_1 + ROW_H;
const Y_ROW_3: f32 = Y_ROW_2 + ROW_H;
const Y_BUTTONS_HEADER: f32 = Y_ROW_3 + ROW_H;
const BUTTONS_HEADER_H: f32 = 2.0 * LINE_HEIGHT;
const Y_BINDS: f32 = Y_BUTTONS_HEADER + BUTTONS_HEADER_H;
const BIND_ROW_H: f32 = 20.0;
const BIND_BUTTON_W: f32 = 100.0;
const BIND_NAME_GAP: f32 = 8.0;
const LIST_PAD_BOTTOM: f32 = 4.0;
const CONTENT_H: f32 = Y_BINDS + ACTIONS.len() as f32 * BIND_ROW_H + LIST_PAD_BOTTOM;

const CONTROLS_ROW_ADVANCE: f32 = WIDGET_HEIGHT + 4.0;

struct ListScroll {
    offset: f32,
    drag: Option<f32>,
}

impl ListScroll {
    const TOP: ListScroll = ListScroll {
        offset: 0.0,
        drag: None,
    };
}

static SCROLL: Mutex<ListScroll> = Mutex::new(ListScroll::TOP);

fn on_off(caption: &str, on: bool) -> String {
    format!("{caption}: {}", if on { "ON" } else { "OFF" })
}

fn percent(caption: &str, value: i32) -> String {
    format!("{caption}: {value}%")
}

fn curve_label(tenths: i32) -> String {
    if tenths == LOOK_CURVE.0 {
        return "Look Curve: Linear".to_owned();
    }
    format!("Look Curve: {}.{}", tenths / 10, tenths % 10)
}

/// Drawn from here so that the controls screen, which is upstream's, needs a
/// single call. Returns the list area left under the row.
pub(in crate::gui) fn controls_row(
    p: &mut Painter,
    state: &mut GuiState,
    ctx: &ScreenCtx,
    list_y: f32,
    list_h: f32,
) -> (f32, f32) {
    let left = (ctx.vw / 2.0 - GRID_LEFT_OFFSET).floor();
    if Button::new(left, list_y, BIG_W, WIDGET_HEIGHT, OPEN).draw(p, ctx) {
        state.keybinds.capturing = None;
        *SCROLL.lock().unwrap() = ListScroll::TOP;
        state.nav = Some(Screen::GamepadSettings);
    }
    (
        list_y + CONTROLS_ROW_ADVANCE,
        (list_h - CONTROLS_ROW_ADVANCE).max(0.0),
    )
}

fn slider(
    p: &mut Painter,
    ctx: &ScreenCtx,
    id: u32,
    (x, y): (f32, f32),
    (min, max): (i32, i32),
    value: &mut u32,
    label: impl Fn(i32) -> String,
) -> bool {
    Slider {
        id,
        x,
        y,
        w: COLUMN_W,
        h: WIDGET_HEIGHT,
        min,
        max,
        value: *value as i32,
        label,
    }
    .draw_into(p, ctx, value)
}

pub fn draw(p: &mut Painter, state: &mut GuiState, ctx: &ScreenCtx) {
    draw_title(p, ctx, TITLE);

    let mut store = STORE.lock().unwrap();
    let mut list = SCROLL.lock().unwrap();
    let ListScroll {
        offset: scroll,
        drag,
    } = &mut *list;

    let left = (ctx.vw / 2.0 - GRID_LEFT_OFFSET).floor();
    let (list_x, list_y, list_w, list_h) = LAYOUT.content_rect(ctx.vw, ctx.vh);
    scroll_input(scroll, drag, ctx, left, BIG_W, list_y, list_h, CONTENT_H);
    let top = (list_y - *scroll).floor();

    let list_input = masked_input(ctx, (list_x, list_y, list_w, list_h), drag.is_some());
    let list_ctx = &ctx.with_input(&list_input);

    let clip = p.push_clip(list_x, list_y, list_w, list_h);
    let cell = |column: f32, row_y: f32| (left + column * COLUMN_STEP, top + row_y + ROW_INSET);
    let mut changed = false;

    let (x, y) = cell(0.0, Y_ROW_0);
    let caption = format!("Profile: {}", store.active + 1);
    if Button::new(x, y, COLUMN_W, WIDGET_HEIGHT, &caption).draw(p, list_ctx) {
        store.active = (store.active + 1) % PROFILES;
        store.capturing = None;
        changed = true;
    }

    let capturing = store.capturing;
    let profile = store.profile_mut();

    let (x, y) = cell(1.0, Y_ROW_0);
    let caption = on_off("Swap Sticks", profile.swap_sticks);
    if Button::new(x, y, COLUMN_W, WIDGET_HEIGHT, &caption).draw(p, list_ctx) {
        profile.swap_sticks = !profile.swap_sticks;
        changed = true;
    }

    let (x, y) = cell(0.0, Y_ROW_2);
    let caption = on_off("Safe Deadzone", profile.safe_deadzone);
    if Button::new(x, y, COLUMN_W, WIDGET_HEIGHT, &caption).draw(p, list_ctx) {
        profile.set_safe_deadzone(!profile.safe_deadzone);
        changed = true;
    }

    changed |= slider(
        p,
        list_ctx,
        MOVE_DEADZONE_SLIDER_ID,
        cell(0.0, Y_ROW_1),
        MOVE_DEADZONE,
        &mut profile.move_deadzone_pct,
        |v| percent("Move Deadzone", v),
    );
    changed |= slider(
        p,
        list_ctx,
        LOOK_DEADZONE_SLIDER_ID,
        cell(1.0, Y_ROW_1),
        profile.look_deadzone_range(),
        &mut profile.look_deadzone_pct,
        |v| percent("Look Deadzone", v),
    );
    changed |= slider(
        p,
        list_ctx,
        TRIGGER_POINT_SLIDER_ID,
        cell(1.0, Y_ROW_2),
        TRIGGER_POINT,
        &mut profile.trigger_point_pct,
        |v| percent("Trigger Point", v),
    );
    changed |= slider(
        p,
        list_ctx,
        LOOK_CURVE_SLIDER_ID,
        cell(0.0, Y_ROW_3),
        LOOK_CURVE,
        &mut profile.look_curve_tenths,
        curve_label,
    );

    p.text_centered(
        "Buttons",
        ctx.vw / 2.0,
        top + Y_BUTTONS_HEADER + BUTTONS_HEADER_H - LINE_HEIGHT - ROW_INSET,
        0xFFFFFF,
        true,
    );

    let mut picked = None;
    let button_x = left + BIG_W - BIND_BUTTON_W;
    for (i, def) in ACTIONS.iter().enumerate() {
        let row_y = top + Y_BINDS + i as f32 * BIND_ROW_H;
        if !row_visible(row_y, BIND_ROW_H, list_y, list_h) {
            continue;
        }
        let name = p.fit(def.name, BIG_W - BIND_BUTTON_W - BIND_NAME_GAP);
        p.text_plain(&name, left, row_y + 6.0, 0xFFFFFF, true);

        let button = settings::button_name(profile.button(def.action));
        let (label, color) = if capturing == Some(def.action) {
            (format!("> {button} <"), 0xFFFF55)
        } else {
            (button.to_owned(), 0xFFFFFF)
        };
        if Button::new(button_x, row_y, BIND_BUTTON_W, BIND_ROW_H, "").draw(p, list_ctx) {
            picked = Some(def.action);
        }
        p.text_centered(
            &label,
            button_x + BIND_BUTTON_W / 2.0,
            row_y + 6.0,
            color,
            true,
        );
    }

    p.pop_clip(clip);
    draw_scrollbar(p, *scroll, left, BIG_W, list_y, list_h, CONTENT_H);

    let footer_left = centered_row_x(ctx.vw, 2.0 * FOOTER_W + FOOTER_GAP);
    let footer_y = LAYOUT.footer_y(ctx.vh);
    let reset = Button {
        x: footer_left,
        y: footer_y,
        w: FOOTER_W,
        h: WIDGET_HEIGHT,
        label: "Reset Profile",
        active: *profile != Profile::DEFAULT,
    };
    if reset.draw(p, ctx) {
        *profile = Profile::DEFAULT;
        picked = None;
        store.capturing = None;
        changed = true;
    }
    if picked.is_some() {
        store.capturing = picked;
    }
    if changed {
        store.mark_unsaved();
    }
    if !ctx.input.left_down {
        store.flush();
    }

    let done = Button::new(
        footer_left + FOOTER_W + FOOTER_GAP,
        footer_y,
        FOOTER_W,
        WIDGET_HEIGHT,
        "Done",
    );
    if done.draw(p, ctx) {
        store.capturing = None;
        state.nav = Some(Screen::Controls);
    }
}
