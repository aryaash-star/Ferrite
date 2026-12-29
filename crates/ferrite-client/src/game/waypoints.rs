use super::*;
use ferrite_client::{text::Text, ui, widgets};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use winit::keyboard::{KeyCode, PhysicalKey};

const PALETTE: [(&str, [u8; 4]); 9] = [
    ("Red", [255, 85, 85, 255]),
    ("Green", [85, 255, 85, 255]),
    ("Aqua", [85, 255, 255, 255]),
    ("Yellow", [255, 255, 85, 255]),
    ("Gold", [255, 170, 0, 255]),
    ("Purple", [170, 85, 255, 255]),
    ("Pink", [255, 105, 180, 255]),
    ("Blue", [85, 130, 255, 255]),
    ("White", [255, 255, 255, 255]),
];

const WHITE: u32 = 0xFFFF_FFFF;
const GREY: u32 = 0xFFA0_A0A0;
const DIM_GREY: u32 = 0xFF70_7070;

fn rgba_to_hud(c: [u8; 4]) -> u32 {
    ferrite_client::hud::rgba(c[0], c[1], c[2], c[3])
}

fn color_name(c: [u8; 4]) -> &'static str {
    PALETTE
        .iter()
        .find(|(_, rgba)| rgba[0] == c[0] && rgba[1] == c[1] && rgba[2] == c[2])
        .map_or("Custom", |(name, _)| *name)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Waypoint {
    pub id: u64,
    pub name: String,
    pub pos: [f64; 3],
    pub dim: String,
    pub color: [u8; 4],
    pub visible: bool,
}

#[derive(Default)]
pub(super) struct WaypointStore {
    pub waypoints: Vec<Waypoint>,
    pub overlay_visible: bool,
    pub selected_id: Option<u64>,
    pub renaming: Option<(u64, String)>,
    pub scroll: f32,
    next_id: u64,
    loaded_key: Option<String>,
}

impl WaypointStore {
    pub fn new() -> Self {
        Self {
            waypoints: Vec::new(),
            overlay_visible: true,
            selected_id: None,
            renaming: None,
            scroll: 0.0,
            next_id: 1,
            loaded_key: None,
        }
    }

    fn file_path(world_key: &str) -> PathBuf {
        let sanitized: String = world_key
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let dir = Game::options_path()
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .join("waypoints");
        let _ = std::fs::create_dir_all(&dir);
        dir.join(format!("{sanitized}.json"))
    }

    pub fn ensure_loaded(&mut self, world_key: &str) {
        if self.loaded_key.as_deref() == Some(world_key) {
            return;
        }
        self.loaded_key = Some(world_key.to_owned());
        self.waypoints.clear();
        self.selected_id = None;
        self.renaming = None;
        self.scroll = 0.0;
        self.next_id = 1;
        let path = Self::file_path(world_key);
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(list) = serde_json::from_str::<Vec<Waypoint>>(&text)
        {
            self.next_id = list.iter().map(|w| w.id).max().unwrap_or(0) + 1;
            self.selected_id = list.first().map(|w| w.id);
            self.waypoints = list;
        }
    }

    pub fn save(&self) {
        let Some(key) = &self.loaded_key else { return };
        let path = Self::file_path(key);
        if let Ok(json) = serde_json::to_string_pretty(&self.waypoints) {
            let _ = std::fs::write(path, json);
        }
    }

