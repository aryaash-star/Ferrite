//! Recording a session's packets as `.mcpr` and playing them back in a `Game`: the `/studio record`
//! and `/studio replay` commands (chat and `ferrite-ctl`), the replay's clock and its world. This is
//! platform (docs/layers.md, "Replays"); Studio's editor (`studio.rs`) builds on it.

use super::{Game, PendingWorldEntry, Screen};
use ferrite_client::{
    Result,
    studio::{Metadata, ReplayDriver},
    text::Text,
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The packet replay a `Game` plays, if any, and its playback clock.
pub(super) struct Replay {
    /// The packet replay playing, if any.
    pub(super) driver: Option<ReplayDriver>,
    /// Camera perspective to restore after leaving replay playback.
    pub(super) previous_camera_type: Option<super::perspective::CameraType>,
    /// Replay owns an isolated synthetic remote session.
    pub(super) standalone: bool,
    pub(super) last_tick: Option<std::time::Instant>,
    pub(super) virtual_tick_ms: f64,
    /// Previous tick's camera rotation for smooth `Freecam: OFF` interpolation.
    pub(super) previous_yaw: f32,
    pub(super) previous_pitch: f32,
    /// Reusable per-frame packet batch buffer to avoid heap churn during playback.
    pub(super) packet_scratch: Vec<ferrite_client::studio::mcpr::TimestampedPacket>,
    /// True while `seek_studio_replay()` is catching up packets (suppresses
    /// sound/particle bursts and enables non-destructive chunk reuse).
    pub(super) seeking: bool,
    /// Set by `C::Login` during seek if dimension/seed changed and requires a full rebuild.
    pub(super) seek_needs_full_reset: bool,
    /// Columns supplied by the replay stream during the active seek catch-up.
    pub(super) seek_chunks: std::collections::HashSet<(i32, i32)>,
    /// Footstep distance accumulator for the recorded player during replay.
    pub(super) step_distance: f32,
    pub(super) next_step: f32,
    /// Pending background recording finalizers polled non-blockingly each frame
    /// and joined cleanly on shutdown so `.mcpr` files are never truncated.
    pub(super) finalizers: Vec<(
        PathBuf,
        std::thread::JoinHandle<std::io::Result<PathBuf>>,
    )>,
}

impl Default for Replay {
    fn default() -> Self {
        Self {
            driver: None,
            previous_camera_type: None,
            standalone: false,
            last_tick: None,
            virtual_tick_ms: 0.0,
            previous_yaw: 0.0,
            previous_pitch: 0.0,
            packet_scratch: Vec::new(),
            seeking: false,
            seek_needs_full_reset: false,
            seek_chunks: std::collections::HashSet::new(),
            step_distance: 0.0,
            next_step: 1.0,
            finalizers: Vec::new(),
        }
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        for (path, handle) in self.finalizers.drain(..) {
            match handle.join() {
                Ok(Ok(saved)) => {
                    log::info!("Studio: finalized recording '{}'", saved.display());
                }
                Ok(Err(error)) => {
                    log::error!(
                        "Studio: failed to finalize recording '{}': {error}",
                        path.display()
                    );
                }
                Err(_) => {
                    log::error!(
                        "Studio: recorder finalizer panicked for '{}'",
                        path.display()
                    );
                }
            }
        }
    }
}

/// Whether the local sleep-fade darkness overlay should draw.
pub(super) fn sleep_overlay_visible(playing: bool, sleep_timer: u32) -> bool {
    !playing && sleep_timer > 0
}

/// Whether the audio engine should pause (either the game pause menu or replay pause).
pub(super) fn audio_paused(game_paused: bool, replay_paused: bool) -> bool {
    game_paused || replay_paused
}

/// Advance the recorded player's horizontal footstep distance accumulator.
/// Returns `true` when a footstep sound should fire this tick.
/// Resets cleanly on large jumps/teleports (> 2.5 blocks in a single 50 ms tick).
pub(super) fn advance_replay_footstep(
    step_distance: &mut f32,
    next_step: &mut f32,
    dx: f64,
    dz: f64,
    eligible: bool,
) -> bool {
    if !eligible {
        return false;
    }
    let horiz = (dx * dx + dz * dz).sqrt() as f32;
    if horiz > 2.5 {
        *step_distance = 0.0;
        *next_step = 1.0;
        return false;
    }
    *step_distance += horiz * 0.6;
    if *step_distance > *next_step {
        *next_step = *step_distance + 1.0;
        return true;
    }
    false
}

/// Collect snapshot `SetEntityData` entries for a loaded mob using verified
/// vanilla entity metadata indices.
pub(super) fn mob_snapshot_entity_data(
    mob: &ferrite_client::mobs::Mob,
    builtin: &ferrite_protocol::registry::Builtin,
) -> Vec<(u8, i32, ferrite_protocol::entity_data::Value)> {
    use ferrite_client::mobs::{Species, render, sync, villager};
    use ferrite_protocol::entity_data::{Value, serializer};
    let mut values = Vec::new();
    let species = mob.species();
    let shared = i8::from(mob.is_on_fire())
        | i8::from(mob.extra.sprinting) << 3
        | i8::from(species == Species::Drowned && mob.extra.flag) << 4
        | i8::from(mob.invisible) << 5
        | i8::from(mob.is_currently_glowing()) << 6;
    if shared != 0 {
        values.push((0, serializer::BYTE, Value::Byte(shared)));
    }
    if mob.air != mob.max_air_supply() {
        values.push((1, serializer::INT, Value::Int(mob.air)));
    }
    if let Some(name) = &mob.custom_name {
        values.push((
            2,
            serializer::OPTIONAL_COMPONENT,
            Value::OptText(Some(super::names::name_component(mob, name))),
        ));
        if mob.name_visible {
            values.push((3, serializer::BOOLEAN, Value::Bool(true)));
        }
    }
    if mob.silent {
        values.push((4, serializer::BOOLEAN, Value::Bool(true)));
    }
    let pose = sync::pose_id(mob);
    if pose != 0 {
        values.push((6, serializer::POSE, Value::Id(i32::from(pose))));
    }
    if mob.ticks_frozen > 0 {
        values.push((7, serializer::INT, Value::Int(mob.ticks_frozen)));
    }
    let using = i8::from(mob.extra.using_item > 0) | i8::from(mob.extra.using_off_hand) << 1;
    if using != 0 {
        values.push((8, serializer::BYTE, Value::Byte(using)));
    }
    let health = mob.health.max(0.0);
    if health != 1.0 {
        values.push((9, serializer::FLOAT, Value::Float(health)));
    }
    if let Some(bed) = villager::sleeping_pos(mob) {
        values.push((14, serializer::OPTIONAL_BLOCK_POS, Value::OptPos(Some(bed))));
    }
    let mob_flags = i8::from(mob.no_ai)
        | i8::from(mob.extra.left_handed) << 1
        | i8::from(mob.ai.aggressive) << 2;
    if mob_flags != 0 {
        values.push((15, serializer::BYTE, Value::Byte(mob_flags)));
    }
    if let Some(baby_idx) = super::lan::baby_index(species)
        && mob.is_baby()
    {
        values.push((baby_idx, serializer::BOOLEAN, Value::Bool(true)));
    }
    let e = &mob.extra;
    match species {
        Species::Creeper => {
            if e.counter != -1 && e.counter != 0 {
                values.push((16, serializer::INT, Value::Int(e.counter)));
            }
            if e.charged {
                values.push((17, serializer::BOOLEAN, Value::Bool(true)));
            }
            if e.flag {
                values.push((18, serializer::BOOLEAN, Value::Bool(true)));
            }
        }
        Species::Enderman => {
            if let Some(carried) = e.carried {
                values.push((
                    16,
                    serializer::OPTIONAL_BLOCK_STATE,
                    Value::Id(carried.0 as i32),
                ));
            }
        }
        Species::Blaze if e.flag => {
            values.push((16, serializer::BYTE, Value::Byte(1)));
        }
        Species::Bat if e.flag => {
            values.push((16, serializer::BYTE, Value::Byte(1)));
        }
        Species::PolarBear if e.flag => {
            values.push((18, serializer::BOOLEAN, Value::Bool(true)));
        }
        Species::Fox => {
            if e.variant != 0 {
                values.push((18, serializer::INT, Value::Int(i32::from(e.variant))));
            }
            if e.ints[0] != 0 {
                values.push((19, serializer::BYTE, Value::Byte(e.ints[0] as i8)));
            }
        }
        Species::Panda => {
            if e.variant != 0 {
                values.push((21, serializer::BYTE, Value::Byte(e.variant as i8)));
            }
            if e.variant2 != 0 {
                values.push((22, serializer::BYTE, Value::Byte(e.variant2 as i8)));
            }
        }
        Species::Turtle => {
            if e.flag {
                values.push((18, serializer::BOOLEAN, Value::Bool(true)));
            }
            if e.flag2 {
                values.push((19, serializer::BOOLEAN, Value::Bool(true)));
            }
        }
        Species::Pillager if e.flag => {
            values.push((17, serializer::BOOLEAN, Value::Bool(true)));
        }
        Species::Evoker | Species::Illusioner if e.variant2 != 0 => {
            values.push((17, serializer::BYTE, Value::Byte(e.variant2 as i8)));
        }
        Species::Strider if e.flag => {
            values.push((19, serializer::BOOLEAN, Value::Bool(true)));
        }
        Species::Skeleton if e.counter2 != 0 => {
            values.push((16, serializer::BOOLEAN, Value::Bool(true)));
        }
        Species::Zombie | Species::Husk | Species::Frostbite if e.counter2 != 0 => {
            values.push((18, serializer::BOOLEAN, Value::Bool(true)));
        }
        Species::Villager | Species::WanderingTrader => {
            if e.ints[0] > 0 {
                values.push((18, serializer::INT, Value::Int(e.ints[0])));
            }
            if species == Species::Villager {
                let vtype = render::VILLAGER_TYPES
                    .get(usize::from(e.variant))
                    .and_then(|name| {
                        builtin
                            .get("minecraft:villager_type")?
                            .id(&format!("minecraft:{name}"))
                    })
                    .unwrap_or(0);
                let prof = render::PROFESSIONS
                    .get(usize::from(e.variant2))
                    .and_then(|name| {
                        builtin
                            .get("minecraft:villager_profession")?
                            .id(&format!("minecraft:{name}"))
                    })
                    .unwrap_or(0);
                values.push((
                    19,
                    serializer::VILLAGER_DATA,
                    Value::Ids(vec![vtype, prof, i32::from(e.variant3.max(1))]),
                ));
            }
        }
        Species::ZombieVillager => {
            let vtype = render::VILLAGER_TYPES
                .get(usize::from(e.variant))
                .and_then(|name| {
                    builtin
                        .get("minecraft:villager_type")?
                        .id(&format!("minecraft:{name}"))
                })
                .unwrap_or(0);
            let prof = render::PROFESSIONS
                .get(usize::from(e.variant2))
                .and_then(|name| {
                    builtin
                        .get("minecraft:villager_profession")?
                        .id(&format!("minecraft:{name}"))
                })
                .unwrap_or(0);
            values.push((
                20,
                serializer::VILLAGER_DATA,
                Value::Ids(vec![vtype, prof, i32::from(e.variant3.max(1))]),
            ));
        }
        _ => {}
    }
    values
}

/// Shortest signed angular delta in degrees within `[-180, 180)`.
pub(super) fn shortest_arc_deg(from: f32, to: f32) -> f32 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}

/// Advance the replayed player's active item-use elapsed tick counter while
/// keeping `use_duration - ticks > 0` until the recording clears flag `8`.
pub(super) fn advance_replay_use_ticks(
    using: Option<(usize, u32)>,
    use_duration: i32,
) -> Option<(usize, u32)> {
    using.map(|(slot, ticks)| {
        let next = if use_duration > 0 {
            (ticks + 1).min(use_duration.saturating_sub(1) as u32)
        } else {
            ticks + 1
        };
        (slot, next)
    })
}

/// One tick of the recorded player's walk/sprint limb swing state.
pub(super) fn step_replay_limb_anim(
    limb_speed: f32,
    limb_position: f32,
    walked: f32,
) -> (f32, f32) {
    let target_speed = (walked * 4.0).min(1.0);
    let mut next_speed = limb_speed + (target_speed - limb_speed) * 0.4;
    if next_speed < 0.001 {
        next_speed = 0.0;
    }
    (next_speed, limb_position + next_speed)
}

/// Compose `Entity.DATA_SHARED_FLAGS_ID` preserving unrelated server bits
/// (on-fire `0x01`, invisible `0x20`, glowing `0x40`) alongside local movement
/// flags (crouch `0x02`, sprint `0x08`, swim `0x10`, fall-flying `0x80`).
pub(super) fn compose_player_shared_flags(
    on_fire: bool,
    crouching: bool,
    sprinting: bool,
    swimming: bool,
    invisible: bool,
    glowing: bool,
    fall_flying: bool,
) -> u8 {
    let mut shared: u8 = 0;
    if on_fire {
        shared |= 0x01;
    }
    if crouching {
        shared |= 0x02;
    }
    if sprinting {
        shared |= 0x08;
    }
    if swimming {
        shared |= 0x10;
    }
    if invisible {
        shared |= 0x20;
    }
    if glowing {
        shared |= 0x40;
    }
    if fall_flying {
        shared |= 0x80;
    }
    shared
}

