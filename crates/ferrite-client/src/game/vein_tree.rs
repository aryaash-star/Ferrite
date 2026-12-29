use super::*;
use ferrite_world::registry::BlockStateId;
use std::collections::{HashSet, VecDeque};

impl Game<'_> {
    fn player_is_sneaking(&self) -> bool {
        self.keys.held(Mapping::Sneak)
    }

    fn tool_remaining_durability(&self) -> Option<u32> {
        let stack = self.held()?;
        let max = self.items().mining_damage_capacity(stack);
        if max <= 0 {
            return None;
        }
        let used = stack.damage.max(0) as u32;
        Some((max as u32).saturating_sub(used))
    }

    fn held_tool_damage(&self) -> Option<u32> {
        self.held().map(|s| s.damage)
    }

    fn restore_held_tool_damage(&mut self, orig_damage: Option<u32>) {
        if let (Some(dmg), Some(stack)) = (orig_damage, self.held_mut()) {
            stack.damage = dmg;
        }
    }

    fn pattern_matches(pattern: &str, name: &str) -> bool {
        let bare = name.strip_prefix("minecraft:").unwrap_or(name);
        let pat = pattern.strip_prefix("minecraft:").unwrap_or(pattern);
        if let Some(suffix) = pat.strip_prefix('*') {
            bare.ends_with(suffix)
        } else if let Some(prefix) = pat.strip_suffix('*') {
            bare.starts_with(prefix)
        } else {
            bare == pat
        }
    }

    fn is_veinminer_target(blocks: &[String], name: &str) -> bool {
        if blocks.is_empty() {
            let bare = name.strip_prefix("minecraft:").unwrap_or(name);
            return bare.ends_with("_ore")
                || matches!(bare, "ancient_debris" | "glowstone" | "amethyst_cluster");
        }
        blocks.iter().any(|p| Self::pattern_matches(p, name))
    }

    fn has_valid_veinminer_tool(&self, origin_name: &str, origin_state: BlockStateId) -> bool {
        let facts = self.res.facts().get(origin_state);
        if !facts.requires_tool {
            return true;
        }
        let Some(stack) = self.held() else {
            return false;
        };
        if stack.count <= 0 || &*stack.item == "minecraft:air" {
            return false;
        }
        if self.res.items().correct_for_drops(Some(stack), origin_name) {
            return true;
        }
        let item_bare = stack.item.strip_prefix("minecraft:").unwrap_or(&stack.item);
        let block_bare = origin_name.strip_prefix("minecraft:").unwrap_or(origin_name);
        if block_bare.ends_with("_ore") || block_bare == "ancient_debris" {
            return item_bare.ends_with("_pickaxe");
        }
        false
    }

    fn ore_family(name: &str) -> &str {
        let bare = name.strip_prefix("minecraft:").unwrap_or(name);
        bare.strip_prefix("deepslate_").unwrap_or(bare)
    }

    fn tree_species_for_log(
        name: &str,
        nether: bool,
        mushrooms: bool,
    ) -> Option<(&'static str, &'static [&'static str], &'static str, bool)> {
        let bare = name.strip_prefix("minecraft:").unwrap_or(name);
        match bare {
            "oak_log" | "oak_wood" | "stripped_oak_log" | "stripped_oak_wood" => {
                Some(("oak", &["oak_leaves"], "minecraft:oak_sapling", true))
            }
            "spruce_log" | "spruce_wood" | "stripped_spruce_log" | "stripped_spruce_wood" => {
                Some(("spruce", &["spruce_leaves"], "minecraft:spruce_sapling", false))
            }
            "birch_log" | "birch_wood" | "stripped_birch_log" | "stripped_birch_wood" => {
                Some(("birch", &["birch_leaves"], "minecraft:birch_sapling", false))
            }
            "jungle_log" | "jungle_wood" | "stripped_jungle_log" | "stripped_jungle_wood" => {
                Some(("jungle", &["jungle_leaves"], "minecraft:jungle_sapling", true))
            }
            "acacia_log" | "acacia_wood" | "stripped_acacia_log" | "stripped_acacia_wood" => {
                Some(("acacia", &["acacia_leaves"], "minecraft:acacia_sapling", true))
            }
            "dark_oak_log" | "dark_oak_wood" | "stripped_dark_oak_log" | "stripped_dark_oak_wood" => {
                Some(("dark_oak", &["dark_oak_leaves"], "minecraft:dark_oak_sapling", true))
            }
            "mangrove_log" | "mangrove_wood" | "stripped_mangrove_log" | "stripped_mangrove_wood" => {
                Some(("mangrove", &["mangrove_leaves"], "minecraft:mangrove_propagule", true))
            }
            "cherry_log" | "cherry_wood" | "stripped_cherry_log" | "stripped_cherry_wood" => {
                Some(("cherry", &["cherry_leaves"], "minecraft:cherry_sapling", true))
            }
            "pale_oak_log" | "pale_oak_wood" | "stripped_pale_oak_log" | "stripped_pale_oak_wood" => {
                Some(("pale_oak", &["pale_oak_leaves"], "minecraft:pale_oak_sapling", true))
            }
            "poplar_log" | "poplar_wood" | "stripped_poplar_log" | "stripped_poplar_wood" => {
                Some((
                    "poplar",
                    &["red_poplar_leaves", "orange_poplar_leaves", "yellow_poplar_leaves"],
                    "minecraft:poplar_sapling",
                    true,
                ))
            }
            "crimson_stem" | "crimson_hyphae" | "stripped_crimson_stem" | "stripped_crimson_hyphae" if nether => {
                Some(("crimson", &["nether_wart_block", "shroomlight"], "minecraft:crimson_fungus", true))
            }
            "warped_stem" | "warped_hyphae" | "stripped_warped_stem" | "stripped_warped_hyphae" if nether => {
                Some(("warped", &["warped_wart_block", "shroomlight"], "minecraft:warped_fungus", true))
            }
            "mushroom_stem" if mushrooms => {
                Some(("mushroom", &["red_mushroom_block", "brown_mushroom_block"], "minecraft:red_mushroom", true))
            }
            _ => None,
        }
    }

    fn is_upright_log(&self, state: BlockStateId) -> bool {
        let Some(reg_state) = self.pack.assets.registry.state(state) else {
            return true;
        };
        match reg_state.properties.get("axis").map(String::as_str) {
            Some("x") | Some("z") => false,
            _ => true,
        }
    }

    fn is_natural_leaf(&self, state: BlockStateId, expected_leaves: &[&str]) -> bool {
        let facts = self.res.facts().get(state);
        let bare = facts.name.strip_prefix("minecraft:").unwrap_or(&facts.name);
        if !expected_leaves.contains(&bare) {
            return false;
        }
        let Some(reg_state) = self.pack.assets.registry.state(state) else {
            return false;
        };
        reg_state.properties.get("persistent").map(String::as_str) != Some("true")
    }

    fn is_valid_soil_for_sapling(&self, below_pos: [i32; 3], sapling: &str) -> bool {
        let state = self.world.block(below_pos[0], below_pos[1], below_pos[2]);
        let name = &*self.res.facts().get(state).name;
        let bare = name.strip_prefix("minecraft:").unwrap_or(name);
        if sapling.contains("fungus") {
            matches!(bare, "crimson_nylium" | "warped_nylium" | "netherrack" | "soul_soil" | "dirt" | "podzol" | "mycelium")
        } else if sapling.contains("mushroom") {
            matches!(bare, "mycelium" | "podzol" | "dirt" | "grass_block" | "moss_block")
        } else {
            matches!(bare, "dirt" | "grass_block" | "podzol" | "coarse_dirt" | "rooted_dirt" | "moss_block" | "mud" | "muddy_mangrove_roots")
        }
    }

    pub(super) fn post_player_break_vein_or_tree(&mut self, origin: [i32; 3], broken_state: BlockStateId) {
        if self.creative || self.vein_tree_active {
            return;
        }
        let origin_name = self.res.facts().get(broken_state).name.clone();
        if self.try_tree_harvester(origin, &origin_name, broken_state) {
            return;
        }
        self.try_vein_miner(origin, &origin_name, broken_state);
    }

    fn try_vein_miner(&mut self, origin: [i32; 3], origin_name: &str, origin_state: BlockStateId) -> bool {
        let cfg = self.settings.extras.veinminer.clone();
        if !cfg.enabled {
            return false;
        }
        if cfg.must_sneak && !self.player_is_sneaking() {
            return false;
        }
        if !Self::is_veinminer_target(&cfg.blocks, origin_name) {
            return false;
        }
        if cfg.require_correct_tool && !self.has_valid_veinminer_tool(origin_name, origin_state) {
            return false;
        }
        let family = Self::ore_family(origin_name).to_owned();
        let mut queue = VecDeque::new();
        let mut visited = HashSet::new();
        let mut targets = Vec::new();
        visited.insert(origin);
        queue.push_back(origin);
        'bfs: while let Some(cur) = queue.pop_front() {
            if targets.len() >= cfg.max_blocks {
                break;
            }
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if dx == 0 && dy == 0 && dz == 0 {
                            continue;
                        }
                        let next = [cur[0] + dx, cur[1] + dy, cur[2] + dz];
                        if !visited.insert(next) {
                            continue;
                        }
                        let st = self.world.block(next[0], next[1], next[2]);
                        let nm = &*self.res.facts().get(st).name;
                        if Self::ore_family(nm) == family {
                            targets.push(next);
                            queue.push_back(next);
                            if targets.len() >= cfg.max_blocks {
                                break 'bfs;
                            }
                        }
                    }
                }
            }
        }
        if targets.is_empty() {
            return false;
        }
        self.vein_tree_active = true;
        self.vein_tree_skip_damage = !cfg.damage_tool;
        let orig_damage = self.held_tool_damage();
        let prev_collect = if cfg.merge_drops {
            Some(self.break_collect.take().unwrap_or_default())
        } else {
            None
        };
        if cfg.merge_drops {
            self.break_collect = Some(Vec::new());
        }
        for pos in targets {
            if cfg.damage_tool
                && cfg.prevent_tool_break
                && self.tool_remaining_durability().is_some_and(|d| d <= 1)
            {
                break;
            }
            let _ = self.with_player_actor(|game| game.break_block_as_player(pos));
            if !cfg.damage_tool {
                self.restore_held_tool_damage(orig_damage);
            }
        }
        if !cfg.damage_tool {
            self.restore_held_tool_damage(orig_damage);
        }
        if let Some(mut outer) = prev_collect {
            if let Some(collected) = self.break_collect.take() {
                for stack in collected {
                    if self.break_collect.is_none() {
                        self.pop_resource(origin, stack);
                    } else {
                        outer.push(stack);
                    }
                }
            }
            if !outer.is_empty() {
                self.break_collect = Some(outer);
            }
        }
        self.vein_tree_skip_damage = false;
        self.vein_tree_active = false;
        true
    }

    fn try_tree_harvester(&mut self, origin: [i32; 3], origin_name: &str, origin_state: BlockStateId) -> bool {
        let cfg = self.settings.extras.tree_harvester.clone();
        if !cfg.enabled {
            return false;
        }
        if cfg.must_sneak && !self.player_is_sneaking() {
            return false;
        }
        if cfg.must_hold_axe {
            let holding_axe = self.held().is_some_and(|s| s.item.ends_with("_axe"));
            if !holding_axe {
                return false;
            }
        }
        let Some((species, leaf_names, sapling_id, allows_branches)) =
            Self::tree_species_for_log(origin_name, cfg.enable_nether_trees, cfg.enable_huge_mushrooms)
        else {
            return false;
        };
        if cfg.ignore_player_made && !allows_branches && !self.is_upright_log(origin_state) {
            return false;
        }
        let mut base = origin;
        if cfg.auto_find_bottom {
            let mut down = origin;
            for _ in 0..64 {
                let mut stepped = None;
                'down_step: for dx in -1..=1 {
                    for dz in -1..=1 {
                        let below = [down[0] + dx, down[1] - 1, down[2] + dz];
                        if (below[0] - origin[0]).abs() > 3 || (below[2] - origin[2]).abs() > 3 {
                            continue;
                        }
                        let st = self.world.block(below[0], below[1], below[2]);
                        let nm = &*self.res.facts().get(st).name;
                        if Self::tree_species_for_log(nm, cfg.enable_nether_trees, cfg.enable_huge_mushrooms)
                            .is_some_and(|(sp, _, _, _)| sp == species)
                        {
                            stepped = Some(below);
                            break 'down_step;
                        }
                    }
                }
                if let Some(next_down) = stepped {
                    down = next_down;
                } else {
                    break;
                }
            }
            base = down;
        }
        let min_scan_y = base[1] - 1;
        let mut queue = VecDeque::new();
        let mut visited = HashSet::new();
        let mut logs = Vec::new();
        visited.insert(origin);
        queue.push_back(origin);
        if base != origin && visited.insert(base) {
            logs.push(base);
            queue.push_back(base);
        }
        'tree_bfs: while let Some(cur) = queue.pop_front() {
            if logs.len() >= cfg.max_logs {
                break;
            }
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        if dx == 0 && dy == 0 && dz == 0 {
                            continue;
                        }
                        let next = [cur[0] + dx, cur[1] + dy, cur[2] + dz];
                        if next[1] < min_scan_y
                            || (next[0] - base[0]).abs() > 9
                            || (next[2] - base[2]).abs() > 9
                        {
                            continue;
                        }
                        if !visited.insert(next) {
                            continue;
                        }
                        let st = self.world.block(next[0], next[1], next[2]);
                        let nm = &*self.res.facts().get(st).name;
                        if Self::tree_species_for_log(nm, cfg.enable_nether_trees, cfg.enable_huge_mushrooms)
                            .is_some_and(|(sp, _, _, _)| sp == species)
                        {
                            if cfg.ignore_player_made && !allows_branches && !self.is_upright_log(st) {
                                continue;
                            }
                            logs.push(next);
                            queue.push_back(next);
                            if logs.len() >= cfg.max_logs {
                                break 'tree_bfs;
                            }
                        }
                    }
                }
            }
        }
        let all_logs: Vec<[i32; 3]> = std::iter::once(origin).chain(logs.iter().copied()).collect();
        let min_y = all_logs.iter().map(|p| p[1]).min().unwrap_or(base[1]);
        let max_y = all_logs.iter().map(|p| p[1]).max().unwrap_or(base[1]);
        let base_columns: Vec<[i32; 3]> = all_logs.iter().copied().filter(|p| p[1] == min_y).collect();
        if cfg.ignore_player_made {
            if base_columns.is_empty()
                || !base_columns
                    .iter()
                    .all(|col| self.is_valid_soil_for_sapling([col[0], col[1] - 1, col[2]], sapling_id))
            {
                return false;
            }
            let crown_min_y = max_y - 4;
            let mut natural_leaves = 0usize;
            'scan: for log in all_logs.iter().filter(|p| p[1] >= crown_min_y) {
                for dx in -3..=3 {
                    for dy in -1..=3 {
                        for dz in -3..=3 {
                            let st = self.world.block(log[0] + dx, log[1] + dy, log[2] + dz);
                            if self.is_natural_leaf(st, leaf_names) {
                                natural_leaves += 1;
                                if natural_leaves >= 4 {
                                    break 'scan;
                                }
                            }
                        }
                    }
                }
            }
            if natural_leaves < 4 {
                return false;
            }
        }
        logs.sort_by(|a, b| b[1].cmp(&a[1]));
        self.vein_tree_active = true;
        self.vein_tree_skip_damage = !cfg.damage_axe;
        let orig_damage = self.held_tool_damage();
        let prev_collect = if cfg.merge_drops {
            Some(self.break_collect.take().unwrap_or_default())
        } else {
            None
        };
        if cfg.merge_drops {
            self.break_collect = Some(Vec::new());
        }
        let mut felled_logs = vec![origin];
        for pos in logs {
            if cfg.damage_axe
                && cfg.prevent_axe_break
                && self.tool_remaining_durability().is_some_and(|d| d <= 1)
            {
                break;
            }
            if self
                .with_player_actor(|game| game.break_block_as_player(pos))
                .unwrap_or(false)
            {
                felled_logs.push(pos);
            }
            if !cfg.damage_axe {
                self.restore_held_tool_damage(orig_damage);
            }
        }
        if !cfg.damage_axe {
            self.restore_held_tool_damage(orig_damage);
        }
        let mut leaf_q = VecDeque::new();
        let mut leaf_seen = HashSet::new();
        for log in &felled_logs {
            for (dx, dy, dz) in [(-1,0,0),(1,0,0),(0,-1,0),(0,1,0),(0,0,-1),(0,0,1)] {
                let p = [log[0] + dx, log[1] + dy, log[2] + dz];
                if leaf_seen.insert(p) {
                    let st = self.world.block(p[0], p[1], p[2]);
                    if self.is_natural_leaf(st, leaf_names) {
                        leaf_q.push_back((p, 1u8));
                    }
                }
            }
        }
        while let Some((p, dist)) = leaf_q.pop_front() {
            let felled_dist = felled_logs
                .iter()
                .map(|l| (l[0] - p[0]).abs() + (l[1] - p[1]).abs() + (l[2] - p[2]).abs())
                .min()
                .unwrap_or(dist as i32);
            let mut closer_other_log = false;
            'log_chk: for lx in -4_i32..=4 {
                for ly in -4_i32..=4 {
                    for lz in -4_i32..=4 {
                        let manhattan = lx.abs() + ly.abs() + lz.abs();
                        if manhattan == 0 || manhattan > 6 || manhattan >= felled_dist {
                            continue;
                        }
                        let st = self.world.block(p[0] + lx, p[1] + ly, p[2] + lz);
                        let nm = &*self.res.facts().get(st).name;
                        if Self::tree_species_for_log(nm, cfg.enable_nether_trees, cfg.enable_huge_mushrooms).is_some() {
                            closer_other_log = true;
                            break 'log_chk;
                        }
                    }
                }
            }
            let st = self.world.block(p[0], p[1], p[2]);
            if cfg.fast_leaf_decay && !closer_other_log {
                let held = self.held().cloned();
                let loot = self.block_loot_at(p, st, held.as_ref(), None);
                self.with_level(|b, level, ticks| {
                    b.destroy_block(level, ticks, BlockPos::new(p[0], p[1], p[2]), false);
                });
                for d in loot {
                    if &*d.item != "minecraft:air" {
                        self.pop_break_drop(if cfg.merge_drops { base } else { p }, d);
                    }
                }
            } else {
                self.with_level(|b, level, ticks| {
                    b.schedule_tick(level, ticks, BlockPos::new(p[0], p[1], p[2]), (dist as i32) * 3 + 1);
                });
            }
            if dist < 7 && !closer_other_log {
                for (dx, dy, dz) in [(-1,0,0),(1,0,0),(0,-1,0),(0,1,0),(0,0,-1),(0,0,1)] {
                    let n = [p[0] + dx, p[1] + dy, p[2] + dz];
                    if leaf_seen.insert(n) {
                        let nst = self.world.block(n[0], n[1], n[2]);
                        if self.is_natural_leaf(nst, leaf_names) {
                            leaf_q.push_back((n, dist + 1));
                        }
                    }
                }
            }
        }
        let mut replant_cols = if base_columns.is_empty() { vec![base] } else { base_columns };
        replant_cols.sort_by_key(|p| (p[0], p[2]));
        replant_cols.dedup();
        let mut pending_replants = Vec::new();
        if let Some(mut collected) = self.break_collect.take() {
            if cfg.replace_sapling {
                for col in &replant_cols {
                    if self.is_valid_soil_for_sapling([col[0], col[1] - 1, col[2]], sapling_id) {
                        if let Some(stack) = collected.iter_mut().find(|s| &*s.item == sapling_id && s.count > 0) {
                            if let Some(sapling_state) = self.pack.assets.registry.default_state(sapling_id) {
                                stack.count -= 1;
                                let at = BlockPos::new(col[0], col[1], col[2]);
                                self.with_level(|b, level, ticks| b.set_block(level, ticks, at, sapling_state, 3));
                                pending_replants.push(*col);
                            }
                        }
                    }
                }
            }
            for stack in collected {
                if stack.count > 0 {
                    self.pop_resource(base, stack);
                }
            }
        }
        if let Some(outer) = prev_collect
            && !outer.is_empty()
        {
            self.break_collect = Some(outer);
        }
        if cfg.replace_sapling {
            for col in &replant_cols {
                if pending_replants.contains(col) {
                    continue;
                }
                if self.is_valid_soil_for_sapling([col[0], col[1] - 1, col[2]], sapling_id) {
                    if let Some(slot) = self.inventory.iter_mut().flatten().find(|s| &*s.item == sapling_id && s.count > 0) {
                        if let Some(sapling_state) = self.pack.assets.registry.default_state(sapling_id) {
                            slot.count -= 1;
                            let at = BlockPos::new(col[0], col[1], col[2]);
                            self.with_level(|b, level, ticks| b.set_block(level, ticks, at, sapling_state, 3));
                        }
                    }
                }
            }
        }
        self.vein_tree_skip_damage = false;
        self.vein_tree_active = false;
        true
    }
}