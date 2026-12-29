//! Ferrite's inventory sorting engine modeled on Nemo's Inventory Sorting:
//! merges partial stacks first, then compares by creative rank, stack count
//! (descending), display/hover name, and canonical item/NBT/component data
//! so distinct stacks settle deterministically and never re-sort on extra clicks.
use crate::items::ItemStack;

/// Full item key: `(creative_order, reverse_count, display_name, component_key)`.
pub type Rank = (usize, std::cmp::Reverse<u32>, String, String);

/// Canonical key from item id, damage, and serialized component/extra data.
pub fn component_sort_key(stack: &ItemStack) -> String {
    let extra = stack
        .extra
        .as_deref()
        .map(|extra| format!("{extra:?}"))
        .unwrap_or_default();
    format!("{}#d={}:{}", stack.item, stack.damage, extra)
}

/// A hand and slots under `AbstractContainerMenu.doClick`'s left `PICKUP`.
struct Sim<'a> {
    slots: Vec<Option<ItemStack>>,
    hand: Option<ItemStack>,
    max: &'a dyn Fn(&ItemStack) -> u32,
    clicks: Vec<usize>,
}

impl Sim<'_> {
    fn click(&mut self, i: usize) {
        self.clicks.push(i);
        let slot = self.slots[i].take();
        match (self.hand.take(), slot) {
            (None, s) => self.hand = s,
            (Some(h), None) => self.slots[i] = Some(h),
            (Some(mut h), Some(mut s)) if s.same_item_same_components(&h) => {
                let n = (self.max)(&s).saturating_sub(s.count).min(h.count);
                s.count += n;
                h.count -= n;
                self.slots[i] = Some(s);
                self.hand = (h.count > 0).then_some(h);
            }
            (Some(h), Some(s)) => {
                self.slots[i] = Some(h);
                self.hand = Some(s);
            }
        }
    }

    fn partial(&self, i: usize) -> Option<&ItemStack> {
        self.slots[i].as_ref().filter(|s| s.count < (self.max)(s))
    }
}