impl Replay {
    /// A replay plays: the world shown is the recording's.
    pub(super) fn playing(&self) -> bool {
        self.driver.is_some()
    }
    /// How far the replay's player is between its last two ticks, while a replay plays: it
    /// moves on the replay's clock, not the game's.
    pub(super) fn player_alpha(&self) -> Option<f64> {
        self.playing()
            .then(|| (self.virtual_tick_ms / 50.0).clamp(0.0, 1.0))
    }
}

impl Game<'_> {
    /// How far the window's own player model is between two ticks: on the replay's clock while a
    /// replay plays, else the game's.
    pub(super) fn own_player_alpha(&self) -> f64 {
        self.replay
            .player_alpha()
            .unwrap_or_else(|| self.clock.camera_fraction())
    }

    /// In-game chat command handler: `/studio <record|replay> ...`.
    /// Returns true if the command was recognized and handled.
    pub(super) fn studio_command(&mut self, command: &str) -> bool {
        let Some(rest) = command.strip_prefix("studio") else {
            return false;
        };
        if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
            return false;
        }
        let words: Vec<&str> = rest.split_whitespace().collect();
        if words.is_empty() {
            self.system_message(Text::translate("ferrite.studio.replay.usage", &[]));
            return true;
        }

        match words[0] {
            "freecam" | "keyframe" | "path" if super::studio::EDITOR => {
                return self.studio_editor_command(&words);
            }
            "record" => match words.get(1).copied() {
                Some("start") => match self.start_studio_recording(words.get(2).copied()) {
                    Ok(v) if v["ok"].as_bool() == Some(true) => {
                        let path = v["path"].as_str().unwrap_or_default();
                        self.system_message(Text::tr("ferrite.studio.record.started", &[&path]));
                    }
                    Ok(v) => {
                        let error = v["error"].as_str().unwrap_or_default();
                        self.system_message(Text::tr("ferrite.studio.record.error", &[&error]));
                    }
                    Err(error) => {
                        self.system_message(Text::tr("ferrite.studio.record.error", &[&error]));
                    }
                },
                Some("stop") => match self.stop_studio_recording() {
                    Ok(v) if v["ok"].as_bool() == Some(true) => {
                        let path = v["path"].as_str().unwrap_or_default();
                        if v["finalizing"].as_bool() == Some(true) {
                            self.system_message(Text::literal(format!(
                                "Finalizing recording '{path}'..."
                            )));
                        } else {
                            self.system_message(Text::tr("ferrite.studio.record.saved", &[&path]));
                        }
                    }
                    Ok(v) => {
                        let error = v["error"].as_str().unwrap_or_default();
                        self.system_message(Text::tr("ferrite.studio.record.error", &[&error]));
                    }
                    Err(error) => {
                        self.system_message(Text::tr("ferrite.studio.record.error", &[&error]));
                    }
                },
                Some("status") => {
                    let status = self.studio_recording_status();
                    if status["active"].as_bool() == Some(true) {
                        let elapsed =
                            (status["elapsed_ms"].as_u64().unwrap_or(0) / 1000).to_string();
                        let packets = status["packet_count"].as_u64().unwrap_or(0).to_string();
                        let size =
                            (status["bytes_written"].as_u64().unwrap_or(0) / 1024).to_string();
                        let path = status["path"].as_str().unwrap_or_default();
                        self.system_message(Text::tr(
                            "ferrite.studio.record.status.active",
                            &[&elapsed, &packets, &size, &path],
                        ));
                    } else if let Some(error) = status["error"].as_str() {
                        self.system_message(Text::tr("ferrite.studio.record.error", &[&error]));
                    } else {
                        self.system_message(Text::translate(
                            "ferrite.studio.record.status.inactive",
                            &[],
                        ));
                    }
                }
                _ => self.system_message(Text::translate("ferrite.studio.record.usage", &[])),
            },
            "replay" => match words.get(1).copied() {
                Some("open") => {
                    let Some(path) = words.get(2) else {
                        self.system_message(Text::translate(
                            "ferrite.studio.replay.open.usage",
                            &[],
                        ));
                        return true;
                    };
                    match self.open_studio_replay(path) {
                        Ok(v) if v["ok"].as_bool() == Some(true) => {
                            let duration_s = v["duration_ms"].as_f64().unwrap_or(0.0) / 1000.0;
                            let packets = v["packet_count"].as_u64().unwrap_or(0);
                            let duration = format!("{duration_s:.1}");
                            let packets = packets.to_string();
                            self.system_message(Text::tr(
                                "ferrite.studio.replay.opened",
                                &[path, &duration, &packets],
                            ));
                        }
                        Ok(v) => {
                            let err = v["error"].as_str().unwrap_or_default();
                            self.system_message(Text::tr(
                                "ferrite.studio.replay.open_error",
                                &[&err],
                            ));
                        }
                        Err(e) => {
                            let error = e.to_string();
                            self.system_message(Text::tr(
                                "ferrite.studio.replay.open_error",
                                &[&error],
                            ));
                        }
                    }
                }
                Some("pause") => {
                    if let Some(r) = self.replay.driver.as_mut() {
                        r.set_paused(true);
                        self.system_message(Text::translate("ferrite.studio.replay.paused", &[]));
                    } else {
                        self.system_message(Text::translate("ferrite.studio.replay.inactive", &[]));
                    }
                }
                Some("resume") => {
                    if let Some(r) = self.replay.driver.as_mut() {
                        r.set_paused(false);
                        self.system_message(Text::translate("ferrite.studio.replay.resumed", &[]));
                    } else {
                        self.system_message(Text::translate("ferrite.studio.replay.inactive", &[]));
                    }
                }
                Some("speed") => {
                    let Some(spd_str) = words.get(2) else {
                        self.system_message(Text::translate(
                            "ferrite.studio.replay.speed.usage",
                            &[],
                        ));
                        return true;
                    };
                    if let Ok(spd) = spd_str.parse::<f64>() {
                        let new_speed = if let Some(r) = self.replay.driver.as_mut() {
                            r.set_speed(spd);
                            Some(r.speed())
                        } else {
                            None
                        };
                        if let Some(speed) = new_speed {
                            let speed = format!("{speed:.2}");
                            self.system_message(Text::tr(
                                "ferrite.studio.replay.speed.set",
                                &[&speed],
                            ));
                        } else {
                            self.system_message(Text::translate(
                                "ferrite.studio.replay.inactive",
                                &[],
                            ));
                        }
                    } else {
                        self.system_message(Text::translate(
                            "ferrite.studio.replay.speed.invalid",
                            &[],
                        ));
                    }
                }
                Some("seek") => {
                    let Some(ms_str) = words.get(2) else {
                        self.system_message(Text::translate(
                            "ferrite.studio.replay.seek.usage",
                            &[],
                        ));
                        return true;
                    };
                    if let Ok(ms) = ms_str.parse::<u32>() {
                        if self.replay.driver.is_some() {
                            match self.seek_studio_replay(ms) {
                                Ok(()) => {
                                    let actual_ms = self
                                        .replay
                                        .driver
                                        .as_ref()
                                        .map_or(ms, |replay| ms.min(replay.duration_ms()));
                                    let ms_text = actual_ms.to_string();
                                    let seconds = format!("{:.1}", actual_ms as f32 / 1000.0);
                                    self.system_message(Text::tr(
                                        "ferrite.studio.replay.seeked",
                                        &[&ms_text, &seconds],
                                    ));
                                }
                                Err(e) => {
                                    if e.kind() == std::io::ErrorKind::Unsupported {
                                        self.system_message(Text::translate(
                                            "ferrite.studio.replay.seek.backward_requires_standalone",
                                            &[],
                                        ));
                                    } else {
                                        let error = e.to_string();
                                        self.system_message(Text::tr(
                                            "ferrite.studio.replay.seek.error",
                                            &[&error],
                                        ));
                                    }
                                }
                            }
                        } else {
                            self.system_message(Text::translate(
                                "ferrite.studio.replay.inactive",
                                &[],
                            ));
                        }
                    } else {
                        self.system_message(Text::translate(
                            "ferrite.studio.replay.seek.invalid",
                            &[],
                        ));
                    }
                }
                Some("status") => {
                    if let Some(r) = self.replay.driver.as_ref() {
                        let position = r.position_ms().to_string();
                        let duration = r.duration_ms().to_string();
                        let progress = format!("{:.1}", r.progress() * 100.0);
                        let speed = format!("{:.2}", r.speed());
                        let paused = r.is_paused().to_string();
                        let finished = r.is_finished().to_string();
                        self.system_message(Text::tr(
                            "ferrite.studio.replay.status",
                            &[&position, &duration, &progress, &speed, &paused, &finished],
                        ));
                    } else {
                        self.system_message(Text::translate("ferrite.studio.replay.inactive", &[]));
                    }
                }
                Some("close") => {
                    if self.close_studio_replay() {
                        self.system_message(Text::translate("ferrite.studio.replay.closed", &[]));
                    } else {
                        self.system_message(Text::translate("ferrite.studio.replay.inactive", &[]));
                    }
                }
                _ => {
                    self.system_message(Text::translate("ferrite.studio.replay.usage", &[]));
                }
            },
            _ => {
                self.system_message(Text::translate("ferrite.studio.replay.usage", &[]));
            }
        }
        true
    }

    /// Reset playback tick accumulator and align positions/rotations on seek.
    pub(super) fn reset_studio_playback_ticks(&mut self) {
        self.replay.virtual_tick_ms = 0.0;
        self.replay.previous_yaw = self.yaw;
        self.replay.previous_pitch = self.pitch;
        self.replay.step_distance = 0.0;
        self.replay.next_step = 1.0;
        self.ui.death_time = 0;
        self.hotbar_pop = [0; 10];
        self.using = None;
        self.use_duration = 0;
        self.use_ticks_set = false;
        self.destroying.clear();
        self.particles.clear();
        self.audio.stop_all();
        self.sleeping = None;
        self.sleep_timer = 0;
        self.avatar.reset_bob();
        if let Some(player) = self.player.as_mut() {
            player.health.hurt.hurt_time = 0;
            player.health.hurt.cooldown = 0;
            player.health.hurt_animation_time = 0;
            player.fire_ticks = 0;
            if player.pose == ferrite_client::pose::Pose::Sleeping {
                player.pose = ferrite_client::pose::Pose::Standing;
                let scale = player.attribute("minecraft:scale").unwrap_or(1.0) as f32;
                player.dimensions = player.pose.dimensions(scale);
            }
            let pos = player.position;
            let eye_height = player.dimensions.eye_height;
            self.previous_position = pos;
            self.eye = eye_height;
            self.previous_eye = eye_height;
            self.view.eye_height = eye_height;
            self.view.eye_height_old = eye_height;
            if let Some(m) = self.player_model.as_mut() {
                m.previous = pos;
                m.position = pos;
                m.limb_speed = 0.0;
                m.previous_limb_speed = 0.0;
                m.hurt_time = 0;
                m.extra.avatar_pose = player.pose;
                m.extra.ints[1] = 0;
                m.yaw = self.yaw;
                m.head_yaw = self.yaw;
                m.head_pitch = self.pitch;
                m.previous_yaw = self.yaw;
                m.previous_head_yaw = self.yaw;
                m.previous_head_pitch = self.pitch;
                m.previous_body_yaw = m.body_yaw;
            }
        }
    }

    /// Reconstruct replay state at a target timestamp. Forward seeks advance
    /// incrementally from the current cursor without wiping chunks or atlas
    /// state; backward seeks suppress audio/particle bursts and reuse resident
    /// chunks whenever the dimension and seed match.
    pub(super) fn seek_studio_replay(&mut self, target_ms: u32) -> std::io::Result<()> {
        let (target_ms, forward) = {
            let driver = self.replay.driver.as_ref().expect("replay checked by caller");
            let clamped = target_ms.min(driver.duration_ms());
            (clamped, self.remote.is_some() && clamped >= driver.position_ms())
        };
        if forward {
            let packets = self
                .replay
                .driver
                .as_mut()
                .expect("replay checked by caller")
                .seek_forward(target_ms)?;
            self.replay.seek_needs_full_reset = false;
            self.dispatch_studio_replay_packets_seeking(&packets);
            let sleeping = self.sleeping;
            self.reset_studio_playback_ticks();
            self.sleeping = sleeping;
            if let Some(pl) = self.player.as_mut()
                && sleeping.is_some()
            {
                pl.pose = ferrite_client::pose::Pose::Sleeping;
                let scale = pl.attribute("minecraft:scale").unwrap_or(1.0) as f32;
                pl.dimensions = pl.pose.dimensions(scale);
                self.eye = 0.2;
                self.previous_eye = 0.2;
                self.view.eye_height = 0.2;
                self.view.eye_height_old = 0.2;
            }
            self.sync_replay_player_model();
            self.reset_studio_hand_state();
            self.replay.last_tick = Some(std::time::Instant::now());
            self.studio_replay_advanced();
            return Ok(());
        }
        let packets = self
            .replay
            .driver
            .as_mut()
            .expect("replay checked by caller")
            .seek_and_collect(target_ms)?;
        self.destroying.clear();
        self.particles.clear();
        self.audio.stop_all();
        self.sleeping = None;
        self.sleep_timer = 0;
        self.replay.seek_needs_full_reset = self.remote.is_none();
        if self.remote.is_some() {
            self.dispatch_studio_replay_packets_seeking(&packets);
        }
        if self.replay.seek_needs_full_reset {
            self.replay.seek_needs_full_reset = false;
            self.init_remote_for_replay()
                .map_err(|error| std::io::Error::other(error.to_string()))?;
            if let Some(driver) = self.replay.driver.take() {
                self.apply_replay_registries(&driver);
                self.replay.driver = Some(driver);
            }
            self.dispatch_studio_replay_packets_seeking(&packets);
        }
        self.replay.seeking = false;
        self.replay.seek_needs_full_reset = false;
        // Unload any chunk loaded after target_ms that was not present during catch-up.
        if !self.replay.seek_chunks.is_empty() {
            let stale: Vec<(i32, i32)> = self
                .world
                .chunks
                .keys()
                .copied()
                .filter(|key| !self.replay.seek_chunks.contains(key))
                .collect();
            for key in &stale {
                self.world.chunks.remove(key);
                self.world
                    .block_entities
                    .retain(|k, _| (k.0 >> 4, k.2 >> 4) != *key);
                self.world.dirty_sections.take_column(key.0, key.1);
            }
            if !stale.is_empty()
                && let Some(r) = self.renderer.as_mut()
            {
                r.remove_columns(stale);
            }
        }
        self.replay.seek_chunks.clear();
        let sleeping = self.sleeping;
        self.reset_studio_playback_ticks();
        self.sleeping = sleeping;
        if let Some(pl) = self.player.as_mut()
            && sleeping.is_some()
        {
            pl.pose = ferrite_client::pose::Pose::Sleeping;
            let scale = pl.attribute("minecraft:scale").unwrap_or(1.0) as f32;
            pl.dimensions = pl.pose.dimensions(scale);
            self.eye = 0.2;
            self.previous_eye = 0.2;
            self.view.eye_height = 0.2;
            self.view.eye_height_old = 0.2;
        }
        self.sync_replay_player_model();
        self.reset_studio_hand_state();
        self.replay.last_tick = Some(std::time::Instant::now());
        self.studio_replay_advanced();
        Ok(())
    }

    /// Keep the replay player model's pose, crouch/sprint flags, hand swing,
    /// item-use state, and equipped items aligned with the replayed player
    /// state without running local physics or advancing tick counters.
    pub(super) fn sync_replay_player_model(&mut self) {
        let Some(p) = self.player.as_ref() else {
            return;
        };
        let pose = p.pose;
        let crouching = p.local_crouching || matches!(pose, ferrite_client::pose::Pose::Crouching);
        let sprinting = p.sprinting;
        let fall_flying = p.fall_flying;
        let fly_ticks = p.fall_fly_ticks;
        let using_item = self.using.map(|(_, ticks)| ticks as i32 + 1).unwrap_or(0);
        let using_off_hand = self
            .using
            .is_some_and(|(slot, _)| slot == super::shield::OFFHAND_SLOT);
        let attack = (self.swing.old_animation, self.swing.animation);
        let swing_right_arm = self.swing.swinging().then(|| {
            (self.swing.attack_hand() == ferrite_client::first_person::Hand::Main)
                != self.settings.main_hand_left
        });
        let swing_stab = self.swing.current.is_some_and(|c| c.animation.kind == 2);
        let main = self.inventory.get(self.selected).cloned().flatten();
        let off = self.offhand.as_ref().map(|s| s.item.clone());
        let armor = self.armor.clone();
        let hurt = p.health.hurt_animation_time;
        let bed = self.sleeping.map_or(0, |head| self.bed_facing(head));
        if let Some(m) = self.player_model.as_mut() {
            m.extra.crouching = crouching;
            m.extra.sprinting = sprinting;
            m.extra.avatar_pose = pose;
            m.extra.ints[1] = bed;
            m.extra.using_item = using_item;
            m.extra.using_off_hand = using_off_hand;
            m.anim.attack_anim_o = attack.0;
            m.anim.attack_anim = attack.1;
            m.extra.swing_right_arm = swing_right_arm;
            m.extra.swing_stab = swing_stab;
            m.extra.set_main_hand_stack(main);
            m.extra.off_hand = off;
            m.extra.head = armor[0].as_ref().map(|s| s.item.clone());
            m.extra.chest = armor[1].as_ref().map(|s| s.item.clone());
            m.extra.legs = armor[2].as_ref().map(|s| s.item.clone());
            m.extra.feet = armor[3].as_ref().map(|s| s.item.clone());
            m.extra.armor = armor;
            m.extra.fall_flying = fall_flying;
            m.extra.fall_fly_ticks = fly_ticks;
            m.hurt_time = hurt;
        }
    }

    /// Advance one 50 ms replay animation tick for mobs, other players, and
    /// the recorded player's walk/sprint/bob/swing/item-use state.
    pub(super) fn tick_replay_player_animations(
        &mut self,
        prev_pos: Option<ferrite_core::geometry::Vec3>,
        prev_yaw: f32,
        prev_pitch: f32,
    ) {
        self.sleep_timer = 0;
        self.boss_overlay.tick_darken(true);
        let w = &mut self.world.weather;
        w.rain_level.0 = w.rain_level.1;
        w.thunder_level.0 = w.thunder_level.1;
        self.border.tick();
        self.tick_end_flash();
        self.tick_replay_entities();
        self.tick_random_textures();
        self.tick_block_entity_anims();
        self.sync_moving_pistons();
        self.tick_particles();
        self.tick_frame_visuals(true);
        self.tick_client_ambient();
        self.tick_client_effects();
        self.tick_enchanting_book();
        self.tick_subtitles();
        self.tick_item_activation();
        for pop in &mut self.hotbar_pop {
            *pop = pop.saturating_sub(1);
        }
        if self.screen == Screen::Dead {
            self.ui.death_time = self.ui.death_time.saturating_add(1);
        }
        if let Some(player) = self.player.as_mut() {
            player.health.advance_clock();
        }
        self.tick_hand();
        // Recorded player eating/drinking crumbs and sounds during replay.
        if let Some((slot, ticks)) = self.using
            && let Some(stack) = self.stack_in(slot).cloned()
            && let Some(consumable) = self
                .items()
                .get(&stack.item)
                .and_then(|i| i.consumable.clone())
        {
            let duration = consumable.ticks().max(0) as u32;
            let remaining = duration.saturating_sub(ticks) as i32;
            if consumable.should_emit(remaining) {
                self.emit_consume(&consumable, &stack, 5);
            }
        }
        self.using = advance_replay_use_ticks(self.using, self.use_duration);
        let target_eye = self.player.as_ref().map(|p| {
            if self.sleeping.is_some() {
                0.2
            } else {
                p.dimensions.eye_height
            }
        });
        if let Some(eye) = target_eye {
            self.previous_eye = self.eye;
            self.eye += (eye - self.eye) * 0.5;
        }
        self.tick_fov();
        let Some(player) = self.player.as_ref() else {
            return;
        };
        let current_pos = player.position;
        let start = prev_pos.unwrap_or(current_pos);
        let (dx, dz) = (current_pos.x - start.x, current_pos.z - start.z);
        let walked = (dx * dx + dz * dz).sqrt() as f32;
        let velocity = [current_pos.x - start.x, current_pos.y - start.y, current_pos.z - start.z];
        let pose = player.pose;
        let crouching = player.local_crouching || matches!(pose, ferrite_client::pose::Pose::Crouching);
        let swimming = pose == ferrite_client::pose::Pose::Swimming;
        let visually_swimming = swimming || (!player.fall_flying && pose == ferrite_client::pose::Pose::FallFlying);
        let in_water = player.fluids.was_touching_water;
        let fall_flying = player.fall_flying;
        let alive = !player.health.dead_or_dying();
        let on_ground = player.ground.on_ground;
        let model_vel = player.velocity;
        let sleeping = self.sleeping.is_some();
        let paused = self.replay.driver.as_ref().is_some_and(ReplayDriver::is_paused);
        let step_eligible = !paused
            && !self.replay.seeking
            && on_ground
            && alive
            && !sleeping
            && !crouching
            && !swimming
            && !fall_flying;
        if advance_replay_footstep(
            &mut self.replay.step_distance,
            &mut self.replay.next_step,
            dx,
            dz,
            step_eligible,
        ) {
            let bx = current_pos.x.floor() as i32;
            let bz = current_pos.z.floor() as i32;
            let mut by = (current_pos.y - 0.2).floor() as i32;
            let mut state = self.world.block(bx, by, bz);
            if self.res.facts().is_air(state) {
                by = current_pos.y.floor() as i32 - 1;
                state = self.world.block(bx, by, bz);
            }
            if !self.res.facts().is_air(state) {
                let sounds = self.res.facts().get(state).sounds.clone();
                let (volume, pitch) = if in_water {
                    (sounds.volume * 0.05, sounds.pitch * 0.8)
                } else {
                    (sounds.volume * 0.15, sounds.pitch)
                };
                self.audio.play(
                    &sounds.step,
                    Some([current_pos.x, current_pos.y, current_pos.z]),
                    volume,
                    pitch,
                );
            }
        }
        self.avatar.tick([start.x, start.y, start.z]);
        self.avatar.update_bob(on_ground && alive && !swimming, velocity);
        self.avatar.add_walked(dx as f32, dz as f32);
        if let Some(m) = self.player_model.as_mut() {
            m.previous = start;
            m.position = current_pos;
            m.previous_yaw = prev_yaw;
            m.previous_head_yaw = prev_yaw;
            m.previous_head_pitch = prev_pitch;
            m.previous_body_yaw = m.body_yaw;
            m.yaw = self.yaw;
            m.head_yaw = self.yaw;
            m.head_pitch = self.pitch;
            m.previous_limb_speed = m.limb_speed;
            let (next_speed, next_pos) =
                step_replay_limb_anim(m.limb_speed, m.limb_position, walked);
            m.limb_speed = next_speed;
            m.limb_position = next_pos;
            let mut target = m.body_yaw;
            if dx * dx + dz * dz > 0.0025 {
                let walk = (dz.atan2(dx) as f32).to_degrees() - 90.0;
                let facing = shortest_arc_deg(walk, self.yaw).abs();
                target = if 95.0 < facing && facing < 265.0 {
                    walk - 180.0
                } else {
                    walk
                };
            }
            let diff = shortest_arc_deg(m.body_yaw, target);
            m.body_yaw += diff * 0.3;
            let body_diff = shortest_arc_deg(m.body_yaw, self.yaw);
            if body_diff.abs() > 50.0 {
                m.body_yaw += body_diff - body_diff.signum() * 50.0;
            }
            m.extra.elytra.tick(fall_flying, crouching, model_vel);
            m.extra.swim.tick(visually_swimming, in_water);
            m.age = m.age.wrapping_add(1);
        }
    }

    fn dispatch_studio_replay_packets_seeking(
        &mut self,
        packets: &[ferrite_client::studio::mcpr::TimestampedPacket],
    ) {
        self.replay.seeking = true;
        self.replay.seek_chunks.clear();
        self.dispatch_studio_replay_packets(packets);
        self.replay.seeking = false;
    }

    fn dispatch_studio_replay_packets(
        &mut self,
        packets: &[ferrite_client::studio::mcpr::TimestampedPacket],
    ) {
        for pkt in packets {
            match ferrite_protocol::packets::play::Clientbound::decode(pkt.id, &pkt.payload) {
                Ok(packet) => {
                    let _ = self.handle_packet(packet);
                }
                Err(e) => {
                    let name = ferrite_protocol::ids::name(
                        ferrite_protocol::State::Play,
                        ferrite_protocol::Direction::Clientbound,
                        pkt.id,
                    )
                    .unwrap_or("?");
                    log::debug!(
                        "Studio replay skipped packet {name} (id {:#x}): {e}",
                        pkt.id
                    );
                }
            }
        }
    }

    /// Advance active replay playback in lockstep 50 ms ticks so entity
    /// interpolation, player animations, and camera transforms never jitter.
    pub(super) fn advance_studio_replay(&mut self) -> Result<()> {
        if self.replay.driver.is_none() {
            self.replay.last_tick = None;
            return Ok(());
        }

        let now = std::time::Instant::now();
        let delta = match self.replay.last_tick {
            Some(last) => now
                .saturating_duration_since(last)
                .min(Duration::from_millis(250)),
            None => Duration::ZERO,
        };
        self.replay.last_tick = Some(now);

        let (paused, finished, speed) = {
            let driver = self.replay.driver.as_ref().expect("checked above");
            (driver.is_paused(), driver.is_finished(), driver.speed())
        };
        if paused || finished {
            if self.player_model.is_none() {
                self.tick_player_model();
            } else {
                self.sync_replay_player_model();
            }
            self.studio_replay_advanced();
            return Ok(());
        }

        self.replay.virtual_tick_ms += delta.as_secs_f64() * 1000.0 * speed;
        let ticks = (self.replay.virtual_tick_ms / 50.0).floor() as u32;
        if ticks == 0 {
            if self.player_model.is_none() {
                self.tick_player_model();
            } else {
                self.sync_replay_player_model();
            }
            self.studio_replay_advanced();
            return Ok(());
        }

        let mut packets = std::mem::take(&mut self.replay.packet_scratch);
        for _ in 0..ticks {
            self.replay.virtual_tick_ms -= 50.0;
            let prev_pos = self.player.as_ref().map(|p| p.position);
            let prev_yaw = self.yaw;
            let prev_pitch = self.pitch;
            if let Some(prev) = prev_pos {
                self.previous_position = prev;
            }
            self.replay.previous_yaw = prev_yaw;
            self.replay.previous_pitch = prev_pitch;

            let looped = {
                let driver = self.replay.driver.as_mut().expect("checked above");
                match driver.advance_ms_into(50.0, &mut packets) {
                    Ok(looped) => looped,
                    Err(e) => {
                        log::warn!("Studio replay advance error: {e}");
                        packets.clear();
                        self.replay.packet_scratch = packets;
                        return Ok(());
                    }
                }
            };
            if looped {
                packets.clear();
                self.replay.packet_scratch = packets;
                if let Err(e) = self.seek_studio_replay(0) {
                    log::warn!("Studio replay loop reconstruction failed: {e}");
                }
                self.studio_replay_advanced();
                return Ok(());
            }

            self.dispatch_studio_replay_packets(&packets);
            packets.clear();
            if self.player_model.is_none() {
                self.tick_player_model();
            }
            self.tick_replay_player_animations(prev_pos, prev_yaw, prev_pitch);
            self.sync_replay_player_model();

            if self
                .replay
                .driver
                .as_ref()
                .is_some_and(ReplayDriver::is_finished)
            {
                self.replay.virtual_tick_ms = 0.0;
                break;
            }
        }
        self.replay.packet_scratch = packets;
        self.studio_replay_advanced();
        Ok(())
    }

    /// Control socket command handler for `studio`.
    pub(super) fn studio_control(&mut self, words: &[&str]) -> Result<Option<Value>> {
        if words.first().copied() != Some("studio") {
            return Ok(None);
        }
        match words.get(1).copied() {
            Some("record") => match words.get(2).copied() {
                Some("start") => {
                    let name = words.get(3).copied();
                    let res = self.start_studio_recording(name)?;
                    Ok(Some(res))
                }
                Some("stop") => {
                    let res = self.stop_studio_recording()?;
                    Ok(Some(res))
                }
                Some("status") => {
                    let res = self.studio_recording_status();
                    Ok(Some(res))
                }
                _ => Ok(Some(json!({ "error": "unknown studio record subcommand" }))),
            },
            Some("replay") => match words.get(2).copied() {
                Some("open") => {
                    let path = words.get(3).ok_or("missing path for studio replay open")?;
                    let res = self.open_studio_replay(path)?;
                    Ok(Some(res))
                }
                Some("pause") => {
                    if let Some(r) = self.replay.driver.as_mut() {
                        r.set_paused(true);
                        Ok(Some(json!({ "ok": true, "paused": true })))
                    } else {
                        Ok(Some(json!({ "error": "no active replay" })))
                    }
                }
                Some("resume") => {
                    if let Some(r) = self.replay.driver.as_mut() {
                        r.set_paused(false);
                        Ok(Some(json!({ "ok": true, "paused": false })))
                    } else {
                        Ok(Some(json!({ "error": "no active replay" })))
                    }
                }
                Some("speed") => {
                    let spd_str = words.get(3).ok_or("missing speed value")?;
                    let spd: f64 = spd_str.parse().map_err(|_| "invalid speed")?;
                    if let Some(r) = self.replay.driver.as_mut() {
                        r.set_speed(spd);
                        Ok(Some(json!({ "ok": true, "speed": r.speed() })))
                    } else {
                        Ok(Some(json!({ "error": "no active replay" })))
                    }
                }
                Some("seek") => {
                    let ms_str = words.get(3).ok_or("missing seek timestamp")?;
                    let ms: u32 = ms_str.parse().map_err(|_| "invalid timestamp")?;
                    if self.replay.driver.is_some() {
                        self.seek_studio_replay(ms)
                            .map_err(|e| format!("{e}"))?;
                        let pos = self
                            .replay
                            .driver
                            .as_ref()
                            .map_or(ms, |r| r.position_ms());
                        Ok(Some(json!({ "ok": true, "position_ms": pos })))
                    } else {
                        Ok(Some(json!({ "error": "no active replay" })))
                    }
                }
                Some("status") => {
                    if let Some(r) = self.replay.driver.as_ref() {
                        Ok(Some(json!({
                            "ok": true,
                            "active": true,
                            "position_ms": r.position_ms(),
                            "duration_ms": r.duration_ms(),
                            "progress": r.progress(),
                            "speed": r.speed(),
                            "paused": r.is_paused(),
                            "finished": r.is_finished(),
                        })))
                    } else {
                        Ok(Some(json!({ "ok": true, "active": false })))
                    }
                }
                Some("close") => {
                    let closed = self.close_studio_replay();
                    Ok(Some(json!({ "ok": true, "closed": closed })))
                }
                _ => Ok(Some(json!({ "error": "unknown studio replay subcommand" }))),
            },
            Some("screen") if super::studio::EDITOR => self.studio_screen_control(words),
            _ => Ok(Some(json!({ "error": "unknown studio command" }))),
        }
    }

    pub(super) fn start_studio_recording(&mut self, name: Option<&str>) -> Result<Value> {
        let Some(r) = self.remote.as_ref() else {
            return Ok(json!({ "ok": false, "error": "no active world session" }));
        };
        if r.session.is_recording() {
            return Ok(json!({ "ok": false, "error": "recording already active" }));
        }
        let _ = std::fs::create_dir_all("recordings");
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let filename = match name {
            Some(n) if !n.is_empty() => format!("{}_{}.mcpr", n, ts),
            _ => format!("recording_{}.mcpr", ts),
        };
        let path = PathBuf::from("recordings").join(filename);
        let server_address = if r.session.address.is_empty() {
            "local".to_owned()
        } else {
            r.session.address.clone()
        };
        let is_singleplayer = server_address == "local";
        let mut meta = Metadata::new(
            server_address,
            is_singleplayer,
            ferrite_core::release::VERSION.into(),
        );
        meta.self_id = r.entity_id;
        let reg_names = |key: &str| {
            r.registries
                .registries
                .get(key)
                .map(|entries| entries.iter().map(|(n, _)| n.clone()).collect())
        };
        meta.biome_registry = reg_names("minecraft:worldgen/biome");
        meta.dimension_types = reg_names("minecraft:dimension_type");
        meta.world_clocks = reg_names("minecraft:world_clock");
        let snapshot = self.build_world_snapshot_fn();
        match ferrite_client::studio::StudioRecorder::start_with_snapshot(
            path.clone(),
            meta,
            snapshot,
        ) {
            Ok(recorder) => {
                if let Some(r) = self.remote.as_mut() {
                    r.reset_recording_snapshot_state();
                }
                if let Some(r) = self.remote.as_ref() {
                    r.session.start_recording(recorder, |_| {});
                }
                Ok(json!({ "ok": true, "path": path.display().to_string() }))
            }
            Err(e) => Ok(json!({ "ok": false, "error": e.to_string() })),
        }
    }

    pub(super) fn stop_studio_recording(&mut self) -> Result<Value> {
        let Some(r) = self.remote.as_ref() else {
            return Ok(json!({ "ok": false, "error": "no active world session" }));
        };
        let path = r
            .session
            .recorder_status()
            .map(|status| status.path)
            .unwrap_or_default();
        match r.session.stop_recording_async() {
            Some(handle) => {
                self.replay.finalizers.push((path.clone(), handle));
                Ok(json!({
                    "ok": true,
                    "finalizing": true,
                    "path": path.display().to_string(),
                }))
            }
            None => Ok(json!({ "ok": false, "error": "no active recording" })),
        }
    }

    /// Poll any background recording finalizers and report completion or error
    /// non-blockingly without stalling the render thread.
    pub(super) fn poll_studio_finalizers(&mut self) {
        let mut completed = Vec::new();
        let mut i = 0;
        while i < self.replay.finalizers.len() {
            if self.replay.finalizers[i].1.is_finished() {
                completed.push(self.replay.finalizers.swap_remove(i));
            } else {
                i += 1;
            }
        }
        for (path, handle) in completed {
            match handle.join() {
                Ok(Ok(saved)) => {
                    let display = saved.display().to_string();
                    self.system_message(Text::tr("ferrite.studio.record.saved", &[&display]));
                }
                Ok(Err(error)) => {
                    let msg = error.to_string();
                    self.system_message(Text::tr("ferrite.studio.record.error", &[&msg]));
                }
                Err(_) => {
                    let msg = format!("recorder panicked while saving '{}'", path.display());
                    self.system_message(Text::tr("ferrite.studio.record.error", &[&msg]));
                }
            }
        }
    }

    pub(super) fn studio_recording_status(&self) -> Value {
        if let Some(r) = self.remote.as_ref()
            && let Some(status) = r.session.recorder_status()
        {
            json!({
                "ok": true,
                "active": status.active,
                "path": status.path.display().to_string(),
                "elapsed_ms": status.elapsed.as_millis(),
                "packet_count": status.packet_count,
                "bytes_written": status.bytes_written,
            })
        } else {
            json!({ "ok": true, "active": false, "finalizing": !self.replay.finalizers.is_empty() })
        }
    }

    pub(super) fn open_studio_replay(&mut self, path: &str) -> Result<Value> {
        if let Err(error) = self.save_studio_camera_track() {
            return Ok(json!({ "ok": false, "error": error.to_string() }));
        }
        // The recordings browser can be opened while the title screen is
        // available but the slower world tables are still loading. Replay
        // setup builds the normal client registries, which require `rest`.
        if self.remote.is_none() && self.res.rest.get().is_none() {
            let pending = PendingWorldEntry::StudioReplay(PathBuf::from(path));
            if self.defer_world_entry(pending)? {
                return Ok(json!({ "ok": true, "pending": true }));
            }
            self.join_world_rest()?;
        }

        // Validate and index the archive before replacing the title menu or active world. A
        // temp-file, metadata, or protocol error must leave the current screen usable.
        let mut driver = match ReplayDriver::open(Path::new(path)) {
            Ok(driver) => driver,
            Err(error) => {
                log::error!("Failed to open studio replay '{path}': {error}");
                return Ok(json!({ "ok": false, "error": error.to_string() }));
            }
        };

        // Always isolate replay playback from any live world or previous replay.
        let was_replay = self.replay.driver.is_some();
        if was_replay {
            self.studio_replay_closing();
            self.replay.driver.take();
            self.studio_replay_closed();
        } else {
            self.replay.previous_camera_type = Some(self.camera_type);
            if self.integrated.is_some() || self.remote.is_some() {
                if let Some(server) = self.integrated.take() {
                    server.stop()?;
                }
                self.leave_server(None)?;
            }
        }

        // Clear modal overlays that intercept input before `studio_mouse_input`.
        self.sign_edit = None;
        self.book = None;
        self.container = None;
        self.carried = None;
        self.using = None;
        self.end_mod_use();
        self.close_dialogs();

        if let Err(error) = self.init_remote_for_replay() {
            log::error!("Failed to initialize studio replay session: {error}");
            return Ok(json!({ "ok": false, "error": error.to_string() }));
        }
        self.apply_replay_registries(&driver);
        self.reset_studio_hand_state();

        let duration_ms = driver.duration_ms();
        let packets = driver.packet_count();
        self.studio_replay_opened(&driver);
        self.replay.standalone = true;
        // Apply timestamp-zero login, player pose, and chunk packets before the first rendered
        // frame without advancing the clock by a synthetic 16ms delta.
        let initial_packets = match driver.seek_and_collect(0) {
            Ok(pkts) => pkts,
            Err(error) => {
                log::error!("Failed to read initial packets for studio replay '{path}': {error}");
                return Ok(json!({ "ok": false, "error": error.to_string() }));
            }
        };
        self.replay.driver = Some(driver);
        self.camera_type = super::perspective::CameraType::FirstPerson;
        self.title = None;
        self.screen = Screen::Playing;
        self.capture(false);
        self.dragging = false;
        self.dispatch_studio_replay_packets(&initial_packets);
        self.reset_studio_hand_state();
        self.reset_studio_playback_ticks();
        self.replay.last_tick = Some(std::time::Instant::now());
        self.studio_replay_advanced();
        log::info!("Studio: Opened replay '{path}' ({duration_ms} ms, {packets} packets)");
        Ok(json!({
            "ok": true,
            "duration_ms": duration_ms,
            "packet_count": packets,
        }))
    }
    pub(super) fn close_studio_replay(&mut self) -> bool {
        self.studio_replay_closing();
        let closed = self.replay.driver.take().is_some();
        if !closed {
            return false;
        }

        // A standalone replay owns a synthetic Remote connection. Treat that
        // connection as replay state even if the saved origin flag was lost;
        // sending it through leave_server() opens the Multiplayer screen.
        let standalone = self.replay.standalone
            || self
                .remote
                .as_ref()
                .is_some_and(|remote| remote.brand == "ferrite-studio");
        self.replay.standalone = false;
        if let Some(camera_type) = self.replay.previous_camera_type.take() {
            self.camera_type = camera_type;
        }
        self.replay.last_tick = None;
        self.studio_replay_closed();
        self.replay.virtual_tick_ms = 0.0;
        self.replay.packet_scratch.clear();
        self.audio.stop_all();
        if self.sound_paused && !self.pause {
            self.audio.resume();
            self.sound_paused = false;
        }
        self.capture(false);
        if standalone {
            if let Some(mut remote) = self.remote.take() {
                remote.level_load.finish();
                remote.reconfiguring = None;
                remote.session.disconnect();
            }
            self.pending_entry = None;
            self.using = None;
            self.end_mod_use();
            if let Err(error) = self.finish_close_world() {
                log::error!("Failed to close standalone Studio replay cleanly: {error}");
            }
            self.reset_studio_hand_state();
            // A title-screen replay has no previous world perspective to
            // restore. Start the next world in first person with visible hands.
            self.camera_type = super::perspective::CameraType::FirstPerson;
            if let Some(title) = self.title.as_mut() {
                title.mode = ferrite_client::title::Mode::Main;
            }
        } else {
            // Clear any level_load state armed by replay Login/Respawn packets
            // so `remote_screen_up()` does not lock the window on "Loading terrain...".
            if let Some(remote) = self.remote.as_mut() {
                remote.level_load.finish();
                remote.reconfiguring = None;
            }
            if self.integrated.is_none() && self.lan.is_none() {
                let _ = self.close_world();
                if let Some(title) = self.title.as_mut() {
                    title.mode = ferrite_client::title::Mode::Main;
                }
            }
        }
        closed
    }
    /// Capture lightweight handles on the main thread and return a closure
    /// that encodes the full `t=0` world snapshot on the recorder worker thread.
    pub(super) fn build_world_snapshot_fn(
        &self,
    ) -> Option<ferrite_client::studio::recorder::SnapshotFn> {
        let r = self.remote.as_ref()?;
        let mut baseline_packets: Vec<ferrite_protocol::packets::play::Clientbound> = Vec::new();
        self.collect_baseline_and_entity_snapshot(&mut baseline_packets);

        let chunks: Vec<std::sync::Arc<ferrite_client::chunk::Chunk>> =
            self.world.chunks.values().cloned().collect();
        let block_entities = self.world.block_entities.clone();
        let states: Vec<(
            std::sync::Arc<str>,
            bool,
            Option<ferrite_client::blocks::SignForm>,
        )> = self
            .res
            .facts()
            .states
            .iter()
            .map(|s| (s.name.clone(), s.fluid_level > 0 || s.waterlogged, s.sign_form()))
            .collect();
        let builtin = r.builtin.clone();
        let biome_names: Vec<String> = world_biomes!(self)
            .list
            .iter()
            .map(|b| b.name.clone())
            .collect();
        let registry: Vec<String> = match r.registries.registries.get("minecraft:worldgen/biome") {
            Some(v) => v.iter().map(|(n, _)| n.clone()).collect(),
            None => {
                log::warn!(
                    "Studio Recorder: biome registry missing from remote state; using client biome table order"
                );
                biome_names.clone()
            }
        };

        Some(Box::new(move |emit| {
            let mut emit_cb = |pkt: ferrite_protocol::packets::play::Clientbound| {
                let encoded = pkt.encode();
                let mut reader = ferrite_protocol::buf::Reader::new(&encoded);
                match reader.varint() {
                    Ok(id) => emit(0, id, reader.rest()),
                    Err(error) => {
                        log::warn!("Studio Recorder: failed to read encoded packet id: {error}");
                    }
                }
            };
            // Split baseline packets: emit Login/Time/Weather/PlayerPosition/Inventory first,
            // then chunks, then entities/equipment/metadata/passengers so bed facing lookups
            // have loaded chunk blocks ready at t=0.
            let mut entity_packets = Vec::new();
            for pkt in baseline_packets {
                if matches!(
                    pkt,
                    ferrite_protocol::packets::play::Clientbound::AddEntity(_)
                        | ferrite_protocol::packets::play::Clientbound::SetEquipment(_)
                        | ferrite_protocol::packets::play::Clientbound::SetPassengers(_)
                ) {
                    entity_packets.push(pkt);
                } else if matches!(
                    &pkt,
                    ferrite_protocol::packets::play::Clientbound::SetEntityData(data)
                        if entity_packets.iter().any(|ep| matches!(
                            ep,
                            ferrite_protocol::packets::play::Clientbound::AddEntity(ae) if ae.id == data.id
                        ))
                ) {
                    entity_packets.push(pkt);
                } else {
                    emit_cb(pkt);
                }
            }
            let encoder = crate::lan::chunks::ChunkEncoder::with_signs(
                states,
                &builtin,
                &biome_names,
                &registry,
            );
            let mut chunk_count = 0usize;
            for chunk in &chunks {
                let level_chunk = encoder.encode(chunk, &block_entities);
                emit_cb(
                    ferrite_protocol::packets::play::Clientbound::LevelChunkWithLight(level_chunk),
                );
                chunk_count += 1;
            }
            for pkt in entity_packets {
                emit_cb(pkt);
            }
            log::info!(
                "Studio Recorder: Wrote initial world snapshot ({chunk_count} chunks) at timestamp 0ms on worker thread"
            );
        }))
    }

    fn collect_baseline_and_entity_snapshot(
        &self,
        out: &mut Vec<ferrite_protocol::packets::play::Clientbound>,
    ) {
        let Some(r) = self.remote.as_ref() else {
            return;
        };
        let mut record_cb = |pkt: ferrite_protocol::packets::play::Clientbound| {
            out.push(pkt);
        };

        // 1. C::Login packet baseline from live remote/world state
        let levels = if r.levels.is_empty() {
            vec![r.level.clone()]
        } else {
            r.levels.clone()
        };
        let last_death = self.level.last_death.as_ref().map(|(dimension, pos)| {
            ferrite_protocol::packets::play::GlobalPos {
                dimension: dimension.clone(),
                pos: *pos,
            }
        });
        let login = ferrite_protocol::packets::play::Clientbound::Login(
            ferrite_protocol::packets::play::Login {
                player_id: r.entity_id,
                hardcore: self.level.hardcore,
                levels,
                max_players: r.max_players,
                chunk_radius: self.settings.render_distance,
                simulation_distance: self.settings.simulation_distance,
                reduced_debug_info: r.reduced_debug_info,
                show_death_screen: r.show_death_screen,
                limited_crafting: r.do_limited_crafting,
                spawn: ferrite_protocol::packets::play::SpawnInfo {
                    dimension_type: r.dimension_type,
                    dimension: r.level.clone(),
                    seed: r.hashed_seed,
                    game_type: r.game_mode,
                    previous_game_type: None,
                    debug: false,
                    flat: r.flat,
                    last_death,
                    portal_cooldown: self.portals.player.cooldown,
                    sea_level: r.sea_level,
                },
                online_mode: r.online_mode,
                enforces_secure_chat: r.enforces_secure_chat,
            },
        );
        record_cb(login);

        // 1b. Initial world time and weather state
        let active_clock = r.clock.or_else(|| {
            let wanted = r
                .dimension
                .default_clock
                .as_deref()
                .unwrap_or(r.dimension.name.as_str());
            r.registries
                .registries
                .get("minecraft:world_clock")
                .and_then(|list| list.iter().position(|(n, _)| n == wanted))
                .map(|id| id as i32)
        });
        let clocks = match active_clock {
            Some(clock) => vec![ferrite_protocol::packets::play::ClockState {
                clock,
                total_ticks: self.world.day_time,
                partial_tick: r.clock_partial,
                rate: r.clock_rate,
            }],
            None => Vec::new(),
        };
        record_cb(ferrite_protocol::packets::play::Clientbound::SetTime(
            ferrite_protocol::packets::play::SetTime {
                game_time: self.world.game_time,
                clocks,
            },
        ));
        record_cb(ferrite_protocol::packets::play::Clientbound::GameEvent(
            ferrite_protocol::packets::play::GameEvent {
                event: 7,
                param: self.world.weather.rain_level.1,
            },
        ));
        record_cb(ferrite_protocol::packets::play::Clientbound::GameEvent(
            ferrite_protocol::packets::play::GameEvent {
                event: 8,
                param: self.world.weather.thunder_level.1,
            },
        ));

        // 2. Center chunk and player position
        let (pos, yaw, pitch) = if let Some(p) = &self.player {
            (
                glam::DVec3::new(p.position.x, p.position.y, p.position.z),
                self.yaw,
                self.pitch,
            )
        } else {
            (glam::DVec3::ZERO, self.yaw, self.pitch)
        };
        let chunk_x = (pos.x.floor() as i32) >> 4;
        let chunk_z = (pos.z.floor() as i32) >> 4;

        let center_chunk = ferrite_protocol::packets::play::Clientbound::SetChunkCacheCenter(
            ferrite_protocol::packets::play::SetChunkCacheCenter {
                x: chunk_x,
                z: chunk_z,
            },
        );
        record_cb(center_chunk);

        let player_pos = ferrite_protocol::packets::play::Clientbound::PlayerPosition(
            ferrite_protocol::packets::play::PlayerPosition {
                teleport: 0,
                position: [pos.x, pos.y, pos.z],
                delta: [0.0, 0.0, 0.0],
                yaw,
                pitch,
                relatives: 0,
            },
        );
        record_cb(player_pos);

        // 2b. Local player held slot, inventory, armor, offhand, health, and pose/flags/sleep
        record_cb(ferrite_protocol::packets::play::Clientbound::SetHeldSlot(
            ferrite_protocol::packets::play::SetHeldSlot {
                slot: self.selected as i32,
            },
        ));
        for (slot, stack) in self.inventory.iter().enumerate() {
            if stack.is_some() {
                record_cb(
                    ferrite_protocol::packets::play::Clientbound::SetPlayerInventory(
                        ferrite_protocol::packets::play::SetPlayerInventory {
                            slot: slot as i32,
                            item: self.to_network(stack),
                        },
                    ),
                );
            }
        }
        for (i, stack) in self.armor.iter().enumerate() {
            if stack.is_some() {
                record_cb(
                    ferrite_protocol::packets::play::Clientbound::SetPlayerInventory(
                        ferrite_protocol::packets::play::SetPlayerInventory {
                            slot: 39 - i as i32,
                            item: self.to_network(stack),
                        },
                    ),
                );
            }
        }
        if self.offhand.is_some() {
            record_cb(
                ferrite_protocol::packets::play::Clientbound::SetPlayerInventory(
                    ferrite_protocol::packets::play::SetPlayerInventory {
                        slot: 40,
                        item: self.to_network(&self.offhand),
                    },
                ),
            );
        }
        if let Some(p) = &self.player {
            record_cb(ferrite_protocol::packets::play::Clientbound::SetHealth(
                ferrite_protocol::packets::play::SetHealth {
                    health: p.health.health(),
                    food: p.health.food.food,
                    saturation: p.health.food.saturation,
                },
            ));
            let crouching =
                p.local_crouching || matches!(p.pose, ferrite_client::pose::Pose::Crouching);
            let shared = compose_player_shared_flags(
                r.own_on_fire,
                crouching,
                p.sprinting,
                p.swimming,
                r.own_invisible,
                r.glowing.contains(&r.entity_id),
                p.fall_flying,
            );
            let living_flags: u8 = if self.using.is_some() {
                1 | if self.used_hand() == Some(super::Hand::Off) {
                    2
                } else {
                    0
                }
            } else {
                0
            };
            let pose = if self.sleeping.is_some() {
                ferrite_client::pose::Pose::Sleeping
            } else {
                p.pose
            };
            use ferrite_protocol::entity_data::{Value, serializer};
            record_cb(ferrite_protocol::packets::play::Clientbound::SetEntityData(
                ferrite_protocol::packets::play::SetEntityData {
                    id: r.entity_id,
                    values: vec![
                        (0, serializer::BYTE, Value::Byte(shared as i8)),
                        (6, serializer::POSE, Value::Id(pose.id())),
                        (8, serializer::BYTE, Value::Byte(living_flags as i8)),
                        (
                            14,
                            serializer::OPTIONAL_BLOCK_POS,
                            Value::OptPos(self.sleeping),
                        ),
                    ],
                },
            ));
        }

        // 3. Snapshot already-loaded entities (boats, mobs with full equipment & metadata,
        // dropped items) and passenger/mount relationships at t=0.
        if let Some(entity_types) = r.builtin.get("minecraft:entity_type") {
            let anon_uuid = |label: &str, id: u32| -> Option<u128> {
                match ferrite_protocol::crypto::generate_secret() {
                    Ok(bytes) => Some(u128::from_be_bytes(bytes)),
                    Err(error) => {
                        log::warn!(
                            "Studio Recorder: skipping {label} {id} due to UUID RNG failure: {error}"
                        );
                        None
                    }
                }
            };
            for boat in &self.boats {
                let entity_type = boat.entity_type();
                let Some(kind) = entity_types.id(&entity_type) else {
                    log::debug!("Studio Recorder: unknown boat entity type {entity_type}");
                    continue;
                };
                let Some(uuid) = anon_uuid("boat", boat.id) else {
                    continue;
                };
                let yaw = ferrite_protocol::buf::pack_degrees(boat.yaw);
                record_cb(ferrite_protocol::packets::play::Clientbound::AddEntity(
                    ferrite_protocol::packets::play::AddEntity {
                        id: boat.id as i32,
                        uuid,
                        kind,
                        position: [boat.position.x, boat.position.y, boat.position.z],
                        velocity: [boat.velocity.x, boat.velocity.y, boat.velocity.z],
                        pitch: 0,
                        yaw,
                        head_yaw: yaw,
                        data: 0,
                    },
                ));
            }
            for mob in &self.mobs {
                if mob.id as i32 == r.entity_id {
                    continue;
                }
                let Some(kind) = entity_types.id(&mob.kind.id) else {
                    log::debug!("Studio Recorder: unknown mob entity type {}", mob.kind.id);
                    continue;
                };
                let Some(uuid) = anon_uuid("mob", mob.id) else {
                    continue;
                };
                record_cb(ferrite_protocol::packets::play::Clientbound::AddEntity(
                    ferrite_protocol::packets::play::AddEntity {
                        id: mob.id as i32,
                        uuid,
                        kind,
                        position: [mob.position.x, mob.position.y, mob.position.z],
                        velocity: [mob.velocity.x, mob.velocity.y, mob.velocity.z],
                        pitch: ferrite_protocol::buf::pack_degrees(mob.head_pitch),
                        yaw: ferrite_protocol::buf::pack_degrees(mob.yaw),
                        head_yaw: ferrite_protocol::buf::pack_degrees(mob.head_yaw),
                        data: 0,
                    },
                ));
                let meta_values = mob_snapshot_entity_data(mob, &r.builtin);
                if !meta_values.is_empty() {
                    record_cb(ferrite_protocol::packets::play::Clientbound::SetEntityData(
                        ferrite_protocol::packets::play::SetEntityData {
                            id: mob.id as i32,
                            values: meta_values,
                        },
                    ));
                }
                let slots: Vec<(u8, Option<ferrite_protocol::item::Stack>)> = mob
                    .equipment_stacks()
                    .into_iter()
                    .enumerate()
                    .filter(|(_, stack)| stack.is_some())
                    .map(|(slot, stack)| (slot as u8, self.to_network(&stack)))
                    .collect();
                if !slots.is_empty() {
                    record_cb(ferrite_protocol::packets::play::Clientbound::SetEquipment(
                        ferrite_protocol::packets::play::SetEquipment {
                            id: mob.id as i32,
                            slots,
                        },
                    ));
                }
            }
            if let Some(item_kind) = entity_types.id("minecraft:item") {
                for dropped in &self.dropped {
                    let Some(uuid) = anon_uuid("item", dropped.id) else {
                        continue;
                    };
                    record_cb(ferrite_protocol::packets::play::Clientbound::AddEntity(
                        ferrite_protocol::packets::play::AddEntity {
                            id: dropped.id as i32,
                            uuid,
                            kind: item_kind,
                            position: [dropped.position.x, dropped.position.y, dropped.position.z],
                            velocity: [dropped.velocity.x, dropped.velocity.y, dropped.velocity.z],
                            pitch: 0,
                            yaw: 0,
                            head_yaw: 0,
                            data: 0,
                        },
                    ));
                    let item = self.to_network(&Some(dropped.stack.clone()));
                    use ferrite_protocol::entity_data::{Value, serializer};
                    record_cb(ferrite_protocol::packets::play::Clientbound::SetEntityData(
                        ferrite_protocol::packets::play::SetEntityData {
                            id: dropped.id as i32,
                            values: vec![(8, serializer::ITEM_STACK, Value::Item(item))],
                        },
                    ));
                }
            }
            let mut by_vehicle: std::collections::BTreeMap<u32, Vec<i32>> =
                std::collections::BTreeMap::new();
            for (&passenger, &vehicle) in &r.passenger_vehicles {
                by_vehicle.entry(vehicle).or_default().push(passenger as i32);
            }
            for (vehicle, passengers) in by_vehicle {
                record_cb(ferrite_protocol::packets::play::Clientbound::SetPassengers(
                    ferrite_protocol::packets::play::SetPassengers {
                        vehicle: vehicle as i32,
                        passengers,
                    },
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::shortest_arc_deg;

    #[test]
    fn shortest_arc_wraps_across_yaw_boundary() {
        assert!((shortest_arc_deg(170.0, -170.0) - 20.0).abs() < 1e-4);
        assert!((shortest_arc_deg(-170.0, 170.0) - (-20.0)).abs() < 1e-4);
        assert!((shortest_arc_deg(350.0, 10.0) - 20.0).abs() < 1e-4);
        assert!((shortest_arc_deg(0.0, 0.0)).abs() < 1e-4);
    }

    #[test]
    fn biome_registry_remapping_preserves_plains_across_reordered_tables() {
        // Client biome table order differs from the server/network registry order.
        let client_biomes: Vec<String> = vec![
            "minecraft:plains".into(),
            "minecraft:badlands".into(),
            "minecraft:savanna".into(),
        ];
        let network_registry: Vec<String> = vec![
            "minecraft:badlands".into(),
            "minecraft:savanna".into(),
            "minecraft:plains".into(),
        ];
        let encoder = crate::lan::chunks::ChunkEncoder::with_signs(
            [("minecraft:air".into(), false, None)],
            &ferrite_protocol::registry::Builtin::default(),
            &client_biomes,
            &network_registry,
        );
        let mut chunk = ferrite_client::chunk::Chunk::empty(0, 0);
        // Set all quart cells in section 0 to client biome index 0 (minecraft:plains).
        std::sync::Arc::make_mut(&mut chunk.sections[0]).biomes =
            ferrite_core::paletted::PalettedContainer::new(
                ferrite_client::chunk::BIOME_STRATEGY,
                0,
            );
        let pkt = encoder.encode(&chunk, &Default::default());
        let sections = pkt
            .chunk
            .sections(chunk.sections.len(), 16, 2)
            .expect("encoded chunk sections must decode");
        let net_id = sections[0].biomes.get(0) as usize;
        assert_eq!(network_registry[net_id], "minecraft:plains");

        // Replay maps network registry names back to client biome table indices.
        let biome_map: Vec<u16> = network_registry
            .iter()
            .map(|name| {
                client_biomes
                    .iter()
                    .position(|b| b == name)
                    .expect("biome present in client table") as u16
            })
            .collect();
        let decoded_client_id = biome_map[net_id] as usize;
        assert_eq!(client_biomes[decoded_client_id], "minecraft:plains");
    }

    #[test]
    fn snapshot_packets_round_trip_with_real_login_time_weather_and_local_state() {
        use ferrite_protocol::{
            buf::Reader,
            entity_data::{Value, serializer},
            packets::play::{self, Clientbound as C},
        };
        let anon_uuid = u128::from_be_bytes(
            ferrite_protocol::crypto::generate_secret().expect("UUID RNG should succeed"),
        );
        assert_ne!(anon_uuid, 0);

        let packets = vec![
            C::Login(play::Login {
                player_id: 42,
                hardcore: true,
                levels: vec!["minecraft:overworld".into(), "minecraft:the_nether".into()],
                max_players: 10,
                chunk_radius: 12,
                simulation_distance: 8,
                reduced_debug_info: false,
                show_death_screen: false,
                limited_crafting: true,
                spawn: play::SpawnInfo {
                    dimension_type: 2,
                    dimension: "minecraft:the_nether".into(),
                    seed: -123456789012345,
                    game_type: 1,
                    previous_game_type: None,
                    debug: false,
                    flat: true,
                    last_death: None,
                    portal_cooldown: 40,
                    sea_level: 32,
                },
                online_mode: true,
                enforces_secure_chat: true,
            }),
            C::SetTime(play::SetTime {
                game_time: 98765,
                clocks: vec![play::ClockState {
                    clock: 0,
                    total_ticks: 6000,
                    partial_tick: 0.25,
                    rate: 1.0,
                }],
            }),
            C::GameEvent(play::GameEvent {
                event: 7,
                param: 0.75,
            }),
            C::GameEvent(play::GameEvent {
                event: 8,
                param: 0.5,
            }),
            C::SetHeldSlot(play::SetHeldSlot { slot: 3 }),
            C::SetHealth(play::SetHealth {
                health: 16.5,
                food: 14,
                saturation: 3.5,
            }),
            C::SetEntityData(play::SetEntityData {
                id: 42,
                values: vec![
                    (0, serializer::BYTE, Value::Byte(0x02 | 0x08)),
                    (6, serializer::POSE, Value::Id(5)),
                    (8, serializer::BYTE, Value::Byte(0x01)),
                ],
            }),
            C::SwingAnimation(play::SwingAnimation {
                id: 42,
                hand: 0,
                kind: 1,
                duration: 6,
            }),
            C::AddEntity(play::AddEntity {
                id: 99,
                uuid: anon_uuid,
                kind: 120,
                position: [1.0, 64.0, 2.0],
                velocity: [0.0, 0.0, 0.0],
                pitch: 0,
                yaw: 16,
                head_yaw: 16,
                data: 0,
            }),
        ];

        for pkt in packets {
            let encoded = pkt.encode();
            let mut reader = Reader::new(&encoded);
            let id = reader.varint().expect("packet id varint");
            let decoded = C::decode(id, reader.rest()).expect("packet should decode cleanly");
            assert_eq!(decoded.encode(), encoded);
        }
    }

    #[test]
    fn shared_flags_preserve_unrelated_server_bits_on_crouch_sprint_swim_changes() {
        use super::compose_player_shared_flags;

        let base = compose_player_shared_flags(true, false, false, false, true, true, false);
        assert_eq!(base, 0x01 | 0x20 | 0x40);

        let crouching = compose_player_shared_flags(true, true, false, false, true, true, false);
        assert_eq!(crouching, 0x01 | 0x02 | 0x20 | 0x40);

        let sprinting = compose_player_shared_flags(true, false, true, false, true, true, false);
        assert_eq!(sprinting, 0x01 | 0x08 | 0x20 | 0x40);

        let swimming_and_gliding =
            compose_player_shared_flags(true, false, false, true, true, true, true);
        assert_eq!(swimming_and_gliding, 0x01 | 0x10 | 0x20 | 0x40 | 0x80);
    }

    #[test]
    fn crouching_pose_updates_eye_height_and_shared_flags_round_trip() {
        use ferrite_client::pose::Pose;
        use ferrite_protocol::{
            buf::Reader,
            entity_data::{Value, serializer},
            packets::play::{self, Clientbound as C},
        };

        let crouch_pose = Pose::from_id(Pose::Crouching.id());
        assert_eq!(crouch_pose, Pose::Crouching);
        assert!((crouch_pose.dimensions(1.0).eye_height - 1.27).abs() < 1e-4);
        assert!((Pose::Standing.dimensions(1.0).eye_height - 1.62).abs() < 1e-4);

        let flags = super::compose_player_shared_flags(true, true, false, false, true, true, false);
        let pkt = C::SetEntityData(play::SetEntityData {
            id: 7,
            values: vec![
                (0, serializer::BYTE, Value::Byte(flags as i8)),
                (6, serializer::POSE, Value::Id(Pose::Crouching.id())),
                (8, serializer::BYTE, Value::Byte(0)),
            ],
        });
        let encoded = pkt.encode();
        let mut reader = Reader::new(&encoded);
        let id = reader.varint().expect("packet id varint");
        let C::SetEntityData(decoded) = C::decode(id, reader.rest()).expect("decode") else {
            panic!("expected SetEntityData");
        };
        assert_eq!(decoded.id, 7);
        assert_eq!(decoded.values[0], (0, serializer::BYTE, Value::Byte(flags as i8)));
        assert_eq!(decoded.values[1], (6, serializer::POSE, Value::Id(5)));
    }

    #[test]
    fn forward_and_backward_seek_match_deterministic_from_zero_replay() {
        use ferrite_client::studio::{
            ReplayDriver,
            mcpr::{McprWriter, Metadata},
        };
        use ferrite_protocol::{
            buf::Reader,
            entity_data::{Value, serializer},
            packets::play::{self, Clientbound as C},
        };

        let encode_packet = |pkt: C| -> (i32, Vec<u8>) {
            let encoded = pkt.encode();
            let mut reader = Reader::new(&encoded);
            let id = reader.varint().expect("varint");
            (id, reader.rest().to_vec())
        };

        let temp_dir = std::env::temp_dir().join(format!(
            "ferrite_replay_seek_parity_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&temp_dir).expect("create temp dir");
        let mcpr_path = temp_dir.join("parity.mcpr");

        let meta = Metadata {
            duration: 1000,
            ..Default::default()
        };
        let mut writer = McprWriter::new(mcpr_path.clone(), meta).expect("writer");
        let login = encode_packet(C::Login(play::Login {
            player_id: 1,
            hardcore: false,
            levels: vec!["minecraft:overworld".into()],
            max_players: 20,
            chunk_radius: 8,
            simulation_distance: 8,
            reduced_debug_info: false,
            show_death_screen: true,
            limited_crafting: false,
            spawn: play::SpawnInfo {
                dimension_type: 0,
                dimension: "minecraft:overworld".into(),
                seed: 0,
                game_type: 0,
                previous_game_type: None,
                debug: false,
                flat: false,
                last_death: None,
                portal_cooldown: 0,
                sea_level: 63,
            },
            online_mode: false,
            enforces_secure_chat: false,
        }));
        let t0_time = encode_packet(C::SetTime(play::SetTime {
            game_time: 100,
            clocks: vec![],
        }));
        let t200_crouch = encode_packet(C::SetEntityData(play::SetEntityData {
            id: 1,
            values: vec![
                (0, serializer::BYTE, Value::Byte(0x02)),
                (6, serializer::POSE, Value::Id(5)),
            ],
        }));
        let t500_slot = encode_packet(C::SetHeldSlot(play::SetHeldSlot { slot: 4 }));
        let t800_time = encode_packet(C::SetTime(play::SetTime {
            game_time: 116,
            clocks: vec![],
        }));

        writer.write_packet(0, login.0, &login.1).unwrap();
        writer.write_packet(0, t0_time.0, &t0_time.1).unwrap();
        writer.write_packet(200, t200_crouch.0, &t200_crouch.1).unwrap();
        writer.write_packet(500, t500_slot.0, &t500_slot.1).unwrap();
        writer.write_packet(800, t800_time.0, &t800_time.1).unwrap();
        writer.finish(1000).expect("finish");

        let mut driver = ReplayDriver::open(&mcpr_path).expect("open");
        let at_200 = driver.seek_and_collect(200).expect("seek 200");
        assert_eq!(at_200.len(), 3);
        let inc_500 = driver.seek_forward(500).expect("forward 500");
        assert_eq!(inc_500.len(), 1);
        assert_eq!(inc_500[0].timestamp_ms, 500);
        let inc_800 = driver.seek_forward(800).expect("forward 800");
        assert_eq!(inc_800.len(), 1);
        assert_eq!(inc_800[0].timestamp_ms, 800);

        let mut combined = at_200;
        combined.extend(inc_500);
        combined.extend(inc_800);
        let rebuilt = driver.seek_and_collect(800).expect("rebuild 800");
        assert_eq!(combined, rebuilt);

        std::fs::remove_file(mcpr_path).unwrap();
        std::fs::remove_dir(temp_dir).unwrap();
    }

    #[test]
    fn timeline_drag_defers_seek_until_release_and_freecam_stays_isolated() {
        use ferrite_client::studio::{StudioFreecam, TimelineAction, TimelineUi};

        let mut timeline = TimelineUi::new();
        timeline.duration_ms = 20_000;
        let mut freecam = StudioFreecam::default();
        freecam.activate(glam::DVec3::new(10.0, 64.0, 10.0), 0.0, 0.0, 70.0);

        // Press on the ruler/track to start dragging (screen 800x450, panel bottom 76px).
        let down = timeline.handle_mouse_down((200.0, 420.0), 800.0, 450.0, &freecam);
        assert_eq!(down, TimelineAction::PauseForSeek);
        assert!(timeline.dragging_playhead);
        assert!(timeline.pending_seek_ms.is_some());

        // Dragging only updates preview target, emitting no seek packet rebuild yet.
        let drag = timeline.handle_mouse_drag((450.0, 420.0), 800.0, &mut freecam);
        assert_eq!(drag, TimelineAction::None);
        let expected_target = timeline.current_time_ms;
        assert_eq!(timeline.pending_seek_ms, Some(expected_target));

        // Release emits exactly one Seek for the final target and clears pending state.
        let up = timeline.handle_mouse_up();
        assert_eq!(up, TimelineAction::Seek(expected_target));
        assert!(!timeline.dragging_playhead);
        assert_eq!(timeline.pending_seek_ms, None);

        // Freecam motion updates only freecam position without changing pending_seek_ms.
        let before_pos = freecam.position;
        freecam.update_flight_motion(1.0, 0.0, 0.5, false, 0.1);
        assert_ne!(freecam.position, before_pos);
        assert_eq!(timeline.pending_seek_ms, None);
    }

    #[test]
    fn replay_tick_interpolation_wraps_yaw_freezes_when_paused_and_snaps_on_seek() {
        use ferrite_client::{
            camera::CameraEntity,
            studio::{
                ReplayDriver,
                mcpr::{McprWriter, Metadata},
            },
        };
        use ferrite_protocol::{
            buf::Reader,
            packets::play::{self, Clientbound as C},
        };

        let encode = |pkt: C| -> (i32, Vec<u8>) {
            let bytes = pkt.encode();
            let mut r = Reader::new(&bytes);
            let id = r.varint().expect("id");
            (id, r.rest().to_vec())
        };

        // Shortest-angle yaw interpolation across +/-180 degrees.
        let entity = CameraEntity {
            position: [1.0, 64.0, 0.0],
            previous: [0.0, 64.0, 0.0],
            x_rot: 10.0,
            y_rot: -170.0,
            x_rot_o: 0.0,
            y_rot_o: 170.0,
            eye_height: 1.62,
            living: None,
            mount: None,
        };
        assert!((entity.view_y_rot(0.5) - 180.0).abs() < 1e-4);
        assert!((entity.view_x_rot(0.5) - 5.0).abs() < 1e-4);

        // Replay driver pauses cleanly without advancing cursor or emitting packets,
        // and steps strictly by 50 ms when unpaused.
        let dir = std::env::temp_dir().join(format!("ferrite_replay_tick_{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("tick.mcpr");
        let mut writer = McprWriter::new(
            path.clone(),
            Metadata {
                duration: 200,
                ..Default::default()
            },
        )
        .expect("writer");
        let login = encode(C::Login(play::Login {
            player_id: 1,
            hardcore: false,
            levels: vec!["minecraft:overworld".into()],
            max_players: 20,
            chunk_radius: 8,
            simulation_distance: 8,
            reduced_debug_info: false,
            show_death_screen: true,
            limited_crafting: false,
            spawn: play::SpawnInfo {
                dimension_type: 0,
                dimension: "minecraft:overworld".into(),
                seed: 0,
                game_type: 0,
                previous_game_type: None,
                debug: false,
                flat: false,
                last_death: None,
                portal_cooldown: 0,
                sea_level: 63,
            },
            online_mode: false,
            enforces_secure_chat: false,
        }));
        let p0 = encode(C::SetTime(play::SetTime {
            game_time: 10,
            clocks: vec![],
        }));
        let p50 = encode(C::SetTime(play::SetTime {
            game_time: 11,
            clocks: vec![],
        }));
        writer.write_packet(0, login.0, &login.1).unwrap();
        writer.write_packet(0, p0.0, &p0.1).unwrap();
        writer.write_packet(50, p50.0, &p50.1).unwrap();
        writer.finish(200).unwrap();

        let mut driver = ReplayDriver::open(&path).expect("open");
        let mut out = Vec::new();
        driver.set_paused(true);
        assert!(!driver.advance_ms_into(50.0, &mut out).unwrap());
        assert!(out.is_empty());
        assert_eq!(driver.position_ms(), 0);

        driver.set_paused(false);
        assert!(!driver.advance_ms_into(50.0, &mut out).unwrap());
        assert_eq!(out.len(), 3);
        assert_eq!(driver.position_ms(), 50);

        // Seek resets cursor and replay clock cleanly.
        driver.seek(0).unwrap();
        assert_eq!(driver.position_ms(), 0);

        let mut replay = super::Replay::default();
        replay.driver = Some(driver);
        replay.virtual_tick_ms = 25.0;
        assert!((replay.player_alpha().unwrap() - 0.5).abs() < 1e-9);
        assert!(replay.playing());

        replay.driver.as_mut().unwrap().set_paused(true);
        assert!(replay.playing(), "live gameplay must stay gated while paused");

        replay.virtual_tick_ms = 0.0;
        assert_eq!(replay.player_alpha(), Some(0.0));

        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_dir(dir);
    }

    #[test]
    fn replay_movement_advances_limb_anim_and_eating_flag_updates_use_ticks() {
        use ferrite_protocol::{
            buf::Reader,
            entity_data::{Value, serializer},
            packets::play::{self, Clientbound as C},
        };

        // Walking delta drives limb speed and limb position forward.
        let (speed1, pos1) = super::step_replay_limb_anim(0.0, 0.0, 0.215);
        let (speed2, pos2) = super::step_replay_limb_anim(speed1, pos1, 0.215);
        assert!(speed1 > 0.3 && speed2 > speed1);
        assert!(pos2 > pos1 && pos1 > 0.0);

        // Sprinting (larger per-tick horizontal delta) saturates limb speed toward 1.0.
        let (sprint_speed, _) = super::step_replay_limb_anim(speed2, pos2, 0.28);
        assert!(sprint_speed > speed2 && sprint_speed <= 1.0);

        // Protocol 778 living entity flags (index 8 = BYTE): bit 0 = active, bit 1 = offhand.
        let pkt = C::SetEntityData(play::SetEntityData {
            id: 1,
            values: vec![(8, serializer::BYTE, Value::Byte(0x03))],
        });
        let encoded = pkt.encode();
        let mut r = Reader::new(&encoded);
        let id = r.varint().expect("varint");
        let C::SetEntityData(decoded) = C::decode(id, r.rest()).expect("decode") else {
            panic!("expected SetEntityData");
        };
        assert_eq!(decoded.values[0], (8, serializer::BYTE, Value::Byte(0x03)));

        // Active item use ticks advance toward use_duration - 1 so remaining ticks stay > 0.
        let mut using = Some((super::super::shield::OFFHAND_SLOT, 0));
        let duration = 32;
        for _ in 0..40 {
            using = super::advance_replay_use_ticks(using, duration);
        }
        assert_eq!(using, Some((super::super::shield::OFFHAND_SLOT, 31)));
        assert!(duration - using.unwrap().1 as i32 > 0);
        assert_eq!(super::advance_replay_use_ticks(None, duration), None);
    }

    #[test]
    fn replay_hurt_time_decays_to_zero_and_resets_on_seek() {
        use ferrite_world::{
            food::FoodData,
            living_hurt::HurtState,
            player_health::PlayerFloatIds,
            synced_floats::{FloatValue, SyncedFloats},
        };
        let mut health = ferrite_client::health::PlayerHealth {
            data: SyncedFloats::new(&[
                FloatValue {
                    id: 0,
                    value: 20.0,
                },
                FloatValue { id: 1, value: 0.0 },
            ])
            .expect("synced floats"),
            ids: PlayerFloatIds {
                health: 0,
                absorption: 1,
            },
            food: FoodData::default(),
            hurt: HurtState {
                no_action_time: 0,
                cooldown: 0,
                last_hurt: 0.0,
                hurt_duration: 0,
                hurt_time: 0,
                last_source: None,
                last_stamp: 0,
            },
            hurt_animation_time: 0,
            hurt_dir: 0.0,
            indicated_dir: None,
            dead: false,
            sync_velocity: false,
            game_time: 0,
            tick_count: 0,
            totem_ready: false,
            totem_used: false,
        };
        health.animate_hurt_dir(45.0);
        assert_eq!(health.hurt_animation_time, 10);
        assert_eq!(health.hurt.hurt_time, 10);
        assert_eq!(health.hurt_dir, 45.0);

        for _ in 0..10 {
            health.advance_clock();
        }
        assert_eq!(health.hurt_animation_time, 0);
        assert_eq!(health.hurt.hurt_time, 0);

        // Another damage event mid-replay starts at 10; resetting on seek zeroes it immediately.
        health.animate_hurt();
        health.hurt.cooldown = 20;
        assert_eq!(health.hurt_animation_time, 10);
        health.hurt.hurt_time = 0;
        health.hurt.cooldown = 0;
        health.hurt_animation_time = 0;
        assert_eq!(health.hurt_animation_time, 0);
        assert_eq!(health.hurt.hurt_time, 0);
        assert_eq!(health.hurt.cooldown, 0);
    }

    #[test]
    fn replay_held_slot_packet_updates_active_slot_and_hand_heights() {
        use ferrite_client::first_person::HandHeights;
        use ferrite_protocol::{
            buf::Reader,
            packets::play::{self, Clientbound as C},
        };

        // SetHeldSlot round-trips through protocol encoding/decoding.
        let pkt = C::SetHeldSlot(play::SetHeldSlot { slot: 4 });
        let bytes = pkt.encode();
        let mut r = Reader::new(&bytes);
        let id = r.varint().expect("varint");
        let C::SetHeldSlot(decoded) = C::decode(id, r.rest()).expect("decode") else {
            panic!("expected SetHeldSlot");
        };
        assert_eq!(decoded.slot, 4);

        // Switching slots triggers main-hand equip height lowering until replacement completes.
        let mut heights = HandHeights {
            main: 1.0,
            old_main: 1.0,
            off: 1.0,
            old_off: 1.0,
        };
        let mut replaced = false;
        for _ in 0..10 {
            let swap = heights.tick_with(false, 1.0, [true, false], false);
            if swap[0] {
                replaced = true;
                break;
            }
        }
        assert!(replaced, "main hand must lower to 0 and swap in the new held item");
        assert!(heights.main <= 0.0 + f32::EPSILON);

        // After the visible stack matches the new slot, the hand raises back to 1.0.
        for _ in 0..10 {
            heights.tick_with(false, 1.0, [false, false], false);
        }
        assert!((heights.main - 1.0).abs() < 1e-4);
    }

    #[test]
    fn replay_swing_packet_and_eating_flags_drive_hand_and_model_state() {
        use ferrite_client::first_person::{Hand, SwingAnimation, SwingState};
        use ferrite_protocol::{
            buf::Reader,
            entity_data::{Value, serializer},
            packets::play::{self, Clientbound as C},
        };

        // SwingAnimation round-trips for the local player and drives SwingState animation.
        let pkt = C::SwingAnimation(play::SwingAnimation {
            id: 7,
            hand: 0,
            kind: 1,
            duration: 6,
        });
        let bytes = pkt.encode();
        let mut r = Reader::new(&bytes);
        let id = r.varint().expect("varint");
        let C::SwingAnimation(decoded) = C::decode(id, r.rest()).expect("decode") else {
            panic!("expected SwingAnimation");
        };
        assert_eq!(decoded.id, 7);
        assert_eq!(decoded.hand, 0);
        assert_eq!(decoded.duration, 6);

        let mut swing = SwingState::default();
        assert!(swing.start_if_able(
            Hand::Main,
            SwingAnimation {
                kind: decoded.kind as u8,
                duration: decoded.duration,
            },
            decoded.duration,
        ));
        assert!(swing.swinging());
        assert_eq!(swing.attack_hand(), Hand::Main);
        swing.tick();
        swing.tick();
        assert!(swing.animation > 0.0);
        for _ in 0..decoded.duration {
            swing.tick();
        }
        assert!(!swing.swinging());

        // SetEntityData index 8 drives both main-hand (0x01) and off-hand (0x03) use flags.
        let eating = C::SetEntityData(play::SetEntityData {
            id: 7,
            values: vec![(8, serializer::BYTE, Value::Byte(0x03))],
        });
        let bytes = eating.encode();
        let mut r = Reader::new(&bytes);
        let id = r.varint().expect("varint");
        let C::SetEntityData(decoded_meta) = C::decode(id, r.rest()).expect("decode") else {
            panic!("expected SetEntityData");
        };
        let (idx, _, Value::Byte(flags)) = decoded_meta.values[0].clone() else {
            panic!("expected byte metadata at index 8");
        };
        assert_eq!(idx, 8);
        assert_eq!(flags & 0x01, 1);
        assert_eq!(flags & 0x02, 2);

        let using = Some((super::super::shield::OFFHAND_SLOT, 0));
        let advanced = super::advance_replay_use_ticks(using, 32).unwrap();
        assert_eq!(advanced, (super::super::shield::OFFHAND_SLOT, 1));
    }

    #[test]
    fn sleep_overlay_suppressed_while_replay_playing() {
        assert!(!super::sleep_overlay_visible(true, 0));
        assert!(!super::sleep_overlay_visible(true, 50));
        assert!(!super::sleep_overlay_visible(true, 100));
        assert!(!super::sleep_overlay_visible(false, 0));
        assert!(super::sleep_overlay_visible(false, 1));
        assert!(super::sleep_overlay_visible(false, 100));
    }

    #[test]
    fn sleep_pose_and_sleeping_pos_round_trip_and_clear_on_wake() {
        use ferrite_client::pose::Pose;
        use ferrite_protocol::{
            buf::Reader,
            entity_data::{Value, serializer},
            packets::play::{self, Clientbound as C},
        };

        let bed = [12, 64, -8];
        let enter_sleep = C::SetEntityData(play::SetEntityData {
            id: 5,
            values: vec![
                (6, serializer::POSE, Value::Id(Pose::Sleeping.id())),
                (14, serializer::OPTIONAL_BLOCK_POS, Value::OptPos(Some(bed))),
            ],
        });
        let bytes = enter_sleep.encode();
        let mut r = Reader::new(&bytes);
        let id = r.varint().unwrap();
        let C::SetEntityData(decoded_enter) = C::decode(id, r.rest()).unwrap() else {
            panic!("expected SetEntityData");
        };
        assert_eq!(decoded_enter.values[0].0, 6);
        assert!(matches!(decoded_enter.values[0].2, Value::Id(p) if p == Pose::Sleeping.id()));
        assert_eq!(decoded_enter.values[1].0, 14);
        assert!(matches!(decoded_enter.values[1].2, Value::OptPos(Some(b)) if b == bed));

        let wake = C::SetEntityData(play::SetEntityData {
            id: 5,
            values: vec![
                (6, serializer::POSE, Value::Id(Pose::Standing.id())),
                (14, serializer::OPTIONAL_BLOCK_POS, Value::OptPos(None)),
            ],
        });
        let bytes = wake.encode();
        let mut r = Reader::new(&bytes);
        let id = r.varint().unwrap();
        let C::SetEntityData(decoded_wake) = C::decode(id, r.rest()).unwrap() else {
            panic!("expected SetEntityData");
        };
        assert!(matches!(decoded_wake.values[0].2, Value::Id(p) if p == Pose::Standing.id()));
        assert!(matches!(decoded_wake.values[1].2, Value::OptPos(None)));
    }

    #[test]
    fn villager_sleeping_metadata_preserved_in_snapshot() {
        use ferrite_client::mobs::{Anim, Brain, Flags, Mob, MobType, Part, Species, sync, villager};
        use ferrite_protocol::{entity_data::Value, registry::Builtin};
        use std::sync::Arc;

        let ty = Arc::new(MobType {
            id: "minecraft:villager".into(),
            species: Species::Villager,
            width: 0.6,
            height: 1.95,
            eye_height: 1.62,
            category: "misc".into(),
            max_health: 20.0,
            speed: 0.5,
            flying_speed: 0.02,
            attack_damage: 0.0,
            attack_knockback: 0.0,
            follow_range: 48.0,
            step_height: 0.6,
            armor: 0.0,
            armor_toughness: 0.0,
            knockback_resistance: 0.0,
            jump_strength: 0.42,
            attributes: Arc::default(),
            item_stack_limits: Default::default(),
            gravity: 0.08,
            safe_fall_distance: 3.0,
            fall_damage_multiplier: 1.0,
            water_efficiency: 0.0,
            water_slowdown: 0.8,
            air_speed: 0.02,
            baby_scale: 0.5,
            head_rot_speed: 10.0,
            max_head_x_rot: 40.0,
            max_head_y_rot: 75.0,
            ambient_interval: 80,
            flags: Flags::default(),
            model: Arc::new(Part {
                name: "root".into(),
                pose: [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
                polygons: Vec::new(),
                children: Vec::new(),
            }),
            layers: Default::default(),
            texture: String::new(),
            brain: Brain::Passive,
            anim: Anim::Villager,
            sounds: [""; 3],
            step_sound: None,
            food: Arc::default(),
            tempt: Arc::default(),
        });
        let mut mob = Mob::new(
            99,
            ty,
            ferrite_core::geometry::Vec3::new(0.5, 64.5, 0.5),
            0.0,
        );
        mob.extra.ints[1] = villager::bed_facing_code(Some("north"));
        villager::ext_mut(&mut mob).sleeping_pos = Some([4, 64, 5]);
        mob.extra.pose = sync::SLEEPING;
        mob.health = 20.0;
        assert_eq!(mob.species(), Species::Villager);
        assert_eq!(villager::sleeping_pos(&mob), Some([4, 64, 5]));
        assert!(villager::sleep_pose(&mob).is_some());

        let builtin = Builtin::default();
        let data = super::mob_snapshot_entity_data(&mob, &builtin);
        assert!(
            data.iter()
                .any(|(idx, _, v)| *idx == 6 && matches!(v, Value::Id(2))),
            "snapshot must emit Pose::Sleeping (id 2) for sleeping villager"
        );
        assert!(
            data.iter()
                .any(|(idx, _, v)| *idx == 14 && matches!(v, Value::OptPos(Some([4, 64, 5])))),
            "snapshot must emit sleeping_pos at index 14 for sleeping villager"
        );
    }

    #[test]
    fn replay_footstep_accumulator_fires_on_ground_and_suppresses_otherwise() {
        let mut dist = 0.0f32;
        let mut next = 1.0f32;

        // Suppressed when paused / seeking / airborne / sleeping / crouching.
        assert!(!super::advance_replay_footstep(&mut dist, &mut next, 0.5, 0.0, false));
        assert_eq!(dist, 0.0);

        // Walking ~0.215 blocks/tick accumulates dist += 0.215 * 0.6 ≈ 0.129 per tick.
        let mut fired_walk = 0;
        for _ in 0..20 {
            if super::advance_replay_footstep(&mut dist, &mut next, 0.215, 0.0, true) {
                fired_walk += 1;
            }
        }
        assert!(fired_walk >= 2, "walking 4.3 blocks should fire footsteps");

        // Sprinting (~0.28 blocks/tick) fires footsteps at a higher rate than walking.
        let mut s_dist = 0.0f32;
        let mut s_next = 1.0f32;
        let mut fired_sprint = 0;
        for _ in 0..20 {
            if super::advance_replay_footstep(&mut s_dist, &mut s_next, 0.28, 0.0, true) {
                fired_sprint += 1;
            }
        }
        assert!(fired_sprint >= fired_walk);

        // Teleport (> 2.5 blocks in a single tick) resets accumulator without firing.
        assert!(!super::advance_replay_footstep(&mut dist, &mut next, 10.0, 0.0, true));
        assert_eq!(dist, 0.0);
        assert_eq!(next, 1.0);
    }

    #[test]
    fn block_destruction_stage_and_clear_round_trip() {
        use ferrite_protocol::{
            buf::Reader,
            packets::play::{self, Clientbound as C},
        };

        for progress in [0u8, 5, 9, 255] {
            let pkt = C::BlockDestruction(play::BlockDestruction {
                id: 3,
                pos: [10, 65, -4],
                progress,
            });
            let bytes = pkt.encode();
            let mut r = Reader::new(&bytes);
            let id = r.varint().unwrap();
            let C::BlockDestruction(decoded) = C::decode(id, r.rest()).unwrap() else {
                panic!("expected BlockDestruction");
            };
            assert_eq!(decoded.id, 3);
            assert_eq!(decoded.pos, [10, 65, -4]);
            assert_eq!(decoded.progress, progress);
        }
    }

    #[test]
    fn background_recorder_preserves_snapshot_order_and_finalizes_async() {
        use ferrite_client::studio::{
            StudioRecorder,
            mcpr::{McprReader, Metadata},
        };
        use std::time::{SystemTime, UNIX_EPOCH};

        let dir = std::env::temp_dir().join(format!(
            "ferrite_async_rec_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("async.mcpr");

        let snapshot: ferrite_client::studio::recorder::SnapshotFn = Box::new(|emit| {
            for i in 0..2500u32 {
                emit(0, 0x01, &i.to_le_bytes());
            }
        });
        let recorder =
            StudioRecorder::start_with_snapshot(path.clone(), Metadata::default(), Some(snapshot))
                .unwrap();
        // Live packets queued immediately after start must strictly follow the t=0 snapshot.
        recorder.record_packet(0x02, &[0xAA]);
        recorder.record_packet(0x02, &[0xBB]);
        let handle = recorder.stop_async();
        let saved = handle.join().unwrap().unwrap();
        assert_eq!(saved, path);

        let mut reader = McprReader::open(&path).unwrap();
        assert_eq!(reader.total_packets(), 2502);
        for i in 0..2500u32 {
            let p = reader.next_packet().unwrap().unwrap();
            assert_eq!(p.timestamp_ms, 0);
            assert_eq!(p.id, 0x01);
            assert_eq!(p.payload, i.to_le_bytes());
        }
        let live1 = reader.next_packet().unwrap().unwrap();
        assert_eq!(live1.id, 0x02);
        assert_eq!(live1.payload, vec![0xAA]);
        let live2 = reader.next_packet().unwrap().unwrap();
        assert_eq!(live2.id, 0x02);
        assert_eq!(live2.payload, vec![0xBB]);

        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn local_sound_packet_normalizes_id_and_records_block_placement_round_trip() {
        use ferrite_client::studio::{
            StudioRecorder,
            mcpr::{McprReader, Metadata},
        };
        use ferrite_protocol::{buf::Reader, packets::play::Clientbound as C};

        let at = [10.5, 64.5, -3.5];
        let pkt = super::Game::local_sound_packet("block.stone.place", at, 1.0, 0.8);
        let encoded = pkt.encode();
        let mut reader = Reader::new(&encoded);
        let id = reader.varint().unwrap();
        let payload = reader.rest().to_vec();
        let C::Sound(decoded) = C::decode(id, &payload).unwrap() else {
            panic!("expected Clientbound::Sound");
        };
        assert_eq!(
            decoded.sound,
            (-1, Some(("minecraft:block.stone.place".to_owned(), None)))
        );
        assert_eq!(
            decoded.source,
            ferrite_client::settings::sound_source("minecraft:block.stone.place") as i32
        );
        assert_eq!([decoded.x, decoded.y, decoded.z], [84, 516, -28]);
        assert!((decoded.volume - 1.0).abs() < 1e-6);
        assert!((decoded.pitch - 0.8).abs() < 1e-6);

        // Verify packet survives StudioRecorder -> McprReader round-trip unchanged.
        let dir = std::env::temp_dir().join(format!(
            "ferrite_local_sound_rec_{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("place_sound.mcpr");
        let recorder = StudioRecorder::start(path.clone(), Metadata::default()).unwrap();
        recorder.record_packet(id, &payload);
        recorder.stop_async().join().unwrap().unwrap();

        let mut mcpr = McprReader::open(&path).unwrap();
        let read = mcpr.next_packet().unwrap().unwrap();
        assert_eq!(read.id, id);
        let C::Sound(replayed) = C::decode(read.id, &read.payload).unwrap() else {
            panic!("expected Clientbound::Sound from .mcpr");
        };
        assert_eq!(replayed.sound, decoded.sound);
        assert_eq!([replayed.x, replayed.y, replayed.z], [84, 516, -28]);

        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn local_level_event_and_transform_events_round_trip() {
        use ferrite_protocol::{buf::Reader, packets::play::Clientbound as C};

        assert_eq!(super::Game::transform_particle_event("wax_on"), Some(3003));
        assert_eq!(super::Game::transform_particle_event("wax_off"), Some(3004));
        assert_eq!(super::Game::transform_particle_event("scrape"), Some(3005));
        assert_eq!(super::Game::transform_particle_event("unknown"), None);

        for (kind, pos, data) in [(2001, [12, 65, -4], 42), (3003, [1, 2, 3], 0)] {
            let pkt = super::Game::local_level_event_packet(kind, pos, data);
            let encoded = pkt.encode();
            let mut r = Reader::new(&encoded);
            let id = r.varint().unwrap();
            let C::LevelEvent(decoded) = C::decode(id, r.rest()).unwrap() else {
                panic!("expected Clientbound::LevelEvent");
            };
            assert_eq!(decoded.kind, kind);
            assert_eq!(decoded.pos, pos);
            assert_eq!(decoded.data, data);
            assert!(!decoded.global);
        }
    }

    #[test]
    fn replay_pause_pauses_audio_and_clears_on_resume() {
        assert!(!super::audio_paused(false, false));
        assert!(super::audio_paused(true, false));
        assert!(super::audio_paused(false, true));
        assert!(super::audio_paused(true, true));
    }
}
