//! `minecraft:crevasse` surface-carving feature (26.4+).
use super::{
    DecodeError, Object,
    block_feature::FeatureBlockBindings,
    block_predicate::BlockPredicate,
    feature::{FeatureError, FeatureWorld},
    feature_graph::FeatureExecutionError,
    int_range, number_text, optional,
    placement::PlacementContext,
    required,
    state_provider::BlockStateProvider,
    tree::kind,
    tree_blocks::{self as tb, TreeBlocks},
    value_provider::IntProvider,
};
use crate::registry::BlockStateId;
use ferrite_core::random::RandomSource;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

#[derive(Clone, Debug)]
struct CarveColumn {
    surface_pos: [i32; 3],
    original_surface_block: BlockStateId,
    depth: i32,
}

impl CarveColumn {
    fn bottom_y(&self) -> i32 {
        self.surface_pos[1].wrapping_sub(self.depth)
    }

    fn contains_y(&self, y: i32) -> bool {
        y >= self.bottom_y() && y <= self.surface_pos[1]
    }
}

#[derive(Clone, Debug)]
pub struct CrevasseFeature {
    max_width: i32,
    max_length: i32,
    min_footprint: i32,
    cursor_surface_search_range: i32,
    column_surface_search_range: i32,
    twistiness: f32,
    tapering: f32,
    turn_factor: f32,
    carve_depth: IntProvider,
    fill_depth: IntProvider,
    surface_block: BlockStateProvider,
    fill_block: BlockStateProvider,
    carvable_blocks: BlockPredicate,
    acceptable_barrier: BlockPredicate,
    air: BlockStateId,
    blocks: Arc<TreeBlocks>,
}

fn float_field(object: &Object, name: &'static str, min: f32, max: f32) -> Result<f32, DecodeError> {
    let value: f32 = number_text(required(object, name)?)?
        .parse()
        .map_err(|_| DecodeError::Field(name))?;
    if !value.is_finite() || value < min || value > max {
        return Err(DecodeError::Field(name));
    }
    Ok(value)
}

