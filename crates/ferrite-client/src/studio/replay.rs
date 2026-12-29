//! Studio Replay Playback Driver
//!
//! Feeds recorded `.mcpr` packet streams into the client's packet processing
//! loop at user-controlled playback speeds (slow-motion, 1x, fast-forward, pause).

use super::{
    mcpr::{Marker, McprReader, McprWriter, Metadata, TimestampedPacket},
    spline::CameraTrack,
};
use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};

/// Playback controller driving recorded packets according to a virtual timeline.
pub struct ReplayDriver {
    pub metadata: Metadata,
    reader: McprReader,
    path: PathBuf,
    cursor_ms: f64,
    speed: f64,
    paused: bool,
    looping: bool,
    finished: bool,
    next_packet_cache: Option<TimestampedPacket>,
}

impl ReplayDriver {
    /// Open an `.mcpr` recording archive for replay playback.
    pub fn open(path: &Path) -> io::Result<Self> {
        let mut reader = McprReader::open(path)?;
        validate_metadata(&reader.metadata)?;
        let metadata = reader.metadata.clone();
        let next_packet_cache = reader.next_packet()?;
        let first = next_packet_cache
            .as_ref()
            .ok_or_else(|| invalid_replay("recording contains no play-state packets"))?;
        validate_play_stream_start(first)?;

        Ok(Self {
            metadata,
            reader,
            path: path.to_path_buf(),
            cursor_ms: 0.0,
            speed: 1.0,
            paused: false,
            looping: false,
            finished: false,
            next_packet_cache,
        })
    }

    /// Current timeline position in milliseconds.
    pub fn position_ms(&self) -> u32 {
        self.cursor_ms as u32
    }

    /// Total recording duration in milliseconds.
    pub fn duration_ms(&self) -> u32 {
        self.metadata.duration
    }

    /// Total number of indexed packets in the recording stream.
    pub fn packet_count(&self) -> usize {
        self.reader.total_packets()
    }

    /// Synchronized biome registry names recorded in `metaData.json`, if present.
    pub fn biome_registry(&self) -> Option<&[String]> {
        self.metadata.biome_registry.as_deref()
    }

    /// Synchronized dimension type registry names recorded in `metaData.json`, if present.
    pub fn dimension_types(&self) -> Option<&[String]> {
        self.metadata.dimension_types.as_deref()
    }

    /// Synchronized world clock registry names recorded in `metaData.json`, if present.
    pub fn world_clocks(&self) -> Option<&[String]> {
        self.metadata.world_clocks.as_deref()
    }

    /// Camera keyframes saved alongside the packet stream, if present.
    pub fn camera_track(&self) -> Option<&CameraTrack> {
        self.reader.camera_track.as_ref()
    }

    /// Markers saved alongside the packet stream, in timeline order.
    pub fn markers(&self) -> &[Marker] {
        &self.reader.markers
    }

    /// Add a bookmark at the current playhead and persist it in `markers.json`.
    pub fn add_marker(&mut self, label: String) -> io::Result<Marker> {
        let marker = Marker {
            time_ms: self.position_ms(),
            label,
        };
        let mut markers = self.reader.markers.clone();
        markers.push(marker.clone());
        markers.sort_by_key(|entry| entry.time_ms);
        McprWriter::replace_markers(&self.path, &markers)?;
        self.reader.markers = markers;
        Ok(marker)
    }

    /// Save the edited camera path in the recording archive.
    pub fn save_camera_track(&mut self, track: &CameraTrack) -> io::Result<()> {
        McprWriter::replace_camera_track(&self.path, track)?;
        self.reader.camera_track = (!track.is_empty()).then(|| track.clone());
        Ok(())
    }

    /// Current playback progress as a fraction from 0.0 to 1.0.
    pub fn progress(&self) -> f32 {
        if self.metadata.duration == 0 {
            0.0
        } else {
            (self.cursor_ms / self.metadata.duration as f64).clamp(0.0, 1.0) as f32
        }
    }

    /// Current playback speed multiplier (e.g. 0.25, 1.0, 2.0).
    pub fn speed(&self) -> f64 {
        self.speed
    }