/// Computes the ordered `PICKUP` slot indices required to merge and sort `slots`.
/// Returns an empty vector when already sorted or if a state cannot be reached.
pub fn plan(
    slots: &[Option<ItemStack>],
    rank: &dyn Fn(&ItemStack) -> Rank,
    max: &dyn Fn(&ItemStack) -> u32,
) -> Vec<usize> {
    let n = slots.len();
    let mut sim = Sim {
        slots: slots.to_vec(),
        hand: None,
        max,
        clicks: Vec::new(),
    };

    // Pass 1: merge partial stacks of identical item + components left-to-right.
    for i in 0..n {
        for j in i + 1..n {
            let Some(s) = sim.partial(i) else {
                break;
            };
            if !sim
                .partial(j)
                .is_some_and(|t| t.same_item_same_components(s))
            {
                continue;
            }
            sim.click(j);
            sim.click(i);
            if sim.hand.is_some() {
                sim.click(j);
            }
        }
    }

    // Pass 2: rank stacks deterministically and place full stacks ahead of partials.
    let stacks: Vec<ItemStack> = sim.slots.iter().flatten().cloned().collect();
    let ranks: Vec<Rank> = stacks.iter().map(rank).collect();
    let mut order: Vec<usize> = (0..stacks.len()).collect();
    order.sort_by(|&a, &b| {
        ranks[a]
            .cmp(&ranks[b])
            .then(stacks[b].count.cmp(&stacks[a].count))
    });

    let target: Vec<Option<ItemStack>> = order
        .iter()
        .map(|&i| Some(stacks[i].clone()))
        .chain(std::iter::repeat(None))
        .take(n)
        .collect();

    for i in 0..n {
        if sim.slots[i] == target[i] {
            continue;
        }
        let Some(j) = (i + 1..n).find(|&j| sim.slots[j] == target[i]) else {
            return Vec::new();
        };
        sim.click(j);
        sim.click(i);
        if sim.hand.is_some() {
            sim.click(j);
        }
    }

    if sim.hand.is_some() || sim.slots != target {
        return Vec::new();
    }
    sim.clicks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::{Input, Kind};

    fn stack(item: &str, count: u32) -> Option<ItemStack> {
        Some(ItemStack {
            item: format!("minecraft:{item}").into(),
            count,
            damage: 0,
            extra: None,
        })
    }

    fn rank(order: &'static [&'static str]) -> impl Fn(&ItemStack) -> Rank {
        move |s| {
            let id = s.item.trim_start_matches("minecraft:");
            let i = order.iter().position(|o| *o == id).unwrap_or(usize::MAX);
            (i, std::cmp::Reverse(s.count), id.to_owned(), component_sort_key(s))
        }
    }

    fn max(s: &ItemStack) -> u32 {
        match &*s.item {
            "minecraft:ender_pearl" => 16,
            "minecraft:diamond_sword" => 1,
            _ => 64,
        }
    }

    const ORDER: &[&str] = &["stone", "dirt", "diamond_sword", "ender_pearl"];

    #[test]
    fn merges_partial_stacks_then_orders_full_stacks_first() {
        let slots = vec![
            stack("ender_pearl", 3),
            None,
            stack("dirt", 40),
            stack("stone", 64),
            stack("dirt", 40),
            stack("ender_pearl", 15),
            stack("diamond_sword", 1),
            stack("zombie_head", 1),
        ];
        let clicks = plan(&slots, &rank(ORDER), &max);
        let mut sim = Sim {
            slots: slots.clone(),
            hand: None,
            max: &max,
            clicks: Vec::new(),
        };
        for i in clicks {
            sim.click(i);
        }
        assert_eq!(sim.hand, None);
        assert_eq!(
            sim.slots,
            vec![
                stack("stone", 64),
                stack("dirt", 64),
                stack("dirt", 16),
                stack("diamond_sword", 1),
                stack("ender_pearl", 16),
                stack("ender_pearl", 2),
                stack("zombie_head", 1),
                None,
            ]
        );
        assert!(plan(&sim.slots, &rank(ORDER), &max).is_empty());
    }

    #[test]
    fn the_clicks_sort_a_chest_in_the_menu_engine() {
        crate::menu::tests::with_menu(Kind::Chest(3), |env, menu| {
            let max = |s: &ItemStack| env.items.get(&s.item).map_or(64, |i| i.max_stack);
            let names = ["stone", "dirt", "ender_pearl", "oak_log", "snowball"];
            let mut seed = 7u32;
            for round in 0..40 {
                let slots: Vec<Option<ItemStack>> = (0..27)
                    .map(|_| {
                        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                        let pick = (seed >> 16) as usize % 8;
                        let item = names.get(pick)?;
                        let top = if *item == "ender_pearl" || *item == "snowball" {
                            16
                        } else {
                            64
                        };
                        stack(item, 1 + (seed >> 8) % top)
                    })
                    .collect();
                for (i, s) in slots.iter().enumerate() {
                    menu.set_slot(env, i, s.clone());
                }
                let clicks = plan(&slots, &rank(&["oak_log", "stone", "dirt"]), &max);
                for i in &clicks {
                    menu.click(env, *i as i32, 0, Input::Pickup).unwrap();
                }
                assert_eq!(menu.carried, None, "round {round}");
                let after: Vec<Option<ItemStack>> =
                    (0..27).map(|i| menu.slot(i).cloned()).collect();
                assert!(plan(&after, &rank(&["oak_log", "stone", "dirt"]), &max).is_empty());
            }
        });
    }

    #[test]
    fn sorts_only_player_main_inventory_and_merges_27_single_stacks() {
        crate::menu::tests::with_menu(Kind::Inventory, |env, menu| {
            let max = |s: &ItemStack| env.items.get(&s.item).map_or(64, |i| i.max_stack);
            for slot in 9..=35 {
                menu.set_slot(env, slot, stack("oak_planks", 1));
            }
            menu.set_slot(env, 36, stack("water_bucket", 1));
            for slot in 37..=44 {
                menu.set_slot(env, slot, stack("oak_planks", 1));
            }
            let views: Vec<Option<ItemStack>> = (9..=35).map(|i| menu.slot(i).cloned()).collect();
            let clicks = plan(&views, &rank(&["oak_planks"]), &max);
            assert!(!clicks.is_empty());
            for i in clicks {
                menu.click(env, (9 + i) as i32, 0, Input::Pickup).unwrap();
            }
            assert_eq!(menu.carried, None);
            assert_eq!(menu.slot(9), stack("oak_planks", 27).as_ref());
            for slot in 10..=35 {
                assert_eq!(menu.slot(slot), None, "slot {slot}");
            }
            assert_eq!(menu.slot(36), stack("water_bucket", 1).as_ref());
            for slot in 37..=44 {
                assert_eq!(menu.slot(slot), stack("oak_planks", 1).as_ref());
            }
        });
    }
}