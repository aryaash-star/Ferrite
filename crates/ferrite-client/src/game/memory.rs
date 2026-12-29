//! `ferrite-ctl memory`: what holds the game's memory, by category. The
//! process's resident set and the allocator's committed bytes say how much;
//! the census of the client's columns, the integrated server's levels, the
//! renderer's bookkeeping and the GPU allocator's resources by label say
//! where it goes. Bytes the census doesn't reach show as the difference.
use super::Game;
use ferrite_client::chunk::ColumnCensus;
use ferrite_client::fast_hash::FxHashSet;
use ferrite_client::world::World;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MB: f64 = 1048576.0;
const MIN_BUDGET_MB: u64 = 2048;
const POLL_INTERVAL: Duration = Duration::from_millis(1500);
const SOFT_PCT: u64 = 80;
const HARD_PCT: u64 = 92;
const RELEASE_PCT: u64 = 75;
const MIN_CLAMPED_RADIUS: i32 = 4;
const MAX_CLAMP_DELTA: i32 = 2;
const LOD_EVICT_BATCH: usize = 64;
const HOLD_SOFT_MAX_BYTES: u64 = 256 << 20;

/// Hitch-free runtime memory budget wired to the launcher's `FERRITE_MAX_RAM_MB` env var.
/// Disabled (`limit_bytes: None`) when unset, `0`, or unparseable.
pub(super) struct RamBudget {
    limit_bytes: Option<u64>,
    last_poll: Instant,
    /// Temporary reduction below `settings.render_distance` (0, 1, or 2).
    clamp_delta: i32,
    throttled: bool,
}

impl RamBudget {
    /// Reads `FERRITE_MAX_RAM_MB` once at startup. Unset/`0`/invalid leaves the budget disabled.
    pub(super) fn from_env() -> Self {
        let limit_bytes = std::env::var("FERRITE_MAX_RAM_MB")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&mb| mb > 0)
            .map(|mb| mb.max(MIN_BUDGET_MB).saturating_mul(1024 * 1024));
        if let Some(bytes) = limit_bytes {
            log::info!(
                "Ferrite: RAM budget enabled at {} MiB (soft {}%, hard {}%, release <{}%)",
                bytes >> 20,
                SOFT_PCT,
                HARD_PCT,
                RELEASE_PCT
            );
        }
        Self {
            limit_bytes,
            last_poll: Instant::now(),
            clamp_delta: 0,
            throttled: false,
        }
    }

    pub(super) fn effective_radius(&self, desired: i32) -> i32 {
        if self.clamp_delta <= 0 {
            desired
        } else {
            desired.saturating_sub(self.clamp_delta).max(MIN_CLAMPED_RADIUS)
        }
    }
}

fn mb(bytes: impl TryInto<u64>) -> f64 {
    let bytes: u64 = bytes.try_into().unwrap_or(0);
    (bytes as f64 / MB * 10.0).round() / 10.0
}

/// The columns of `worlds`, each section counted once however many columns
/// (or worlds) share it.
fn census<'a>(worlds: impl IntoIterator<Item = &'a World>) -> ColumnCensus {
    let mut census = ColumnCensus::default();
    let mut seen = FxHashSet::default();
    for world in worlds {
        for chunk in world.chunks.values() {
            chunk.census(&mut census, &mut seen);
        }
    }
    census
}

fn census_json(c: &ColumnCensus) -> Value {
    json!({
        "total_mb": mb(c.total_bytes()),
        "columns": c.columns,
        "sections": c.sections,
        "unique_sections": c.unique_sections,
        "uniform_block_sections": c.uniform_block_sections,
        "light_arrays": c.light_arrays,
        "blocks_mb": mb(c.block_bytes),
        "biomes_mb": mb(c.biome_bytes),
        "light_mb": mb(c.light_bytes),
        "heightmaps_mb": mb(c.heightmap_bytes),
        "section_records_mb": mb(c.section_record_bytes),
        "column_records_mb": mb(c.column_bytes),
    })
}