    pub fn add(&mut self, name: String, pos: [f64; 3], dim: &str) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let color = PALETTE[(id as usize) % PALETTE.len()].1;
        self.waypoints.push(Waypoint {
            id,
            name,
            pos,
            dim: dim.to_owned(),
            color,
            visible: true,
        });
        self.selected_id = Some(id);
        self.save();
        id
    }

    pub fn rename(&mut self, id: u64, new_name: String) {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(wp) = self.waypoints.iter_mut().find(|w| w.id == id) {
            wp.name = trimmed.to_owned();
            self.save();
        }
    }

    pub fn cycle_color(&mut self, id: u64) {
        if let Some(wp) = self.waypoints.iter_mut().find(|w| w.id == id) {
            let idx = PALETTE
                .iter()
                .position(|(_, c)| c[0] == wp.color[0] && c[1] == wp.color[1] && c[2] == wp.color[2])
                .unwrap_or(0);
            wp.color = PALETTE[(idx + 1) % PALETTE.len()].1;
            self.save();
        }
    }

    pub fn toggle_visible(&mut self, id: u64) {
        if let Some(wp) = self.waypoints.iter_mut().find(|w| w.id == id) {
            wp.visible = !wp.visible;
            self.save();
        }
    }

    pub fn delete(&mut self, id: u64) {
        self.waypoints.retain(|w| w.id != id);
        if self.selected_id == Some(id) {
            self.selected_id = self.waypoints.first().map(|w| w.id);
        }
        if self.renaming.as_ref().is_some_and(|(rid, _)| *rid == id) {
            self.renaming = None;
        }
        self.save();
    }
}

pub(super) fn project_to_gui(
    target: [f64; 3],
    camera: glam::DVec3,
    view_proj: glam::Mat4,
    gui_w: f32,
    gui_h: f32,
) -> Option<(f32, f32, f32)> {
    let delta = glam::DVec3::from_array(target) - camera;
    let dist = delta.length() as f32;
    let rel = delta.as_vec3();
    let clip = view_proj * glam::Vec4::new(rel.x, rel.y, rel.z, 1.0);
    if clip.w <= 0.001 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    if ndc.x < -1.15 || ndc.x > 1.15 || ndc.y < -1.15 || ndc.y > 1.15 {
        return None;
    }
    let gx = (ndc.x * 0.5 + 0.5) * gui_w;
    let gy = (-ndc.y * 0.5 + 0.5) * gui_h;
    Some((gx, gy, dist))
}

#[derive(Clone, Copy)]
struct VanillaLayout {
    list_x: f32,
    list_y: f32,
    list_w: f32,
    list_h: f32,
    row_h: f32,
    edit_box: [f32; 4],
    new_btn: [f32; 4],
    rename_btn: [f32; 4],
    color_btn: [f32; 4],
    vis_btn: [f32; 4],
    del_btn: [f32; 4],
    done_btn: [f32; 4],
}

fn vanilla_layout(w: f32, h: f32, renaming: bool) -> VanillaLayout {
    let panel_w = (w - 32.0).clamp(240.0, 308.0);
    let left = ((w - panel_w) * 0.5).floor();
    let list_x = left;
    let list_w = panel_w;
    let list_y = 38.0;
    let footer_top = if renaming { h - 82.0 } else { h - 58.0 };
    let list_h = (footer_top - list_y).max(48.0);
    let row_h = 26.0;

    let edit_box = [left, h - 78.0, panel_w, 20.0];
    let row1_y = h - 52.0;
    let row2_y = h - 28.0;

    let gap = 4.0;
    let col_w = ((panel_w - gap * 2.0) / 3.0).floor();
    let col1_x = left;
    let col2_x = left + col_w + gap;
    let col3_x = left + (col_w + gap) * 2.0;
    let col3_w = panel_w - (col_w + gap) * 2.0;

    let new_btn = [col1_x, row1_y, col_w, 20.0];
    let rename_btn = [col2_x, row1_y, col_w, 20.0];
    let color_btn = [col3_x, row1_y, col3_w, 20.0];

    let vis_btn = [col1_x, row2_y, col_w, 20.0];
    let del_btn = [col2_x, row2_y, col_w, 20.0];
    let done_btn = [col3_x, row2_y, col3_w, 20.0];

    VanillaLayout {
        list_x,
        list_y,
        list_w,
        list_h,
        row_h,
        edit_box,
        new_btn,
        rename_btn,
        color_btn,
        vis_btn,
        del_btn,
        done_btn,
    }
}

