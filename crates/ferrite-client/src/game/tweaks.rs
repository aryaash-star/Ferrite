//! Nemo's Inventory Sorting replication for Ferrite's container screens:
//! - Exact 1:1 11x11 pixel sprites extracted from Nemo's Inventory Sorting
//! - Slot locking via Alt+Click / Alt+Drag with persistent JSON storage
//! - Atomic local menu_ops execution + throttled multiplayer click queue
//! - Mouse Tweaks-compatible drag & wheel item transfer gestures
use super::{Creative, Game, NativeSlotRole as Role, Screen};
use ferrite_client::{
    containers::BlockEntity,
    hud::{HudBatch, rgba},
    inv_sort::{self, component_sort_key},
    items::ItemStack,
    keybinds,
    menu::Input,
    stations::hover_name,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, VecDeque},
    fs,
    path::PathBuf,
};
use winit::{event::MouseButton, keyboard::KeyCode};

const BTN_W: f32 = 11.0;
const BTN_H: f32 = 11.0;
const MULTIPLAYER_CLICKS_PER_TICK: usize = 8;

/// Exact 11x11 glyph bitmaps extracted 1:1 from Nemo's PNG sprites:
/// '.' = background face, '#' = foreground glyph pixel
const GLYPH_SORT: [&str; 11] = [
    "...........",
    "...........",
    "...........",
    "....####...",
    "...#.......",
    "....###....",
    ".......#...",
    "...####....",
    "...........",
    "...........",
    "...........",
];

const GLYPH_MOVE_SAME: [&str; 11] = [
    "...........",
    "...........",
    "...........",
    "...........",
    "...#####...",
    "...........",
    "...#####...",
    "...........",
    "...........",
    "...........",
    "...........",
];

const GLYPH_MOVE_ALL: [&str; 11] = [
    "...........",
    "...........",
    "...........",
    "....#.#....",
    "....#.#....",
    "....#.#....",
    "....#.#....",
    "....#.#....",
    "...........",
    "...........",
    "...........",
];