/// The sections of `worlds` that are also in `others` (by address), and
/// their heap bytes: what one copy of them costs.
fn shared<'a>(
    worlds: impl IntoIterator<Item = &'a World>,
    others: &FxHashSet<usize>,
) -> (usize, usize) {
    let mut seen = FxHashSet::default();
    let (mut count, mut bytes) = (0, 0);
    for world in worlds {
        for chunk in world.chunks.values() {
            for section in &chunk.sections {
                let at = Arc::as_ptr(section) as usize;
                if others.contains(&at) && seen.insert(at) {
                    count += 1;
                    bytes += section.heap_bytes();
                }
            }
        }
    }
    (count, bytes)
}

impl Game<'_> {
    fn all_worlds(&self) -> impl Iterator<Item = &World> {
        std::iter::once(&self.world).chain(self.levels.parked_worlds())
    }
    /// The census of this game's levels: the one in place and the parked ones.
    fn level_census(&self) -> ColumnCensus {
        census(self.all_worlds())
    }
    /// The addresses of this game's sections.
    fn section_addresses(&self) -> FxHashSet<usize> {
        self.all_worlds()
            .flat_map(|w| w.chunks.values())
            .flat_map(|c| c.sections.iter().map(|s| Arc::as_ptr(s) as usize))
            .collect()
    }

    pub(super) fn memory_report(&self) -> Value {
        let (commit, peak_commit) = ferrite_threads::allocator_commit();
        let client = self.level_census();
        // The single-player server thread's own levels: a second copy of the
        // columns both hold, unless they share sections.
        let server = self
            .integrated
            .as_ref()
            .and_then(|i| i.call(|g| (g.level_census(), g.section_addresses())));
        // The server thread's generation: proto chunks waiting for their
        // neighbours, and the light jobs' views of them.
        let generation = self.integrated.as_ref().and_then(|i| {
            i.call(|g| {
                let c = g.streaming.proto_census();
                let [blocks, lists, heightmaps, other, biomes, records] = c.bytes;
                json!({
                    "protos": c.protos,
                    "protos_mb": mb(c.bytes.iter().sum::<usize>()),
                    "proto_blocks_mb": mb(blocks),
                    "proto_section_lists_mb": mb(lists),
                    "proto_heightmaps_mb": mb(heightmaps),
                    "proto_other_terrain_mb": mb(other),
                    "proto_biomes_mb": mb(biomes),
                    "proto_records_mb": mb(records),
                    "proto_sections_by_bits": c.sections_by_bits,
                    "light_views": c.light_views,
                    "light_views_mb": mb(c.light_view_bytes),
                    "caches": c.caches.iter().map(|(name, n, bytes)| json!([name, n, bytes.map(mb)])).collect::<Vec<_>>(),
                    "stages": g.streaming.stages().iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
                })
            })
        });
        // The window's sections the server thread holds too (lan/handoff.rs).
        let shared = server.as_ref().map(|(_, at)| {
            let (sections, bytes) = shared(self.all_worlds(), at);
            json!({ "sections": sections, "mb": mb(bytes) })
        });
        let renderer = self.renderer.as_ref().map(|r| {
            let [arenas, vertices] = r.section_vertex_bytes();
            let cpu: serde_json::Map<String, Value> = r
                .cpu_census()
                .into_iter()
                .map(|(k, v)| (format!("{k}_mb"), mb(v).into()))
                .collect();
            let gpu = r
                .gpu_memory_by_label()
                .map(|(allocated, reserved, labels)| {
                    json!({
                        "allocated_mb": mb(allocated),
                        "reserved_mb": mb(reserved),
                        "by_label_mb": labels
                            .iter()
                            .take(40)
                            .map(|(label, bytes)| json!([label, mb(*bytes)]))
                            .collect::<Vec<_>>(),
                    })
                });
            json!({
                "section_arenas_mb": mb(arenas),
                "section_vertices_mb": mb(vertices),
                "cpu": cpu,
                "gpu": gpu,
            })
        });
        json!({
            "process": {
                "resident_mb": ferrite_threads::process_memory::resident_bytes().map(mb),
                "allocator_commit_mb": mb(commit),
                "allocator_peak_commit_mb": mb(peak_commit),
            },
            "render_distance": self.streaming.radius,
            "client_columns": census_json(&client),
            "server_columns": server.as_ref().map(|(c, _)| census_json(c)),
            "shared_with_server": shared,
            "server_generation": generation,
            "far_tiles": self.lod.as_ref().map(|lod| {
                let (active, cached) = lod.stats();
                json!({ "active": active, "cached": cached })
            }),
            "renderer": renderer,
            // A build with the `alloc-census` feature: the live heap by the
            // startup step, span or pool job that allocated it, else its thread.
            "heap_by_tag_mb": ferrite_threads::HEAP_CENSUS.then(|| {
                ferrite_threads::heap_census::census()
                    .into_iter()
                    .take(60)
                    .map(|(tag, bytes)| json!([tag, mb(bytes.max(0) as u64)]))
                    .collect::<Vec<_>>()
            }),
        })
    }

    /// Low-frequency (1.5s) RAM budget check. Zero per-frame overhead.
    pub(super) fn tick_ram_budget(&mut self) {
        let Some(limit) = self.ram_budget.limit_bytes else {
            return;
        };
        if self.ram_budget.last_poll.elapsed() < POLL_INTERVAL {
            return;
        }
        self.ram_budget.last_poll = Instant::now();

        let Some(rss) = ferrite_threads::process_memory::resident_bytes() else {
            return;
        };
        let (commit, _) = ferrite_threads::allocator_commit();
        let commit = commit as u64;

        let soft = limit.saturating_mul(SOFT_PCT) / 100;
        let hard = limit.saturating_mul(HARD_PCT) / 100;
        let release = limit.saturating_mul(RELEASE_PCT) / 100;

        let mut drained = false;
        if rss >= soft || commit >= soft {
            if let Some(lod) = &mut self.lod {
                let evicted = lod.evict_kept_oldest(LOD_EVICT_BATCH);
                if evicted > 0 {
                    drained = true;
                }
            }
            if let Some(renderer) = &mut self.renderer {
                let hold_cap = (limit / 10).min(HOLD_SOFT_MAX_BYTES);
                if renderer.release_hold_if_over(hold_cap) {
                    drained = true;
                }
                renderer.trim_arenas();
            }
        }

        // Windows RSS guard: mimalloc/Windows may retain freed heap pages in RSS even after
        // caches are drained. Only hold/enter hard clamp when live commit also remains high.
        let hard_pressure = rss >= hard && commit >= soft;
        let can_release = rss < release || (commit < release && !drained);

        if hard_pressure {
            self.ram_budget.throttled = true;
            self.streaming.ram_throttle = true;
            if self.ram_budget.clamp_delta < MAX_CLAMP_DELTA {
                self.ram_budget.clamp_delta += 1;
            }
            let effective = self.ram_budget.effective_radius(self.settings.render_distance);
            if effective < self.streaming.radius {
                log::warn!(
                    "Ferrite: RAM budget pressure (rss={} MiB, commit={} MiB, limit={} MiB); clamping streaming radius {} -> {}",
                    rss >> 20,
                    commit >> 20,
                    limit >> 20,
                    self.streaming.radius,
                    effective
                );
                self.streaming.radius = effective;
            }
        } else if can_release && (self.ram_budget.throttled || self.ram_budget.clamp_delta > 0) {
            self.ram_budget.throttled = false;
            self.streaming.ram_throttle = false;
            self.ram_budget.clamp_delta = 0;
            self.streaming.radius = self.settings.render_distance;
            log::info!(
                "Ferrite: RAM budget pressure cleared (rss={} MiB, commit={} MiB, limit={} MiB); restored streaming radius to {}",
                rss >> 20,
                commit >> 20,
                limit >> 20,
                self.streaming.radius
            );
        }
    }
}