impl Game<'_> {
    fn current_waypoint_key(&self) -> String {
        if let Some(r) = &self.remote {
            if let Some(folder) = &r.save_folder {
                format!("world_{folder}")
            } else {
                format!("server_{}", r.session.address)
            }
        } else if let Some(server) = &self.integrated {
            format!("world_{}", server.world_name)
        } else if !self.world_root.as_os_str().is_empty() {
            let folder = self
                .world_root
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("singleplayer");
            format!("world_{folder}")
        } else {
            "singleplayer".to_owned()
        }
    }

    pub(super) fn quick_add_waypoint(&mut self) {
        let key = self.current_waypoint_key();
        self.user_waypoints.ensure_loaded(&key);
        let dim = self.dim.id();
        let mut num = 1usize;
        while self.user_waypoints.waypoints.iter().any(|w| {
            w.dim == dim
                && (w.name == format!("Waypoint {num}")
                    || w.name.starts_with(&format!("Waypoint {num} (")))
        }) {
            num += 1;
        }
        let c = self.last_camera;
        let pos = [c.x.floor() + 0.5, c.y.floor() + 0.5, c.z.floor() + 0.5];
        let name = format!(
            "Waypoint {num} ({}, {}, {})",
            pos[0] as i32,
            pos[1] as i32,
            pos[2] as i32
        );
        self.user_waypoints.add(name.clone(), pos, dim);
        self.titles.set_overlay(
            Text::literal(&format!("Added waypoint: {name}")),
            false,
        );
    }

    pub(super) fn open_waypoints_screen(&mut self) {
        let key = self.current_waypoint_key();
        self.user_waypoints.ensure_loaded(&key);
        let dim = self.dim.id();
        if self
            .user_waypoints
            .selected_id
            .is_none_or(|id| !self.user_waypoints.waypoints.iter().any(|w| w.id == id && w.dim == dim))
        {
            self.user_waypoints.selected_id = self
                .user_waypoints
                .waypoints
                .iter()
                .find(|w| w.dim == dim)
                .map(|w| w.id);
        }
        self.keys.clear();
        self.screen = Screen::Waypoints;
        self.capture(false);
    }

    pub(super) fn close_waypoints_screen(&mut self) {
        if let Some((id, buf)) = self.user_waypoints.renaming.take() {
            self.user_waypoints.rename(id, buf);
        }
        self.screen = Screen::Playing;
        self.capture(true);
    }

    pub(super) fn waypoints_scroll(&mut self, delta: f32) {
        if self.screen != Screen::Waypoints {
            return;
        }
        let (_, h) = self.gui_size();
        let lay = vanilla_layout(self.gui_size().0, h, self.user_waypoints.renaming.is_some());
        let dim = self.dim.id();
        let count = self
            .user_waypoints
            .waypoints
            .iter()
            .filter(|w| w.dim == dim)
            .count() as f32;
        let max_scroll = (count * lay.row_h - lay.list_h).max(0.0);
        self.user_waypoints.scroll = (self.user_waypoints.scroll - delta * 18.0).clamp(0.0, max_scroll);
    }

    pub(super) fn waypoints_screen_click(&mut self) {
        let (w, h) = self.gui_size();
        let renaming = self.user_waypoints.renaming.is_some();
        let lay = vanilla_layout(w, h, renaming);
        let cursor = self.cursor;
        let has_sel = self.user_waypoints.selected_id.is_some();

        if ui::hovered(cursor, lay.done_btn[0], lay.done_btn[1], lay.done_btn[2], lay.done_btn[3]) {
            self.audio.play_button_click();
            self.close_waypoints_screen();
            return;
        }
        if ui::hovered(cursor, lay.new_btn[0], lay.new_btn[1], lay.new_btn[2], lay.new_btn[3]) {
            self.audio.play_button_click();
            if let Some((rid, buf)) = self.user_waypoints.renaming.take() {
                self.user_waypoints.rename(rid, buf);
            }
            let dim = self.dim.id();
            let mut num = 1usize;
            while self.user_waypoints.waypoints.iter().any(|w| {
                w.dim == dim
                    && (w.name == format!("Waypoint {num}")
                        || w.name.starts_with(&format!("Waypoint {num} (")))
            }) {
                num += 1;
            }
            let c = self.last_camera;
            let pos = [c.x.floor() + 0.5, c.y.floor() + 0.5, c.z.floor() + 0.5];
            let default_name = format!("Waypoint {num}");
            let id = self.user_waypoints.add(default_name.clone(), pos, dim);
            self.user_waypoints.selected_id = Some(id);
            self.user_waypoints.renaming = Some((id, default_name));
            return;
        }
        if has_sel
            && ui::hovered(
                cursor,
                lay.rename_btn[0],
                lay.rename_btn[1],
                lay.rename_btn[2],
                lay.rename_btn[3],
            )
        {
            self.audio.play_button_click();
            if let Some((rid, buf)) = self.user_waypoints.renaming.take() {
                self.user_waypoints.rename(rid, buf);
            } else if let Some(sel_id) = self.user_waypoints.selected_id
                && let Some(wp) = self.user_waypoints.waypoints.iter().find(|w| w.id == sel_id)
            {
                self.user_waypoints.renaming = Some((sel_id, wp.name.clone()));
            }
            return;
        }
        if has_sel
            && ui::hovered(
                cursor,
                lay.color_btn[0],
                lay.color_btn[1],
                lay.color_btn[2],
                lay.color_btn[3],
            )
            && let Some(sel_id) = self.user_waypoints.selected_id
        {
            self.audio.play_button_click();
            self.user_waypoints.cycle_color(sel_id);
            return;
        }
        if has_sel
            && ui::hovered(cursor, lay.vis_btn[0], lay.vis_btn[1], lay.vis_btn[2], lay.vis_btn[3])
            && let Some(sel_id) = self.user_waypoints.selected_id
        {
            self.audio.play_button_click();
            self.user_waypoints.toggle_visible(sel_id);
            return;
        }
        if has_sel
            && ui::hovered(cursor, lay.del_btn[0], lay.del_btn[1], lay.del_btn[2], lay.del_btn[3])
            && let Some(sel_id) = self.user_waypoints.selected_id
        {
            self.audio.play_button_click();
            self.user_waypoints.delete(sel_id);
            return;
        }

        if renaming
            && ui::hovered(
                cursor,
                lay.edit_box[0],
                lay.edit_box[1],
                lay.edit_box[2],
                lay.edit_box[3],
            )
        {
            return;
        }

        if ui::hovered(cursor, lay.list_x, lay.list_y, lay.list_w, lay.list_h) {
            let dim = self.dim.id();
            let items: Vec<u64> = self
                .user_waypoints
                .waypoints
                .iter()
                .filter(|w| w.dim == dim)
                .map(|w| w.id)
                .collect();
            let rel_y = cursor.1 - lay.list_y + self.user_waypoints.scroll;
            if rel_y >= 0.0 {
                let idx = (rel_y / lay.row_h) as usize;
                if let Some(&id) = items.get(idx) {
                    self.audio.play_button_click();
                    if cursor.0 <= lay.list_x + 20.0 {
                        self.user_waypoints.selected_id = Some(id);
                        self.user_waypoints.cycle_color(id);
                        return;
                    }
                    if self.user_waypoints.selected_id == Some(id) {
                        if let Some(wp) = self.user_waypoints.waypoints.iter().find(|w| w.id == id) {
                            self.user_waypoints.renaming = Some((id, wp.name.clone()));
                        }
                    } else {
                        if let Some((rid, buf)) = self.user_waypoints.renaming.take() {
                            self.user_waypoints.rename(rid, buf);
                        }
                        self.user_waypoints.selected_id = Some(id);
                    }
                    return;
                }
            }
        }

        if let Some((rid, buf)) = self.user_waypoints.renaming.take() {
            self.user_waypoints.rename(rid, buf);
        }
    }

    pub(super) fn waypoints_keyboard_input(&mut self, event: &winit::event::KeyEvent) -> bool {
        if self.screen != Screen::Waypoints {
            return false;
        }
        if event.state != winit::event::ElementState::Pressed {
            return true;
        }
        if let Some((id, buf)) = &mut self.user_waypoints.renaming {
            match event.physical_key {
                PhysicalKey::Code(KeyCode::Escape) => {
                    self.user_waypoints.renaming = None;
                }
                PhysicalKey::Code(KeyCode::Enter) | PhysicalKey::Code(KeyCode::NumpadEnter) => {
                    let committed = buf.clone();
                    let rid = *id;
                    self.user_waypoints.renaming = None;
                    self.user_waypoints.rename(rid, committed);
                    self.audio.play_button_click();
                }
                PhysicalKey::Code(KeyCode::Backspace) => {
                    buf.pop();
                }
                _ => {
                    if let Some(text) = &event.text {
                        for ch in text.chars() {
                            if !ch.is_control() && buf.len() < 40 {
                                buf.push(ch);
                            }
                        }
                    }
                }
            }
            return true;
        }

        let dim = self.dim.id();
        let dim_ids: Vec<u64> = self
            .user_waypoints
            .waypoints
            .iter()
            .filter(|w| w.dim == dim)
            .map(|w| w.id)
            .collect();

        match event.physical_key {
            PhysicalKey::Code(KeyCode::Escape) | PhysicalKey::Code(KeyCode::KeyM) => {
                self.close_waypoints_screen();
            }
            PhysicalKey::Code(KeyCode::ArrowUp) => {
                if let Some(cur) = self.user_waypoints.selected_id
                    && let Some(pos) = dim_ids.iter().position(|&id| id == cur)
                    && pos > 0
                {
                    self.user_waypoints.selected_id = Some(dim_ids[pos - 1]);
                }
            }
            PhysicalKey::Code(KeyCode::ArrowDown) => {
                if let Some(cur) = self.user_waypoints.selected_id
                    && let Some(pos) = dim_ids.iter().position(|&id| id == cur)
                    && pos + 1 < dim_ids.len()
                {
                    self.user_waypoints.selected_id = Some(dim_ids[pos + 1]);
                }
            }
            PhysicalKey::Code(KeyCode::Delete) | PhysicalKey::Code(KeyCode::Backspace) => {
                if let Some(sel) = self.user_waypoints.selected_id {
                    self.audio.play_button_click();
                    self.user_waypoints.delete(sel);
                }
            }
            PhysicalKey::Code(KeyCode::KeyR) | PhysicalKey::Code(KeyCode::Enter) => {
                if let Some(sel) = self.user_waypoints.selected_id
                    && let Some(wp) = self.user_waypoints.waypoints.iter().find(|w| w.id == sel)
                {
                    self.user_waypoints.renaming = Some((sel, wp.name.clone()));
                }
            }
            _ => {}
        }
        true
    }

    pub(super) fn draw_waypoints_screen(&mut self, batch: &mut HudBatch) {
        let key = self.current_waypoint_key();
        self.user_waypoints.ensure_loaded(&key);
        let (w, h) = (batch.width, batch.height);
        let renaming = self.user_waypoints.renaming.is_some();
        let lay = vanilla_layout(w, h, renaming);
        let atlas = &self.gui.atlas;
        let cursor = self.cursor;

        widgets::begin_screen(|| widgets::ScreenInfo::new("waypoints", "Waypoints"));
        ui::menu_background(batch, atlas, 0.0, 0.0, w, h, true);

        let title = Text::literal("Waypoints");
        let tw = atlas.font.width_text(&title);
        batch.text_styled(atlas, &title, ((w - tw) * 0.5).floor(), 12.0, WHITE, true);

        let dim = self.dim.id();
        let sub = format!("Dimension: {dim}");
        let sw = atlas.font.width(&sub) as f32;
        batch.text(atlas, &sub, ((w - sw) * 0.5).floor(), 24.0, GREY, true);

        // Vanilla SelectionList well
        batch.fill(atlas, lay.list_x, lay.list_y, lay.list_w, lay.list_h, 0x7700_0000);
        batch.fill(atlas, lay.list_x, lay.list_y, lay.list_w, 1.0, 0xFF33_3333);
        batch.fill(
            atlas,
            lay.list_x,
            lay.list_y + lay.list_h - 1.0,
            lay.list_w,
            1.0,
            0xFF33_3333,
        );

        let dim_wps: Vec<Waypoint> = self
            .user_waypoints
            .waypoints
            .iter()
            .filter(|wp| wp.dim == dim)
            .cloned()
            .collect();

        let total_h = (dim_wps.len() as f32) * lay.row_h;
        let max_scroll = (total_h - lay.list_h).max(0.0);
        self.user_waypoints.scroll = self.user_waypoints.scroll.clamp(0.0, max_scroll);

        if dim_wps.is_empty() {
            let empty = "No waypoints in this dimension. Click \"New Waypoint\" or press N.";
            let max_w = (lay.list_w - 24.0).max(80.0);
            let lines = ferrite_client::multiplayer::wrap(empty, max_w, atlas);
            let total_h = (lines.len() as f32) * 11.0;
            let mut ty = lay.list_y + ((lay.list_h - total_h) * 0.5).floor();
            let box_center = lay.list_x + lay.list_w * 0.5;
            for line in lines {
                let lw = atlas.font.width(&line) as f32;
                let tx = (box_center - lw * 0.5).floor().max(lay.list_x + 6.0);
                batch.text(atlas, &line, tx, ty, GREY, true);
                ty += 11.0;
            }
        } else {
            for (i, wp) in dim_wps.iter().enumerate() {
                let ry = lay.list_y + (i as f32) * lay.row_h - self.user_waypoints.scroll;
                if ry + lay.row_h < lay.list_y || ry > lay.list_y + lay.list_h {
                    continue;
                }
                let row_top = ry.max(lay.list_y);
                let row_bot = (ry + lay.row_h - 2.0).min(lay.list_y + lay.list_h);
                if row_bot <= row_top {
                    continue;
                }
                let is_sel = self.user_waypoints.selected_id == Some(wp.id);
                let is_hov = ui::hovered(cursor, lay.list_x + 2.0, row_top, lay.list_w - 4.0, row_bot - row_top);

                if is_sel {
                    // Vanilla white selection box
                    batch.fill(atlas, lay.list_x + 2.0, row_top, lay.list_w - 4.0, row_bot - row_top, 0xFF80_8080);
                    batch.fill(atlas, lay.list_x + 3.0, row_top + 1.0, lay.list_w - 6.0, (row_bot - row_top - 2.0).max(1.0), 0xFF00_0000);
                } else if is_hov {
                    batch.fill(atlas, lay.list_x + 2.0, row_top, lay.list_w - 4.0, row_bot - row_top, 0x4422_2222);
                }

                if ry >= lay.list_y - 2.0 && ry + lay.row_h <= lay.list_y + lay.list_h + 2.0 {
                    // Beacon color swatch
                    batch.fill(atlas, lay.list_x + 7.0, ry + 7.0, 10.0, 10.0, rgba_to_hud(wp.color));

                    let name_col = if wp.visible { WHITE } else { DIM_GREY };
                    batch.text(atlas, &wp.name, lay.list_x + 23.0, ry + 3.0, name_col, true);

                    let dist = (glam::DVec3::from_array(wp.pos) - self.last_camera).length();
                    let detail = format!(
                        "{}, {}, {}  ({:.0}m)",
                        wp.pos[0].floor() as i32,
                        wp.pos[1].floor() as i32,
                        wp.pos[2].floor() as i32,
                        dist
                    );
                    batch.text(atlas, &detail, lay.list_x + 23.0, ry + 14.0, GREY, true);

                    let badge = if wp.visible { "Shown" } else { "Hidden" };
                    let badge_col = if wp.visible { 0xFF55_FF55 } else { 0xFFFF_5555 };
                    let bw = atlas.font.width(badge) as f32;
                    batch.text(atlas, badge, lay.list_x + lay.list_w - bw - 8.0, ry + 8.0, badge_col, true);
                }
            }
        }

        // Classic vanilla EditBox when renaming
        if let Some((_, buf)) = &self.user_waypoints.renaming {
            let [ex, ey, ew, eh] = lay.edit_box;
            batch.fill(atlas, ex, ey, ew, eh, WHITE);
            batch.fill(atlas, ex + 1.0, ey + 1.0, ew - 2.0, eh - 2.0, 0xFF00_0000);
            let blink = (self.ticks / 6) % 2 == 0;
            let text = if blink { format!("{buf}_") } else { buf.clone() };
            batch.text(atlas, &text, ex + 5.0, ey + 6.0, WHITE, true);
        }

        let sel_wp = self
            .user_waypoints
            .selected_id
            .and_then(|id| self.user_waypoints.waypoints.iter().find(|w| w.id == id));
        let has_sel = sel_wp.is_some();
        let vis_label = match sel_wp {
            Some(wp) if wp.visible => "Hide",
            Some(_) => "Show",
            None => "Show/Hide",
        };
        let color_label = match sel_wp {
            Some(wp) => format!("Color: {}", color_name(wp.color)),
            None => "Color".to_owned(),
        };

        widgets::declare_action(widgets::Action::Done, lay.done_btn, true);

        let buttons = [
            (lay.new_btn, "New Waypoint", true),
            (lay.rename_btn, "Rename", has_sel),
            (lay.color_btn, color_label.as_str(), has_sel),
            (lay.vis_btn, vis_label, has_sel),
            (lay.del_btn, "Delete", has_sel),
            (lay.done_btn, "Done", true),
        ];
        for ([bx, by, bw, bh], label, active) in buttons {
            let hover = active && ui::hovered(cursor, bx, by, bw, bh);
            ui::button(batch, atlas, bx, by, bw, bh, &Text::literal(label), active, hover);
        }
    }

    pub(super) fn draw_waypoints(
        &mut self,
        batch: &mut HudBatch,
        camera: glam::DVec3,
        view_proj: glam::Mat4,
    ) {
        if !self.user_waypoints.overlay_visible || self.title.is_some() {
            return;
        }
        let key = self.current_waypoint_key();
        self.user_waypoints.ensure_loaded(&key);
        let dim = self.dim.id();

        for wp in &self.user_waypoints.waypoints {
            if !wp.visible || wp.dim != dim {
                continue;
            }
            let Some((gx, gy, dist)) =
                project_to_gui(wp.pos, camera, view_proj, batch.width, batch.height)
            else {
                continue;
            };

            let label = format!("{} ({:.0}m)", wp.name, dist);
            let text_w = self.gui.atlas.font.width(&label) as f32;
            let pad = 3.0;
            let box_w = text_w + pad * 2.0;
            let box_h = 11.0;

            batch.fill(&self.gui.atlas, gx - box_w * 0.5, gy - 12.0, box_w, box_h, 0x9600_0000);
            batch.text(
                &self.gui.atlas,
                &label,
                gx - text_w * 0.5,
                gy - 10.0,
                rgba_to_hud(wp.color),
                true,
            );
        }
    }

    pub(super) fn waypoint_beam_geometry(
        &mut self,
        camera: glam::DVec3,
        alpha: f64,
        out: &mut Vec<ferrite_client::mesher::Vertex>,
    ) {
        if !self.user_waypoints.overlay_visible || self.title.is_some() {
            return;
        }
        let Some(sprite) = self
            .gui
            .atlas
            .sprites
            .get("entity/beacon/beacon_beam")
            .copied()
        else {
            return;
        };
        let key = self.current_waypoint_key();
        self.user_waypoints.ensure_loaded(&key);
        let dim = self.dim.id();
        let time = (self.world.game_time.rem_euclid(40)) as f32 + alpha as f32;
        let scoping = self.scoping();

        for wp in &self.user_waypoints.waypoints {
            if !wp.visible || wp.dim != dim {
                continue;
            }
            let base = glam::DVec3::new(wp.pos[0], wp.pos[1].floor(), wp.pos[2]);
            let offset = base - camera;
            let horizontal = glam::DVec2::new(offset.x, offset.z).length();
            if horizontal < 3.5 {
                continue;
            }
            let scale = if scoping {
                1.0
            } else {
                (horizontal as f32 / 96.0).max(1.0)
            };
            let origin = (glam::DVec3::new(
                wp.pos[0].floor(),
                wp.pos[1].floor(),
                wp.pos[2].floor(),
            ) - camera)
                .as_vec3();
            let rgb = u32::from_be_bytes([0, wp.color[0], wp.color[1], wp.color[2]]);
            let start = out.len();
            ferrite_client::block_entity_render::beacon_beam(
                origin,
                &[(rgb, 1)],
                time,
                scale,
                sprite,
                out,
            );
            for v in &mut out[start..] {
                v.layer |= u32::from(ferrite_client::mesher::BRIGHT) << 16;
            }
        }
    }
}