const GLYPH_DROP_ALL: [&str; 11] = [
    "...........",
    "...........",
    "...........",
    "...###.....",
    ".....#.....",
    "...#####...",
    "....###....",
    ".....#.....",
    "...........",
    "...........",
    "...........",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SortAction {
    Sort,
    MoveSame,
    MoveAll,
    DropAll,
}

#[derive(Clone, Debug)]
struct ActionBtn {
    x: f32,
    y: f32,
    action: SortAction,
    slots: Vec<usize>,
    is_player_inv: bool,
    tooltip: &'static str,
}

#[derive(Clone, Debug)]
struct RenderedBtn {
    screen_x: f32,
    screen_y: f32,
    action: SortAction,
    slots: Vec<usize>,
    is_player_inv: bool,
}

#[derive(Serialize, Deserialize, Default)]
struct PersistedSortingState {
    #[serde(default)]
    locked_inv_slots: Vec<usize>,
}

#[derive(Default)]
pub(super) struct Tweaks {
    drag: Option<Drag>,
    wheel: f32,
    loaded_path: Option<PathBuf>,
    locked_inv_slots: HashSet<usize>,
    lock_dragging: bool,
    lock_drag_visited: HashSet<usize>,
    pending_batches: VecDeque<Vec<(Option<usize>, i32, Input)>>,
    rendered_buttons: Vec<RenderedBtn>,
}

pub(super) fn tweak_menu(name: &str) -> bool {
    name == "inventory"
        || name.starts_with("minecraft:generic_9x")
        || matches!(
            name,
            "minecraft:shulker_box"
                | "minecraft:hopper"
                | "minecraft:generic_3x3"
                | "minecraft:furnace"
                | "minecraft:blast_furnace"
                | "minecraft:smoker"
                | "minecraft:crafting"
        )
}

#[derive(Clone, Debug)]
struct Drag {
    right: bool,
    held: Option<ItemStack>,
    active: bool,
    visited: Vec<usize>,
}

impl Tweaks {
    fn state_file_path() -> PathBuf {
        Game::options_path()
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("nemos-inventory-sorting.json")
    }

    fn ensure_loaded(&mut self) {
        let path = Self::state_file_path();
        if self.loaded_path.as_ref() == Some(&path) {
            return;
        }
        self.loaded_path = Some(path.clone());
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(parsed) = serde_json::from_str::<PersistedSortingState>(&raw)
        {
            self.locked_inv_slots = parsed.locked_inv_slots.into_iter().collect();
        }
        log::info!(
            "[tweaks] loaded path={:?} locked={:?}",
            path,
            self.locked_inv_slots
        );
    }

    fn save_state(&self) {
        let path = Self::state_file_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut locked: Vec<usize> = self.locked_inv_slots.iter().copied().collect();
        locked.sort_unstable();
        let data = PersistedSortingState {
            locked_inv_slots: locked,
        };
        if let Ok(json) = serde_json::to_string_pretty(&data) {
            let _ = fs::write(path, json);
        }
    }

    fn toggle_lock(&mut self, inv_slot: usize) {
        if !self.locked_inv_slots.remove(&inv_slot) {
            self.locked_inv_slots.insert(inv_slot);
        }
        self.save_state();
    }
}

fn inside_rect(p: (f32, f32), x: f32, y: f32, w: f32, h: f32) -> bool {
    p.0 >= x && p.1 >= y && p.0 < x + w && p.1 < y + h
}

/// Renders Nemo's exact 1:1 11x11 pixel texture (dark_mode palette + exact PNG pixel matrices).
fn draw_button_sprite(
    batch: &mut HudBatch,
    atlas: &ferrite_client::hud::HudAtlas,
    x: f32,
    y: f32,
    hovered: bool,
    action: SortAction,
) {
    let (outer, bevel_hi, face, bevel_lo, corner_mid, glyph) = if hovered {
        (
            rgba(0x00, 0x04, 0x23, 255),
            rgba(0x5C, 0x68, 0xA7, 255),
            rgba(0x3F, 0x4A, 0x87, 255),
            rgba(0x15, 0x1E, 0x50, 255),
            rgba(0x30, 0x39, 0x6D, 255),
            rgba(0xFF, 0xFF, 0xFF, 255),
        )
    } else {
        (
            rgba(0x00, 0x00, 0x00, 255),
            rgba(0x7E, 0x7E, 0x7E, 255),
            rgba(0x31, 0x31, 0x31, 255),
            rgba(0x55, 0x55, 0x55, 255),
            rgba(0x6C, 0x6C, 0x6C, 255),
            rgba(0xFF, 0xFF, 0xFF, 255),
        )
    };

    // Row 0 & Row 10: 1px outer border with transparent 1px corners
    batch.fill(atlas, x + 1.0, y, 9.0, 1.0, outer);
    batch.fill(atlas, x + 1.0, y + 10.0, 9.0, 1.0, outer);
    // Left & Right 1px outer borders (rows 1..=9)
    batch.fill(atlas, x, y + 1.0, 1.0, 9.0, outer);
    batch.fill(atlas, x + 10.0, y + 1.0, 1.0, 9.0, outer);

    // Interior 9x9 face
    batch.fill(atlas, x + 1.0, y + 1.0, 9.0, 9.0, face);
    // Top & Left inner bevels
    batch.fill(atlas, x + 1.0, y + 1.0, 8.0, 1.0, bevel_hi);
    batch.fill(atlas, x + 1.0, y + 1.0, 1.0, 8.0, bevel_hi);
    // Corner transition pixels (9,1) and (1,9)
    batch.fill(atlas, x + 9.0, y + 1.0, 1.0, 1.0, corner_mid);
    batch.fill(atlas, x + 1.0, y + 9.0, 1.0, 1.0, corner_mid);
    // Bottom & Right inner shadows
    batch.fill(atlas, x + 2.0, y + 9.0, 8.0, 1.0, bevel_lo);
    batch.fill(atlas, x + 9.0, y + 2.0, 1.0, 7.0, bevel_lo);

    let pattern = match action {
        SortAction::Sort => &GLYPH_SORT,
        SortAction::MoveSame => &GLYPH_MOVE_SAME,
        SortAction::MoveAll => &GLYPH_MOVE_ALL,
        SortAction::DropAll => &GLYPH_DROP_ALL,
    };

    for (dy, row) in pattern.iter().enumerate() {
        for (dx, ch) in row.bytes().enumerate() {
            if ch == b'#' {
                batch.fill(atlas, x + dx as f32, y + dy as f32, 1.0, 1.0, glyph);
            }
        }
    }
}

impl Game<'_> {
    pub(super) fn tweaks_on(&self) -> bool {
        if !self.settings.extras.mouse_tweaks
            || self.screen != Screen::Inventory
            || self.station.is_some()
            || self.mount_active()
        {
            return false;
        }
        if self.remote.is_some() {
            self.remote_menu_type().is_none_or(tweak_menu)
        } else {
            matches!(self.container_kind(), None | Some(BlockEntity::Chest(_)))
        }
    }

    pub(super) fn cancel_pending_tweaks(&mut self) {
        self.tweaks.pending_batches.clear();
    }

    pub(super) fn slot_view_ref(&self, i: usize) -> Option<&ItemStack> {
        if i >= super::mount_menu::SADDLE
            || i >= super::stations::INPUT
            || i == 200
            || (i == 309 && matches!(self.container_kind(), Some(BlockEntity::Crafter(_))))
        {
            return None;
        }
        if (500..504).contains(&i) {
            return self.armor[i - 500].as_ref();
        }
        if i == 504 {
            return self.offhand.as_ref();
        }
        if i >= 300 {
            return self
                .container_kind()
                .and_then(|be| be.slots().get(i - 300))
                .and_then(Option::as_ref);
        }
        if (100..109).contains(&i) {
            self.craft_grid.get(i - 100).and_then(Option::as_ref)
        } else {
            self.inventory.get(i).and_then(Option::as_ref)
        }
    }

    pub(super) fn tweak_tick(&mut self) {
        if self.screen != Screen::Inventory {
            self.tweaks.pending_batches.clear();
            self.tweaks.rendered_buttons.clear();
            self.tweaks.lock_dragging = false;
            self.tweaks.lock_drag_visited.clear();
            return;
        }
        if self.carried.is_some() {
            self.tweaks.pending_batches.clear();
            return;
        }
        if self.tweaks.pending_batches.is_empty() {
            return;
        }
        let mut budget = if self.remote.is_some() {
            MULTIPLAYER_CLICKS_PER_TICK
        } else {
            usize::MAX
        };
        while budget > 0 {
            let Some(batch) = self.tweaks.pending_batches.pop_front() else {
                break;
            };
            let cost = batch.len();
            if !self.execute_menu_batch(&batch) {
                self.tweaks.pending_batches.clear();
                break;
            }
            budget = budget.saturating_sub(cost);
        }
    }

    fn execute_menu_batch(&mut self, ops: &[(Option<usize>, i32, Input)]) -> bool {
        let ok = self.menu_ops(ops);
        log::info!("[tweaks] execute_menu_batch ops={} ok={}", ops.len(), ok);
        if !ok {
            return false;
        }
        if let Some(key) = self.container {
            self.container_changed(key);
        }
        true
    }

    fn enqueue_or_run_batches(&mut self, batches: Vec<Vec<(Option<usize>, i32, Input)>>) {
        if batches.is_empty() {
            return;
        }
        if self.remote.is_some() {
            self.tweaks.pending_batches.extend(batches);
            self.tweak_tick();
            return;
        }
        let flat: Vec<(Option<usize>, i32, Input)> = batches.into_iter().flatten().collect();
        let _ = self.execute_menu_batch(&flat);
    }

    pub(super) fn tweak_click(&mut self, slot: usize, button: i32, input: Input) -> bool {
        if self.remote.is_some() {
            return self.remote_menu_ops(&[(Some(slot), button, input)]);
        }
        if !self.menu_click(Some(slot), button, input) {
            return false;
        }
        if let Some(key) = self.container {
            self.container_changed(key);
        }
        true
    }

    fn tweak_put(&mut self, slot: usize, right: bool) -> bool {
        let kind = i32::from(right) << 2;
        let ops = [
            (None, kind, Input::QuickCraft),
            (Some(slot), kind | 1, Input::QuickCraft),
            (None, kind | 2, Input::QuickCraft),
        ];
        if self.remote.is_some() {
            return self.remote_menu_ops(&ops);
        }
        if !self.menu_ops(&ops) {
            return false;
        }
        if let Some(key) = self.container {
            self.container_changed(key);
        }
        true
    }

    pub(super) fn tweak_press(&mut self, slot: Option<usize>, right: bool, shift: bool) -> bool {
        self.tweaks.drag = None;
        let Some(slot) = slot.filter(|&s| s != 200 && s < Creative::DISPLAY) else {
            return false;
        };
        if !self.tweaks_on() {
            return false;
        }
        let held = self.carried.clone();
        if right {
            if shift || held.is_none() || self.tweak_result(slot) {
                return false;
            }
            let mut drag = Drag {
                right,
                held,
                active: true,
                visited: vec![slot],
            };
            self.tweak_place(&mut drag, slot);
            self.inv_drag = None;
            self.inv_clicks.skip_release();
            self.tweaks.drag = Some(drag);
            return true;
        }
        if held.is_some() || shift {
            self.tweaks.drag = Some(Drag {
                right,
                held,
                active: false,
                visited: vec![slot],
            });
        }
        false
    }

    fn tweak_place(&mut self, drag: &mut Drag, slot: usize) {
        let Some(held) = drag.held.clone() else {
            return;
        };
        if self.tweak_takes_one(slot, &held) && self.tweak_put(slot, true) {
            drag.held = (held.count > 1).then(|| ItemStack {
                count: held.count - 1,
                ..held
            });
        }
    }

    pub(super) fn tweak_drag_move(&mut self, slot: Option<usize>) -> bool {
        self.tweaks.ensure_loaded();
        if self.tweaks.lock_dragging
            && self.has_alt_down()
            && let Some(s) = slot
            && !self.tweaks.lock_drag_visited.contains(&s)
            && self.is_lockable_slot(s)
        {
            self.tweaks.lock_drag_visited.insert(s);
            self.tweaks.toggle_lock(s);
            return true;
        }

        let Some(mut drag) = self.tweaks.drag.take() else {
            return false;
        };
        let active = drag.active;
        let entered =
            slot.filter(|s| *s != 200 && *s < Creative::DISPLAY && !drag.visited.contains(s));
        if let Some(slot) = entered {
            drag.visited.push(slot);
            let stack = self.slot_view(slot);
            let shift = self.has_shift_down();
            if drag.right {
                self.tweak_place(&mut drag, slot);
            } else if let Some(held) = drag.held.clone() {
                let spread = self.inv_drag.as_ref().is_some_and(|(_, s)| s.len() > 1);
                if let Some(s) = stack.filter(|s| s.same_item_same_components(&held))
                    && (drag.active || !spread)
                {
                    if !drag.active {
                        drag.active = true;
                        self.inv_drag = None;
                        self.inv_clicks.skip_release();
                    }
                    if shift {
                        self.tweak_click(slot, 0, Input::QuickMove);
                    } else if held.count + s.count <= self.max_stack(&s)
                        && self.tweak_click(slot, 0, Input::Pickup)
                        && self.tweak_click(slot, 0, Input::Pickup)
                    {
                        drag.held = Some(ItemStack {
                            count: held.count + s.count,
                            ..held
                        });
                    }
                }
            } else if shift && stack.is_some() {
                drag.active = true;
                self.tweak_click(slot, 0, Input::QuickMove);
            }
        }
        let owned = drag.active || active;
        self.tweaks.drag = Some(drag);
        owned
    }

    pub(super) fn tweak_release(&mut self) {
        self.tweaks.drag = None;
        self.tweaks.lock_dragging = false;
        self.tweaks.lock_drag_visited.clear();
    }

    pub(super) fn tweak_scroll(&mut self, delta: f32, slot: Option<usize>) -> bool {
        if !self.settings.extras.mouse_tweaks_wheel || !self.tweaks_on() || self.carried.is_some() {
            return false;
        }
        let Some(slot) = slot else {
            self.tweaks.wheel = 0.0;
            return false;
        };
        self.tweaks.wheel += delta;
        let steps = self.tweaks.wheel.trunc();
        self.tweaks.wheel -= steps;
        for _ in 0..steps.abs() as u32 {
            if steps < 0.0 {
                self.tweak_push(slot);
            } else {
                self.tweak_pull(slot);
            }
        }
        true
    }

    fn tweak_result(&mut self, slot: usize) -> bool {
        let mut result = false;
        self.menu_session(|menu, _, to_menu| {
            result = to_menu(slot).is_some_and(|i| menu.is_result(i));
            Some(false)
        });
        result
    }

    fn tweak_takes_one(&mut self, slot: usize, stack: &ItemStack) -> bool {
        let mut takes = false;
        self.menu_session(|menu, env, to_menu| {
            takes = to_menu(slot).is_some_and(|i| menu.takes_one(env, i, stack));
            Some(false)
        });
        takes
    }

    fn tweak_landing(&mut self, slot: usize) -> Vec<usize> {
        let slots = self.slots();
        let mut landing = Vec::new();
        self.menu_session(|menu, env, to_menu| {
            let from = to_menu(slot)?;
            landing = menu
                .quick_move_landing(env, from)
                .into_iter()
                .filter_map(|i| slots.iter().copied().find(|&g| to_menu(g) == Some(i)))
                .collect();
            Some(false)
        });
        landing
    }

    fn other_side(&self, slot: usize) -> Vec<usize> {
        let table = self.craft_size == 3;
        let own: Vec<usize> = self
            .slots()
            .into_iter()
            .filter(|s| (300..500).contains(s) || (table && (100..109).contains(s)))
            .collect();
        let player = || (0..9).rev().chain((9..36).rev());
        match slot {
            100..109 | 300..500 => player().collect(),
            0..36 if !own.is_empty() => own,
            0..9 => (9..36).collect(),
            9..36 => (0..9).collect(),
            _ => Vec::new(),
        }
    }

    fn tweak_push(&mut self, slot: usize) {
        let Some(stack) = self.slot_view(slot) else {
            return;
        };
        let landing = self.tweak_landing(slot);
        let Some(&target) = landing.first() else {
            return;
        };
        if self.tweak_result(slot) {
            if self.tweak_click(slot, 0, Input::Pickup) {
                for target in landing {
                    self.tweak_put(target, false);
                }
            }
            return;
        }
        if self.tweak_click(slot, 0, Input::Pickup) {
            self.tweak_put(target, true);
            if stack.count > 1 {
                self.tweak_put(slot, false);
            }
        }
    }

    fn tweak_pull(&mut self, slot: usize) {
        let Some(stack) = self.slot_view(slot) else {
            return;
        };
        if !self.tweak_takes_one(slot, &stack) {
            return;
        }
        let mut source = None;
        for s in self.other_side(slot) {
            if let Some(v) = self.slot_view(s)
                && v.same_item_same_components(&stack)
                && !self.tweak_result(s)
            {
                source = Some((s, v.count));
                break;
            }
        }
        let Some((source, count)) = source else {
            return;
        };
        if self.tweak_click(source, 0, Input::Pickup) {
            self.tweak_put(slot, true);
            if count > 1 {
                self.tweak_put(source, false);
            }
        }
    }
}

