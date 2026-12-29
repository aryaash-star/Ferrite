//! Ferrite's optional extras (minimap, lighting, inventory tools): their
//! settings, kept in `ferrite-extras.txt` next to `options.txt` so that file
//! stays exactly vanilla's, and the logic behind them. Every extra is off by
//! default; see `docs/extras.md`. Ferrite's own switches outside the Extras page
//! (No AI, Agent Control) are kept here too.
use std::{collections::VecDeque, fs, path::Path};

pub const FILE: &str = "ferrite-extras.txt";
/// The name the options screen uses while the sort key waits for a key.
pub const SORT_KEY: &str = "ferrite.sort";
pub const ZOOM_KEY: &str = "ferrite.zoom";
/// The 3D skin layers line, here and in the `options.txt` that held it first.
const SKIN_LAYERS_KEY: &str = "threeDSkinLayers";
/// The emote wheel's key, here and in the `key_key.emote` line #10092 wrote to `options.txt`.
const EMOTE_KEY: &str = "emoteKey";
const OLD_EMOTE_LINE: &str = "key_key.emote";

/// The minimap's sizes in GUI pixels, and its zooms in blocks per pixel.
pub const MINIMAP_SIZES: [(u8, &str); 3] = [(64, "Small"), (96, "Medium"), (128, "Large")];
pub const MINIMAP_ZOOMS: [f32; 4] = [0.5, 1.0, 2.0, 4.0];