impl CrevasseFeature {
    pub(crate) fn decode(
        json: &str,
        bindings: &FeatureBlockBindings<'_>,
        depth: usize,
        remaining: &mut usize,
    ) -> Result<Self, DecodeError> {
        let object: Object = serde_json::from_str(json)?;
        if kind(&object)? != "minecraft:crevasse" {
            return Err(DecodeError::Field("crevasse type"));
        }
        let (providers, catalog, _) = bindings
            .simple_blocks
            .as_ref()
            .ok_or(DecodeError::Field("crevasse provider bindings"))?;
        let decode_provider = |name: &'static str, rem: &mut usize| {
            catalog.provider_with_budget(required(&object, name)?.get(), providers, depth + 1, rem)
        };
        let surface_block = decode_provider("surface_block", remaining)?;
        let fill_block = decode_provider("fill_block", remaining)?;
        let carvable_blocks = BlockPredicate::decode_with_blocks(
            required(&object, "carvable_blocks")?.get(),
            depth + 1,
            remaining,
            Some(bindings),
        )?;
        let acceptable_barrier = BlockPredicate::decode_with_blocks(
            required(&object, "acceptable_barrier")?.get(),
            depth + 1,
            remaining,
            Some(bindings),
        )?;
        Ok(Self {
            max_width: int_range(required(&object, "max_width")?, "max_width", 1, 64)?,
            max_length: int_range(required(&object, "max_length")?, "max_length", 1, 128)?,
            min_footprint: optional(&object, "min_footprint")
                .map(|raw| int_range(raw, "min_footprint", 1, 4096))
                .transpose()?
                .unwrap_or(1),
            cursor_surface_search_range: int_range(
                required(&object, "cursor_surface_search_range")?,
                "cursor_surface_search_range",
                1,
                128,
            )?,
            column_surface_search_range: int_range(
                required(&object, "column_surface_search_range")?,
                "column_surface_search_range",
                1,
                128,
            )?,
            twistiness: float_field(&object, "twistiness", 0.0, 64.0)?,
            tapering: float_field(&object, "tapering", 0.0, 1.0)?,
            turn_factor: float_field(&object, "turn_factor", 0.0, 4.0)?,
            carve_depth: IntProvider::decode(required(&object, "carve_depth")?, depth + 1, remaining)?,
            fill_depth: IntProvider::decode(required(&object, "fill_depth")?, depth + 1, remaining)?,
            surface_block,
            fill_block,
            carvable_blocks,
            acceptable_barrier,
            air: bindings.air[0],
            blocks: bindings.tree_blocks()?,
        })
    }

    pub(crate) fn place<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        random: &mut impl RandomSource,
        origin: [i32; 3],
    ) -> Result<bool, FeatureExecutionError<W::Error>> {
        let carve_depth = self.carve_depth.sample(random)?;
        let min_y = world.min_y().map_err(FeatureExecutionError::Query)?;
        if origin[1] <= min_y.wrapping_add(carve_depth) {
            return Ok(false);
        }
        let half_length = self.max_length / 2;
        let angle = random.next_float() * std::f32::consts::TAU;
        let fill_depth = self.fill_depth.sample(random)?;
        let mut columns = BTreeMap::new();
        for branch in 0..2 {
            self.append_branch_columns(
                &mut columns,
                world,
                origin,
                half_length,
                carve_depth,
                angle + (branch as f32) * std::f32::consts::PI,
                random,
            )?;
        }
        remove_disconnected_columns(&mut columns, origin);
        if (columns.len() as i32) < self.min_footprint {
            return Ok(false);
        }
        let min_surface_y = columns
            .values()
            .map(|c| c.surface_pos[1])
            .min()
            .unwrap_or(origin[1]);
        let fill_level = origin[1].wrapping_sub(fill_depth).min(min_surface_y.wrapping_sub(1));
        let mut ordered: Vec<CarveColumn> = columns.values().cloned().collect();
        ordered.sort_by_key(|c| (c.surface_pos[1], c.surface_pos[0], c.surface_pos[2]));
        for col in &ordered {
            self.carve_column(world, &columns, col, fill_level, random)?;
        }
        Ok(true)
    }

    fn find_carvable_surface<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        pos: [i32; 3],
        search_range: i32,
    ) -> Result<Option<([i32; 3], BlockStateId)>, FeatureExecutionError<W::Error>> {
        let start_y = pos[1].wrapping_add(search_range / 2);
        let above = world
            .block([pos[0], start_y.wrapping_add(1), pos[2]])
            .map_err(|e| FeatureExecutionError::Basic(FeatureError::World(e)))?;
        let mut was_air = self.blocks.is_air(above);
        let min_y = world
            .min_y()
            .map_err(FeatureExecutionError::Query)?
            .max(start_y.wrapping_sub(search_range));
        for y in (min_y..=start_y).rev() {
            let p = [pos[0], y, pos[2]];
            let state = world
                .block(p)
                .map_err(|e| FeatureExecutionError::Basic(FeatureError::World(e)))?;
            if was_air
                && self
                    .carvable_blocks
                    .test(world, p)
                    .map_err(FeatureExecutionError::Query)?
            {
                return Ok(Some((p, state)));
            }
            was_air = self.blocks.is_air(state);
        }
        Ok(None)
    }

    #[allow(clippy::too_many_arguments)]
    fn append_branch_columns<W: FeatureWorld + PlacementContext>(
        &self,
        columns: &mut BTreeMap<(i32, i32), CarveColumn>,
        world: &mut W,
        origin: [i32; 3],
        half_length: i32,
        carve_depth: i32,
        mut angle: f32,
        random: &mut impl RandomSource,
    ) -> Result<(), FeatureExecutionError<W::Error>> {
        let mut cx = f64::from(origin[0]);
        let mut cz = f64::from(origin[2]);
        let mut cy = origin[1];
        let mut turn = 0.0_f32;
        for step in 0..half_length {
            cx += f64::from(angle).cos();
            cz += f64::from(angle).sin();
            let g = random.next_gaussian() as f32;
            let f = random.next_float();
            turn = turn * 0.5 + g * f * self.twistiness;
            angle += turn * self.turn_factor;
            let cur_x = cx.floor() as i32;
            let cur_z = cz.floor() as i32;
            let Some((surface_pos, _)) =
                self.find_carvable_surface(world, [cur_x, cy, cur_z], self.cursor_surface_search_range)?
            else {
                continue;
            };
            let t = (step as f32) / (half_length.max(1) as f32);
            let scale = 1.0 - t * self.tapering;
            let half_width = ((self.max_width as f32) * 0.5 * scale).max(0.5);
            let radius_sq = half_width * half_width;
            let radius = half_width.ceil() as i32;
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    if ((dx * dx + dz * dz) as f32) > radius_sq {
                        continue;
                    }
                    let key = (cur_x.wrapping_add(dx), cur_z.wrapping_add(dz));
                    if columns.contains_key(&key) {
                        continue;
                    }
                    let Some((col_pos, col_state)) = self.find_carvable_surface(
                        world,
                        [key.0, surface_pos[1], key.1],
                        self.column_surface_search_range,
                    )?
                    else {
                        continue;
                    };
                    let mut depth = 1_i32;
                    while depth < carve_depth
                        && self
                            .carvable_blocks
                            .test(world, [key.0, col_pos[1].wrapping_sub(depth), key.1])
                            .map_err(FeatureExecutionError::Query)?
                    {
                        depth += 1;
                    }
                    columns.insert(
                        key,
                        CarveColumn {
                            surface_pos: col_pos,
                            original_surface_block: col_state,
                            depth: depth - 1,
                        },
                    );
                }
            }
            cy = surface_pos[1];
        }
        Ok(())
    }

    fn would_expose_side_liquid<W: FeatureWorld>(
        &self,
        world: &mut W,
        pos: [i32; 3],
    ) -> Result<bool, FeatureExecutionError<W::Error>> {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let state = world
                .block([pos[0].wrapping_add(dx), pos[1], pos[2].wrapping_add(dz)])
                .map_err(|e| FeatureExecutionError::Basic(FeatureError::World(e)))?;
            if self.blocks.has(state, tb::ANY_FLUID) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn seal_external_sides<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        columns: &BTreeMap<(i32, i32), CarveColumn>,
        col: &CarveColumn,
        pos: [i32; 3],
        fill_state: BlockStateId,
    ) -> Result<(), FeatureExecutionError<W::Error>> {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let neighbor = [pos[0].wrapping_add(dx), pos[1], pos[2].wrapping_add(dz)];
            if self
                .acceptable_barrier
                .test(world, neighbor)
                .map_err(FeatureExecutionError::Query)?
            {
                continue;
            }
            if let Some(other) = columns.get(&(neighbor[0], neighbor[2]))
                && other.contains_y(pos[1])
            {
                continue;
            }
            let existing = world
                .block(neighbor)
                .map_err(|e| FeatureExecutionError::Basic(FeatureError::World(e)))?;
            if self.blocks.same_block(existing, fill_state) {
                continue;
            }
            world
                .set_block(neighbor, col.original_surface_block, 2)
                .map_err(|e| FeatureExecutionError::Basic(FeatureError::World(e)))?;
        }
        Ok(())
    }

    fn seal_filled_bottom<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        col: &CarveColumn,
        pos: [i32; 3],
        fill_state: BlockStateId,
    ) -> Result<(), FeatureExecutionError<W::Error>> {
        let below = [pos[0], pos[1].wrapping_sub(1), pos[2]];
        if self
            .acceptable_barrier
            .test(world, below)
            .map_err(FeatureExecutionError::Query)?
        {
            return Ok(());
        }
        let existing = world
            .block(below)
            .map_err(|e| FeatureExecutionError::Basic(FeatureError::World(e)))?;
        if self.blocks.same_block(existing, fill_state) {
            return Ok(());
        }
        world
            .set_block(below, col.original_surface_block, 2)
            .map_err(|e| FeatureExecutionError::Basic(FeatureError::World(e)))?;
        Ok(())
    }

    fn carve_column<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        columns: &BTreeMap<(i32, i32), CarveColumn>,
        col: &CarveColumn,
        fill_level: i32,
        random: &mut impl RandomSource,
    ) -> Result<(), FeatureExecutionError<W::Error>> {
        let bottom = col.bottom_y();
        let mut carved = false;
        for y in (bottom..=col.surface_pos[1]).rev() {
            let pos = [col.surface_pos[0], y, col.surface_pos[2]];
            let fill_opt = self
                .fill_block
                .get_optional_state(world, random, pos)
                .map_err(FeatureExecutionError::Provider)?;
            let filled = fill_opt.is_some() && y <= fill_level;
            if !filled && self.would_expose_side_liquid(world, pos)? {
                break;
            }
            if filled && let Some(fill_state) = fill_opt {
                self.seal_external_sides(world, columns, col, pos, fill_state)?;
            }
            let target = if filled {
                fill_opt.unwrap_or(self.air)
            } else {
                self.air
            };
            world
                .set_block(pos, target, 2)
                .map_err(|e| FeatureExecutionError::Basic(FeatureError::World(e)))?;
            if filled && y == bottom && let Some(fill_state) = fill_opt {
                self.seal_filled_bottom(world, col, pos, fill_state)?;
            }
            carved = true;
        }
        if carved
            && let Some(surface) = self
                .surface_block
                .get_optional_state(world, random, col.surface_pos)
                .map_err(FeatureExecutionError::Provider)?
        {
            world
                .set_block(col.surface_pos, surface, 2)
                .map_err(|e| FeatureExecutionError::Basic(FeatureError::World(e)))?;
        }
        Ok(())
    }
}