impl Game<'_> {
    fn is_lockable_slot(&self, slot: usize) -> bool {
        slot < 36
    }

    fn effective_slots(&self, slots: &[usize], is_player_inv: bool) -> Vec<usize> {
        let include_hotbar = is_player_inv && self.has_shift_down();
        let mut base: Vec<usize> = slots
            .iter()
            .copied()
            .filter(|&s| !(is_player_inv && !include_hotbar && s < 9))
            .collect();
        if include_hotbar {
            let all = self.slots();
            for h in 0..9 {
                if !base.contains(&h) && all.contains(&h) {
                    base.push(h);
                }
            }
        }
        base.retain(|&s| !(s < 36 && self.tweaks.locked_inv_slots.contains(&s)));
        base
    }

    fn container_right_edge(&self, slots: &[usize]) -> f32 {
        slots
            .iter()
            .map(|&s| self.slot_position(s).0 + 23.0)
            .fold(176.0_f32, f32::max)
    }

    fn nemo_action_buttons(&self) -> Vec<ActionBtn> {
        if self.screen != Screen::Inventory || self.station.is_some() || self.mount_active() {
            return Vec::new();
        }
        let roles = self.native_slot_roles();
        let of = |role| -> Vec<usize> {
            let mut v: Vec<usize> = roles
                .iter()
                .filter(|(_, r)| *r == role)
                .map(|(s, _)| *s)
                .collect();
            v.sort_unstable();
            v
        };
        let mut storage = of(Role::Storage);
        let mut main = of(Role::Inventory);

        if storage.is_empty() && main.is_empty() {
            let all = self.slots();
            storage = (300..500).filter(|s| all.contains(s)).collect();
            main = (9..36).filter(|s| all.contains(s)).collect();
        }

        let has_storage = !storage.is_empty();
        let inv_y = main
            .iter()
            .map(|&s| self.slot_position(s).1 - 13.0)
            .fold(f32::MAX, f32::min);
        let inv_y = if inv_y.is_finite() { inv_y } else { 71.0 };

        let mut out = Vec::new();

        if has_storage {
            let right = self.container_right_edge(&storage);
            let top = storage
                .iter()
                .map(|&s| self.slot_position(s).1 - 13.0)
                .fold(f32::MAX, f32::min);
            let specs = [
                (right - 61.0, SortAction::Sort, "Sort"),
                (right - 47.0, SortAction::MoveSame, "Move Matching"),
                (right - 33.0, SortAction::MoveAll, "Move All"),
                (right - 19.0, SortAction::DropAll, "Drop All"),
            ];
            for (x, action, tooltip) in specs {
                out.push(ActionBtn {
                    x,
                    y: top,
                    action,
                    slots: storage.clone(),
                    is_player_inv: false,
                    tooltip,
                });
            }

            let inv_right = self.container_right_edge(&main);
            let inv_specs = [
                (inv_right - 61.0, SortAction::Sort, "Sort"),
                (inv_right - 47.0, SortAction::MoveSame, "Move Matching"),
                (inv_right - 33.0, SortAction::MoveAll, "Move All"),
                (inv_right - 19.0, SortAction::DropAll, "Drop All"),
            ];
            for (x, action, tooltip) in inv_specs {
                out.push(ActionBtn {
                    x,
                    y: inv_y,
                    action,
                    slots: main.clone(),
                    is_player_inv: true,
                    tooltip,
                });
            }
        } else if !main.is_empty() {
            let inv_right = self.container_right_edge(&main);
            // Left button: Sort ('S'), Right button: Drop All (hooked down arrow)
            out.push(ActionBtn {
                x: inv_right - 40.0,
                y: inv_y,
                action: SortAction::Sort,
                slots: main.clone(),
                is_player_inv: true,
                tooltip: "Sort",
            });
            out.push(ActionBtn {
                x: inv_right - 22.0,
                y: inv_y,
                action: SortAction::DropAll,
                slots: main,
                is_player_inv: true,
                tooltip: "Drop All",
            });
        }

        out
    }

    pub(super) fn draw_sort_buttons(&mut self, batch: &mut HudBatch, ox: f32, oy: f32) {
        self.tweaks.ensure_loaded();
        let (cx, cy) = self.cursor;
        let mut hover_tip = None;
        self.tweaks.rendered_buttons.clear();

        for btn in self.nemo_action_buttons() {
            let bx = (ox + btn.x).floor();
            let by = (oy + btn.y).floor();
            let hovered = inside_rect((cx, cy), bx, by, BTN_W, BTN_H);
            if hovered {
                hover_tip = Some(btn.tooltip);
            }
            draw_button_sprite(batch, &self.gui.atlas, bx, by, hovered, btn.action);
            self.tweaks.rendered_buttons.push(RenderedBtn {
                screen_x: bx,
                screen_y: by,
                action: btn.action,
                slots: btn.slots,
                is_player_inv: btn.is_player_inv,
            });
        }

        if self.has_alt_down() {
            for slot in self.slots() {
                if slot < 36 && self.tweaks.locked_inv_slots.contains(&slot) {
                    let (sx, sy) = self.slot_position(slot);
                    let x = (ox + sx).floor();
                    let y = (oy + sy).floor();
                    batch.fill(&self.gui.atlas, x, y, 16.0, 16.0, rgba(166, 103, 103, 145));
                }
            }
        }

        if let Some(tip) = hover_tip {
            self.draw_tooltip_lines(
                batch,
                &[(ferrite_client::text::Text::literal(tip.to_owned()), u32::MAX)],
                cx,
                cy,
            );
        }
    }

    pub(super) fn sort_press(&mut self) -> bool {
        self.tweaks.ensure_loaded();
        let (cx, cy) = self.cursor;

        if self.has_alt_down()
            && let Some(slot) = self.inventory_target().0
            && self.is_lockable_slot(slot)
        {
            self.tweaks.lock_dragging = true;
            self.tweaks.lock_drag_visited.clear();
            self.tweaks.lock_drag_visited.insert(slot);
            self.tweaks.toggle_lock(slot);
            self.audio.play_button_click();
            return true;
        }

        let hit = self
            .tweaks
            .rendered_buttons
            .iter()
            .find(|btn| inside_rect((cx, cy), btn.screen_x, btn.screen_y, BTN_W, BTN_H))
            .cloned();
        let Some(btn) = hit else {
            return false;
        };
        self.audio.play_button_click();
        log::info!(
            "[tweaks] sort_press action={:?} player_inv={} slots={}",
            btn.action,
            btn.is_player_inv,
            btn.slots.len()
        );
        self.run_sort_action(btn.action, &btn.slots, btn.is_player_inv);
        true
    }

    pub(super) fn sort_key_press(&mut self, key: KeyCode) -> bool {
        self.tweaks.ensure_loaded();
        keybinds::key_name(key).is_some_and(|name| self.sort_input(name))
    }

    pub(super) fn sort_mouse_press(&mut self, button: MouseButton) -> bool {
        self.sort_input(&keybinds::mouse_name(button))
    }

    fn sort_input(&mut self, name: &str) -> bool {
        let e = &self.settings.extras;
        if e.sort_key != name || self.recipe_search_focused() {
            return false;
        }
        let buttons = self.nemo_action_buttons();
        let hovered = self.inventory_target().0;
        let hit = buttons
            .iter()
            .find(|btn| {
                btn.action == SortAction::Sort && hovered.is_some_and(|h| btn.slots.contains(&h))
            })
            .or_else(|| buttons.iter().find(|btn| btn.action == SortAction::Sort));
        let Some(btn) = hit else {
            return false;
        };
        self.run_sort_action(btn.action, &btn.slots, btn.is_player_inv);
        true
    }

    fn run_sort_action(&mut self, action: SortAction, slots: &[usize], is_player_inv: bool) {
        if !self.tweaks.pending_batches.is_empty() || self.carried.is_some() {
            log::info!(
                "[tweaks] run_sort_action early return pending={} carried={}",
                self.tweaks.pending_batches.len(),
                self.carried.is_some()
            );
            return;
        }
        let targets = self.effective_slots(slots, is_player_inv);
        log::info!(
            "[tweaks] run_sort_action action={:?} targets={:?} locked={:?}",
            action,
            targets,
            self.tweaks.locked_inv_slots
        );
        if targets.is_empty() {
            return;
        }
        match action {
            SortAction::Sort => self.sort_slots(&targets),
            SortAction::MoveSame => {
                let other_keys: HashSet<(String, String)> = self
                    .slots()
                    .into_iter()
                    .filter(|s| {
                        if is_player_inv {
                            (300..500).contains(s) || *s >= super::mount_menu::CHEST
                        } else {
                            *s < 36
                        }
                    })
                    .filter_map(|s| self.slot_view(s))
                    .map(|st| (st.item.to_string(), component_sort_key(&st)))
                    .collect();
                let batches: Vec<Vec<(Option<usize>, i32, Input)>> = targets
                    .into_iter()
                    .filter(|&slot| {
                        self.slot_view(slot).is_some_and(|st| {
                            other_keys.contains(&(st.item.to_string(), component_sort_key(&st)))
                        })
                    })
                    .map(|slot| vec![(Some(slot), 0, Input::QuickMove)])
                    .collect();
                self.enqueue_or_run_batches(batches);
            }
            SortAction::MoveAll => {
                let batches: Vec<Vec<(Option<usize>, i32, Input)>> = targets
                    .into_iter()
                    .filter(|&slot| self.slot_view(slot).is_some())
                    .map(|slot| vec![(Some(slot), 0, Input::QuickMove)])
                    .collect();
                self.enqueue_or_run_batches(batches);
            }
            SortAction::DropAll => {
                let batches: Vec<Vec<(Option<usize>, i32, Input)>> = targets
                    .into_iter()
                    .filter(|&slot| self.slot_view(slot).is_some())
                    .map(|slot| vec![(Some(slot), 1, Input::Throw)])
                    .collect();
                self.enqueue_or_run_batches(batches);
            }
        }
    }

    fn sort_max_stack(&self, stack: &ItemStack) -> u32 {
        let data = stack.data();
        if data.is_some_and(|d| d.other("!minecraft:max_stack_size").is_some()) {
            return 1;
        }
        if let Some(ferrite_world::nbt::Tag::Int(n)) =
            data.and_then(|d| d.other("minecraft:max_stack_size"))
            && (1..=99).contains(n)
        {
            return *n as u32;
        }
        self.max_stack(stack)
    }

    fn sort_slots(&mut self, slots: &[usize]) {
        if self.carried.is_some() {
            return;
        }
        let views: Vec<Option<ItemStack>> = slots.iter().map(|&s| self.slot_view(s)).collect();
        let clicks = {
            let rank = |s: &ItemStack| -> inv_sort::Rank {
                let order = self.creative_screen.order_of(s).unwrap_or(usize::MAX);
                let name = hover_name(&self.pack.names, s);
                let key = format!("{}\0{}", s.item, component_sort_key(s));
                (order, std::cmp::Reverse(s.count), name, key)
            };
            let max = |s: &ItemStack| self.sort_max_stack(s);
            inv_sort::plan(&views, &rank, &max)
        };
        if clicks.is_empty() {
            return;
        }
        // Group clicks into atomic `carried == None -> carried == None` batches so
        // multiplayer throttling never leaves a cursor stack stranded across ticks.
        let mut sim_slots = views;
        let mut hand: Option<ItemStack> = None;
        let mut batches: Vec<Vec<(Option<usize>, i32, Input)>> = Vec::new();
        let mut current: Vec<(Option<usize>, i32, Input)> = Vec::new();
        for idx in clicks {
            current.push((Some(slots[idx]), 0, Input::Pickup));
            let slot_stack = sim_slots[idx].take();
            match (hand.take(), slot_stack) {
                (None, s) => hand = s,
                (Some(h), None) => sim_slots[idx] = Some(h),
                (Some(mut h), Some(mut s)) if s.same_item_same_components(&h) => {
                    let cap = self.sort_max_stack(&s);
                    let moved = cap.saturating_sub(s.count).min(h.count);
                    s.count += moved;
                    h.count -= moved;
                    sim_slots[idx] = Some(s);
                    hand = (h.count > 0).then_some(h);
                }
                (Some(h), Some(s)) => {
                    sim_slots[idx] = Some(h);
                    hand = Some(s);
                }
            }
            if hand.is_none() {
                batches.push(std::mem::take(&mut current));
            }
        }
        if !current.is_empty() {
            batches.push(current);
        }
        self.enqueue_or_run_batches(batches);
    }
}

#[cfg(test)]
mod tests {
    use super::tweak_menu;

    #[test]
    fn the_tweaks_run_in_the_menus_with_plain_click_rules() {
        for menu in [
            "inventory",
            "minecraft:generic_9x1",
            "minecraft:generic_9x6",
            "minecraft:shulker_box",
            "minecraft:hopper",
            "minecraft:generic_3x3",
            "minecraft:furnace",
            "minecraft:blast_furnace",
            "minecraft:smoker",
            "minecraft:crafting",
        ] {
            assert!(tweak_menu(menu), "{menu}");
        }
        for menu in [
            "minecraft:anvil",
            "minecraft:enchantment",
            "minecraft:merchant",
            "minecraft:beacon",
            "minecraft:grindstone",
            "minecraft:stonecutter",
            "minecraft:loom",
            "minecraft:brewing_stand",
            "minecraft:crafter_3x3",
        ] {
            assert!(!tweak_menu(menu), "{menu}");
        }
    }
}