/// A screen corner for an overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}
impl Corner {
    pub const ALL: [Corner; 4] = [
        Corner::TopLeft,
        Corner::TopRight,
        Corner::BottomLeft,
        Corner::BottomRight,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Corner::TopLeft => "top_left",
            Corner::TopRight => "top_right",
            Corner::BottomLeft => "bottom_left",
            Corner::BottomRight => "bottom_right",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Corner::TopLeft => "Top left",
            Corner::TopRight => "Top right",
            Corner::BottomLeft => "Bottom left",
            Corner::BottomRight => "Bottom right",
        }
    }
    pub fn parse(s: &str, default: Corner) -> Corner {
        Self::ALL
            .into_iter()
            .find(|c| c.name() == s)
            .unwrap_or(default)
    }
    pub fn top(self) -> bool {
        matches!(self, Corner::TopLeft | Corner::TopRight)
    }
    pub fn left(self) -> bool {
        matches!(self, Corner::TopLeft | Corner::BottomLeft)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VeinMinerSettings {
    pub enabled: bool,
    pub must_sneak: bool,
    pub require_correct_tool: bool,
    pub max_blocks: usize,
    pub merge_drops: bool,
    pub damage_tool: bool,
    pub prevent_tool_break: bool,
    pub blocks: Vec<String>,
}
impl Default for VeinMinerSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            must_sneak: true,
            require_correct_tool: true,
            max_blocks: 64,
            merge_drops: true,
            damage_tool: true,
            prevent_tool_break: true,
            blocks: vec![
                "*_ore".into(),
                "minecraft:ancient_debris".into(),
                "minecraft:glowstone".into(),
                "minecraft:amethyst_cluster".into(),
            ],
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeHarvesterSettings {
    pub enabled: bool,
    pub must_sneak: bool,
    pub must_hold_axe: bool,
    pub auto_find_bottom: bool,
    pub ignore_player_made: bool,
    pub fast_leaf_decay: bool,
    pub replace_sapling: bool,
    pub enable_nether_trees: bool,
    pub enable_huge_mushrooms: bool,
    pub max_logs: usize,
    pub merge_drops: bool,
    pub damage_axe: bool,
    pub prevent_axe_break: bool,
}
impl Default for TreeHarvesterSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            must_sneak: true,
            must_hold_axe: true,
            auto_find_bottom: true,
            ignore_player_made: true,
            fast_leaf_decay: true,
            replace_sapling: true,
            enable_nether_trees: true,
            enable_huge_mushrooms: true,
            max_logs: 256,
            merge_drops: true,
            damage_axe: true,
            prevent_axe_break: true,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Extras {
    /// The Select Resource Packs screen's Add button, which browses
    /// Modrinth. Off by default: it is Ferrite's own and the screen is
    /// otherwise vanilla's (tools/test_pack_screen_parity.py).
    pub pack_browser: bool,
    /// Make /pregen available in single-player and hosted LAN worlds.
    pub pregen: bool,
    pub fullbright: bool,
    /// Held, dropped and burning light sources light their surroundings (`dynamic_light`).
    pub dynamic_lights: bool,
    pub zoom: bool,
    /// A vanilla key name (`key.keyboard.z`).
    pub zoom_key: String,
    /// The zoom the key starts at.
    pub zoom_level: u8,
    /// Ease through vanilla's FOV easing (as the spyglass does).
    pub zoom_smooth: bool,
    /// Divide mouse turning by the zoom.
    pub zoom_sensitivity: bool,
    /// Far terrain a zoom magnifies is planned finer, so a spyglass does not
    /// show the coarse cells it was given for an unzoomed screen
    /// (`lod::Aim`). Costs far tiles while the zoom is held and gives them
    /// back after, and does nothing at all unless far terrain is on
    /// (`lodDistance`) and the view is actually zoomed. Off by default until
    /// a measurement shows the extra tiles land while the zoom is still held.
    pub lod_zoom_detail: bool,
    /// The FPS counter and keystrokes extras are official mods now: their
    /// old settings stay here, kept as they were.
    pub fps: bool,
    pub fps_corner: Corner,
    /// Also show the minimum and 1% low.
    pub fps_lows: bool,
    pub keystrokes: bool,
    pub keystrokes_corner: Corner,
    /// Clicks per second under the mouse buttons.
    pub keystrokes_cps: bool,
    /// The official mods once installed for the extras they replace, by mod
    /// id (`movedToMods`).
    pub moved: Vec<String>,
    pub minimap: bool,
    pub minimap_corner: Corner,
    /// Side in GUI pixels (`MINIMAP_SIZES`).
    pub minimap_size: u8,
    pub minimap_round: bool,
    /// Blocks per pixel (`MINIMAP_ZOOMS`).
    pub minimap_zoom: f32,
    /// Turn with the player (forward up) instead of north up.
    pub minimap_rotate: bool,
    /// Retry lost multiplayer connections (`reconnect`).
    pub auto_reconnect: bool,
    /// Positional sounds leave a few static sound channels free for UI sounds
    /// and others played to the listener (`sound_engine::HEARD_RESERVE`).
    pub ui_sound_reserve: bool,
    /// The player's own name tag over its model in third person.
    pub own_name_tag: bool,
    /// No particles from breaking or mining a block (other particles stay).
    pub hide_block_particles: bool,
    /// Mouse Tweaks-style drags in the inventory and storage containers.
    pub mouse_tweaks: bool,
    /// With them, the wheel over a slot moves its items one at a time.
    pub mouse_tweaks_wheel: bool,
    /// Sort buttons on the inventory and chest-like containers.
    pub sort: bool,
    /// A vanilla key name: sorts the part under the cursor.
    pub sort_key: String,
    /// The emote wheel's key (`key.emote`), as the game last saved it. The live binding is
    /// `Settings::keys`, bound in Controls with the vanilla ones; it is only kept in this file
    /// so that `options.txt` stays vanilla's (`Settings::load` hands it over, `save` takes it back).
    pub emote_key: String,
    /// A new chat line slides in from the left while it fades in (`Chat::layout`).
    pub chat_animation: bool,
    /// The indicator bar at the left of a chat line (on by default, as vanilla).
    pub chat_indicator: bool,
    /// No AI: every AI feature hidden and off (`ferrite_core::no_ai`; the launcher writes it too).
    pub no_ai: bool,
    /// Agents may control the game the player starts: it opens its control socket for
    /// ferrite-ctl and MCP clients (off by default; an agent's own launch always opens it).
    pub agent_control: bool,
    /// F3+R and F3+E start/stop a repro recording and write its bundle (off by
    /// default: a recording copies the world).
    pub repro_keys: bool,
    /// Another controller can join P1's world (`splitscreen`, off by default).
    pub splitscreen: bool,
    /// Two players in one window: 0 auto (side by side when wider than tall), 1 side by side,
    /// 2 top and bottom (`splitscreenTwo`).
    pub splitscreen_two: u8,
    /// Three players on a screen: 0 one wide on top, 1 one tall on the left, 2 side by side
    /// (`splitscreenThree`).
    pub splitscreen_three: u8,
    /// Splitscreen: each player's name in the corner of their view (`splitscreenNames`).
    pub splitscreen_names: bool,
    /// The wheel over a cycle button in the settings changes it (`CycleButton.mouseScrolled`,
    /// on by default as vanilla); off, the wheel only scrolls the list.
    pub wheel_cycles_settings: bool,
    /// The built-in music tracks the Music page turned off (sound ids): they
    /// leave every pool they play in (`musicOff`, empty by default: vanilla's
    /// random selection).
    pub music_off: Vec<String>,
    /// The Music page: the Music... button on Music & Sounds, playing a
    /// built-in track and leaving the off ones out (`musicPage`, off by
    /// default: vanilla plays exactly as before).
    pub music_page: bool,
    /// Cosmetics (`ferrite_cosmetics`, off unless enabled), the lines `ferrite_cosmetics::prefs`
    /// shares with the launcher's Wardrobe: Show my cosmetics (the account's, sent to the service;
    /// on by default), how much of other players' to show (no line until chosen:
    /// `effective_others`), and whether their trails and auras are hidden (off by default).
    pub cosmetics_mine: bool,
    pub cosmetics_others: Option<ferrite_cosmetics::prefs::Others>,
    pub cosmetics_hide_fx: bool,
    /// My cosmetics in single player too (`cosmeticsSolo`, off by default): the window's own server
    /// names the player by their offline profile, which the service doesn't know, so their own
    /// cosmetics and name tag style show only with this on.
    pub cosmetics_solo: bool,
    /// Whether the signed-in account owns a cosmetic, as the service said (never saved; the game
    /// sets it): with no choice made, others' cosmetics show only then.
    pub cosmetics_owner: bool,
    /// Ferrite's mark before the names of other Ferrite players (name tags, player list), and
    /// whether the service may say this player plays Ferrite: both on by default.
    pub ferrite_marks: bool,
    pub ferrite_listed: bool,
    /// 3D skin layers (`threeDSkinLayers`, Options Ã¢â€ â€™ Skin Customization): each
    /// painted texel of a player's outer layer drawn as a slab
    /// (`ferrite_client::mobs::skin_layers`).
    pub three_d_skin_layers: bool,
    pub custom_skin: bool,
    pub custom_skin_slim: bool,
    pub veinminer: VeinMinerSettings,
    pub tree_harvester: TreeHarvesterSettings,

 

    pub pvp: crate::pvp::Pvp,
}
impl Default for Extras {
    fn default() -> Self {
        Self {
            pack_browser: false,
            pregen: false,
            fullbright: false,
            dynamic_lights: false,
            zoom: false,
            zoom_key: "key.keyboard.z".into(),
            zoom_level: 4,
            zoom_smooth: true,
            zoom_sensitivity: true,
            lod_zoom_detail: false,
            fps: false,
            fps_corner: Corner::TopLeft,
            fps_lows: false,
            keystrokes: false,
            keystrokes_corner: Corner::TopLeft,
            keystrokes_cps: true,
            moved: Vec::new(),
            minimap: false,
            minimap_corner: Corner::TopRight,
            minimap_size: 96,
            minimap_round: false,
            minimap_zoom: 1.0,
            minimap_rotate: false,
            auto_reconnect: false,
            ui_sound_reserve: false,
            own_name_tag: false,
            hide_block_particles: false,
            mouse_tweaks: false,
            mouse_tweaks_wheel: true,
            sort: false,
            sort_key: "key.keyboard.unknown".into(),
            emote_key: crate::keybinds::KeyBinds::default_of("key.emote").into(),
            chat_animation: false,
            chat_indicator: true,
            no_ai: false,
            agent_control: false,
            repro_keys: false,
            splitscreen: false,
            splitscreen_two: 0,
            splitscreen_three: 0,
            splitscreen_names: true,
            wheel_cycles_settings: false,
            music_off: Vec::new(),
            music_page: false,
            cosmetics_mine: true,
            cosmetics_others: None,
            cosmetics_hide_fx: false,
            cosmetics_solo: false,
            cosmetics_owner: false,
            ferrite_marks: true,
            ferrite_listed: true,
            three_d_skin_layers: false,
            custom_skin: false,
            custom_skin_slim: false,
            veinminer: Default::default(),
            tree_harvester: Default::default(),
            pvp: Default::default(),

 

        }
    }
}
fn bool_text(v: bool) -> &'static str {
    if v { "true" } else { "false" }
}
impl Extras {
    /// How much of other players' cosmetics shows: the player's choice, else all of it for an
    /// account that owns a cosmetic and none for any other (a vanilla game).
    pub fn effective_others(&self) -> ferrite_cosmetics::prefs::Others {
        ferrite_cosmetics::prefs::Others::effective(self.cosmetics_others, self.cosmetics_owner)
    }
    pub fn load(dir: &Path) -> Self {
        fs::read_to_string(dir.join(FILE))
            .map(|t| Self::parse(&t))
            .unwrap_or_default()
    }
    pub fn parse(text: &str) -> Self {
        let mut e = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim();
            let flag = |d: bool| match value {
                "true" => true,
                "false" => false,
                _ => d,
            };
            match key.trim() {
                "packBrowser" => e.pack_browser = flag(e.pack_browser),
                "pregen" => e.pregen = flag(e.pregen),
                "fullbright" => e.fullbright = flag(e.fullbright),
                "dynamicLights" => e.dynamic_lights = flag(e.dynamic_lights),
                "zoom" => e.zoom = flag(e.zoom),
                "zoomKey" if value.starts_with("key.") => e.zoom_key = value.to_owned(),
                "zoomLevel" => {
                    if let Ok(v) = value.parse::<u8>() {
                        e.zoom_level = v.clamp(2, 10);
                    }
                }
                "zoomSmooth" => e.zoom_smooth = flag(e.zoom_smooth),
                "zoomSensitivity" => e.zoom_sensitivity = flag(e.zoom_sensitivity),
                "lodZoomDetail" => e.lod_zoom_detail = flag(e.lod_zoom_detail),
                "fps" => e.fps = flag(e.fps),
                "fpsCorner" => e.fps_corner = Corner::parse(value, e.fps_corner),
                "fpsLows" => e.fps_lows = flag(e.fps_lows),
                "keystrokes" => e.keystrokes = flag(e.keystrokes),
                "keystrokesCorner" => {
                    e.keystrokes_corner = Corner::parse(value, e.keystrokes_corner)
                }
                "keystrokesCps" => e.keystrokes_cps = flag(e.keystrokes_cps),
                "movedToMods" => {
                    e.moved = value
                        .split(',')
                        .map(str::trim)
                        .filter(|id| !id.is_empty())
                        .map(str::to_owned)
                        .collect()
                }
                "minimap" => e.minimap = flag(e.minimap),
                "minimapCorner" => e.minimap_corner = Corner::parse(value, e.minimap_corner),
                "minimapSize" => {
                    if let Some(&(v, _)) = MINIMAP_SIZES.iter().find(|s| s.0.to_string() == value) {
                        e.minimap_size = v;
                    }
                }
                "minimapShape" => e.minimap_round = value == "round",
                "minimapZoom" => {
                    if let Some(&z) = MINIMAP_ZOOMS.iter().find(|z| z.to_string() == value) {
                        e.minimap_zoom = z;
                    }
                }
                "minimapRotate" => e.minimap_rotate = flag(e.minimap_rotate),
                "autoReconnect" => e.auto_reconnect = flag(e.auto_reconnect),
                "uiSoundReserve" => e.ui_sound_reserve = flag(e.ui_sound_reserve),
                "ownNameTag" => e.own_name_tag = flag(e.own_name_tag),
                "hideBlockParticles" => e.hide_block_particles = flag(e.hide_block_particles),
                "mouseTweaks" => e.mouse_tweaks = flag(e.mouse_tweaks),
                "mouseTweaksWheel" => e.mouse_tweaks_wheel = flag(e.mouse_tweaks_wheel),
                "sort" => e.sort = flag(e.sort),
                "sortKey" if value.starts_with("key.") => e.sort_key = value.to_owned(),
                EMOTE_KEY if value.starts_with("key.") => e.emote_key = value.to_owned(),
                "chatAnimation" => e.chat_animation = flag(e.chat_animation),
                "chatIndicator" => e.chat_indicator = flag(e.chat_indicator),
                ferrite_core::no_ai::KEY => e.no_ai = flag(e.no_ai),
                "agentControl" => e.agent_control = flag(e.agent_control),
                "reproKeys" => e.repro_keys = flag(e.repro_keys),
                "splitscreen" => e.splitscreen = flag(e.splitscreen),
                "splitscreenTwo" => e.splitscreen_two = value.parse().unwrap_or(0).min(2),
                "splitscreenThree" => e.splitscreen_three = value.parse().unwrap_or(0).min(2),
                "splitscreenNames" => e.splitscreen_names = flag(e.splitscreen_names),
                // A new name: `wheelCyclesSettings` was written as true by every
                // install while it was the default, so it says nothing of a choice.
                "wheelCyclesListSettings" => {
                    e.wheel_cycles_settings = flag(e.wheel_cycles_settings)
                }
                "musicOff" => {
                    e.music_off = value
                        .split(',')
                        .map(str::trim)
                        .filter(|id| !id.is_empty())
                        .map(str::to_owned)
                        .collect()
                }
                "musicPage" => e.music_page = flag(e.music_page),
                "cosmeticsMine" => e.cosmetics_mine = flag(e.cosmetics_mine),
                "cosmeticsOthers" => {
                    e.cosmetics_others =
                        ferrite_cosmetics::prefs::Others::parse(value).or(e.cosmetics_others)
                }
                "cosmeticsHideFx" => e.cosmetics_hide_fx = flag(e.cosmetics_hide_fx),
                "cosmeticsSolo" => e.cosmetics_solo = flag(e.cosmetics_solo),
                ferrite_cosmetics::prefs::MARKS => e.ferrite_marks = flag(e.ferrite_marks),
                ferrite_cosmetics::prefs::LISTED => e.ferrite_listed = flag(e.ferrite_listed),
                SKIN_LAYERS_KEY => e.three_d_skin_layers = flag(e.three_d_skin_layers),
                "customSkin" => e.custom_skin = flag(e.custom_skin),
                "customSkinSlim" => e.custom_skin_slim = flag(e.custom_skin_slim),
                "veinminer" => e.veinminer.enabled = flag(e.veinminer.enabled),
                "veinminerSneak" => e.veinminer.must_sneak = flag(e.veinminer.must_sneak),
                "veinminerTool" => e.veinminer.require_correct_tool = flag(e.veinminer.require_correct_tool),
                "veinminerMaxBlocks" => { if let Ok(v) = value.parse::<usize>() { e.veinminer.max_blocks = v.clamp(1, 512); } }
                "veinminerMergeDrops" => e.veinminer.merge_drops = flag(e.veinminer.merge_drops),
                "veinminerDamageTool" => e.veinminer.damage_tool = flag(e.veinminer.damage_tool),
                "veinminerPreventBreak" => e.veinminer.prevent_tool_break = flag(e.veinminer.prevent_tool_break),
                "veinminerBlocks" => { let list: Vec<String> = value.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect(); if !list.is_empty() { e.veinminer.blocks = list; } }
                "treeHarvester" => e.tree_harvester.enabled = flag(e.tree_harvester.enabled),
                "treeHarvesterSneak" => e.tree_harvester.must_sneak = flag(e.tree_harvester.must_sneak),
                "treeHarvesterAxe" => e.tree_harvester.must_hold_axe = flag(e.tree_harvester.must_hold_axe),
                "treeHarvesterFindBottom" => e.tree_harvester.auto_find_bottom = flag(e.tree_harvester.auto_find_bottom),
                "treeHarvesterIgnorePlayerMade" => e.tree_harvester.ignore_player_made = flag(e.tree_harvester.ignore_player_made),
                "treeHarvesterLeafDecay" => e.tree_harvester.fast_leaf_decay = flag(e.tree_harvester.fast_leaf_decay),
                "treeHarvesterReplant" => e.tree_harvester.replace_sapling = flag(e.tree_harvester.replace_sapling),
                "treeHarvesterNether" => e.tree_harvester.enable_nether_trees = flag(e.tree_harvester.enable_nether_trees),
                "treeHarvesterMushrooms" => e.tree_harvester.enable_huge_mushrooms = flag(e.tree_harvester.enable_huge_mushrooms),
                "treeHarvesterMaxLogs" => { if let Ok(v) = value.parse::<usize>() { e.tree_harvester.max_logs = v.clamp(1, 512); } }
                "treeHarvesterMergeDrops" => e.tree_harvester.merge_drops = flag(e.tree_harvester.merge_drops),
                "treeHarvesterDamageAxe" => e.tree_harvester.damage_axe = flag(e.tree_harvester.damage_axe),
                "treeHarvesterPreventBreak" => e.tree_harvester.prevent_axe_break = flag(e.tree_harvester.prevent_axe_break),
                key => {
                    e.pvp.parse_line(key, value);
                }
            }
        }
        e
    }
    pub fn serialize(&self) -> String {
        let mut text = format!(
            "packBrowser:{}\npregen:{}\nfullbright:{}\ndynamicLights:{}\nzoom:{}\nzoomKey:{}\nzoomLevel:{}\nzoomSmooth:{}\nzoomSensitivity:{}\nlodZoomDetail:{}\nfps:{}\nfpsCorner:{}\nfpsLows:{}\nkeystrokes:{}\nkeystrokesCorner:{}\nkeystrokesCps:{}\nmovedToMods:{}\nminimap:{}\nminimapCorner:{}\nminimapSize:{}\nminimapShape:{}\nminimapZoom:{}\nminimapRotate:{}\nautoReconnect:{}\nuiSoundReserve:{}\nownNameTag:{}\nhideBlockParticles:{}\nmouseTweaks:{}\nmouseTweaksWheel:{}\nsort:{}\nsortKey:{}\nchatAnimation:{}\nchatIndicator:{}\n{}:{}\nagentControl:{}\nreproKeys:{}\nsplitscreen:{}\nsplitscreenTwo:{}\nsplitscreenThree:{}\nsplitscreenNames:{}\nwheelCyclesListSettings:{}\nmusicOff:{}\nmusicPage:{}\ncosmeticsMine:{}\n{}cosmeticsHideFx:{}\ncosmeticsSolo:{}\n{}:{}\n{}:{}\n{}:{}\n",
            bool_text(self.pack_browser),
            bool_text(self.pregen),
            bool_text(self.fullbright),
            bool_text(self.dynamic_lights),
            bool_text(self.zoom),
            self.zoom_key,
            self.zoom_level,
            bool_text(self.zoom_smooth),
            bool_text(self.zoom_sensitivity),
            bool_text(self.lod_zoom_detail),
            bool_text(self.fps),
            self.fps_corner.name(),
            bool_text(self.fps_lows),
            bool_text(self.keystrokes),
            self.keystrokes_corner.name(),
            bool_text(self.keystrokes_cps),
            self.moved.join(","),
            bool_text(self.minimap),
            self.minimap_corner.name(),
            self.minimap_size,
            if self.minimap_round {
                "round"
            } else {
                "square"
            },
            self.minimap_zoom,
            bool_text(self.minimap_rotate),
            bool_text(self.auto_reconnect),
            bool_text(self.ui_sound_reserve),
            bool_text(self.own_name_tag),
            bool_text(self.hide_block_particles),
            bool_text(self.mouse_tweaks),
            bool_text(self.mouse_tweaks_wheel),
            bool_text(self.sort),
            self.sort_key,
            bool_text(self.chat_animation),
            bool_text(self.chat_indicator),
            ferrite_core::no_ai::KEY,
            bool_text(self.no_ai),
            bool_text(self.agent_control),
            bool_text(self.repro_keys),
            bool_text(self.splitscreen),
            self.splitscreen_two,
            self.splitscreen_three,
            bool_text(self.splitscreen_names),
            bool_text(self.wheel_cycles_settings),
            self.music_off.join(","),
            bool_text(self.music_page),
            bool_text(self.cosmetics_mine),
            // Written once the player chose.
            self.cosmetics_others
                .map_or(String::new(), |o| format!("cosmeticsOthers:{}\n", o.name())),
            bool_text(self.cosmetics_hide_fx),
            bool_text(self.cosmetics_solo),
            ferrite_cosmetics::prefs::MARKS,
            bool_text(self.ferrite_marks),
            ferrite_cosmetics::prefs::LISTED,
            bool_text(self.ferrite_listed),
            SKIN_LAYERS_KEY,
            bool_text(self.three_d_skin_layers),
        );
        text.push_str(&format!("{EMOTE_KEY}:{}\n", self.emote_key));
        text.push_str(&format!(
            "customSkin:{}\ncustomSkinSlim:{}\nveinminer:{}\nveinminerSneak:{}\nveinminerTool:{}\nveinminerMaxBlocks:{}\nveinminerMergeDrops:{}\nveinminerDamageTool:{}\nveinminerPreventBreak:{}\nveinminerBlocks:{}\ntreeHarvester:{}\ntreeHarvesterSneak:{}\ntreeHarvesterAxe:{}\ntreeHarvesterFindBottom:{}\ntreeHarvesterIgnorePlayerMade:{}\ntreeHarvesterLeafDecay:{}\ntreeHarvesterReplant:{}\ntreeHarvesterNether:{}\ntreeHarvesterMushrooms:{}\ntreeHarvesterMaxLogs:{}\ntreeHarvesterMergeDrops:{}\ntreeHarvesterDamageAxe:{}\ntreeHarvesterPreventBreak:{}\n",
            bool_text(self.custom_skin),
            bool_text(self.custom_skin_slim),
            bool_text(self.veinminer.enabled),
            bool_text(self.veinminer.must_sneak),
            bool_text(self.veinminer.require_correct_tool),
            self.veinminer.max_blocks,
            bool_text(self.veinminer.merge_drops),
            bool_text(self.veinminer.damage_tool),
            bool_text(self.veinminer.prevent_tool_break),
            self.veinminer.blocks.join(","),
            bool_text(self.tree_harvester.enabled),
            bool_text(self.tree_harvester.must_sneak),
            bool_text(self.tree_harvester.must_hold_axe),
            bool_text(self.tree_harvester.auto_find_bottom),
            bool_text(self.tree_harvester.ignore_player_made),
            bool_text(self.tree_harvester.fast_leaf_decay),
            bool_text(self.tree_harvester.replace_sapling),
            bool_text(self.tree_harvester.enable_nether_trees),
            bool_text(self.tree_harvester.enable_huge_mushrooms),
            self.tree_harvester.max_logs,
            bool_text(self.tree_harvester.merge_drops),
            bool_text(self.tree_harvester.damage_axe),
            bool_text(self.tree_harvester.prevent_axe_break),
        ));
        self.pvp.serialize(&mut text);
        text
    }
    /// Adopts the settings `options.txt` held before they moved here, while
    /// this file (`own`) has no line of its own: 3D skin layers and the emote key were
    /// `options.txt` lines. Vanilla's `Options.save` drops lines it doesn't
    /// know, so it is read there once, the first start after the update.
    pub fn read_old_options(&mut self, own: &str, options_txt: &str) {
        fn line<'a>(text: &'a str, name: &str) -> Option<&'a str> {
            text.lines().find_map(|l| {
                l.split_once(':')
                    .filter(|(key, _)| *key == name)
                    .map(|(_, value)| value)
            })
        }
        if line(own, SKIN_LAYERS_KEY).is_none()
            && let Some(value) = line(options_txt, SKIN_LAYERS_KEY)
        {
            self.three_d_skin_layers = value == "true";
        }
        // The emote key was a `key_key.emote` line of options.txt (#10092): a rebound key is kept.
        if line(own, EMOTE_KEY).is_none()
            && let Some(value) = line(options_txt, OLD_EMOTE_LINE).map(str::trim)
            && value.starts_with("key.")
            && (value == "key.keyboard.unknown"
                || crate::keybinds::key_code(value).is_some()
                || crate::keybinds::mouse_button(value).is_some())
        {
            self.emote_key = value.to_owned();
        }
    }
    /// Binds the extra key `name` (`SORT_KEY`); false for
    /// another name (a vanilla mapping).
    pub fn set_key(&mut self, name: &str, value: String) -> bool {
        match name {
            ZOOM_KEY => self.zoom_key = value,
            SORT_KEY => self.sort_key = value,
            crate::pvp::HUD_EDITOR_KEY => self.pvp.editor_key = value,
            _ => return false,
        }
        true
    }
    /// Written only once something differs from the defaults, so a vanilla
    /// setup gains no file. The settings stores of this file follow these lines
    /// (`ferrite_hooks::settings`).
    pub fn save(&self, dir: &Path) {
        let path = dir.join(FILE);
        let mut text = self.serialize();
        let stores_default = ferrite_hooks::settings::engine::append(FILE, &mut text);
        if *self == Self::default() && stores_default && !path.exists() {
            return;
        }
        let _ = fs::write(path, text);
    }
}