fn has_steep_neighbor(columns: &BTreeMap<(i32, i32), CarveColumn>, col: &CarveColumn) -> bool {
    let [x, y, z] = col.surface_pos;
    [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().any(|(dx, dz)| {
        columns
            .get(&(x.wrapping_add(dx), z.wrapping_add(dz)))
            .is_some_and(|n| y.wrapping_sub(n.surface_pos[1]).abs() > 1)
    })
}

fn remove_disconnected_columns(columns: &mut BTreeMap<(i32, i32), CarveColumn>, origin: [i32; 3]) {
    let start_key = (origin[0], origin[2]);
    let Some(start) = columns.get(&start_key) else {
        columns.clear();
        return;
    };
    if has_steep_neighbor(columns, start) {
        columns.clear();
        return;
    }
    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    visited.insert(start_key);
    queue.push_back(start_key);
    while let Some((x, z)) = queue.pop_front() {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let next = (x.wrapping_add(dx), z.wrapping_add(dz));
            if visited.contains(&next) {
                continue;
            }
            let Some(col) = columns.get(&next) else {
                continue;
            };
            if has_steep_neighbor(columns, col) {
                continue;
            }
            visited.insert(next);
            queue.push_back(next);
        }
    }
    columns.retain(|k, _| visited.contains(k));
}