    /// Set playback speed multiplier. Clamped between 0.01x and 20.0x.
    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed.clamp(0.01, 20.0);
    }

    /// Check if playback is paused.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Set paused state.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Toggle paused state.
    pub fn toggle_pause(&mut self) {
        self.paused = !self.paused;
    }

    /// Set whether replay should loop when reaching the end.
    pub fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
    }

    /// Check if playback reached the end of the recording.
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// Advance virtual time by `delta` and collect all packets scheduled up to the new time.
    pub fn advance(&mut self, delta: Duration) -> io::Result<Vec<TimestampedPacket>> {
        let mut ready = Vec::new();
        let _ = self.advance_into(delta, &mut ready)?;
        Ok(ready)
    }

    /// Advance virtual time by `delta` and append all packets scheduled up to
    /// the new time into `out`, reusing its capacity across frames.
    /// Returns `Ok(true)` when a looping replay reached the end and the caller
    /// should perform a full reconstruction back at timestamp `0`.
    pub fn advance_into(
        &mut self,
        delta: Duration,
        out: &mut Vec<TimestampedPacket>,
    ) -> io::Result<bool> {
        self.advance_ms_into(delta.as_secs_f64() * 1000.0 * self.speed, out)
    }

    /// Advance virtual time by an explicit millisecond step (already scaled by
    /// playback speed) and append all scheduled packets into `out`.
    pub fn advance_ms_into(
        &mut self,
        delta_ms: f64,
        out: &mut Vec<TimestampedPacket>,
    ) -> io::Result<bool> {
        out.clear();
        if self.paused || self.finished {
            return Ok(false);
        }

        self.cursor_ms += delta_ms;

        let target_ms = self.cursor_ms as u32;
        let mut looped = false;

        loop {
            let Some(pkt) = &self.next_packet_cache else {
                if self.cursor_ms >= self.metadata.duration as f64 {
                    if self.looping {
                        looped = true;
                    } else {
                        self.finished = true;
                    }
                }
                break;
            };

            if pkt.timestamp_ms <= target_ms {
                out.push(self.next_packet_cache.take().unwrap());
                self.next_packet_cache = self.reader.next_packet()?;
            } else {
                break;
            }
        }

        Ok(looped)
    }

    /// Seek directly to a specific timestamp in milliseconds.
    pub fn seek(&mut self, target_ms: u32) -> io::Result<()> {
        let clamped_ms = target_ms.min(self.metadata.duration);
        self.cursor_ms = clamped_ms as f64;
        self.finished = false;

        self.reader.seek_to_timestamp(clamped_ms)?;
        self.next_packet_cache = self.reader.next_packet()?;
        Ok(())
    }

    /// Seek from the beginning and return all packets needed to reconstruct the
    /// replay state at `target_ms`. The first packet after the target remains
    /// cached for normal playback.
    pub fn seek_and_collect(&mut self, target_ms: u32) -> io::Result<Vec<TimestampedPacket>> {
        let target_ms = target_ms.min(self.metadata.duration);
        self.reader.seek_to_timestamp(0)?;
        self.next_packet_cache = self.reader.next_packet()?;

        let mut packets = Vec::new();
        while self
            .next_packet_cache
            .as_ref()
            .is_some_and(|packet| packet.timestamp_ms <= target_ms)
        {
            packets.push(self.next_packet_cache.take().expect("checked above"));
            self.next_packet_cache = self.reader.next_packet()?;
        }

        self.cursor_ms = target_ms as f64;
        self.finished = false;
        Ok(packets)
    }

    /// Move forward from the current cursor and return the newly crossed packets.
    pub fn seek_forward(&mut self, target_ms: u32) -> io::Result<Vec<TimestampedPacket>> {
        let target_ms = target_ms.min(self.metadata.duration);
        if (target_ms as f64) < self.cursor_ms {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "cannot seek backwards without rebuilding replay state",
            ));
        }

        let mut packets = Vec::new();
        while self
            .next_packet_cache
            .as_ref()
            .is_some_and(|packet| packet.timestamp_ms <= target_ms)
        {
            packets.push(self.next_packet_cache.take().expect("checked above"));
            self.next_packet_cache = self.reader.next_packet()?;
        }

        self.cursor_ms = target_ms as f64;
        self.finished = false;
        Ok(packets)
    }

    /// Rewind playback to the beginning.
    pub fn restart(&mut self) -> io::Result<()> {
        self.seek(0)
    }
}