/// The field-of-view modifier target `Camera.tickFov` eases toward: vanilla's
/// (`getFieldOfViewModifier`) divided by a mod's zoom (`native_zoom`). A
/// zoom of 1 leaves it as is.
pub fn fov_target(vanilla: f32, zoom: f32) -> f32 {
    if zoom == 1.0 { vanilla } else { vanilla / zoom }
}
/// Frame times over the last few seconds: frames per second, the minimum
/// and the 1% low, recomputed twice a second.
pub struct FpsCounter {
    /// (end time in seconds, frame milliseconds), oldest first.
    frames: VecDeque<(f64, f32)>,
    shown: FpsReading,
    computed_at: f64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FpsReading {
    pub fps: u32,
    pub min: u32,
    pub low: u32,
}
/// Seconds the minimum and 1% low look back.
const LOW_WINDOW: f64 = 5.0;
impl Default for FpsCounter {
    fn default() -> Self {
        Self {
            frames: VecDeque::new(),
            shown: FpsReading::default(),
            computed_at: f64::NEG_INFINITY,
        }
    }
}
impl FpsCounter {
    /// A frame that ended at `now` (seconds) and took `ms`.
    pub fn record(&mut self, now: f64, ms: f32) {
        self.frames.push_back((now, ms));
        while self
            .frames
            .front()
            .is_some_and(|&(t, _)| now - t > LOW_WINDOW)
        {
            self.frames.pop_front();
        }
        if now - self.computed_at >= 0.5 {
            self.computed_at = now;
            self.shown = self.compute(now);
        }
    }
    fn compute(&self, now: f64) -> FpsReading {
        let fps = self.frames.iter().filter(|&&(t, _)| now - t < 1.0).count() as u32;
        let mut times: Vec<f32> = self.frames.iter().map(|f| f.1).collect();
        if times.is_empty() {
            return FpsReading::default();
        }
        times.sort_by(|a, b| b.total_cmp(a));
        let to_fps = |ms: f32| (1000.0 / ms.max(0.001)).round() as u32;
        // The 1% low: the frame rate of the 99th percentile frame time.
        let low = times[(times.len() - 1) / 100];
        FpsReading {
            fps,
            min: to_fps(times[0]),
            low: to_fps(low),
        }
    }
    pub fn reading(&self) -> FpsReading {
        self.shown
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Clicks of one button in the last second.
#[derive(Default)]
pub struct Cps {
    clicks: VecDeque<f64>,
}
impl Cps {
    pub fn click(&mut self, now: f64) {
        self.clicks.push_back(now);
        self.forget(now);
    }
    fn forget(&mut self, now: f64) {
        while self.clicks.front().is_some_and(|&t| now - t >= 1.0) {
            self.clicks.pop_front();
        }
    }
    pub fn per_second(&mut self, now: f64) -> usize {
        self.forget(now);
        self.clicks.len()
    }
}
/// Two players sharing a window (`splitscreen_two`): halves this way.
pub const SPLIT_TWO: [&str; 3] = ["Auto", "Side by side", "Top and bottom"];
/// Three players sharing a window (`splitscreen_three`).
pub const SPLIT_THREE: [&str; 3] = ["One wide on top", "One tall on the left", "Side by side"];

/// The settings the Extras page shows, one per row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Zoom,
    ZoomKey,
    ZoomLevel,
    ZoomSmooth,
    ZoomSensitivity,
    Fullbright,
    DynamicLights,
    OwnNameTag,
    HideBlockParticles,
    AutoReconnect,
    UiSoundReserve,
    /// The Music... page on Music & Sounds (`Music page`).
    MusicPage,
    MouseTweaks,
    MouseTweaksWheel,
    Sort,
    SortKey,
    /// A new chat line slides in and fades in (`Chat::layout`).
    ChatAnimation,
    /// The coloured bar at the left of a chat line.
    ChatIndicator,
    /// Not on the Extras page: Ferrite Settings shows No AI, its AI Agent page Agent Control.
    NoAi,
    AgentControl,
    /// On the AI Agent page, next to Agent Control: the F3 recording shortcuts.
    ReproKeys,
    /// On the Splitscreen settings page.
    Splitscreen,
    WheelCyclesSettings,
    /// The Select Resource Packs screen's Add button (Modrinth).
    PackBrowser,
    Pregen,
    /// Shown only while cosmetics are enabled (`ferrite_cosmetics::enabled`).
    CosmeticsMine,
    CosmeticsOthers,
    CosmeticsHideFx,
    CosmeticsSolo,
    FerriteMarks,
    FerriteMe,
    CustomSkin,
    CustomSkinSlim,
    VeinMiner,
    VeinMinerSneak,
    VeinMinerTool,
    VeinMinerMaxBlocks,
    VeinMinerMergeDrops,
    VeinMinerDamageTool,
    VeinMinerPreventBreak,
    TreeHarvester,
    TreeHarvesterSneak,
    TreeHarvesterAxe,
    TreeHarvesterFindBottom,
    TreeHarvesterIgnorePlayerMade,
    TreeHarvesterLeafDecay,
    TreeHarvesterReplant,
    TreeHarvesterMaxLogs,
    TreeHarvesterDamageAxe,
    TreeHarvesterPreventBreak,

 

    Pvp(crate::pvp::Opt),
}
/// The Extras page: headers (language keys) and items.
pub fn rows() -> Vec<Result<Item, &'static str>> {
    use Item::*;
    // Fullbright, Dynamic lights and Hide block-break particles change the picture: they
    // are on the graphics screen's Quality page (`graphics_ui::rows`), not here.
    vec![
        Err("ferrite.extras.header.third_person"),
        Ok(OwnNameTag),
        Err("ferrite.extras.header.inventory"),
        Ok(MouseTweaks),
        Ok(MouseTweaksWheel),
        Ok(Sort),
        Ok(SortKey),
        Err("ferrite.extras.header.chat"),
        Ok(ChatAnimation),
        Ok(ChatIndicator),
        Err("ferrite.extras.header.world"),
        Ok(Pregen),
        Err("ferrite.extras.header.multiplayer"),
        Ok(AutoReconnect),
        Err("ferrite.extras.header.menus"),
        Ok(WheelCyclesSettings),
        Err("ferrite.extras.header.skin"),
        Ok(CustomSkin),
        Ok(CustomSkinSlim),
        Err("ferrite.extras.header.veinminer"),
        Ok(VeinMiner),
        Ok(VeinMinerSneak),
        Ok(VeinMinerTool),
        Ok(VeinMinerMaxBlocks),
        Ok(VeinMinerMergeDrops),
        Ok(VeinMinerDamageTool),
        Ok(VeinMinerPreventBreak),
        Err("ferrite.extras.header.tree_harvester"),
        Ok(TreeHarvester),
        Ok(TreeHarvesterSneak),
        Ok(TreeHarvesterAxe),
        Ok(TreeHarvesterFindBottom),
        Ok(TreeHarvesterIgnorePlayerMade),
        Ok(TreeHarvesterLeafDecay),
        Ok(TreeHarvesterReplant),
        Ok(TreeHarvesterMaxLogs),
        Ok(TreeHarvesterDamageAxe),
        Ok(TreeHarvesterPreventBreak),
    ]
}
impl Item {
    /// The language key of the caption (`ferrite.*`, assets/ferrite/lang).
    pub fn caption_key(self) -> &'static str {
        match self {
            Item::Zoom => "ferrite.extras.zoom",
            Item::ZoomKey => "ferrite.extras.zoom_key",
            Item::ZoomLevel => "ferrite.extras.zoom_level",
            Item::ZoomSmooth => "ferrite.extras.zoom_smooth",
            Item::ZoomSensitivity => "ferrite.extras.zoom_sensitivity",
            Item::Fullbright => "ferrite.extras.fullbright",
            Item::DynamicLights => "ferrite.extras.dynamic_lights",
            Item::OwnNameTag => "ferrite.extras.own_name_tag",
            Item::HideBlockParticles => "ferrite.extras.hide_block_particles",
            Item::AutoReconnect => "ferrite.extras.auto_reconnect",
            Item::UiSoundReserve => "ferrite.extras.ui_sound_reserve",
            Item::MusicPage => "ferrite.extras.music_page",
            Item::MouseTweaks => "ferrite.extras.mouse_tweaks",
            Item::MouseTweaksWheel => "ferrite.extras.mouse_tweaks_wheel",
            Item::Sort => "ferrite.extras.sort",
            Item::SortKey => "ferrite.extras.sort_key",
            Item::NoAi => "ferrite.extras.no_ai",
            Item::AgentControl => "ferrite.extras.agent_control",
            Item::ReproKeys => "ferrite.extras.repro_keys",
            Item::Splitscreen => "ferrite.extras.splitscreen",
            Item::ChatAnimation => "ferrite.extras.chat_animation",
            Item::ChatIndicator => "ferrite.extras.chat_indicator",
            Item::WheelCyclesSettings => "ferrite.extras.wheel_cycles_settings",

 

            Item::Pregen => "ferrite.extras.pregen",
            Item::CosmeticsMine => "ferrite.extras.cosmetics_mine",
            Item::CosmeticsOthers => "ferrite.extras.cosmetics_others",
            Item::CosmeticsHideFx => "ferrite.extras.cosmetics_hide_fx",
            Item::CosmeticsSolo => "ferrite.extras.cosmetics_solo",
            Item::FerriteMarks => "ferrite.extras.ferrite_marks",
            Item::FerriteMe => "ferrite.extras.ferrite_me",
            Item::PackBrowser => "ferrite.extras.pack_browser",
            Item::CustomSkin => "ferrite.extras.custom_skin",
            Item::CustomSkinSlim => "ferrite.extras.custom_skin_slim",
            Item::VeinMiner => "ferrite.extras.veinminer",
            Item::VeinMinerSneak => "ferrite.extras.veinminer_sneak",
            Item::VeinMinerTool => "ferrite.extras.veinminer_tool",
            Item::VeinMinerMaxBlocks => "ferrite.extras.veinminer_max_blocks",
            Item::VeinMinerMergeDrops => "ferrite.extras.veinminer_merge_drops",
            Item::VeinMinerDamageTool => "ferrite.extras.veinminer_damage_tool",
            Item::VeinMinerPreventBreak => "ferrite.extras.veinminer_prevent_break",
            Item::TreeHarvester => "ferrite.extras.tree_harvester",
            Item::TreeHarvesterSneak => "ferrite.extras.tree_harvester_sneak",
            Item::TreeHarvesterAxe => "ferrite.extras.tree_harvester_axe",
            Item::TreeHarvesterFindBottom => "ferrite.extras.tree_harvester_find_bottom",
            Item::TreeHarvesterIgnorePlayerMade => "ferrite.extras.tree_harvester_ignore_player_made",
            Item::TreeHarvesterLeafDecay => "ferrite.extras.tree_harvester_leaf_decay",
            Item::TreeHarvesterReplant => "ferrite.extras.tree_harvester_replant",
            Item::TreeHarvesterMaxLogs => "ferrite.extras.tree_harvester_max_logs",
            Item::TreeHarvesterDamageAxe => "ferrite.extras.tree_harvester_damage_axe",
            Item::TreeHarvesterPreventBreak => "ferrite.extras.tree_harvester_prevent_break",
            Item::Pvp(o) => o.caption_key(),
        }
    }
    /// The language key of the description shown as the row's tooltip.
    pub fn description_key(self) -> &'static str {
        match self {
            Item::Zoom => "ferrite.extras.zoom.tooltip",
            Item::ZoomKey => "ferrite.extras.zoom_key.tooltip",
            Item::ZoomLevel => "ferrite.extras.zoom_level.tooltip",
            Item::ZoomSmooth => "ferrite.extras.zoom_smooth.tooltip",
            Item::ZoomSensitivity => "ferrite.extras.zoom_sensitivity.tooltip",
            Item::Fullbright => "ferrite.extras.fullbright.tooltip",
            Item::DynamicLights => "ferrite.extras.dynamic_lights.tooltip",
            Item::OwnNameTag => "ferrite.extras.own_name_tag.tooltip",
            Item::HideBlockParticles => "ferrite.extras.hide_block_particles.tooltip",
            Item::AutoReconnect => "ferrite.extras.auto_reconnect.tooltip",
            Item::UiSoundReserve => "ferrite.extras.ui_sound_reserve.tooltip",
            Item::MusicPage => "ferrite.extras.music_page.tooltip",
            Item::MouseTweaks => "ferrite.extras.mouse_tweaks.tooltip",
            Item::MouseTweaksWheel => "ferrite.extras.mouse_tweaks_wheel.tooltip",
            Item::Sort => "ferrite.extras.sort.tooltip",
            Item::SortKey => "ferrite.extras.sort_key.tooltip",
            Item::NoAi => "ferrite.extras.no_ai.tooltip",
            Item::AgentControl => "ferrite.extras.agent_control.tooltip",
            Item::ReproKeys => "ferrite.extras.repro_keys.tooltip",
            Item::Splitscreen => "ferrite.extras.splitscreen.tooltip",
            Item::ChatAnimation => "ferrite.extras.chat_animation.tooltip",
            Item::ChatIndicator => "ferrite.extras.chat_indicator.tooltip",
            Item::WheelCyclesSettings => "ferrite.extras.wheel_cycles_list_settings.tooltip",

 

            Item::Pregen => "ferrite.extras.pregen.tooltip",
            Item::CosmeticsMine => "ferrite.extras.cosmetics_mine.tooltip",
            Item::CosmeticsOthers => "ferrite.extras.cosmetics_others.tooltip",
            Item::CosmeticsHideFx => "ferrite.extras.cosmetics_hide_fx.tooltip",
            Item::CosmeticsSolo => "ferrite.extras.cosmetics_solo.tooltip",
            Item::FerriteMarks => "ferrite.extras.ferrite_marks.tooltip",
            Item::FerriteMe => "ferrite.extras.ferrite_me.tooltip",
            Item::PackBrowser => "ferrite.extras.pack_browser.tooltip",
            Item::CustomSkin => "ferrite.extras.custom_skin.tooltip",
            Item::CustomSkinSlim => "ferrite.extras.custom_skin_slim.tooltip",
            Item::VeinMiner => "ferrite.extras.veinminer.tooltip",
            Item::VeinMinerSneak => "ferrite.extras.veinminer_sneak.tooltip",
            Item::VeinMinerTool => "ferrite.extras.veinminer_tool.tooltip",
            Item::VeinMinerMaxBlocks => "ferrite.extras.veinminer_max_blocks.tooltip",
            Item::VeinMinerMergeDrops => "ferrite.extras.veinminer_merge_drops.tooltip",
            Item::VeinMinerDamageTool => "ferrite.extras.veinminer_damage_tool.tooltip",
            Item::VeinMinerPreventBreak => "ferrite.extras.veinminer_prevent_break.tooltip",
            Item::TreeHarvester => "ferrite.extras.tree_harvester.tooltip",
            Item::TreeHarvesterSneak => "ferrite.extras.tree_harvester_sneak.tooltip",
            Item::TreeHarvesterAxe => "ferrite.extras.tree_harvester_axe.tooltip",
            Item::TreeHarvesterFindBottom => "ferrite.extras.tree_harvester_find_bottom.tooltip",
            Item::TreeHarvesterIgnorePlayerMade => "ferrite.extras.tree_harvester_ignore_player_made.tooltip",
            Item::TreeHarvesterLeafDecay => "ferrite.extras.tree_harvester_leaf_decay.tooltip",
            Item::TreeHarvesterReplant => "ferrite.extras.tree_harvester_replant.tooltip",
            Item::TreeHarvesterMaxLogs => "ferrite.extras.tree_harvester_max_logs.tooltip",
            Item::TreeHarvesterDamageAxe => "ferrite.extras.tree_harvester_damage_axe.tooltip",
            Item::TreeHarvesterPreventBreak => "ferrite.extras.tree_harvester_prevent_break.tooltip",
            Item::Pvp(o) => o.description_key(),
        }
    }
    /// The caption in the current language (English when the key is missing).
    pub fn caption_text(self) -> String {
        crate::lang::get_or(self.caption_key(), self.caption())
    }
    /// The description in the current language (English when the key is missing).
    pub fn description_text(self) -> String {
        crate::lang::get_or(self.description_key(), self.description())
    }
    /// The English caption: the fallback of [`Item::caption_text`], and the text of
    /// `ferrite.extras.*` in en_us.json.
    pub fn caption(self) -> &'static str {
        match self {
            Item::Zoom => "Zoom",
            Item::ZoomKey => "Zoom key",
            Item::ZoomLevel => "Zoom level",
            Item::ZoomSmooth => "Smooth zoom",
            Item::ZoomSensitivity => "Zoom sensitivity",
            Item::Fullbright => "Fullbright",
            Item::DynamicLights => "Dynamic lights",
            Item::OwnNameTag => "Own name tag",
            Item::HideBlockParticles => "Hide block-break particles",
            Item::AutoReconnect => "Auto-reconnect",
            Item::UiSoundReserve => "Keep channels for UI sounds",
            Item::MusicPage => "Music page",
            Item::MouseTweaks => "Mouse Tweaks controls",
            Item::MouseTweaksWheel => "Scroll wheel moves items",
            Item::Sort => "Sort buttons",
            Item::SortKey => "Sort key",
            Item::ChatAnimation => "Smooth chat",
            Item::ChatIndicator => "Message indicator",
            Item::NoAi => "No AI",
            Item::AgentControl => "Agent Control",
            Item::ReproKeys => "Recording shortcuts",
            Item::Splitscreen => "Splitscreen",
            Item::WheelCyclesSettings => "Scroll wheel changes settings",

 

            Item::Pregen => "Chunk pregeneration",
            Item::CosmeticsMine => "My cosmetics",
            Item::CosmeticsOthers => "Other players' cosmetics",
            Item::CosmeticsHideFx => "Hide other players' trails and auras",
            Item::CosmeticsSolo => "In single player",
            Item::FerriteMarks => "Ferrite logos",
            Item::FerriteMe => "Show me as Ferrite",
            Item::PackBrowser => "Resource pack browser",
            Item::CustomSkin => "Custom skin (assets/skins/<username>.png)",
            Item::CustomSkinSlim => "Slim arms model",
            Item::VeinMiner => "VeinMiner",
            Item::VeinMinerSneak => "VeinMiner requires sneak",
            Item::VeinMinerTool => "VeinMiner requires matching tool",
            Item::VeinMinerMaxBlocks => "VeinMiner max blocks",
            Item::VeinMinerMergeDrops => "VeinMiner merge drops at origin",
            Item::VeinMinerPreventBreak => "VeinMiner protect tool at 1 durability",
            Item::TreeHarvester => "Tree Harvester",
            Item::TreeHarvesterSneak => "Tree Harvester requires sneak",
            Item::TreeHarvesterAxe => "Tree Harvester requires axe",
            Item::TreeHarvesterFindBottom => "Auto-find trunk base",
            Item::TreeHarvesterIgnorePlayerMade => "Protect player-built logs",
            Item::TreeHarvesterLeafDecay => "Fast leaf decay",
            Item::TreeHarvesterReplant => "Auto-replant sapling",
            Item::TreeHarvesterMaxLogs => "Tree Harvester max logs",
            Item::TreeHarvesterPreventBreak => "Tree Harvester protect axe at 1 durability",
            Item::VeinMinerDamageTool => "Update item durability",
            Item::TreeHarvesterDamageAxe => "Update item durability",
            Item::Pvp(o) => o.caption(),
        }
    }
    /// The switch this setting belongs to: it does nothing while that is off.
    pub fn parent(self) -> Option<Item> {
        use Item::*;
        Some(match self {
            UiSoundReserve => return None,
            ZoomKey | ZoomLevel | ZoomSmooth | ZoomSensitivity => Zoom,
            MouseTweaksWheel => MouseTweaks,
            SortKey => Sort,

 

            Pvp(o) => return o.parent().map(Pvp),
            ChatIndicator => ChatAnimation,
            CustomSkinSlim => CustomSkin,
            VeinMinerSneak | VeinMinerTool | VeinMinerMaxBlocks | VeinMinerMergeDrops | VeinMinerDamageTool | VeinMinerPreventBreak => VeinMiner,
            TreeHarvesterSneak | TreeHarvesterAxe | TreeHarvesterFindBottom | TreeHarvesterIgnorePlayerMade | TreeHarvesterLeafDecay | TreeHarvesterReplant | TreeHarvesterMaxLogs | TreeHarvesterDamageAxe | TreeHarvesterPreventBreak => TreeHarvester,
            Zoom | Fullbright | DynamicLights | OwnNameTag | HideBlockParticles | MouseTweaks | Sort
            | AutoReconnect | NoAi | AgentControl | ReproKeys | Splitscreen | ChatAnimation
            | WheelCyclesSettings | MusicPage | PackBrowser | CosmeticsMine | CosmeticsOthers
            | CosmeticsHideFx | CosmeticsSolo | FerriteMarks | FerriteMe
            | Pregen | CustomSkin | VeinMiner | TreeHarvester => {
                return None;
            }
        })
    }
    /// The English description: the fallback of [`Item::description_text`].
    pub fn description(self) -> &'static str {
        match self {
            Item::Zoom => "Hold the zoom key to magnify the view.",
            Item::ZoomKey => "Hold to zoom. Click, then press a key or mouse button; Escape unbinds it.",
            Item::ZoomLevel => "Magnification while the zoom key is held (2x to 10x).",
            Item::ZoomSmooth => "Ease smoothly into and out of zoom instead of snapping.",
            Item::ZoomSensitivity => "Slow down mouse turning proportionally while zoomed.",
            Item::Pregen => {
                "Enables /pregen in your single-player and LAN worlds. With cheats enabled, use /pregen start to generate an area before exploring it. Does not enable the command on servers you join."
            }
            Item::Fullbright => "Show blocks and entities at full light, even in dark areas.",
            Item::DynamicLights => {
                "Torches and other light sources held, dropped or on fire light the blocks around them."
            }
            Item::OwnNameTag => {
                "Shows your name above your head in third person, as other players see it. Hidden when the server hides your team's names or you're invisible."
            }
            Item::HideBlockParticles => {
                "Hides the debris particles that burst from a broken block and crumble off the one you mine. Other particles stay."
            }
            Item::AutoReconnect => {
                "Rejoins a server after a lost connection or a restart, never after a kick or ban."
            }
            Item::UiSoundReserve => {
                "Sounds in the world leave 16 of the 247 sound channels free, so a flood of them (a big explosion) can't silence menu clicks."
            }
            Item::MusicPage => {
                "Music & Sounds gets a Music... page: play any built-in track now, or turn one off so the game stops picking it. Nothing changes until you turn a track off."
            }
            Item::MouseTweaks => {
                "Right-drag places one per slot, left-drag gathers the held item, Shift + left-drag moves every slot."
            }
            Item::MouseTweaksWheel => {
                "Down sends one item of the slot to the other side, up brings one back."
            }
            Item::Sort => {
                "Sorts the inventory, chests, barrels, ender chests and shulker boxes in creative tab order, merging stacks."
            }
            Item::SortKey => {
                "Sorts the part under the cursor. Click, then press a key; Escape unbinds it."
            }
            Item::ChatAnimation => {
                "A new chat line slides in from the left while it fades in, instead of appearing whole."
            }
            Item::ChatIndicator => "The coloured bar at the left of a chat line.",
            Item::NoAi => {
                "Hides and turns off every AI feature: agent control, ferrite-ctl and the MCP servers. The launcher's switch too."
            }
            Item::Splitscreen => {
                "In a world, another controller can join as a new player: press A when it asks, then pick a profile and where to play."
            }
            Item::AgentControl => {
                "Your own AI agent can play this game through ferrite-ctl or an MCP client, on this computer only."
            }
            Item::ReproKeys => {
                "F3+R starts or stops a repro recording and F3+E writes its bundle. Off by default: a recording copies the world."
            }
            Item::CosmeticsMine => {
                "Hidden: every Ferrite player sees you without your cosmetics, you included. The same switch as the launcher's Wardrobe."
            }
            Item::CosmeticsOthers => {
                "What other Ferrite players wear: everything, only their name tag styles, or nothing. Hidden unless you own cosmetics, until you choose. Hidden, the game never asks what they wear."
            }
            Item::CosmeticsHideFx => {
                "Other players' trails and auras stay hidden; their other cosmetics still show. Off by default."
            }
            Item::CosmeticsSolo => {
                "Show your cosmetics and your name tag's badge in your single-player worlds too (your name tag with Own name tag). Off: only on servers."
            }
            Item::FerriteMarks => {
                "Show the Ferrite logo next to Ferrite players: a small logo before the names of other players who use Ferrite, above their heads and in the player list. Only Ferrite players see it: servers receive nothing."
            }
            Item::FerriteMe => {
                "Show me as a Ferrite player: other Ferrite players see the logo by your name. On, the service answers anyone who asks about you that you played Ferrite in the last 3 hours; off, it never reports you."
            }
            Item::Pvp(o) => o.description(),
            Item::WheelCyclesSettings => {
                "The scroll wheel over a button in the settings changes its value, as in vanilla. Off, the wheel only scrolls the list."
            }
            Item::PackBrowser => {
                "Select Resource Packs gets an Add button that searches Modrinth and installs a pack into your packs folder. Off, the game never contacts Modrinth."
            }
            Item::CustomSkin => "Uses assets/skins/<username>.png as your player skin in singleplayer, LAN, and offline mode.",
            Item::CustomSkinSlim => "Uses the 3-pixel slim arm model for your custom skin.",
            Item::VeinMiner => "Mines connected ore veins in one break when enabled.",
            Item::VeinMinerSneak => "Only triggers VeinMiner while sneaking.",
            Item::VeinMinerTool => "Requires the proper harvest tool for the vein.",
            Item::VeinMinerMaxBlocks => "Maximum connected blocks mined in one vein (16 to 256).",
            Item::VeinMinerMergeDrops => "Teleports all vein drops to the first mined block.",
            Item::VeinMinerDamageTool => "Consumes tool durability for each extra ore mined. Off: whole vein costs 1 durability.",
            Item::VeinMinerPreventBreak => "Stops vein-mining when your tool reaches 1 durability.",
            Item::TreeHarvester => "Fells entire natural trees when chopping a log.",
            Item::TreeHarvesterSneak => "Only triggers Tree Harvester while sneaking.",
            Item::TreeHarvesterAxe => "Requires holding an axe to fell trees.",
            Item::TreeHarvesterFindBottom => "Walks down to the lowest trunk block even if you chop mid-trunk.",
            Item::TreeHarvesterIgnorePlayerMade => "Requires natural non-persistent leaves attached so wooden houses are never chopped.",
            Item::TreeHarvesterLeafDecay => "Clears connected species leaves when a tree is felled.",
            Item::TreeHarvesterReplant => "Automatically replants a matching sapling or fungus at the trunk base.",
            Item::TreeHarvesterMaxLogs => "Maximum logs felled in a single tree (32 to 256).",
            Item::TreeHarvesterDamageAxe => "Consumes axe durability for each extra log felled. Off: whole tree costs 1 durability.",
            Item::TreeHarvesterPreventBreak => "Stops chopping when your axe reaches 1 durability.",
        }
    }
    /// The frame-time cost the main switch of an extra shows.
    pub fn cost(self) -> Option<crate::graphics_style::Cost> {
        use crate::graphics_style::Cost;
        match self {
            Item::Fullbright => Some(Cost::None),
            Item::UiSoundReserve => Some(Cost::None),
            Item::MusicPage => Some(Cost::None),
            Item::DynamicLights => Some(Cost::Low),
            Item::ChatAnimation => Some(Cost::None),
            Item::OwnNameTag
            | Item::HideBlockParticles
            | Item::AutoReconnect
            | Item::MouseTweaks
            | Item::Sort
            | Item::Splitscreen
            | Item::WheelCyclesSettings
            | Item::PackBrowser => Some(Cost::None),
            Item::CosmeticsMine
            | Item::CosmeticsOthers
            | Item::CosmeticsHideFx
            | Item::CosmeticsSolo
            | Item::FerriteMarks
            | Item::FerriteMe => Some(Cost::Low),
            _ => None,
        }
    }
    /// On/off items and their value.
    pub fn switch(self, e: &Extras) -> Option<bool> {
        Some(match self {
            Item::Zoom => e.zoom,
            Item::ZoomSmooth => e.zoom_smooth,
            Item::ZoomSensitivity => e.zoom_sensitivity,
            Item::Fullbright => e.fullbright,
            Item::DynamicLights => e.dynamic_lights,
            Item::OwnNameTag => e.own_name_tag,
            Item::HideBlockParticles => e.hide_block_particles,
            Item::AutoReconnect => e.auto_reconnect,
            Item::UiSoundReserve => e.ui_sound_reserve,
            Item::MusicPage => e.music_page,
            Item::MouseTweaks => e.mouse_tweaks,
            Item::MouseTweaksWheel => e.mouse_tweaks_wheel,
            Item::Sort => e.sort,
            Item::ChatAnimation => e.chat_animation,
            Item::ChatIndicator => e.chat_indicator,
            Item::NoAi => e.no_ai,
            Item::AgentControl => e.agent_control,
            Item::ReproKeys => e.repro_keys,
            Item::Splitscreen => e.splitscreen,
            Item::WheelCyclesSettings => e.wheel_cycles_settings,

 

            Item::Pregen => e.pregen,
            Item::CustomSkin => e.custom_skin,
            Item::CustomSkinSlim => e.custom_skin_slim,
            Item::VeinMiner => e.veinminer.enabled,
            Item::VeinMinerSneak => e.veinminer.must_sneak,
            Item::VeinMinerTool => e.veinminer.require_correct_tool,
            Item::VeinMinerMergeDrops => e.veinminer.merge_drops,
            Item::VeinMinerDamageTool => e.veinminer.damage_tool,
            Item::VeinMinerPreventBreak => e.veinminer.prevent_tool_break,
            Item::TreeHarvester => e.tree_harvester.enabled,
            Item::TreeHarvesterSneak => e.tree_harvester.must_sneak,
            Item::TreeHarvesterAxe => e.tree_harvester.must_hold_axe,
            Item::TreeHarvesterFindBottom => e.tree_harvester.auto_find_bottom,
            Item::TreeHarvesterIgnorePlayerMade => e.tree_harvester.ignore_player_made,
            Item::TreeHarvesterLeafDecay => e.tree_harvester.fast_leaf_decay,
            Item::TreeHarvesterReplant => e.tree_harvester.replace_sapling,
            Item::TreeHarvesterDamageAxe => e.tree_harvester.damage_axe,
            Item::TreeHarvesterPreventBreak => e.tree_harvester.prevent_axe_break,
            Item::CosmeticsHideFx => e.cosmetics_hide_fx,
            Item::CosmeticsSolo => e.cosmetics_solo,
            Item::FerriteMarks => e.ferrite_marks,
            Item::FerriteMe => e.ferrite_listed,
            Item::Pvp(o) => return o.switch(&e.pvp),
            _ => return None,
        })
    }
    /// The value of the other items, as their button shows it.
    pub fn value(self, e: &Extras) -> String {
        match self {

 

            Item::ZoomLevel => format!("{}x", e.zoom_level),
            Item::VeinMinerMaxBlocks => format!("{}", e.veinminer.max_blocks),
            Item::TreeHarvesterMaxLogs => format!("{}", e.tree_harvester.max_logs),
            Item::ZoomKey => crate::keybinds::display_name(&e.zoom_key).plain(),
            Item::SortKey => crate::keybinds::display_name(&e.sort_key).plain(),
            Item::Pvp(o) if o.switch(&e.pvp).is_none() => o.value(&e.pvp).unwrap_or_default(),
            Item::CosmeticsMine => match e.cosmetics_mine {
                true => crate::lang::get_or("ferrite.extras.cosmetics.shown", "Shown"),
                false => crate::lang::get_or("ferrite.extras.cosmetics.hidden", "Hidden"),
            },
            Item::CosmeticsOthers => {
                use ferrite_cosmetics::prefs::Others;
                match e.effective_others() {
                    Others::Shown => crate::lang::get_or("ferrite.extras.cosmetics.shown", "Shown"),
                    Others::NameTags => {
                        crate::lang::get_or("ferrite.extras.cosmetics.name_tags", "Name tags only")
                    }
                    Others::Hidden => {
                        crate::lang::get_or("ferrite.extras.cosmetics.hidden", "Hidden")
                    }
                }
            }
            other => match other.switch(e) {
                Some(true) => crate::lang::get_or("On", "On"),
                _ => crate::lang::get_or("Off", "Off"),
            },
        }
    }
    /// A click (`back` for the right button: it turns the three-way cosmetics button the other
    /// way; every other item left is a switch, so both flip it). The sort key binds instead.
    pub fn cycle(self, e: &mut Extras, back: bool) {
        match self {
            Item::Zoom => e.zoom = !e.zoom,
            Item::ZoomLevel => {
                e.zoom_level = if back {
                    if e.zoom_level <= 2 { 10 } else { e.zoom_level - 1 }
                } else if e.zoom_level >= 10 {
                    2
                } else {
                    e.zoom_level + 1
                };
            }
            Item::ZoomSmooth => e.zoom_smooth = !e.zoom_smooth,
            Item::ZoomSensitivity => e.zoom_sensitivity = !e.zoom_sensitivity,
            Item::ZoomKey => {}
            Item::Fullbright => e.fullbright = !e.fullbright,
            Item::DynamicLights => e.dynamic_lights = !e.dynamic_lights,
            Item::OwnNameTag => e.own_name_tag = !e.own_name_tag,
            Item::HideBlockParticles => e.hide_block_particles = !e.hide_block_particles,
            Item::AutoReconnect => e.auto_reconnect = !e.auto_reconnect,
            Item::UiSoundReserve => e.ui_sound_reserve = !e.ui_sound_reserve,
            Item::MusicPage => e.music_page = !e.music_page,
            Item::MouseTweaks => e.mouse_tweaks = !e.mouse_tweaks,
            Item::MouseTweaksWheel => e.mouse_tweaks_wheel = !e.mouse_tweaks_wheel,
            Item::Sort => e.sort = !e.sort,
            Item::ChatAnimation => e.chat_animation = !e.chat_animation,
            Item::ChatIndicator => e.chat_indicator = !e.chat_indicator,
            Item::NoAi => e.no_ai = !e.no_ai,
            Item::AgentControl => e.agent_control = !e.agent_control,
            Item::ReproKeys => e.repro_keys = !e.repro_keys,
            Item::Splitscreen => e.splitscreen = !e.splitscreen,
            Item::WheelCyclesSettings => e.wheel_cycles_settings = !e.wheel_cycles_settings,
            Item::PackBrowser => e.pack_browser = !e.pack_browser,
            Item::Pregen => e.pregen = !e.pregen,
            Item::CustomSkin => e.custom_skin = !e.custom_skin,
            Item::CustomSkinSlim => e.custom_skin_slim = !e.custom_skin_slim,
            Item::VeinMiner => e.veinminer.enabled = !e.veinminer.enabled,
            Item::VeinMinerSneak => e.veinminer.must_sneak = !e.veinminer.must_sneak,
            Item::VeinMinerTool => e.veinminer.require_correct_tool = !e.veinminer.require_correct_tool,
            Item::VeinMinerMaxBlocks => { let steps = [16, 32, 64, 128, 256]; let idx = steps.iter().position(|&v| v >= e.veinminer.max_blocks).unwrap_or(2); let next = if back { (idx + steps.len() - 1) % steps.len() } else { (idx + 1) % steps.len() }; e.veinminer.max_blocks = steps[next]; }
            Item::VeinMinerMergeDrops => e.veinminer.merge_drops = !e.veinminer.merge_drops,
            Item::VeinMinerDamageTool => e.veinminer.damage_tool = !e.veinminer.damage_tool,
            Item::VeinMinerPreventBreak => e.veinminer.prevent_tool_break = !e.veinminer.prevent_tool_break,
            Item::TreeHarvester => e.tree_harvester.enabled = !e.tree_harvester.enabled,
            Item::TreeHarvesterSneak => e.tree_harvester.must_sneak = !e.tree_harvester.must_sneak,
            Item::TreeHarvesterAxe => e.tree_harvester.must_hold_axe = !e.tree_harvester.must_hold_axe,
            Item::TreeHarvesterFindBottom => e.tree_harvester.auto_find_bottom = !e.tree_harvester.auto_find_bottom,
            Item::TreeHarvesterIgnorePlayerMade => e.tree_harvester.ignore_player_made = !e.tree_harvester.ignore_player_made,
            Item::TreeHarvesterLeafDecay => e.tree_harvester.fast_leaf_decay = !e.tree_harvester.fast_leaf_decay,
            Item::TreeHarvesterReplant => e.tree_harvester.replace_sapling = !e.tree_harvester.replace_sapling,
            Item::TreeHarvesterMaxLogs => { let steps = [32, 64, 128, 256]; let idx = steps.iter().position(|&v| v >= e.tree_harvester.max_logs).unwrap_or(2); let next = if back { (idx + steps.len() - 1) % steps.len() } else { (idx + 1) % steps.len() }; e.tree_harvester.max_logs = steps[next]; }
            Item::TreeHarvesterDamageAxe => e.tree_harvester.damage_axe = !e.tree_harvester.damage_axe,
            Item::TreeHarvesterPreventBreak => e.tree_harvester.prevent_axe_break = !e.tree_harvester.prevent_axe_break,
            Item::CosmeticsMine => e.cosmetics_mine = !e.cosmetics_mine,
            Item::CosmeticsOthers => {
                // From what the button shows; the result is the player's choice from now on.
                let o = e.effective_others();
                e.cosmetics_others = Some(if back { o.next().next() } else { o.next() });
            }
            Item::CosmeticsHideFx => e.cosmetics_hide_fx = !e.cosmetics_hide_fx,
            Item::CosmeticsSolo => e.cosmetics_solo = !e.cosmetics_solo,
            Item::FerriteMarks => e.ferrite_marks = !e.ferrite_marks,
            Item::FerriteMe => e.ferrite_listed = !e.ferrite_listed,
            Item::Pvp(o) => o.cycle(&mut e.pvp, back),
            Item::SortKey => {}
        }
    }
    /// The key name the options screen waits on for a key item.
    pub fn key_name(self) -> Option<&'static str> {
        match self {
            Item::ZoomKey => Some(ZOOM_KEY),
            Item::SortKey => Some(SORT_KEY),
            Item::Pvp(crate::pvp::Opt::HudEditorKey) => Some(crate::pvp::HUD_EDITOR_KEY),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_players_cosmetics_cycle_three_ways_and_read_the_old_switch() {
        use ferrite_cosmetics::prefs::Others;
        let mut e = Extras {
            cosmetics_owner: true,
            ..Extras::default()
        };
        assert_eq!(
            (e.effective_others(), e.cosmetics_hide_fx, e.cosmetics_mine),
            (Others::Shown, false, true)
        );
        Item::CosmeticsOthers.cycle(&mut e, false);
        assert_eq!(e.cosmetics_others, Some(Others::NameTags));
        Item::CosmeticsOthers.cycle(&mut e, false);
        assert_eq!(e.cosmetics_others, Some(Others::Hidden));
        // The right button goes back.
        Item::CosmeticsOthers.cycle(&mut e, true);
        assert_eq!(e.cosmetics_others, Some(Others::NameTags));
        // Ownership is the service's, never written.
        assert_eq!(
            Extras::parse(&e.serialize()),
            Extras {
                cosmetics_owner: false,
                ..e.clone()
            }
        );
        // The launcher's Wardrobe writes the same lines.
        assert_eq!(
            ferrite_cosmetics::prefs::Prefs::parse(&e.serialize()).others,
            Some(Others::NameTags)
        );
        // Before this, the line was on or off.
        assert_eq!(
            Extras::parse("cosmeticsOthers:false").cosmetics_others,
            Some(Others::Hidden)
        );
    }

    #[test]
    fn others_cosmetics_are_off_for_a_player_who_owns_none_until_chosen() {
        use ferrite_cosmetics::prefs::Others;
        let mut e = Extras::default();
        // Nothing chosen, nothing owned: the button shows Hidden and no line is written.
        assert_eq!(e.effective_others(), Others::Hidden);
        assert_eq!(
            Item::CosmeticsOthers.value(&e),
            crate::lang::get_or("ferrite.extras.cosmetics.hidden", "Hidden")
        );
        assert!(!e.serialize().contains("cosmeticsOthers"));
        // The service says the account owns one: shown, still not a choice.
        e.cosmetics_owner = true;
        assert_eq!(e.effective_others(), Others::Shown);
        assert!(!e.serialize().contains("cosmeticsOthers"));
        // A non-owner pressing the button goes on from Hidden, and that choice is kept.
        e.cosmetics_owner = false;
        Item::CosmeticsOthers.cycle(&mut e, false);
        assert_eq!(e.cosmetics_others, Some(Others::Shown));
        let saved = Extras::parse(&e.serialize());
        assert_eq!(saved.effective_others(), Others::Shown);
        // An owner who chose Hidden keeps it.
        let hidden = Extras {
            cosmetics_owner: true,
            ..Extras::parse("cosmeticsOthers:hidden\n")
        };
        assert_eq!(hidden.effective_others(), Others::Hidden);
    }

    #[test]
    fn a_saved_wheel_setting_from_before_the_default_changed_is_dropped() {
        assert!(!Extras::parse("wheelCyclesSettings:true\n").wheel_cycles_settings);
        let on = Extras {
            wheel_cycles_settings: true,
            ..Extras::default()
        };
        assert!(Extras::parse(&on.serialize()).wheel_cycles_settings);
    }

    #[test]
    fn everything_is_off_by_default_and_round_trips() {
        let d = Extras::default();
        assert!(!d.fullbright && !d.dynamic_lights);
        assert!(!d.zoom && !d.fps && !d.keystrokes && !d.minimap && !d.auto_reconnect);
        assert!(!d.mouse_tweaks && !d.sort && !d.own_name_tag && !d.ui_sound_reserve);
        assert!(!d.hide_block_particles && !d.pregen);
        assert!(!d.music_page && d.music_off.is_empty());
        assert!(!d.wheel_cycles_settings);
        assert_eq!(Extras::parse(""), d);
        assert_eq!(Extras::parse(&d.serialize()), d);
        let mut e = d.clone();
        Item::Fullbright.cycle(&mut e, false);
        assert_eq!(Item::Fullbright.switch(&e), Some(true));
        Item::DynamicLights.cycle(&mut e, false);
        assert_eq!(Item::DynamicLights.switch(&e), Some(true));
        assert_eq!(Extras::parse(&e.serialize()), e);
        e.zoom = true;
        e.zoom_key = "key.keyboard.c".into();
        e.zoom_level = 6;
        e.fps_corner = Corner::BottomRight;
        e.keystrokes = true;
        e.keystrokes_cps = false;
        e.moved = vec!["fps_overlay".into(), "keystrokes".into()];
        e.minimap = true;
        e.minimap_size = 128;
        e.minimap_round = true;
        e.minimap_zoom = 0.5;
        e.minimap_rotate = true;
        e.minimap_corner = Corner::BottomLeft;
        e.auto_reconnect = true;
        Item::Pregen.cycle(&mut e, false);
        assert_eq!(Item::Pregen.switch(&e), Some(true));
        Item::OwnNameTag.cycle(&mut e, false);
        assert_eq!(Item::OwnNameTag.switch(&e), Some(true));
        assert_eq!(Item::HideBlockParticles.switch(&e), Some(false));
        Item::HideBlockParticles.cycle(&mut e, false);
        assert!(e.hide_block_particles);
        assert_eq!(Item::HideBlockParticles.switch(&e), Some(true));
        let only = Extras::parse("hideBlockParticles:true\n");
        assert!(only.hide_block_particles && !only.own_name_tag);
        e.mouse_tweaks = true;
        e.mouse_tweaks_wheel = false;
        e.sort = true;
        e.sort_key = "key.keyboard.r".into();
        e.chat_animation = true;
        e.chat_indicator = false;
        assert!(!e.splitscreen);
        Item::Splitscreen.cycle(&mut e, false);
        assert_eq!(Item::Splitscreen.switch(&e), Some(true));
        Item::WheelCyclesSettings.cycle(&mut e, false);
        assert_eq!(Item::WheelCyclesSettings.switch(&e), Some(true));
        e.music_off = vec![
            "minecraft:music/game/calm1".into(),
            "minecraft:music.menu".into(),
        ];
        assert!(!e.music_page);
        Item::MusicPage.cycle(&mut e, false);
        assert_eq!(Item::MusicPage.switch(&e), Some(true));
        assert_eq!(Extras::parse(&e.serialize()), e);
    }

    #[test]
    fn bad_lines_keep_defaults() {
        let e = Extras::parse("zoom:maybe\nzoomLevel:99\nfpsCorner:middle\nzoomKey:z\nnoise");
        assert!(!e.zoom);
        assert_eq!(e.zoom_level, 10);
        assert_eq!(e.fps_corner, Corner::TopLeft);
        assert_eq!(e.zoom_key, "key.keyboard.z");
    }

    #[test]
    fn a_mods_zoom_eases_like_the_spyglass() {
        // Camera.tickFov halves the distance to the target each tick.
        let mut camera = crate::camera::Camera::default();
        camera.tick(None, 1.0);
        for _ in 0..30 {
            camera.tick(None, 1.0);
        }
        let target = fov_target(1.0, 4.0);
        camera.tick(None, target);
        let first = camera.calculate_fov(1.0, 70, 1.0, None, Default::default(), false);
        assert!((first - 70.0 * 0.625).abs() < 1e-3, "{first}");
        for _ in 0..30 {
            camera.tick(None, target);
        }
        let settled = camera.calculate_fov(1.0, 70, 1.0, None, Default::default(), false);
        assert!((settled - 70.0 / 4.0).abs() < 1e-3, "{settled}");
        // Deeper than the 0.1 floor stops there, as vanilla clamps.
        for _ in 0..30 {
            camera.tick(None, fov_target(1.0, 20.0));
        }
        let floor = camera.calculate_fov(1.0, 70, 1.0, None, Default::default(), false);
        assert!((floor - 7.0).abs() < 1e-3, "{floor}");
    }

    #[test]
    fn fps_counter_reports_rate_minimum_and_low() {
        let mut c = FpsCounter::default();
        let mut t = 0.0;
        // Two seconds at 100 fps with one 50 ms hitch.
        for i in 0..200 {
            let ms = if i == 150 { 50.0 } else { 10.0 };
            t += f64::from(ms) / 1000.0;
            c.record(t, ms);
        }
        c.computed_at = f64::NEG_INFINITY;
        c.record(t + 0.01, 10.0);
        let r = c.reading();
        assert!((95..=101).contains(&r.fps), "{r:?}");
        assert_eq!(r.min, 20);
        assert_eq!(r.low, 100, "one frame in 200 is under the 1% mark");
        // Hitches beyond 1% of frames pull the 1% low down.
        let mut c = FpsCounter::default();
        let mut t = 0.0;
        for i in 0..100 {
            let ms = if i % 25 == 0 { 40.0 } else { 10.0 };
            t += f64::from(ms) / 1000.0;
            c.record(t, ms);
        }
        c.computed_at = f64::NEG_INFINITY;
        c.record(t, 10.0);
        assert_eq!(c.reading().low, 25);
    }

    #[test]
    fn old_frames_leave_the_window() {
        let mut c = FpsCounter::default();
        c.record(0.0, 100.0);
        for i in 1..=700 {
            c.record(f64::from(i) / 100.0, 10.0);
        }
        assert_eq!(c.reading().min, 100, "the 100 ms frame is 7 s old");
    }

    #[test]
    fn cps_counts_the_last_second() {
        let mut cps = Cps::default();
        for i in 0..10 {
            cps.click(f64::from(i) * 0.1);
        }
        assert_eq!(cps.per_second(0.95), 10);
        assert_eq!(cps.per_second(1.25), 7);
        assert_eq!(cps.per_second(3.0), 0);
    }

    #[test]
    fn items_cycle_through_their_values() {
        let mut e = Extras::default();
        Item::Sort.cycle(&mut e, true);
        assert_eq!(Item::Sort.value(&e), "On");
        // The minimap's old keys still parse, for the move to its mod.
        assert_eq!(
            Extras::parse("minimapSize:7\nminimapZoom:3").minimap_zoom,
            1.0
        );
        for item in rows().into_iter().flatten() {
            assert!(!item.caption().is_empty() && !item.description().is_empty());
        }
    }
}