fn invalid_replay(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn validate_metadata(metadata: &Metadata) -> io::Result<()> {
    if metadata.file_format != "MCPR" {
        return Err(invalid_replay(format!(
            "unsupported replay file format {:?}",
            metadata.file_format
        )));
    }
    if metadata.file_format_version != 14 {
        return Err(invalid_replay(format!(
            "unsupported MCPR format version {}; this build supports 14",
            metadata.file_format_version
        )));
    }
    match metadata.protocol {
        Some(protocol) if protocol == ferrite_protocol::PROTOCOL_VERSION => {}
        Some(protocol) => {
            return Err(invalid_replay(format!(
                "unsupported Minecraft protocol {protocol}; this build supports {}",
                ferrite_protocol::PROTOCOL_VERSION
            )));
        }
        None => {
            return Err(invalid_replay(
                "replay does not declare a Minecraft protocol version",
            ));
        }
    }
    Ok(())
}

/// Playback uses the Play packet table, so refuse streams that do not start
/// with the Play login snapshot before interpreting later packet IDs.
fn validate_play_stream_start(first: &TimestampedPacket) -> io::Result<()> {
    let packet = ferrite_protocol::packets::play::Clientbound::decode(first.id, &first.payload)
        .map_err(|error| invalid_replay(format!("invalid initial play packet: {error}")))?;
    if !matches!(
        packet,
        ferrite_protocol::packets::play::Clientbound::Login(_)
    ) {
        return Err(invalid_replay(
            "recording does not start with the Play Login packet",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::studio::mcpr::McprWriter;
    use std::fs;

    fn play_login_packet() -> (i32, Vec<u8>) {
        use ferrite_protocol::{buf::Reader, packets::play};

        let encoded = play::Clientbound::Login(play::Login {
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
        })
        .encode();
        let mut reader = Reader::new(&encoded);
        let id = reader.varint().unwrap();
        (id, reader.rest().to_vec())
    }

    #[test]
    fn playback_refuses_unknown_format_or_protocol_metadata() {
        let mut metadata = Metadata::default();
        assert!(validate_metadata(&metadata).is_ok());

        metadata.file_format = "OTHER".into();
        assert_eq!(
            validate_metadata(&metadata).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        metadata = Metadata::default();
        metadata.file_format_version = 13;
        assert_eq!(
            validate_metadata(&metadata).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        metadata = Metadata::default();
        metadata.protocol = None;
        assert_eq!(
            validate_metadata(&metadata).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        metadata.protocol = Some(ferrite_protocol::PROTOCOL_VERSION + 1);
        assert_eq!(
            validate_metadata(&metadata).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn playback_requires_a_play_login_phase_start() {
        let (id, payload) = play_login_packet();
        assert!(validate_play_stream_start(&TimestampedPacket::new(0, id, payload)).is_ok());

        use ferrite_protocol::packets::play;
        let encoded =
            play::Clientbound::SetChunkCacheCenter(play::SetChunkCacheCenter { x: 0, z: 0 })
                .encode();
        let mut reader = ferrite_protocol::buf::Reader::new(&encoded);
        let id = reader.varint().unwrap();
        assert_eq!(
            validate_play_stream_start(&TimestampedPacket::new(0, id, reader.rest().to_vec()))
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn test_replay_driver_advance_and_speed() {
        let temp_dir =
            std::env::temp_dir().join(format!("replay_driver_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let mcpr_path = temp_dir.join("driver_test.mcpr");

        let meta = Metadata {
            duration: 1000,
            ..Default::default()
        };
        let mut writer = McprWriter::new(mcpr_path.clone(), meta).unwrap();
        let (login_id, login_payload) = play_login_packet();
        writer.write_packet(0, login_id, &login_payload).unwrap();
        writer.write_packet(0, 0x01, &[1]).unwrap();
        writer.write_packet(100, 0x02, &[2]).unwrap();
        writer.write_packet(200, 0x03, &[3]).unwrap();
        writer.write_packet(500, 0x04, &[4]).unwrap();
        writer.finish(1000).unwrap();

        let mut driver = ReplayDriver::open(&mcpr_path).unwrap();
        assert_eq!(driver.position_ms(), 0);
        assert_eq!(driver.duration_ms(), 1000);

        // Advance 50ms at 1.0x -> receives packet at 0ms
        let batch1 = driver.advance(Duration::from_millis(50)).unwrap();
        assert_eq!(batch1.len(), 2);
        assert_eq!(batch1[0].id, login_id);
        assert_eq!(batch1[1].id, 0x01);

        // Advance another 100ms (now 150ms) -> receives packet at 100ms
        let batch2 = driver.advance(Duration::from_millis(100)).unwrap();
        assert_eq!(batch2.len(), 1);
        assert_eq!(batch2[0].id, 0x02);

        // Paused -> advance produces nothing
        driver.set_paused(true);
        let batch_paused = driver.advance(Duration::from_millis(200)).unwrap();
        assert!(batch_paused.is_empty());
        driver.set_paused(false);

        // Speed 2.0x -> advance 100ms real time advances 200ms virtual time (150ms -> 350ms)
        driver.set_speed(2.0);
        let batch3 = driver.advance(Duration::from_millis(100)).unwrap();
        assert_eq!(batch3.len(), 1);
        assert_eq!(batch3[0].id, 0x03);

        // Seek back to 0
        driver.seek(0).unwrap();
        assert_eq!(driver.position_ms(), 0);

        let _ = fs::remove_file(mcpr_path);
        let _ = fs::remove_dir(temp_dir);
    }

    #[test]
    fn seek_reconstructs_packets_and_forward_seek_skips_consumed_packets() {
        let temp_dir =
            std::env::temp_dir().join(format!("replay_driver_seek_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let mcpr_path = temp_dir.join("seek_test.mcpr");
        let meta = Metadata {
            duration: 1000,
            ..Default::default()
        };
        let mut writer = McprWriter::new(mcpr_path.clone(), meta).unwrap();
        let (login_id, login_payload) = play_login_packet();
        writer.write_packet(0, login_id, &login_payload).unwrap();
        for (timestamp, id) in [(0, 1), (100, 2), (200, 3), (500, 4)] {
            writer.write_packet(timestamp, id, &[id as u8]).unwrap();
        }
        writer.finish(1000).unwrap();

        let mut driver = ReplayDriver::open(&mcpr_path).unwrap();
        let at_200 = driver.seek_and_collect(200).unwrap();
        assert_eq!(
            at_200.iter().map(|packet| packet.id).collect::<Vec<_>>(),
            [login_id, 1, 2, 3]
        );
        assert_eq!(driver.position_ms(), 200);

        let forward = driver.seek_forward(500).unwrap();
        assert_eq!(
            forward.iter().map(|packet| packet.id).collect::<Vec<_>>(),
            [4]
        );
        assert_eq!(driver.position_ms(), 500);

        let _ = fs::remove_file(mcpr_path);
        let _ = fs::remove_dir(temp_dir);
    }

    #[test]
    fn advance_into_returns_loop_signal_without_internal_reset() {
        let temp_dir =
            std::env::temp_dir().join(format!("replay_driver_loop_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&temp_dir);
        let mcpr_path = temp_dir.join("loop_test.mcpr");
        let meta = Metadata {
            duration: 200,
            ..Default::default()
        };
        let mut writer = McprWriter::new(mcpr_path.clone(), meta).unwrap();
        let (login_id, login_payload) = play_login_packet();
        writer.write_packet(0, login_id, &login_payload).unwrap();
        writer.finish(200).unwrap();

        let mut driver = ReplayDriver::open(&mcpr_path).unwrap();
        driver.set_looping(true);
        let mut out = Vec::new();
        let looped = driver.advance_into(Duration::from_millis(250), &mut out).unwrap();
        assert!(looped, "looping replay should signal caller to reconstruct at 0");
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, login_id);

        let _ = fs::remove_file(mcpr_path);
        let _ = fs::remove_dir(temp_dir);
    }

    #[test]
    fn registry_metadata_round_trips_and_legacy_metadata_still_loads() {
        let temp_dir =
            std::env::temp_dir().join(format!("replay_driver_registry_meta_{}", std::process::id()));
        fs::create_dir_all(&temp_dir).unwrap();
        let mcpr_path = temp_dir.join("registry_meta.mcpr");
        let meta = Metadata {
            duration: 500,
            self_id: 42,
            biome_registry: Some(vec![
                "minecraft:badlands".into(),
                "minecraft:plains".into(),
                "minecraft:savanna".into(),
            ]),
            dimension_types: Some(vec![
                "minecraft:overworld".into(),
                "minecraft:the_nether".into(),
            ]),
            world_clocks: Some(vec![
                "minecraft:overworld".into(),
                "minecraft:the_end".into(),
            ]),
            ..Default::default()
        };
        let mut writer = McprWriter::new(mcpr_path.clone(), meta).unwrap();
        let (login_id, login_payload) = play_login_packet();
        writer.write_packet(0, login_id, &login_payload).unwrap();
        writer.finish(500).unwrap();

        let driver = ReplayDriver::open(&mcpr_path).unwrap();
        assert_eq!(driver.metadata.self_id, 42);
        assert_eq!(
            driver.biome_registry(),
            Some(
                [
                    "minecraft:badlands".to_owned(),
                    "minecraft:plains".to_owned(),
                    "minecraft:savanna".to_owned()
                ]
                .as_slice()
            )
        );
        assert_eq!(
            driver.dimension_types(),
            Some(
                [
                    "minecraft:overworld".to_owned(),
                    "minecraft:the_nether".to_owned()
                ]
                .as_slice()
            )
        );
        assert_eq!(
            driver.world_clocks(),
            Some(
                [
                    "minecraft:overworld".to_owned(),
                    "minecraft:the_end".to_owned()
                ]
                .as_slice()
            )
        );

        let legacy_json = r#"{
            "singleplayer": true,
            "serverName": "local",
            "duration": 100,
            "date": 0,
            "mcversion": "26.1.2",
            "fileFormat": "MCPR",
            "fileFormatVersion": 14,
            "protocol": 775,
            "generator": "Ferrite Studio",
            "selfId": 7,
            "players": []
        }"#;
        let legacy: Metadata = serde_json::from_str(legacy_json).unwrap();
        assert!(validate_metadata(&legacy).is_ok());
        assert_eq!(legacy.biome_registry, None);
        assert_eq!(legacy.dimension_types, None);
        assert_eq!(legacy.world_clocks, None);

        fs::remove_file(mcpr_path).unwrap();
        fs::remove_dir(temp_dir).unwrap();
    }
}
