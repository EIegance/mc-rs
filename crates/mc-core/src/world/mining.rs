//! The world side of a player mining a block with an empty hand: `Block.getMiningSpeed(player, world, x, y, z)`
//! (`PlayerEntity.getMiningSpeed`, `canMineBlock`), `ServerPlayerInteractionManager.mineBlock` and
//! `Block.afterMinedByPlayer`. Blocks whose classes override a mining hook are not ported (they panic).

use super::*;
use crate::block_table::Material;
use crate::entity::{Entity, PlayerEntity};
use crate::math_helper::floor_d;

fn props(id: i32) -> &'static crate::block::BlockProps {
    crate::block::by_id(id).expect("a registered block")
}

/// The held stack's item id (`PlayerEntity.getItemInHand`), if any.
/// The held stack (`PlayerEntity.getDisplayItemInHand` on the server).
fn held_stack(p: &PlayerEntity) -> Option<&crate::item::ItemStack> {
    p.inventory.items[p.held_idx()].as_ref()
}

fn held_id(p: &PlayerEntity) -> Option<i32> {
    p.inventory.items[p.held_idx()].as_ref().map(|s| s.id)
}

impl World {
    /// `Entity.isSubmergedIn(Material.WATER)` for a server player (`ServerPlayerEntity.getEyeHeight()`: 1.62F).
    pub(super) fn player_submerged_in_water(&mut self, p: &PlayerEntity) -> bool {
        self.player_submerged_in_water_eyes(p, p.base.y + 1.62f32 as f64)
    }

    /// `Entity.isSubmergedIn(WATER)` for the player's eyes at `eye`.
    fn player_submerged_in_water_eyes(&mut self, p: &PlayerEntity, eye: f64) -> bool {
        let (x, y, z) = (floor_d(p.base.x), floor_d(floor_d(eye) as f64), floor_d(p.base.z));
        let id = self.get_block(x, y, z);
        if id != 0 && crate::block::by_id(id).is_some_and(|b| b.material == Material::Water) {
            let mut meta = self.get_block_metadata(x, y, z);
            if meta >= 8 {
                meta = 0;
            }
            let loss = (meta + 1) as f32 / 9.0f32 - 0.11111111f32;
            let top = (y + 1) as f32 - loss;
            eye < top as f64
        } else {
            false
        }
    }

    /// `Block.BY_ID[id].getMiningSpeed(player, world, x, y, z)` with nothing in the player's hand (no tool, no
    /// enchantments, no status effects).
    pub fn player_mining_speed(&mut self, p: &PlayerEntity, x: i32, y: i32, z: i32) -> f32 {
        let id = self.get_block(x, y, z);
        self.player_mining_speed_of(p, id)
    }

    /// `Block.getMiningSpeed` of the block with id `id` (the caller's captured block: `startMiningBlock` reads the
    /// speed of the block it saw before `startMining` ran, `ServerPlayerInteractionManager.java:106`).
    pub fn player_mining_speed_of(&mut self, p: &PlayerEntity, id: i32) -> f32 {
        let eye = p.base.y + 1.62f32 as f64;
        self.player_mining_speed_eyes(p, id, eye)
    }

    /// `Block.getMiningSpeed` as the CLIENT's player computes it (P7-3): its `y` is at the eyes (the shape's `minY` plus the eye
    /// height 1.62) and `PlayerEntity.getEyeHeight()` is 0.12F, so `isSubmergedIn(WATER)` looks at `y + 0.12`. The server's
    /// player has `y` at the feet and `getEyeHeight()` 1.62F (`player_mining_speed`). With the server's rule applied to the
    /// client's body the water test looked 3.24 blocks over the feet: a swimmer's client dug at five times the server's speed,
    /// finished the block first and saw it come back.
    pub fn client_player_mining_speed(&mut self, p: &PlayerEntity, x: i32, y: i32, z: i32) -> f32 {
        let id = self.get_block(x, y, z);
        let eye = p.base.y + 0.12f32 as f64;
        self.player_mining_speed_eyes(p, id, eye)
    }

    fn player_mining_speed_eyes(&mut self, p: &PlayerEntity, id: i32, eye: f64) -> f32 {
        let b = props(id);
        let hardness = b.mining_time;
        if hardness < 0.0f32 {
            return 0.0f32;
        }
        // inventory.getMiningSpeed(block): the held item's (1 for an empty hand); efficiency (32) adds level * level + 1 to
        // a speed above 1 (`!canMineBlock && !(speed > 1)` can not hold inside that test: always the plain addition)
        let held = p.inventory.items.get(p.held_idx()).and_then(|s| s.as_ref());
        let mut speed = held.map_or(1.0f32, |h| self.tool_for(h.id, b.id).0);
        if speed > 1.0f32 {
            let eff = super::monsters::ench_level(held, 32);
            if eff > 0 && held.is_some() {
                speed += (eff * eff + 1) as f32;
            }
        }
        if let Some(amp) = p.living.effect_amplifier(super::effects::HASTE) {
            speed *= 1.0f32 + (amp + 1) as f32 * 0.2f32;
        }
        if let Some(amp) = p.living.effect_amplifier(super::effects::MINING_FATIGUE) {
            speed *= 1.0f32 - (amp + 1) as f32 * 0.2f32;
        }
        // isSubmergedIn(WATER) and no aqua affinity (6) on any worn armour piece
        if self.player_submerged_in_water_eyes(p, eye) && !p.inventory.armor.iter().any(|a| super::monsters::ench_level(a.as_ref(), 6) > 0) {
            speed /= 5.0f32;
        }
        if !p.base.on_ground {
            speed /= 5.0f32;
        }
        if !Self::player_can_mine_with(held, b.id) {
            speed / hardness / 100.0f32
        } else {
            speed / hardness / 30.0f32
        }
    }

    /// `tool_table::tool_for` with the backports' tool speeds (`bp_hoe_speed`, `bp_axe_ladder`, [`crate::bp_ext::tools`]); 1.6.4's table when
    /// none applies. The server and the client's dig prediction both read it, so they agree on how long a block takes.
    pub fn tool_for(&self, item: i32, block: i32) -> (f32, bool) {
        let base = crate::tool_table::tool_for(item, crate::bp_ext::tools::tool_rules_block(block));
        if self.backports.is_empty() {
            return base;
        }
        match crate::bp_ext::tools::tool_speed(self.backports, item, block) {
            Some(speed) => (speed, base.1),
            None => base,
        }
    }

    /// `PlayerEntity.canMineBlock(block)` (`PlayerInventory.canMineBlock`): the material needs no tool, or the held item
    /// can mine it.
    pub fn player_can_mine_with(held: Option<&crate::item::ItemStack>, id: i32) -> bool {
        crate::block::by_id(id).is_some_and(|b| b.material.props().tool_not_required)
            || held.is_some_and(|h| crate::tool_table::tool_for(h.id, crate::bp_ext::tools::tool_rules_block(id)).1)
    }

    /// `PlayerEntity.canMineBlock(x, y, z)`: a player who may modify the world can; in adventure mode only blocks of a
    /// material that can be broken in adventure mode (glass, plants, ice, snow layers, redstone lamps, carpets), or any
    /// block the held item can mine or mines faster than 1.
    pub fn player_can_mine_at(&mut self, p: &PlayerEntity, x: i32, y: i32, z: i32) -> bool {
        if p.abilities.may_build {
            return true;
        }
        let id = self.get_block(x, y, z);
        if id > 0 {
            if props(id).material.props().can_be_broken_in_adventure_mode {
                return true;
            }
            if let Some(h) = p.inventory.items.get(p.held_idx()).and_then(|s| s.as_ref()) {
                let (speed, harvest) = self.tool_for(h.id, id);
                if harvest || speed > 1.0f32 {
                    return true;
                }
            }
        }
        false
    }

    /// `Item.mineBlock(stack, world, block, x, y, z, player)` for the held stack (tools: 1 damage unless the block breaks
    /// at once, swords 2, shears 1 on their blocks); true when the item counts as used. Returns (used, broken).
    pub fn held_item_mine_block(&mut self, p: &mut PlayerEntity, block: i32) -> (bool, bool) {
        let sel = p.held_idx();
        let Some(id) = p.inventory.items[sel].as_ref().map(|s| s.id) else { return (false, false) };
        let hardness = crate::block::by_id(block).map_or(0.0, |b| b.mining_time);
        let (used, damage) = match id {
            256..=258 | 269..=271 | 273..=275 | 277..=279 | 284..=286 => (true, if hardness != 0.0f32 { 1 } else { 0 }),
            267 | 268 | 272 | 276 | 283 => (true, if hardness != 0.0f32 { 2 } else { 0 }),
            // `bp_hoe_speed`: the hoe is a digger as in modern Minecraft, one damage per block that does not break at once
            290..=294 if crate::bp_ext::tools::hoe_wears(self.backports, id) => (true, if hardness != 0.0f32 { 1 } else { 0 }),
            359 => {
                if matches!(block, 18 | 30 | 31 | 106 | 132) {
                    (true, 1)
                } else {
                    (false, 0)
                }
            }
            _ => (false, 0),
        };
        let broken = damage > 0 && self.take_damage_and_break(p, sel, damage);
        (used, broken)
    }

    /// `ItemStack.takeDamageAndBreak(amount, player)` on inventory slot `sel` (not in creative; unbreaking needs
    /// enchantments). True when it broke: `onBrokenItem` (the sound to the others, the particles' random draws), the
    /// stack shrinks and its damage resets (the caller sends the broken-item stat).
    pub fn take_damage_and_break(&mut self, p: &mut PlayerEntity, sel: usize, amount: i32) -> bool {
        let Some(mut st) = p.inventory.items[sel].take() else { return false };
        let broken = self.stack_take_damage_and_break(p, &mut st, amount);
        // `if (size == 0 && getItem() instanceof BowItem) player.clearItemInHand()`: a bow that broke leaves the selected slot
        let bow_gone = broken && st.size == 0 && st.id == 261;
        p.inventory.items[sel] = Some(st);
        if bow_gone {
            let held = p.held_idx();
            p.inventory.items[held] = None;
        }
        broken
    }

    /// `ItemStack.takeDamageAndBreak(amount, player)` on a stack the caller holds (taken out of the inventory).
    pub fn stack_take_damage_and_break(&mut self, p: &mut PlayerEntity, st: &mut crate::item::ItemStack, amount: i32) -> bool {
        if p.abilities.creative_mode {
            return false;
        }
        let props = crate::item::by_id(st.id).expect("a registered item");
        if !(props.max_damage > 0 && !props.has_custom_data) {
            return false;
        }
        // ItemStack.takeDamage: unbreaking (34) lets each point of damage be ignored by chance (the holder's Random)
        let mut amount = amount;
        if amount > 0 {
            let level = super::monsters::ench_level(Some(&*st), 34);
            let mut reduced = 0;
            let mut n = 0;
            while level > 0 && n < amount {
                // UnbreakingEnchantment.shouldReduceDamage: armour ignores 40%... (a 0.6 roll first), then 1 in level + 1
                let skip = armor_item(st.id).is_some() && p.living.random.next_float() < 0.6f32;
                if !skip && p.living.random.next_int_bounded(level + 1) > 0 {
                    reduced += 1;
                }
                n += 1;
            }
            amount -= reduced;
            if amount <= 0 {
                return false;
            }
        }
        st.metadata += amount;
        if st.metadata <= props.max_damage {
            return false;
        }
        // LivingEntity.onBrokenItem: the sound (World.random), five particles (the player's Random three times and
        // Math.random once each; the particles are the client's)
        let pitch = 0.8f32 + self.random.next_float() * 0.4f32;
        let (x, y, z, nid) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z, p.base.network_id);
        self.entity_notify(EntityEvent::Sound { name: "random.break", x, y, z, volume: 0.8f32, pitch, except: Some(nid) });
        for _ in 0..5 {
            p.living.random.next_float();
            self.math_random.next_double();
            p.living.random.next_float();
            p.living.random.next_float();
        }
        st.size -= 1;
        if st.size < 0 {
            st.size = 0;
        }
        st.metadata = 0;
        true
    }

    /// `PlayerInventory.getArmorProtection`: the sum of `ArmorItem.protection` of the worn armour.
    pub fn armor_protection(p: &PlayerEntity) -> i32 {
        p.inventory.armor.iter().flatten().filter_map(|s| armor_item(s.id)).map(|(_, prot)| prot).sum()
    }

    /// `PlayerInventory.damageArmor(damage)`: each worn armour item takes `max(damage / 4, 1)` (truncated) and an emptied
    /// slot is cleared (the broken-item statistic goes out as the stack breaks).
    pub fn player_damage_armor(&mut self, p: &mut PlayerEntity, damage: f32) {
        let mut v = damage / 4.0f32;
        if v < 1.0f32 {
            v = 1.0f32;
        }
        for i in 0..4 {
            let Some(mut st) = p.inventory.armor[i].take() else { continue };
            if armor_item(st.id).is_some() {
                let id = st.id;
                if self.stack_take_damage_and_break(p, &mut st, v as i32) {
                    self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16973824 + id, amount: 1 });
                }
                if st.size == 0 {
                    continue;
                }
            }
            p.inventory.armor[i] = Some(st);
        }
    }

    /// `PlayerEntity.isSwordBlocking`: an item in use whose use action is BLOCK (a sword).
    pub fn player_sword_blocking(p: &PlayerEntity) -> bool {
        p.item_in_use.is_some_and(|slot| p.inventory.items[slot].as_ref().is_some_and(|s| matches!(s.id, 267 | 268 | 272 | 276 | 283)))
    }

    /// `SwordItem.startUsing`: `setItemInUse(stack, 72000)`. The caller sends nothing (the use duration is positive).
    pub fn player_start_sword(&mut self, p: &mut PlayerEntity) {
        let sel = p.held_idx();
        if p.item_in_use != Some(sel) {
            p.item_in_use = Some(sel);
            p.item_use_timer = 72000;
            p.base.using_item = true;
        }
    }

    /// `ArmorItem.startUsing`: the held armour goes into the empty armour slot of its kind (the stack is consumed).
    /// True if it did (the slot was empty).
    pub fn player_equip_armor(&mut self, p: &mut PlayerEntity) -> bool {
        let sel = p.held_idx();
        let Some(st) = p.inventory.items[sel].as_ref() else { return false };
        let Some((slot, _)) = armor_item(st.id) else { return false };
        let idx = 3 - slot;
        if p.inventory.armor[idx].is_some() {
            return false;
        }
        // (setEquipment(slot, stack.copy()): the tags go along)
        p.inventory.armor[idx] = Some(st.copy());
        p.inventory.items[sel] = None;
        true
    }

    /// `ArmorItem.startUsing` as the server's `ServerPlayerInteractionManager.useItem` runs it: in creative mode the stack that
    /// `startUsing` emptied (`stack.size = 0`) gets its old size back (and its old damage), so the hand keeps the armour while
    /// the armour slot holds the copy. (The client's own `useItem` has no such restore: `player_equip_armor`.)
    pub fn player_equip_armor_use_item(&mut self, p: &mut PlayerEntity) -> bool {
        let sel = p.selected_slot as usize;
        let held = p.inventory.items[sel].clone();
        let equipped = self.player_equip_armor(p);
        if equipped && p.abilities.creative_mode {
            let mut st = held.expect("the held armour");
            let (old_size, old_damage) = (st.size, st.metadata);
            super::tools::creative_use_item_restore(&mut st, old_size, old_damage);
            p.inventory.items[sel] = Some(st);
        }
        equipped
    }

    /// `Block.startMining(world, x, y, z, player)` for the ported blocks: the note block plays its note (`playNote` with
    /// the block entity's note; no change), redstone ore lights (`RedstoneOreBlock.interact`), a cake is eaten
    /// (`CakeBlock.eat`, the same as its `use`) and a dragon egg teleports. Others do nothing.
    pub fn player_start_mining(&mut self, p: &mut PlayerEntity, x: i32, y: i32, z: i32) {
        let id = self.get_block(x, y, z);
        match props(id).class {
            "CakeBlock" => self.cake_use(x, y, z, p),
            "DragonEggBlock" => self.dragon_egg_teleport(x, y, z),
            // the VOX bell (A3-1): a hit rings it
            "BellBlock" => self.bell_ring(x, y, z, Some(p.name.as_str())),
            "NoteBlock" => {
                let note = match self.get_block_entity(x, y, z) {
                    Some(crate::block_entity::BlockEntity::Note { note, .. }) => Some(*note),
                    None => None,
                    other => panic!("ClassCastException: not a note block entity ({other:?})"),
                };
                if let Some(n) = note {
                    self.note_play(x, y, z, n);
                    self.bp_stat(p.base.id, crate::bp_ext::stats::PLAY_NOTEBLOCK, 1);
                }
            }
            "RedstoneOreBlock" => self.redstone_ore_interact(x, y, z),
            _ => {}
        }
    }

    /// `Block.startMining` / `Block.use` as the client runs them itself (`ClientPlayerInteractionManager.startMiningBlock` with no progress,
    /// `useBlock` with the player not sneaking over a stack): redstone ore (`RedstoneOreBlock.interact`, `use` answers false afterwards) sparks and
    /// lights, a dragon egg (`tryTeleport`; its `use` answers true) shows the portal trail of the move the server makes. The server's
    /// own call of the same is [`World::player_start_mining`] / `block_use`.
    pub fn client_block_touched(&mut self, x: i32, y: i32, z: i32) {
        match self.get_block(x, y, z) {
            73 | 74 => self.redstone_ore_interact(x, y, z),
            122 => self.dragon_egg_teleport(x, y, z),
            _ => {}
        }
    }

    /// The client's own `Block.use` (`ClientPlayerInteractionManager.useBlock` runs it before the packet goes out) for the blocks whose `use`
    /// has no `isMultiplayer` guard: a wooden door, trap door or fence gate flips at once, a button is pressed, a repeater's delay and a
    /// comparator's mode go on, a cake is eaten (the body's hunger), a plant goes into an empty flower pot (one less in the hand). The
    /// containers, the note block, the lever, the bed, the cauldron, the jukebox and the fence (leads) answer true and do nothing here. The
    /// sounds of the six-argument `World.playSound` are silent in a client's world (the caller plays the door event 1003 itself).
    pub fn client_block_use(&mut self, x: i32, y: i32, z: i32, yaw: f32, p: &mut PlayerEntity) {
        let id = self.get_block(x, y, z);
        if id <= 0 {
            return;
        }
        let Some(b) = crate::block::by_id(id) else { return };
        let heard = self.heard.len();
        match b.class {
            "DoorBlock" if b.material != Material::Iron => self.door_use(x, y, z, None),
            "TrapdoorBlock" if b.material != Material::Iron => self.trapdoor_use(x, y, z, None),
            "FenceGateBlock" => self.fence_gate_use(x, y, z, -1, yaw),
            "StoneButtonBlock" | "WoodenButtonBlock" => self.button_use(id, x, y, z),
            "RepeaterBlock" => self.repeater_use(x, y, z),
            "ComparatorBlock" => self.comparator_use(id == 150, x, y, z),
            "CakeBlock" => self.cake_use(x, y, z, p),
            // `TntBlock.use` with flint and steel in hand: `ignite` does nothing on a client (`!isMultiplayer`), but the block goes (`removeBlock`) and the
            // stack wears by 1 (`takeDamageAndBreak`; a break is the local player's `random.break`)
            "TntBlock" => {
                let sel = p.held_idx();
                if p.inventory.items[sel].as_ref().is_some_and(|s| s.id == 259) {
                    self.set_block_with_metadata(x, y, z, 0, 0, 3);
                    let mut stack = p.inventory.items[sel].take().expect("the flint and steel");
                    self.stack_take_damage_and_break(p, &mut stack, 1);
                    p.inventory.items[sel] = if stack.size > 0 { Some(stack) } else { None };
                }
            }
            "FlowerPotBlock" => {
                self.flower_pot_use(x, y, z, p);
            }
            _ => {}
        }
        // (the break sound of a flint and steel that wears out is the local player's own `playSound`: heard; the six-argument ones are not)
        if b.class != "TntBlock" {
            self.heard.truncate(heard);
        }
    }

    /// `RedstoneOreBlock.interact` (`startMining`, `onSteppedOn`, `use`): `addParticles`, then unlit ore (73) becomes lit ore (74, flags 3).
    pub(super) fn redstone_ore_interact(&mut self, x: i32, y: i32, z: i32) {
        self.redstone_ore_particles(x, y, z);
        if self.get_block(x, y, z) == 73 {
            self.set_block_with_metadata(x, y, z, 74, 0, 3);
        }
    }

    /// `RedstoneOreBlock.addParticles`: a `reddust` on each of the six faces (three `nextFloat` of the world's Random for the place, one cell
    /// off the face when nothing solid lies against it; the bounds test of the original compares y with 0, not with the cell). The server's
    /// listeners ignore them, a client's world shows them ([`World::client_particle`]).
    pub(super) fn redstone_ore_particles(&mut self, x: i32, y: i32, z: i32) {
        let var6 = 0.0625;
        for face in 0..6 {
            let mut var9 = (x as f32 + self.random.next_float()) as f64;
            let mut var11 = (y as f32 + self.random.next_float()) as f64;
            let mut var13 = (z as f32 + self.random.next_float()) as f64;
            let solid = |w: &mut World, dx: i32, dy: i32, dz: i32| crate::block::is_solid_render(w.get_block(x + dx, y + dy, z + dz));
            if face == 0 && !solid(self, 0, 1, 0) {
                var11 = (y + 1) as f64 + var6;
            }
            if face == 1 && !solid(self, 0, -1, 0) {
                var11 = y as f64 + 0.0 - var6;
            }
            if face == 2 && !solid(self, 0, 0, 1) {
                var13 = (z + 1) as f64 + var6;
            }
            if face == 3 && !solid(self, 0, 0, -1) {
                var13 = z as f64 + 0.0 - var6;
            }
            if face == 4 && !solid(self, 1, 0, 0) {
                var9 = (x + 1) as f64 + var6;
            }
            if face == 5 && !solid(self, -1, 0, 0) {
                var9 = x as f64 + 0.0 - var6;
            }
            if var9 < x as f64 || var9 > (x + 1) as f64 || var11 < 0.0 || var11 > (y + 1) as f64 || var13 < z as f64 || var13 > (z + 1) as f64 {
                self.client_particle(super::client_ticks::ClientParticle { name: "reddust".into(), pos: (var9, var11, var13), vel: (0.0, 0.0, 0.0) });
            }
        }
    }

    /// `ServerPlayerInteractionManager.mineBlock(x, y, z)` without a player: the removal and `onBroken`. The tripwire
    /// cut with shears needs the held item (`beforeMinedByPlayer`): see `player_mine_block_p`.
    pub fn player_mine_block(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        if id == 132 {
            panic!("mining a TripwireBlock without its player is not ported (beforeMinedByPlayer reads the held item)");
        }
        let meta = self.get_block_metadata(x, y, z);
        self.mine_block_removed(x, y, z, id, meta)
    }

    /// `ServerPlayerInteractionManager.mineBlock(x, y, z)` with the mining player: `beforeMinedByPlayer` (the tripwire
    /// cut with shears: metadata | 8, flags 4, before the removal), the removal (`removeBlock`, flags 3), then `onBroken`
    /// with the metadata read first. True if it was removed.
    pub fn player_mine_block_p(&mut self, p: &mut PlayerEntity, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        let meta = self.get_block_metadata(x, y, z);
        if id != 0 && props(id).class == "TripwireBlock" && held_id(p) == Some(359) {
            self.set_block_metadata(x, y, z, meta | 8, 4);
        }
        // the creative-mode hooks of `beforeMinedByPlayer` (the other half of a bed or door, the piston behind a head, a skull)
        if id != 0 && p.abilities.creative_mode {
            self.creative_before_mined(x, y, z, id, meta);
        }
        self.mine_block_removed(x, y, z, id, meta)
    }

    /// The creative player's `beforeMinedByPlayer` of block `id` (metadata `meta`) at (x, y, z), before the removal: a
    /// bed's foot goes when its head is mined, a door's lower half when its upper half is, the piston behind a piston head
    /// goes (a normal or a sticky one, removeBlock, no drop), and a skull gets metadata | 8 (flags 4), so that its
    /// `onRemoved` drops nothing. Both the server's `tryMineBlock` and the sandbox's creative break call this.
    pub fn creative_before_mined(&mut self, x: i32, y: i32, z: i32, id: i32, meta: i32) {
        match props(id).class {
            // BedBlock: the foot of a bed whose head is mined
            "BedBlock" if meta & 8 != 0 => {
                const BED_OFFSETS: [[i32; 2]; 4] = [[0, 1], [-1, 0], [0, -1], [1, 0]];
                let f = (meta & 3) as usize;
                let (bx, bz) = (x - BED_OFFSETS[f][0], z - BED_OFFSETS[f][1]);
                if self.get_block(bx, y, bz) == id {
                    self.set_block_with_metadata(bx, y, bz, 0, 0, 3);
                }
            }
            // DoorBlock: the lower half of an upper half
            "DoorBlock" if meta & 8 != 0 => {
                if self.get_block(x, y - 1, z) == id {
                    self.set_block_with_metadata(x, y - 1, z, 0, 0, 3);
                }
            }
            // PistonHeadBlock: the piston behind the head (then Block.beforeMinedByPlayer: nothing)
            "PistonHeadBlock" => {
                let f = (meta & 7) as usize;
                let (bx, by, bz) = (x - super::pistons::DX[f], y - super::pistons::DY[f], z - super::pistons::DZ[f]);
                let b = self.get_block(bx, by, bz);
                if b == 33 || b == 29 {
                    self.set_block_with_metadata(bx, by, bz, 0, 0, 3);
                }
            }
            // SkullBlock: bit 8 (it drops nothing when removed)
            "SkullBlock" => {
                self.set_block_metadata(x, y, z, meta | 8, 4);
            }
            _ => {}
        }
    }

    /// The removal and `Block.onBroken` of `mineBlock`; `id` and `meta` were read before `beforeMinedByPlayer`.
    fn mine_block_removed(&mut self, x: i32, y: i32, z: i32, id: i32, meta: i32) -> bool {
        if id != 0 {
            props(id);
        }
        let removed = self.set_block_with_metadata(x, y, z, 0, 0, 3);
        if removed && id != 0 {
            match props(id).class {
                // TntBlock.onBroken: ignited when the metadata has bit 1 (the block is already gone)
                "TntBlock" => {
                    if meta & 1 == 1 {
                        self.tnt_ignite(x, y, z);
                    }
                }
                // InfestedBlock.onBroken: a silverfish comes out
                "InfestedBlock" => self.infested_on_broken(x, y, z),
                // DiodeBlock.onBroken: a powered diode (94, 150) updates the six neighbours of its position
                "RepeaterBlock" | "ComparatorBlock" if id == 94 || id == 150 => {
                    self.update_neighbors(x + 1, y, z, id);
                    self.update_neighbors(x - 1, y, z, id);
                    self.update_neighbors(x, y, z + 1, id);
                    self.update_neighbors(x, y, z - 1, id);
                    self.update_neighbors(x, y - 1, z, id);
                    self.update_neighbors(x, y + 1, z, id);
                }
                _ => {}
            }
        }
        removed
    }

    /// `PlayerEntity.addFatigue(0.025F)` (`addExhaustion`; nothing for an invulnerable player).
    fn add_fatigue(p: &mut PlayerEntity) {
        if !p.abilities.invulnerable {
            p.exhaustion = (p.exhaustion + 0.025f32).min(40.0f32);
        }
    }

    /// `Block.afterMinedByPlayer(world, player, x, y, z, metadata)`, called after the removal when the held item can
    /// mine the block (the mined-block stat is the caller's; this returns true when that stat is sent after the drops,
    /// as the snow layer's is). Shears (held item 359) on leaves, tall grass, dead bush and vines drop the block itself
    /// with no fatigue; the snow layer drops its snowballs (one stack of 1 to 8) and removes itself; ice adds fatigue,
    /// drops nothing, and becomes flowing water where the block below blocks movement or is liquid; the rest add
    /// fatigue, then drop (no silk touch, fortune 0).
    pub fn player_after_mined(&mut self, p: &mut PlayerEntity, x: i32, y: i32, z: i32, id: i32, meta: i32) -> bool {
        props(id);
        let shears = held_id(p) == Some(359);
        match id {
            18 if shears => self.drop_item(x, y, z, 18, meta & 3),
            31 if shears => self.drop_item(x, y, z, 31, meta),
            32 if shears => self.drop_item(x, y, z, 32, meta),
            106 if shears => self.drop_item(x, y, z, 106, 0),
            78 => {
                self.drop_item_n(x, y, z, 332, (meta & 7) + 1, 0);
                self.set_block_with_metadata(x, y, z, 0, 0, 3);
                return true;
            }
            79 => {
                // IceBlock.afterMinedByPlayer: silk touch drops the ice; otherwise the nether removes it (no water),
                // else the (empty) drops and the water over a blocking or liquid floor
                Self::add_fatigue(p);
                if self.has_silk_touch_drops(id) && super::monsters::ench_level(held_stack(p), 33) > 0 {
                    let (sid, count, dmg) = self.silk_touch_drop(id, meta);
                    self.drop_item_n(x, y, z, sid, count, dmg);
                } else {
                    if self.dimension == -1 {
                        self.set_block_with_metadata(x, y, z, 0, 0, 3);
                        return false;
                    }
                    let fortune = super::monsters::ench_level(held_stack(p), 35);
                    self.drop_items_f(x, y, z, id, meta, 1.0, fortune);
                    let mp = self.get_material(x, y - 1, z).props();
                    if mp.blocks_movement || mp.liquid {
                        self.set_block_with_metadata(x, y, z, 8, 0, 3);
                    }
                }
            }
            _ => {
                // Block.afterMinedByPlayer: silk touch drops the block's silk-touch stack, otherwise the drops with the
                // fortune level of the held item
                Self::add_fatigue(p);
                if self.has_silk_touch_drops(id) && super::monsters::ench_level(held_stack(p), 33) > 0 {
                    let (sid, count, dmg) = self.silk_touch_drop(id, meta);
                    self.drop_item_n(x, y, z, sid, count, dmg);
                } else {
                    let fortune = super::monsters::ench_level(held_stack(p), 35);
                    self.drop_items_f(x, y, z, id, meta, 1.0, fortune);
                }
            }
        }
        false
    }

    /// `Block.hasSilkTouchDrops()`: a cube without a block entity; the cobweb, the ender chest, glass and panes always.
    fn has_silk_touch_drops(&self, id: i32) -> bool {
        let b = props(id);
        matches!(b.class, "CobwebBlock" | "EnderChestBlock" | "GlassBlock" | "PaneBlock") || (b.is_cube && !b.has_block_entity)
    }

    /// `Block.getSilkTouchDrop(metadata)` as (item, count, damage): the block with its metadata when its item has
    /// custom data; the overrides of logs (`AxisBlock`), infested blocks, leaves, panes, quartz, redstone ore and slabs.
    pub(super) fn silk_touch_drop(&self, id: i32, meta: i32) -> (i32, i32, i32) {
        match props(id).class {
            "LogBlock" | "HayBlock" => (id, 1, meta & 3),
            "InfestedBlock" => (
                match meta {
                    1 => 4,
                    2 => 98,
                    _ => 1,
                },
                1,
                0,
            ),
            "LeavesBlock" => (id, 1, meta & 3),
            "PaneBlock" => (id, 1, meta),
            // `bp_mushroom_silk`: the cap (14) or the stem (15) block; off, the plain item of 1.6.4 (the default arm: damage 0)
            "MushroomBlock" if self.backports.is(mc_backports::Feature::MushroomSilk) => (id, 1, crate::bp_ext::mushroom::silk_damage(meta)),
            "QuartzBlock" if meta == 3 || meta == 4 => (id, 1, 2),
            "RedstoneOreBlock" => (73, 1, 0),
            "StoneSlabBlock" => (44, 2, meta & 7),
            "WoodenSlabBlock" => (126, 2, meta & 7),
            _ => {
                let custom = crate::item::by_id(id).expect("Item.BY_ID[block id] is registered").has_custom_data;
                (id, 1, if custom { meta } else { 0 })
            }
        }
    }
}

/// What right-clicking a block did.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockUse {
    /// `use` returned false.
    Nothing,
    /// `use` returned true and nothing opened.
    Used,
    /// `CraftingTableBlock.use`: true, the player opens the table's menu.
    OpenCraftingTable,
    /// `ChestBlock.use`: true, `openChestMenu` over these chests.
    OpenChest(super::chests::ChestInventory),
    /// `FurnaceBlock.use`: true, `openFurnaceMenu` over its block entity.
    OpenFurnace(i32, i32, i32),
    /// `DispenserBlock.use` (also droppers): true, `openDispenserMenu` over its block entity (`true`: a dropper).
    OpenDispenser(i32, i32, i32, bool),
    /// `HopperBlock.use`: true, `openHopperMenu` over its block entity.
    OpenHopper(i32, i32, i32),
    /// `EnchantingTableBlock.use`: true, `openEnchantingTableMenu(x, y, z, name)` with the block entity's custom name.
    OpenEnchantTable(i32, i32, i32, Option<mc_jvm::JString>),
    /// `BrewingStandBlock.use`: true, `openBrewingStandMenu(blockEntity)`.
    OpenBrewingStand(i32, i32, i32),
    /// `EnderChestBlock.use`: true, `openChestMenu(player.getEnderChestInventory())` with this chest as its block entity.
    OpenEnderChest(i32, i32, i32),
    /// `AnvilBlock.use`: true, `openAnvilMenu(x, y, z)`.
    OpenAnvil(i32, i32, i32),
    /// `BeaconBlock.use`: true, `openBeaconMenu(blockEntity)`.
    OpenBeacon(i32, i32, i32),
    /// `StonecutterBlock.use` (`bp_stonecutter`): true, the player opens the stonecutter menu.
    OpenStonecutter(i32, i32, i32),
    /// CUSTOM-ART: the Disc Lathe's use: true, the player opens the lathe's menu (window type 14).
    OpenDiscLathe(i32, i32, i32),
    /// CUSTOM-ART: the Easel's use: true, the player opens the easel's menu (window type 13).
    OpenEasel(i32, i32, i32),
    /// VOX: the Ledger's use (only with the overhaul on): the player is shown the village's Ledger UI (`MCRS|Vox` VillageInfo; a client without the channel sees nothing).
    OpenLedger(i32, i32, i32),
}

/// The block item ids `BlockItem.useOn` places (D135 part I): the blocks whose classes override none of
/// `canBePlaced`, `getPlacementMetadata`, `onPlaced` (checked up the superclass chain; their `onAdded`, if any, is
/// ported: `world.rs` PLACEABLE), and no block entity; the subtype items whose `getBlockMetadata(damage)` is the damage
/// (VariantBlockItem, ColoredBlockItem, tall grass's PlantBlockItem; see `item_block_meta`). Saplings, flowers and tall
/// grass (`PlantBlock.canBePlaced`: grass, dirt or farmland below) and carpets (`CarpetBlock.canBePlaced`: not air
/// below) have their support checked in `can_place`. Not here (part II): logs, leaves, slabs, stairs, torches, the
/// cauldron (118: its collision box is not ported, `collision_box` panics), ...
const PLACEABLE_ITEMS: [i32; 163] = [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 19, 20, 21, 22, 24, 30, 31, 35, 37, 38, 41, 42, 45, 46, 47, 48,
    49, 56, 57, 58, 60, 73, 74, 79, 80, 82, 85, 87, 88, 89, 97, 98, 99, 100, 101, 102, 103, 110, 112, 113, 121, 122, 123,
    124, 129, 132, 133, 139, 152, 153, 159, 171, 172, 173,
    // part II (D138): logs, hay, quartz, torches, ladders, levers, buttons, stairs, slabs, pumpkins, furnaces, chests,
    // dispensers, droppers, pistons, hoppers
    17, 170, 155, 50, 75, 76, 65, 69, 77, 143, 53, 67, 108, 109, 114, 128, 134, 135, 136, 156, 44, 126, 43, 125, 86, 91,
    61, 54, 146, 23, 158, 29, 33, 154,
    // plants with their own rules, snow layers, vines, lily pads, rails
    32, 39, 40, 81, 78, 106, 111, 27, 28, 66, 157,
    // LeavesItem: the damage | 4 (no decay)
    18,
    // ender chests, anvils, beacons (D164)
    130, 145, 138,
    // end portal frames (onPlaced: the facing from the player's yaw), tripwire hooks (canBePlaced(face), getPlacementMetadata,
    // onPlaced(metadata): updateState) (D210)
    120, 131,
    // D217: note blocks, jukeboxes, spawners, enchanting tables, daylight sensors, pressure plates (wood, stone, gold, iron),
    // trapdoors and fence gates
    25, 84, 52, 116, 151, 70, 72, 147, 148, 96, 107,
    // D221: the remaining block ids (a /give of the block's own id; the items of most of them are other ids)
    26, 34, 36, 51, 55, 59, 62, 63, 64, 68, 71, 83, 90, 92, 93, 94, 95, 104, 105, 115, 117, 118, 119, 127, 137, 140, 141,
    142, 144, 149, 150,
];

/// Whether `block_item_use_on` places the block item `id` (the set above).
pub fn is_placeable_item(id: i32) -> bool {
    PLACEABLE_ITEMS.contains(&id) || crate::bp_ext::blocks::is_block(id) || crate::custom_art::is_block(id) || crate::sonar::is_block(id)
}

/// Whether `block_item_use_on` handles the item `id` at all: the block items above and the items whose own `useOn`
/// places or plants something (seeds, carrots, potatoes, nether wart, sugar cane, string, cake, repeater, comparator,
/// redstone, dye). Bone meal (dye 15) is `bone_meal_use_on`.
pub fn is_item_use_on_ported(id: i32) -> bool {
    is_placeable_item(id) || matches!(id, 295 | 361 | 362 | 372 | 391 | 392 | 338 | 354 | 287 | 356 | 404 | 379 | 380 | 390 | 331 | 351 | 259 | 290..=294 | 328 | 342 | 343 | 407 | 408 | 324 | 330 | 397 | 420)
}

/// `BlockItem.getBlockMetadata(damage)` of a placed block item: the damage for the VariantBlockItems (planks, saplings,
/// sandstone, monster eggs, stone bricks, cobblestone walls), the ColoredBlockItems (wool, stained clay, carpets) and
/// the PlantBlockItem of tall grass; 0 for a plain BlockItem.
fn item_block_meta(id: i32, damage: i32) -> i32 {
    match id {
        5 | 6 | 24 | 31 | 35 | 97 | 98 | 139 | 159 | 171 | 17 | 155 | 43 | 44 | 125 | 126 | 78 | 106 | 111 => damage,
        // stained glass and its panes: the colour (`bp_ext::blocks`)
        201 | 202 => damage & 15,
        // LeavesItem.getBlockMetadata
        18 => damage | 4,
        // PistonBlockItem.getBlockMetadata: 7 (no facing yet)
        29 | 33 => 7,
        // AnvilItem.getBlockMetadata: the damage in bits 2 and 3
        145 => damage << 2,
        _ => 0,
    }
}

impl World {
    /// Whether `block_use` at this position needs the player entity (the blocks that read or change it).
    pub fn block_use_needs_player(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        id > 0 && matches!(crate::block::by_id(id).map(|b| b.class), Some("CakeBlock" | "FlowerPotBlock" | "BedBlock" | "TntBlock" | "CauldronBlock" | "FenceBlock" | "SonarBlock"))
    }

    /// `Block.BY_ID[id].use(...)` for a block that is right-clicked by the player with network id `nid` and yaw `yaw`:
    /// nothing for the plain blocks; a crafting table opens its menu (`openCraftingTableMenu`, the server's part);
    /// doors, trapdoors, fence gates, levers and buttons switch; note blocks, repeaters, comparators, cakes, flower
    /// pots, jukeboxes and dragon eggs (the cake and the pot read the `player`: see `block_use_needs_player`).
    pub fn block_use(&mut self, x: i32, y: i32, z: i32, nid: i32, yaw: f32, player: Option<&mut PlayerEntity>) -> BlockUse {
        let id = self.get_block(x, y, z);
        if id == i32::from(mc_backports::ids::LEDGER) && self.vox.is_some() {
            return BlockUse::OpenLedger(x, y, z);
        }
        if id > 0 {
            let b = crate::block::by_id(id).expect("a registered block");
            match b.class {
                "NoteBlock" => {
                    self.note_use(x, y, z);
                    return BlockUse::Used;
                }
                // the VOX bell (A3-1): a right-click rings it
                "BellBlock" => {
                    self.bell_ring(x, y, z, player.as_deref().map(|p| p.name.as_str()));
                    return BlockUse::Used;
                }
                // SPAWN-SONAR: dust in hand loads the fuel, else a ping
                "SonarBlock" => {
                    return if self.sonar_use(x, y, z, player) { BlockUse::Used } else { BlockUse::Nothing };
                }
                // `bp_inverted_detector`: a right-click turns a daylight detector inside out (and an inverted one back)
                "DaylightDetectorBlock" => {
                    if self.daylight_detector_use(x, y, z) {
                        return BlockUse::Used;
                    }
                }
                // `bp_dust_dots`: a right-click turns a lone redstone dust into a cross and back (1.6.4's dust has no `use`)
                "RedstoneWireBlock" => {
                    if self.dust_use(x, y, z) {
                        return BlockUse::Used;
                    }
                }
                "RepeaterBlock" => {
                    self.repeater_use(x, y, z);
                    return BlockUse::Used;
                }
                "ComparatorBlock" => {
                    self.comparator_use(id == 150, x, y, z);
                    return BlockUse::Used;
                }
                "BedBlock" => {
                    self.bed_use(x, y, z, player.expect("the player (block_use_needs_player)"));
                    return BlockUse::Used;
                }
                "CakeBlock" => {
                    self.cake_use(x, y, z, player.expect("the player (block_use_needs_player)"));
                    return BlockUse::Used;
                }
                "TntBlock" => {
                    let used = self.tnt_use(x, y, z, player.expect("the player (block_use_needs_player)"));
                    return if used { BlockUse::Used } else { BlockUse::Nothing };
                }
                "FlowerPotBlock" => {
                    let used = self.flower_pot_use(x, y, z, player.expect("the player (block_use_needs_player)"));
                    return if used { BlockUse::Used } else { BlockUse::Nothing };
                }
                "CauldronBlock" => {
                    self.cauldron_use(x, y, z, player.expect("the player (block_use_needs_player)"));
                    return BlockUse::Used;
                }
                "BrewingStandBlock" => {
                    // BrewingStandBlock.use: true; the menu opens if there is a block entity
                    return match self.get_block_entity(x, y, z) {
                        Some(crate::block_entity::BlockEntity::BrewingStand(_)) => BlockUse::OpenBrewingStand(x, y, z),
                        None => BlockUse::Used,
                        other => panic!("a brewing stand over {other:?} is not ported"),
                    };
                }
                "JukeboxBlock" => {
                    return if self.jukebox_use(x, y, z) { BlockUse::Used } else { BlockUse::Nothing };
                }
                "DragonEggBlock" => {
                    self.dragon_egg_teleport(x, y, z);
                    return BlockUse::Used;
                }
                "DoorBlock" | "TrapdoorBlock" if b.material == Material::Iron => return BlockUse::Used,
                "DoorBlock" => {
                    self.door_use(x, y, z, Some(nid));
                    return BlockUse::Used;
                }
                "TrapdoorBlock" => {
                    self.trapdoor_use(x, y, z, Some(nid));
                    return BlockUse::Used;
                }
                "FenceGateBlock" => {
                    self.fence_gate_use(x, y, z, nid, yaw);
                    return BlockUse::Used;
                }
                "LeverBlock" | "StoneButtonBlock" | "WoodenButtonBlock" => {
                    self.use_block(x, y, z);
                    return BlockUse::Used;
                }
                _ => {}
            }
            if b.class == "CraftingTableBlock" {
                return BlockUse::OpenCraftingTable;
            }
            if b.class == "EnchantingTableBlock" {
                // EnchantingTableBlock.use: the block entity's custom name (if it has one) goes to the menu
                return match self.get_block_entity(x, y, z) {
                    Some(crate::block_entity::BlockEntity::EnchantTable(name)) => {
                        BlockUse::OpenEnchantTable(x, y, z, name.clone().filter(|n| !n.0.is_empty()))
                    }
                    other => panic!("NullPointerException / ClassCastException: an enchanting table over {other:?} is not ported"),
                };
            }
            if b.class == "FurnaceBlock" {
                // FurnaceBlock.use: true; the menu opens over its block entity
                return if self.has_block_entity_at(x, y, z) || self.get_block_entity(x, y, z).is_some() { BlockUse::OpenFurnace(x, y, z) } else { BlockUse::Used };
            }
            if b.class == "DispenserBlock" || b.class == "DropperBlock" {
                // DispenserBlock.use: true; the menu opens if there is a block entity
                return match self.get_block_entity(x, y, z) {
                    Some(crate::block_entity::BlockEntity::Dispenser(_)) => BlockUse::OpenDispenser(x, y, z, false),
                    Some(crate::block_entity::BlockEntity::Dropper(_)) => BlockUse::OpenDispenser(x, y, z, true),
                    None => BlockUse::Used,
                    other => panic!("a {} over {other:?} is not ported", b.class),
                };
            }
            if b.class == "HopperBlock" {
                // HopperBlock.use: true; the menu opens if there is a block entity
                return match self.get_block_entity(x, y, z) {
                    Some(crate::block_entity::BlockEntity::Hopper(_)) => BlockUse::OpenHopper(x, y, z),
                    None => BlockUse::Used,
                    other => panic!("a hopper over {other:?} is not ported"),
                };
            }
            if b.class == "ChestBlock" {
                // ChestBlock.use: true; the menu opens if getInventory finds one
                return match self.chest_menu_inventory(x, y, z) {
                    Some(inv) => BlockUse::OpenChest(inv),
                    None => BlockUse::Used,
                };
            }
            if b.class == "BarrelBlock" {
                // the VOX barrel: it opens like a chest, one block of 27 slots, under any block (a placed one works whatever the switch says)
                return match self.barrel_menu_inventory(x, y, z) {
                    Some(inv) => BlockUse::OpenChest(inv),
                    None => BlockUse::Used,
                };
            }
            if b.class == "BeaconBlock" {
                // BeaconBlock.use: true; the menu opens if there is a block entity
                return match self.get_block_entity(x, y, z) {
                    Some(crate::block_entity::BlockEntity::Beacon { .. }) => BlockUse::OpenBeacon(x, y, z),
                    None => BlockUse::Used,
                    other => panic!("a beacon over {other:?} is not ported"),
                };
            }
            if b.class == "AnvilBlock" {
                return BlockUse::OpenAnvil(x, y, z);
            }
            if b.class == "EaselBlock" {
                // CUSTOM-ART: a placed easel works whatever the switch says
                return BlockUse::OpenEasel(x, y, z);
            }
            if b.class == "DiscLatheBlock" {
                // CUSTOM-ART: a placed lathe works whatever the switch says (like the stonecutter)
                return BlockUse::OpenDiscLathe(x, y, z);
            }
            if b.class == "StonecutterBlock" {
                // `bp_stonecutter` (`StonecutterBlock.useWithoutItem`): true, the stonecutter menu opens (a placed one works whatever the switch says)
                return BlockUse::OpenStonecutter(x, y, z);
            }
            if b.class == "EnderChestBlock" {
                return if self.ender_chest_use(x, y, z) { BlockUse::OpenEnderChest(x, y, z) } else { BlockUse::Used };
            }
            if b.class == "FenceBlock" {
                // FenceBlock.use -> LeadItem.attachLead: the mobs the player leads within 7 blocks are tied to the knot (made if
                // there is none); true if there was one
                let used = self.lead_attach(player.expect("the player (block_use_needs_player)"), x, y, z);
                return if used { BlockUse::Used } else { BlockUse::Nothing };
            }
            match b.class {
                // StairsBlock.use -> baseBlock.use (planks, cobblestone, bricks, sandstone, quartz: all plain blocks),
                // PistonBaseBlock.use and every class with no `use` of its own (daylight detector, ...): false
                "StairsBlock" | "PistonBaseBlock" => return BlockUse::Nothing,
                // RedstoneOreBlock.use: interact (the particles' draws, unlit ore lights), then Block.use: false
                "RedstoneOreBlock" => {
                    self.redstone_ore_interact(x, y, z);
                    return BlockUse::Nothing;
                }
                // CommandBlock.use: true; ServerPlayerEntity.openSignEditor only opens a sign's editor, so nothing opens
                "CommandBlock" => return BlockUse::Used,
                // MovingBlock.use: a moving block with no block entity is removed
                "MovingBlock" => {
                    return if self.get_block_entity(x, y, z).is_none() {
                        self.set_block_with_metadata(x, y, z, 0, 0, 3);
                        BlockUse::Used
                    } else {
                        BlockUse::Nothing
                    };
                }
                _ => {}
            }
        }
        BlockUse::Nothing
    }

    /// `World.isUnobstructed(box, ignore)`: no entity that blocks building (living ones, falling blocks, primed TNT,
    /// minecarts, boats, ender crystals: their `blocksBuilding`) is in the box.
    /// `World.isUnobstructed(box)`.
    pub(super) fn is_unobstructed_pub(&self, b: &crate::entity::Aabb) -> bool {
        self.is_unobstructed(b, u64::MAX)
    }

    fn is_unobstructed(&self, b: &crate::entity::Aabb, ignore: u64) -> bool {
        for id in self.entities_in_box(None, b) {
            let Some(e) = self.entity_map.get(&id) else { continue };
            if !e.base().removed && e.blocks_building() && id != ignore {
                return false;
            }
        }
        true
    }

    /// `Block.canBePlaced(world, x, y, z, face, item)` of the block: the class's own rule (soil, support, the chest
    /// count, ...) or the default (air or a replaceable material).
    pub(super) fn can_be_placed(&mut self, block: i32, x: i32, y: i32, z: i32, face: i32) -> bool {
        let at = self.get_block(x, y, z);
        let free = at == 0 || crate::block::by_id(at).is_some_and(|b| b.material.props().replaceable);
        let below = self.get_block(x, y - 1, z);
        match block {
            // PlantBlock.canBePlaced (saplings, flowers, tall grass: canBePlacedOn grass, dirt, farmland) and
            // CarpetBlock.canBePlaced (canSurvive: the block below is not air)
            6 | 31 | 37 | 38 => free && (below == 2 || below == 3 || below == 60),
            // a wither rose (`bp_wither_rose`): also netherrack and soul sand
            204 => free && crate::bp_ext::blocks::wither_rose_soil(below),
            171 => free && below != 0,
            // TorchBlock.canBePlaced (redstone torches inherit it): a solid neighbour or a floor
            50 | 75 | 76 => self.torch_can_be_placed(x, y, z),
            // TripwireHookBlock.canBePlaced(face): a solid block behind the clicked side (never up or down)
            131 => {
                (face == 2 && self.is_solid_block(x, y, z + 1))
                    || (face == 3 && self.is_solid_block(x, y, z - 1))
                    || (face == 4 && self.is_solid_block(x + 1, y, z))
                    || (face == 5 && self.is_solid_block(x - 1, y, z))
            }
            // AbstractPressurePlateBlock.canBePlaced: a solid top below, or a fence (the static FenceBlock.shouldConnectTo)
            70 | 72 | 147 | 148 => self.has_solid_top(x, y - 1, z) || matches!(below, 85 | 113),
            // TrapdoorBlock.canBePlaced(face): the block behind the clicked side is canBePlacedOn (never up or down)
            // (the extension `modern-trapdoors`: any face, no support)
            96 if self.modern_trapdoors => true,
            96 => match face {
                2 => Self::trapdoor_can_be_placed_on(self.get_block(x, y, z + 1)),
                3 => Self::trapdoor_can_be_placed_on(self.get_block(x, y, z - 1)),
                4 => Self::trapdoor_can_be_placed_on(self.get_block(x + 1, y, z)),
                5 => Self::trapdoor_can_be_placed_on(self.get_block(x - 1, y, z)),
                _ => false,
            },
            // FenceGateBlock.canBePlaced: a solid material below, then Block's
            107 => free && self.get_material(x, y - 1, z).props().solid,
            // LadderBlock.canBePlaced
            65 => self.is_solid_block(x - 1, y, z) || self.is_solid_block(x + 1, y, z) || self.is_solid_block(x, y, z - 1) || self.is_solid_block(x, y, z + 1),
            // LeverBlock.canBePlaced(face)
            69 => {
                (face == 0 && self.is_solid_block(x, y + 1, z))
                    || (face == 1 && self.floor_mount_place_ok(x, y, z))
                    || (face == 2 && self.is_solid_block(x, y, z + 1))
                    || (face == 3 && self.is_solid_block(x, y, z - 1))
                    || (face == 4 && self.is_solid_block(x + 1, y, z))
                    || (face == 5 && self.is_solid_block(x - 1, y, z))
            }
            // ButtonBlock.canBePlaced(face) (`bp_floor_buttons`: the top of a block below, or the underside of one above, as a lever)
            77 | 143 => {
                (face == 2 && self.is_solid_block(x, y, z + 1))
                    || (face == 3 && self.is_solid_block(x, y, z - 1))
                    || (face == 4 && self.is_solid_block(x + 1, y, z))
                    || (face == 5 && self.is_solid_block(x - 1, y, z))
                    || (self.backports.is(mc_backports::Feature::FloorButtons)
                        && ((face == 1 && self.floor_mount_place_ok(x, y, z)) || (face == 0 && self.is_solid_block(x, y + 1, z))))
            }
            // DeadBushBlock.canBePlacedOn: sand
            32 => free && below == 12,
            // MushroomPlantBlock.canBePlaced: canSurvive (mycelium, or dark with a solid-render block below)
            39 | 40 => free && self.bounds.contains_y(y) && (below == 110 || (self.get_actual_light(x, y, z) < 13 && crate::block::is_solid_render(below))),
            // CactusBlock.canBePlaced: canSurvive (no solid material next to it; sand or cactus below)
            81 => {
                free && !self.get_material(x - 1, y, z).props().solid
                    && !self.get_material(x + 1, y, z).props().solid
                    && !self.get_material(x, y, z - 1).props().solid
                    && !self.get_material(x, y, z + 1).props().solid
                    && (below == 81 || below == 12)
            }
            // SugarCaneBlock.canBePlaced: on a cane, or on grass / dirt / sand next to water
            83 => {
                if below == 83 {
                    true
                } else if below != 2 && below != 3 && below != 12 {
                    false
                } else {
                    self.get_material(x - 1, y - 1, z) == Material::Water
                        || self.get_material(x + 1, y - 1, z) == Material::Water
                        || self.get_material(x, y - 1, z - 1) == Material::Water
                        || self.get_material(x, y - 1, z + 1) == Material::Water
                }
            }
            // SnowLayerBlock.canBePlaced
            78 => {
                if below == 0 {
                    false
                } else if below == 78 && (self.get_block_metadata(x, y - 1, z) & 7) == 7 {
                    true
                } else {
                    (below == 18 || crate::block::is_solid_render(below)) && self.get_material(x, y - 1, z).props().blocks_movement
                }
            }
            // VineBlock.canBePlaced(face): the block it grows on
            106 => {
                let grow_on = |w: &mut World, bx: i32, by: i32, bz: i32| {
                    let id = w.get_block(bx, by, bz);
                    id != 0 && crate::block::by_id(id).is_some_and(|b| b.is_cube && b.material.props().blocks_movement)
                };
                match face {
                    1 => grow_on(self, x, y + 1, z),
                    2 => grow_on(self, x, y, z + 1),
                    3 => grow_on(self, x, y, z - 1),
                    4 => grow_on(self, x + 1, y, z),
                    5 => grow_on(self, x - 1, y, z),
                    _ => false,
                }
            }
            // LilyPadBlock (a PlantBlock whose canBePlacedOn is still water)
            111 => free && below == 9,
            // AbstractRailBlock.canBePlaced
            27 | 28 | 66 | 157 => self.has_solid_top(x, y - 1, z),
            // RedstoneWireBlock.canBePlaced
            55 => self.has_solid_top(x, y - 1, z) || below == 89,
            // DiodeBlock.canBePlaced
            93 | 94 | 149 | 150 => self.has_solid_top(x, y - 1, z) && free,
            // PistonHeadBlock and MovingBlock: never (both canBePlaced overloads)
            34 | 36 => false,
            // AprilFoolsChestBlock: always (the cell check is World.canPlace's)
            95 => true,
            // FireBlock.canBePlaced: a solid top below or a flammable neighbour
            51 => self.has_solid_top(x, y - 1, z) || self.fire_has_flammable_neighbor(x, y, z),
            // DoorBlock.canBePlaced: a solid top below, and both cells free (Block's canBePlaced)
            64 | 71 => {
                if y >= self.bounds.max_y - 1 {
                    false
                } else {
                    let top = self.get_block(x, y + 1, z);
                    let top_free = top == 0 || crate::block::by_id(top).is_some_and(|b| b.material.props().replaceable);
                    self.has_solid_top(x, y - 1, z) && free && top_free
                }
            }
            // PlantBlock.canBePlaced with canBePlacedOn farmland (wheat, carrots, potatoes, stems) or soul sand (nether wart)
            59 | 141 | 142 | 104 | 105 => free && below == 60,
            115 => free && below == 88,
            // FlowerPotBlock.canBePlaced
            140 => free && self.has_solid_top(x, y - 1, z),
            // CakeBlock.canBePlaced
            92 => free && self.get_material(x, y - 1, z).props().solid,
            // PumpkinBlock.canBePlaced
            86 | 91 => free && self.has_solid_top(x, y - 1, z),
            // ChestBlock.canBePlaced: at most one chest next to it, and that one is not a double chest already
            54 | 146 => {
                let n = [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)].iter().filter(|&&(a, c)| self.get_block(a, y, c) == block).count();
                if n > 1 {
                    false
                } else {
                    !(self.is_double_chest(block, x - 1, y, z)
                        || self.is_double_chest(block, x + 1, y, z)
                        || self.is_double_chest(block, x, y, z - 1)
                        || self.is_double_chest(block, x, y, z + 1))
                }
            }
            _ => free,
        }
    }

    /// `ChestBlock.isDoubleChest`.
    fn is_double_chest(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        self.get_block(x, y, z) == id
            && (self.get_block(x - 1, y, z) == id || self.get_block(x + 1, y, z) == id || self.get_block(x, y, z - 1) == id || self.get_block(x, y, z + 1) == id)
    }

    /// `World.canPlace(block, x, y, z, false, face, entity, item)` with entities that are not in this world's table: `others` are the boxes of entities that block building (a client
    /// world keeps the server's entities and its own player elsewhere), each counted as `isUnobstructed` counts one in the world.
    #[allow(clippy::too_many_arguments)]
    fn can_place_among(&mut self, block: i32, x: i32, y: i32, z: i32, face: i32, ignore: u64, others: &[crate::entity::Aabb]) -> bool {
        let existing = self.get_block(x, y, z);
        if let Some(b) = self.collision_shape(block, x, y, z) {
            if !self.is_unobstructed(&b, ignore) || others.iter().any(|o| o.intersects(&b)) {
                return false;
            }
        }
        let mut ex = if existing == 0 { None } else { crate::block::by_id(existing) };
        if let Some(e) = ex {
            if matches!(e.id, 8 | 9 | 10 | 11 | 51) || e.material.props().replaceable {
                ex = None;
            }
        }
        if ex.is_some_and(|e| e.material == Material::Decoration) && block == 145 {
            return true;
        }
        block > 0 && ex.is_none() && self.can_be_placed(block, x, y, z, face)
    }

    /// The extension `modern-trapdoors`: the metadata of a trapdoor placed against a block's top (`face` 1: the bottom half) or bottom face
    /// (`face` 0: the top half, bit 3). The hinge side is the far one, away from the player (modern `getStateForPlacement` turns the open
    /// trapdoor toward the player): a player looking along +z (yaw direction 0) hinges at z+1 (direction bits 0), -x at x-1 (3), -z at
    /// z-1 (1), +x at x+1 (2).
    fn modern_trapdoor_meta(face: i32, yaw: f32) -> i32 {
        let look = floor_d((yaw * 4.0f32 / 360.0f32) as f64 + 0.5) & 3;
        let dir = match look {
            0 => 0,
            1 => 3,
            2 => 1,
            _ => 2,
        };
        dir | if face == 0 { 8 } else { 0 }
    }

    /// `Block.getPlacementMetadata(world, x, y, z, dir, dx, dy, dz, metadata)`.
    #[allow(clippy::too_many_arguments, clippy::if_same_then_else)]
    fn placement_metadata(&mut self, block: i32, x: i32, y: i32, z: i32, dir: i32, dy: f32, meta: i32) -> i32 {
        match block {
            // the VOX bell (playtest 1115 V1): hangs under a block or a fence, or on a fence's side; else it stands (inert)
            crate::bp_ext::vox_blocks::BELL => self.bell_placement_meta(x, y, z, dir),
            // AxisBlock (logs, hay): the variant | the axis from the face
            17 | 170 => {
                let axis = match dir {
                    0 | 1 => 0,
                    2 | 3 => 8,
                    4 | 5 => 4,
                    _ => 0,
                };
                (meta & 3) | axis
            }
            // QuartzBlock: the pillar's axis
            155 => {
                if meta == 2 {
                    match dir {
                        0 | 1 => 2,
                        2 | 3 => 4,
                        4 | 5 => 3,
                        _ => meta,
                    }
                } else {
                    meta
                }
            }
            // TorchBlock (redstone torches inherit it)
            50 | 75 | 76 => {
                let mut m = meta;
                if dir == 1 && self.torch_can_sit_on_top(x, y - 1, z) {
                    m = 5;
                }
                if dir == 2 && self.is_solid_blocking_cube(x, y, z + 1, true) {
                    m = 4;
                }
                if dir == 3 && self.is_solid_blocking_cube(x, y, z - 1, true) {
                    m = 3;
                }
                if dir == 4 && self.is_solid_blocking_cube(x + 1, y, z, true) {
                    m = 2;
                }
                if dir == 5 && self.is_solid_blocking_cube(x - 1, y, z, true) {
                    m = 1;
                }
                m
            }
            // TripwireHookBlock.getPlacementMetadata: the side of the support (0 north, 1 east, 2 south, 3 west), 0 when none
            131 => {
                let mut m = 0;
                if dir == 2 && self.is_solid_blocking_cube(x, y, z + 1, true) {
                    m = 2;
                }
                if dir == 3 && self.is_solid_blocking_cube(x, y, z - 1, true) {
                    m = 0;
                }
                if dir == 4 && self.is_solid_blocking_cube(x + 1, y, z, true) {
                    m = 1;
                }
                if dir == 5 && self.is_solid_blocking_cube(x - 1, y, z, true) {
                    m = 3;
                }
                m
            }
            // TrapdoorBlock.getPlacementMetadata: the clicked side (2 0, 3 1, 4 2, 5 3), | 8 for a hit above the middle
            96 => {
                let mut m = match dir {
                    2 => 0,
                    3 => 1,
                    4 => 2,
                    5 => 3,
                    _ => 0,
                };
                if dir != 1 && dir != 0 && dy > 0.5f32 {
                    m |= 8;
                }
                m
            }
            // LadderBlock
            65 => {
                let mut m = meta;
                if (m == 0 || dir == 2) && self.is_solid_block(x, y, z + 1) {
                    m = 2;
                }
                if (m == 0 || dir == 3) && self.is_solid_block(x, y, z - 1) {
                    m = 3;
                }
                if (m == 0 || dir == 4) && self.is_solid_block(x + 1, y, z) {
                    m = 4;
                }
                if (m == 0 || dir == 5) && self.is_solid_block(x - 1, y, z) {
                    m = 5;
                }
                m
            }
            // LeverBlock (the powered bit from the metadata)
            69 => {
                let powered = meta & 8;
                let mut f = -1;
                if dir == 0 && self.is_solid_block(x, y + 1, z) {
                    f = 0;
                }
                if dir == 1 && self.floor_mount_place_ok(x, y, z) {
                    self.note_post_mount(x, y, z);
                    f = 5;
                }
                if dir == 2 && self.is_solid_block(x, y, z + 1) {
                    f = 4;
                }
                if dir == 3 && self.is_solid_block(x, y, z - 1) {
                    f = 3;
                }
                if dir == 4 && self.is_solid_block(x + 1, y, z) {
                    f = 2;
                }
                if dir == 5 && self.is_solid_block(x - 1, y, z) {
                    f = 1;
                }
                f + powered
            }
            // ButtonBlock (reads the metadata of the block already there)
            77 | 143 => {
                let here = self.get_block_metadata(x, y, z);
                let powered = here & 8;
                // (`bp_floor_buttons`: clicked on the top of a block 5, on the underside 0; `onPlaced` turns them with the player)
                if self.backports.is(mc_backports::Feature::FloorButtons) {
                    if dir == 1 && self.floor_mount_place_ok(x, y, z) {
                        self.bp_mounts_used = true;
                        return 5 + powered;
                    }
                    if dir == 0 && self.is_solid_block(x, y + 1, z) {
                        self.bp_mounts_used = true;
                        return powered;
                    }
                }
                let f = if dir == 2 && self.is_solid_block(x, y, z + 1) {
                    4
                } else if dir == 3 && self.is_solid_block(x, y, z - 1) {
                    3
                } else if dir == 4 && self.is_solid_block(x + 1, y, z) {
                    2
                } else if dir == 5 && self.is_solid_block(x - 1, y, z) {
                    1
                } else if self.is_solid_block(x - 1, y, z) {
                    1
                } else if self.is_solid_block(x + 1, y, z) {
                    2
                } else if self.is_solid_block(x, y, z - 1) {
                    3
                } else if self.is_solid_block(x, y, z + 1) {
                    4
                } else {
                    1
                };
                f + powered
            }
            // StairsBlock: upside down from the underside or the upper half of a side
            _ if crate::block::by_id(block).is_some_and(|b| b.class == "StairsBlock") => {
                if dir != 0 && (dir == 1 || (dy as f64) <= 0.5) { meta } else { meta | 4 }
            }
            // SlabBlock (single): the top half
            44 | 126 => {
                if dir != 0 && (dir == 1 || (dy as f64) <= 0.5) { meta } else { meta | 8 }
            }
            // VineBlock
            106 => {
                let v = match dir {
                    2 => 1,
                    3 => 4,
                    4 => 8,
                    5 => 2,
                    _ => 0,
                };
                if v != 0 { v } else { meta }
            }
            // HopperBlock: the opposite of the face, never up
            154 => {
                let opposite = [1, 0, 3, 2, 5, 4][dir as usize];
                if opposite == 1 { 0 } else { opposite }
            }
            _ => meta,
        }
    }

    /// `PistonBaseBlock.getFacingForPlacement(world, x, y, z, entity)`.
    fn piston_facing_for_placement(p: &PlayerEntity, x: i32, y: i32, z: i32) -> i32 {
        let b = &p.base;
        if (b.x as f32 - x as f32).abs() < 2.0f32 && (b.z as f32 - z as f32).abs() < 2.0f32 {
            let eye = b.y + 1.82 - b.eye_height as f64;
            if eye - y as f64 > 2.0 {
                return 1;
            }
            if y as f64 - eye > 0.0 {
                return 0;
            }
        }
        match floor_d((b.yaw * 4.0f32 / 360.0f32) as f64 + 0.5) & 3 {
            0 => 2,
            1 => 5,
            2 => 3,
            _ => 4,
        }
    }

    /// The end of `FurnaceBlock` / `ChestBlock` / `DispenserBlock` / `HopperBlock` / `BrewingStandBlock` `.onPlaced`: an item with a
    /// display name (`hasCustomHoverName`) names the block entity (`setCustomName(item.getHoverName())`; the empty name is
    /// kept, `hasCustomName` decides later whether it counts).
    fn name_placed_container(&mut self, x: i32, y: i32, z: i32, stack: &crate::item::ItemStack) {
        use crate::block_entity::BlockEntity;
        if !crate::anvil::has_custom_hover_name(stack) {
            return;
        }
        let name = mc_jvm::JString::from(crate::anvil::custom_hover_name(stack).expect("a name").as_str());
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::Furnace(f)) => f.custom_name = Some(name),
            Some(BlockEntity::Chest(c)) => c.custom_name = Some(name),
            Some(BlockEntity::Dispenser(d)) | Some(BlockEntity::Dropper(d)) => d.custom_name = Some(name),
            Some(BlockEntity::Hopper(h)) => h.custom_name = Some(name),
            Some(BlockEntity::BrewingStand(b)) => b.custom_name = Some(name),
            Some(BlockEntity::EnchantTable(n)) => *n = Some(name),
            other => panic!("NullPointerException or ClassCastException: no container block entity to name ({other:?})"),
        }
    }

    /// `Block.onPlaced(world, x, y, z, entity, item)` for the placing player.
    fn block_on_placed_by(&mut self, block: i32, x: i32, y: i32, z: i32, p: &PlayerEntity, stack: &crate::item::ItemStack) {
        let yaw = p.base.yaw;
        let quarter = floor_d((yaw * 4.0f32 / 360.0f32) as f64 + 0.5);
        match block {
            // LeverBlock.onPlaced: a floor or ceiling lever turns with the player (the same for a floor or ceiling button, `bp_floor_buttons`)
            69 | 77 | 143 if block == 69 || self.backports.is(mc_backports::Feature::FloorButtons) => {
                let m = self.get_block_metadata(x, y, z);
                let (low, powered) = (m & 7, m & 8);
                if low == 5 {
                    if quarter & 1 == 0 {
                        self.set_block_metadata(x, y, z, 5 | powered, 2);
                    } else {
                        self.set_block_metadata(x, y, z, 6 | powered, 2);
                    }
                } else if low == 0 {
                    if quarter & 1 == 0 {
                        self.set_block_metadata(x, y, z, 7 | powered, 2);
                    } else {
                        self.set_block_metadata(x, y, z, powered, 2);
                    }
                }
            }
            // StairsBlock.onPlaced
            _ if crate::block::by_id(block).is_some_and(|b| b.class == "StairsBlock") => {
                let q = quarter & 3;
                let upside_down = self.get_block_metadata(x, y, z) & 4;
                if q == 0 {
                    self.set_block_metadata(x, y, z, 2 | upside_down, 2);
                }
                if q == 1 {
                    self.set_block_metadata(x, y, z, 1 | upside_down, 2);
                }
                if q == 2 {
                    self.set_block_metadata(x, y, z, 3 | upside_down, 2);
                }
                if q == 3 {
                    self.set_block_metadata(x, y, z, upside_down, 2);
                }
            }
            // EndPortalFrameBlock.onPlaced: the facing from the player's yaw, opposite to the player's
            120 => {
                let m = ((quarter & 3) + 2) % 4;
                self.set_block_metadata(x, y, z, m, 2);
            }
            // FenceGateBlock.onPlaced: the facing from the player's yaw
            107 => {
                self.set_block_metadata(x, y, z, quarter & 3, 2);
            }
            // EnchantingTableBlock.onPlaced: the item's custom name
            116 => self.name_placed_container(x, y, z, stack),
            // PumpkinBlock.onPlaced: facing the player
            86 | 91 => {
                let m = floor_d((yaw * 4.0f32 / 360.0f32) as f64 + 2.5) & 3;
                self.set_block_metadata(x, y, z, m, 2);
            }
            // FurnaceBlock.onPlaced (the lit furnace is the same class)
            61 | 62 => {
                let q = quarter & 3;
                if q == 0 {
                    self.set_block_metadata(x, y, z, 2, 2);
                }
                if q == 1 {
                    self.set_block_metadata(x, y, z, 5, 2);
                }
                if q == 2 {
                    self.set_block_metadata(x, y, z, 3, 2);
                }
                if q == 3 {
                    self.set_block_metadata(x, y, z, 4, 2);
                }
                self.name_placed_container(x, y, z, stack);
            }
            // BeaconBlock.onPlaced: a named item names the beacon
            138 => {
                if crate::anvil::has_custom_hover_name(stack) {
                    let name = crate::anvil::custom_hover_name(stack).expect("a name");
                    if let Some(crate::block_entity::BlockEntity::Beacon { custom_name, .. }) = self.get_block_entity(x, y, z) {
                        *custom_name = Some(name);
                    }
                }
            }
            // AnvilBlock.onPlaced: the facing from the player, the wear kept
            145 => {
                let var7 = ((quarter & 3) + 1) % 4;
                let var8 = self.get_block_metadata(x, y, z) >> 2;
                let facing = match var7 {
                    0 => 2,
                    1 => 3,
                    2 => 0,
                    _ => 1,
                };
                self.set_block_metadata(x, y, z, facing | var8 << 2, 2);
            }
            // EnderChestBlock.onPlaced: the facing from the player
            130 => {
                let f = match quarter & 3 {
                    0 => 2,
                    1 => 5,
                    2 => 3,
                    _ => 4,
                };
                self.set_block_metadata(x, y, z, f, 2);
            }
            // ChestBlock.onPlaced: the facing from the player, and the partner's when it is next to this one
            54 | 146 => {
                let n = self.get_block(x, y, z - 1);
                let s = self.get_block(x, y, z + 1);
                let w = self.get_block(x - 1, y, z);
                let e = self.get_block(x + 1, y, z);
                let f = match quarter & 3 {
                    0 => 2,
                    1 => 5,
                    2 => 3,
                    _ => 4,
                };
                if n != block && s != block && w != block && e != block {
                    self.set_block_metadata(x, y, z, f, 3);
                } else {
                    if (n == block || s == block) && (f == 4 || f == 5) {
                        if n == block {
                            self.set_block_metadata(x, y, z - 1, f, 3);
                        } else {
                            self.set_block_metadata(x, y, z + 1, f, 3);
                        }
                        self.set_block_metadata(x, y, z, f, 3);
                    }
                    if (w == block || e == block) && (f == 2 || f == 3) {
                        if w == block {
                            self.set_block_metadata(x - 1, y, z, f, 3);
                        } else {
                            self.set_block_metadata(x + 1, y, z, f, 3);
                        }
                        self.set_block_metadata(x, y, z, f, 3);
                    }
                }
                self.name_placed_container(x, y, z, stack);
            }
            // DispenserBlock.onPlaced (droppers inherit it)
            23 | 158 => {
                let f = Self::piston_facing_for_placement(p, x, y, z);
                self.set_block_metadata(x, y, z, f, 2);
                self.name_placed_container(x, y, z, stack);
            }
            // `bp_stonecutter` (`StonecutterBlock.getStateForPlacement`: `getHorizontalDirection().getOpposite()`): it faces the player. Metadata 0..3 =
            // the horizontal direction its front looks at (0 south, 1 west, 2 north, 3 east, the yaw quarters' order): the way the player looks, turned round
            200 => {
                self.set_block_metadata(x, y, z, crate::bp_ext::stonecutter::facing_for_yaw(yaw), 2);
            }
            // the VOX blocks with a front (butcher block, grindstone, ...) face the player like the stonecutter; the barrel's opening faces the player like a dispenser's
            // front (the piston's numbering, up and down included)
            id if crate::bp_ext::vox_blocks::has_front(id) => {
                self.set_block_metadata(x, y, z, crate::bp_ext::vox_blocks::facing_for_yaw(yaw), 2);
            }
            crate::bp_ext::vox_blocks::BARREL => {
                let f = Self::piston_facing_for_placement(p, x, y, z);
                self.set_block_metadata(x, y, z, f, 2);
                self.name_placed_container(x, y, z, stack);
            }
            // CUSTOM-ART's Easel and Disc Lathe: they face the player, like the stonecutter
            crate::custom_art::EASEL | crate::custom_art::DISC_LATHE => {
                self.set_block_metadata(x, y, z, crate::custom_art::facing_for_yaw(yaw), 2);
            }
            // `bp_observer` (`ObserverBlock.getStateForPlacement`): facing away from the player (the side it watches is the way the player looks; its back,
            // the output, is towards the player)
            203 => {
                let f = Self::piston_facing_for_placement(p, x, y, z);
                let m = [1, 0, 3, 2, 5, 4][f as usize];
                // a vertical observer keeps the axis the player looked along (its arrow faces turn with it): 6 / 7 = down / up for west / east
                let m = if m < 2 && quarter & 1 == 1 { m + 6 } else { m };
                self.set_block_metadata(x, y, z, m, 2);
            }
            // PistonBaseBlock.onPlaced: the facing, then checkExtended
            29 | 33 => {
                let f = Self::piston_facing_for_placement(p, x, y, z);
                self.set_block_metadata(x, y, z, f, 2);
                self.piston_check_extended(x, y, z);
            }
            // DiodeBlock.onPlaced: facing away from the player, scheduled if it is powered already
            93 | 94 | 149 | 150 => {
                let m = ((quarter & 3) + 2) % 4;
                self.set_block_metadata(x, y, z, m, 3);
                if self.diode_should_be_powered(block, x, y, z, m) {
                    self.schedule_tick(x, y, z, block, 1, 0);
                }
            }
            // HopperBlock.onPlaced (BlockWithBlockEntity: nothing; a custom name)
            154 => self.name_placed_container(x, y, z, stack),
            // BrewingStandBlock.onPlaced: a custom name
            117 => self.name_placed_container(x, y, z, stack),
            // CocoaBlock.onPlaced: ((floor(yaw * 4 / 360 + 0.5) & 3) + 0) % 4
            127 => {
                self.set_block_metadata(x, y, z, quarter & 3, 2);
            }
            // SkullBlock.onPlaced: floor(yaw * 4 / 360 + 2.5) & 3
            144 => {
                let m = floor_d((yaw * 4.0f32 / 360.0f32) as f64 + 2.5) & 3;
                self.set_block_metadata(x, y, z, m, 2);
            }
            // CommandBlock.onPlaced: a named item names the block entity (the cast of a missing entity would throw)
            137 if crate::anvil::has_custom_hover_name(stack) => {
                let name = mc_jvm::JString::from(crate::anvil::custom_hover_name(stack).expect("a name").as_str());
                match self.get_block_entity(x, y, z) {
                    Some(crate::block_entity::BlockEntity::Command { name: n, .. }) => *n = name,
                    other => panic!("a command block over {other:?} is not ported"),
                }
            }
            _ => {}
        }
    }

    /// The place sound of a block item: `world.playSound(x + 0.5F, y + 0.5F, z + 0.5F, place sound, (volume + 1) / 2, pitch * 0.8)`.
    fn place_sound(&mut self, b: &crate::block::BlockProps, x: i32, y: i32, z: i32) {
        let s = crate::bp_ext::bed::sounds_of(self.backports, b.id);
        self.entity_notify(EntityEvent::Sound {
            name: s.place_sound,
            x: (x as f32 + 0.5f32) as f64,
            y: (y as f32 + 0.5f32) as f64,
            z: (z as f32 + 0.5f32) as f64,
            volume: (s.volume + 1.0f32) / 2.0f32,
            pitch: s.pitch * 0.8f32,
            except: None,
        });
    }

    /// `SeedsItem.useOn` / `CropItem.useOn`: the plant on top of its soil.
    fn seeds_item_use_on(&mut self, _p: &PlayerEntity, stack: &mut crate::item::ItemStack, x: i32, y: i32, z: i32, face: i32) -> bool {
        let (plant, soil) = match stack.id {
            295 => (59, 60),
            361 => (104, 60),
            362 => (105, 60),
            372 => (115, 88),
            391 => (141, 60),
            _ => (142, 60),
        };
        if face != 1 {
            return false;
        }
        // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
        if self.get_block(x, y, z) == soil && self.is_air(x, y + 1, z) {
            self.set_block_with_metadata(x, y + 1, z, plant, 0, 3);
            stack.size -= 1;
            true
        } else {
            false
        }
    }

    /// `PlaceableItem.useOn`: the item's block (sugar cane, cake, string, repeater, comparator) next to the face; true even
    /// when it was not placed.
    #[allow(clippy::too_many_arguments)]
    fn placeable_item_use_on(&mut self, p: &PlayerEntity, stack: &mut crate::item::ItemStack, mut x: i32, mut y: i32, mut z: i32, mut face: i32, face_y: f32, all: &[crate::entity::Aabb]) -> bool {
        let block = match stack.id {
            338 => 83,
            354 => 92,
            287 => 132,
            356 => 93,
            379 => 117,
            380 => 118,
            // PlaceableItem(134, FLOWER_POT)
            390 => 140,
            _ => 149,
        };
        let clicked = self.get_block(x, y, z);
        if clicked == 78 && (self.get_block_metadata(x, y, z) & 7) < 1 {
            face = 1;
        } else if clicked != 106 && clicked != 31 && clicked != 32 {
            match face {
                0 => y -= 1,
                1 => y += 1,
                2 => z -= 1,
                3 => z += 1,
                4 => x -= 1,
                5 => x += 1,
                _ => {}
            }
        }
        // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
        if stack.size == 0 {
            return false;
        }
        // (`canPlace(.., null, stack)`: no entity is ignored; a client world counts the ones outside its table as `all`)
        if self.can_place_among(block, x, y, z, face, u64::MAX, all) {
            let b = crate::block::by_id(block).expect("registered");
            let meta = self.placement_metadata(block, x, y, z, face, face_y, 0);
            if self.set_block_with_metadata(x, y, z, block, meta, 3) {
                if self.get_block(x, y, z) == block {
                    self.block_on_placed_by(block, x, y, z, p, stack);
                }
                self.place_sound(b, x, y, z);
                stack.size -= 1;
            }
        }
        true
    }

    /// `RedstoneItem.useOn`: redstone wire on the free cell next to the face.
    fn redstone_item_use_on(&mut self, _p: &PlayerEntity, stack: &mut crate::item::ItemStack, mut x: i32, mut y: i32, mut z: i32, face: i32) -> bool {
        if self.get_block(x, y, z) != 78 {
            match face {
                0 => y -= 1,
                1 => y += 1,
                2 => z -= 1,
                3 => z += 1,
                4 => x -= 1,
                5 => x += 1,
                _ => {}
            }
            if !self.is_air(x, y, z) {
                return false;
            }
        }
        // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
        if self.can_be_placed(55, x, y, z, face) {
            stack.size -= 1;
            self.set_block_with_metadata(x, y, z, 55, 0, 3);
        }
        true
    }

    /// `DyeItem.useOn`: cocoa beans (damage 3) on the side of a jungle log; bone meal (damage 15) is `bone_meal_use_on`.
    fn dye_item_use_on(&mut self, _p: &PlayerEntity, stack: &mut crate::item::ItemStack, mut x: i32, y: i32, mut z: i32, face: i32) -> bool {
        // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
        if stack.metadata == 15 {
            return self.bone_meal_use_on(stack, x, y, z);
        } else if stack.metadata == 3 {
            let clicked = self.get_block(x, y, z);
            let meta = self.get_block_metadata(x, y, z);
            if clicked == 17 && (meta & 3) == 3 {
                if face == 0 || face == 1 {
                    return false;
                }
                match face {
                    2 => z -= 1,
                    3 => z += 1,
                    4 => x -= 1,
                    5 => x += 1,
                    _ => {}
                }
                if self.is_air(x, y, z) {
                    // CocoaBlock.getPlacementMetadata: Facings.OPPOSITE[Facings.FROM_DIR[dir]]
                    let m = match face {
                        2 => 0,
                        3 => 2,
                        4 => 3,
                        _ => 1,
                    };
                    self.set_block_with_metadata(x, y, z, 127, m, 2);
                    stack.size -= 1;
                }
                return true;
            }
        }
        false
    }

    /// `SlabItem.useOn` for a single slab item before `BlockItem.useOn`: merging into the clicked slab (`Some(true)`),
    /// into the one next to it, or `None` to go on with the plain placement.
    #[allow(clippy::too_many_arguments)]
    fn slab_item_use_on(&mut self, _p: &PlayerEntity, stack: &mut crate::item::ItemStack, x: i32, y: i32, z: i32, face: i32, all: &[crate::entity::Aabb]) -> Option<bool> {
        if stack.size == 0 {
            return Some(false);
        }
        // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
        let single = stack.id;
        let double = if single == 44 { 43 } else { 125 };
        let clicked = self.get_block(x, y, z);
        let meta = self.get_block_metadata(x, y, z);
        let kind = meta & 7;
        let top = meta & 8 != 0;
        if ((face == 1 && !top) || (face == 0 && top)) && clicked == single && kind == stack.metadata {
            self.slab_merge(stack, double, kind, x, y, z, all);
            return Some(true);
        }
        // combineSlabs: the cell the click points at
        let (mut cx, mut cy, mut cz) = (x, y, z);
        match face {
            0 => cy -= 1,
            1 => cy += 1,
            2 => cz -= 1,
            3 => cz += 1,
            4 => cx -= 1,
            5 => cx += 1,
            _ => {}
        }
        let other = self.get_block(cx, cy, cz);
        let other_kind = self.get_block_metadata(cx, cy, cz) & 7;
        if other == single && other_kind == stack.metadata {
            self.slab_merge(stack, double, other_kind, cx, cy, cz, all);
            return Some(true);
        }
        None
    }

    /// The merge of `SlabItem`: the double slab replaces the single one if nothing blocks its box.
    #[allow(clippy::too_many_arguments)]
    fn slab_merge(&mut self, stack: &mut crate::item::ItemStack, double: i32, kind: i32, x: i32, y: i32, z: i32, all: &[crate::entity::Aabb]) {
        let shape = self.collision_shape(double, x, y, z).expect("a double slab's box");
        if self.is_unobstructed_pub(&shape) && !all.iter().any(|o| o.intersects(&shape)) && self.set_block_with_metadata(x, y, z, double, kind, 3) {
            let b = crate::block::by_id(double).expect("registered");
            self.place_sound(b, x, y, z);
            stack.size -= 1;
        }
    }

    /// The client's `BlockItem.onPlace(world, x, y, z, dir, player, item)` (`ClientPlayerInteractionManager.useBlock` asks it before it
    /// sends the click; false sends nothing): the snow layer, vine, tall grass and dead bush keep the clicked cell, every other
    /// block goes one cell out along the face, then `canPlace(block, x, y, z, false, dir, null, item)` - no entity is ignored.
    /// `SlabItem.onPlace` accepts a slab that would merge first. `others`: see `can_place_among`.
    #[allow(clippy::too_many_arguments)]
    pub fn client_block_item_on_place(&mut self, item: &crate::item::ItemStack, x: i32, y: i32, z: i32, dir: i32, others: &[crate::entity::Aabb]) -> bool {
        let block = item.id;
        let step = |x: i32, y: i32, z: i32, dir: i32| match dir {
            0 => (x, y - 1, z),
            1 => (x, y + 1, z),
            2 => (x, y, z - 1),
            3 => (x, y, z + 1),
            4 => (x - 1, y, z),
            5 => (x + 1, y, z),
            _ => (x, y, z),
        };
        if matches!(block, 44 | 126) {
            // SlabItem.onPlace: the clicked slab of the same kind on its open side, or the one in the neighbour cell
            let clicked = self.get_block(x, y, z);
            let meta = self.get_block_metadata(x, y, z);
            let top = meta & 8 != 0;
            if ((dir == 1 && !top) || (dir == 0 && top)) && clicked == block && (meta & 7) == item.metadata {
                return true;
            }
            let (nx, ny, nz) = step(x, y, z, dir);
            if self.get_block(nx, ny, nz) == block && (self.get_block_metadata(nx, ny, nz) & 7) == item.metadata {
                return true;
            }
        }
        let at = self.get_block(x, y, z);
        let (mut px, mut py, mut pz, mut face) = (x, y, z, dir);
        if at == 78 {
            face = 1;
        } else if at != 106 && at != 31 && at != 32 {
            (px, py, pz) = step(x, y, z, dir);
        }
        self.can_place_among(block, px, py, pz, face, u64::MAX, others)
    }

    /// `BlockItem.useOn(stack, player, world, x, y, z, face, faceX, faceY, faceZ)` for the block items listed in
    /// `PLACEABLE_ITEMS` (the item's id is the block's; `SlabItem` merges first).
    #[allow(clippy::too_many_arguments)]
    pub fn block_item_use_on(&mut self, p: &mut PlayerEntity, stack: &mut crate::item::ItemStack, x: i32, y: i32, z: i32, face: i32, face_x: f32, face_y: f32, face_z: f32) -> bool {
        // (the player is out of the entity table while its packet is handled; `PlaceableItem` (cake, repeater, comparator, pot, cauldron,
        // brewing stand), `SlabItem`'s merge and the snow layer's pass no entity to `isUnobstructed`, so the placer's own box counts there)
        let own = [p.base.shape];
        self.block_item_use_on_among(p, stack, x, y, z, face, face_x, face_y, face_z, &[], &own)
    }

    /// `ItemStack.useOn` of the held item on a client world (`ClientPlayerInteractionManager.useBlock` after the click went out): every item
    /// `Item.useOn` is for, with `world.isMultiplayer` set (a sign, a bed, a spawn egg, a lead, a cart, a fire charge, a frame, a disc, an eye and bone
    /// meal leave the work to the server; a hoe plays its sound; doors, seeds, redstone, flint and steel, skulls, reeds, cakes ... are placed as on the
    /// server). `others`: the boxes of the entities except the player that block building, `all`: the same with the player's own,
    /// `hanging`: the boxes of the hanging entities.
    #[allow(clippy::too_many_arguments)]
    pub fn client_item_use_on(
        &mut self,
        p: &mut PlayerEntity,
        stack: &mut crate::item::ItemStack,
        x: i32,
        y: i32,
        z: i32,
        face: i32,
        cursor: (f32, f32, f32),
        others: &[crate::entity::Aabb],
        all: &[crate::entity::Aabb],
        hanging: &[crate::entity::Aabb],
    ) -> bool {
        assert!(self.is_multiplayer, "a client's useOn is for a client world");
        let heard_before = self.heard.len();
        let took = match stack.id {
            323 => self.sign_item_use_on(p, stack, x, y, z, face).0,
            355 => self.bed_item_use_on(p, stack, x, y, z, face),
            2256..=2267 | crate::custom_art::CUSTOM_DISC => self.music_disc_use_on(stack, x, y, z),
            321 | 389 | crate::custom_art::CUSTOM_PAINTING => self.decoration_item_use_on_among(p, stack, x, y, z, face, hanging),
            _ => self.block_item_use_on_among(p, stack, x, y, z, face, cursor.0, cursor.1, cursor.2, others, all),
        };
        // every sound a `useOn` makes is the 6-argument `World.playSound` (BlockItem's place sound, the hoe's, flint and steel's ...): it only
        // calls the client's listener, `WorldRenderer.playSound`, which is empty. What is heard is the server's packet 62 (once; the placer
        // is not excluded). World events (a disc's, a door's) stay. So does the one sound of the local player's own `playSound`: a tool that
        // wears out in the click (`takeDamageAndBreak` -> `LivingEntity.onBrokenItem` -> `random.break`) is played by
        // `InputClientPlayerEntity.playSound` (the 7-argument `ClientWorld.playSound`), the server's own going to the others only.
        let mut at = 0;
        self.heard.retain(|ev| {
            at += 1;
            at <= heard_before || !matches!(ev, EntityEvent::Sound { name, .. } if *name != "random.break")
        });
        took
    }

    /// `block_item_use_on` on a client world (`ClientPlayerInteractionManager.useBlock` runs the held item's `useOn` on its own world after
    /// it sent the click): the entities are not in this world's table. `others`: the boxes of the entities that block building except the
    /// player (`canPlace(..., entity = player)` ignores it); `all`: the same plus the player's own box (what `isUnobstructed(box)` with no
    /// entity - the snow layer, a slab merging - counts).
    #[allow(clippy::too_many_arguments)]
    pub fn block_item_use_on_among(
        &mut self,
        p: &mut PlayerEntity,
        stack: &mut crate::item::ItemStack,
        mut x: i32,
        mut y: i32,
        mut z: i32,
        mut face: i32,
        face_x: f32,
        face_y: f32,
        face_z: f32,
        others: &[crate::entity::Aabb],
        all: &[crate::entity::Aabb],
    ) -> bool {
        let block = stack.id;
        match block {
            383 => return self.spawn_egg_item_use_on(p, stack, x, y, z, face),
            385 => return self.fire_charge_use_on(p, stack, x, y, z, face),
            401 => return self.firework_use_on(p, stack, x, y, z, face_x, face_y, face_z),
            295 | 361 | 362 | 372 | 391 | 392 => return self.seeds_item_use_on(p, stack, x, y, z, face),
            338 | 354 | 287 | 356 | 404 | 379 | 380 | 390 => return self.placeable_item_use_on(p, stack, x, y, z, face, face_y, all),
            331 => return self.redstone_item_use_on(p, stack, x, y, z, face),
            351 => return self.dye_item_use_on(p, stack, x, y, z, face),
            259 => return self.flint_and_steel_use_on(p, stack, x, y, z, face),
            // LeadItem.useOn
            420 => return self.lead_item_use_on(p, x, y, z),
            381 => return self.ender_eye_use_on(p, stack, x, y, z, face),
            328 | 342 | 343 | 407 | 408 => return self.minecart_item_use_on(stack, x, y, z),
            321 | 389 | crate::custom_art::CUSTOM_PAINTING => return self.decoration_item_use_on(p, stack, x, y, z, face),
            290..=294 => return self.hoe_use_on(p, stack, x, y, z, face),
            // PotionItem.useOn (false) and the glass bottle's Item.useOn: they act through startUsing only
            373 | 374 => return false,
            324 | 330 => return self.door_item_use_on(p, stack, x, y, z, face),
            397 => return self.skull_item_use_on(p, stack, x, y, z, face),
            // every other item above the block ids has the default `Item.useOn`: false (the buckets, tools, food, ...
            // act through `startUsing` / `onItemRightClick`)
            256.. => return false,
            // an item id of a newer build (a placeholder block item, 174..=255): nothing to place, never a panic
            _ if crate::fallback::is_placeholder_item(block) => return false,
            _ => {}
        }
        let b = match crate::block::by_id(block) {
            Some(b) if block < 256 && is_placeable_item(block) => b,
            // (NP4, unreachable: every block of 1.6.4 below 256 is in `PLACEABLE_ITEMS`; tests/np4_unreachable.rs checks the registry)
            _ => panic!("placing item {block} is not ported"),
        };
        if block == 78 {
            // SnowLayerItem.useOn: another layer on a snow layer
            if stack.size == 0 {
                return false;
            }
            // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
            if self.get_block(x, y, z) == 78 {
                let m = self.get_block_metadata(x, y, z);
                let layers = m & 7;
                let shape = self.collision_shape(78, x, y, z).expect("a snow layer's box");
                if layers <= 6 && self.is_unobstructed_pub(&shape) && !all.iter().any(|o| o.intersects(&shape)) && self.set_block_metadata(x, y, z, (layers + 1) | (m & -8), 2) {
                    self.place_sound(b, x, y, z);
                    stack.size -= 1;
                    return true;
                }
            }
        }
        if matches!(block, 44 | 126) {
            if let Some(r) = self.slab_item_use_on(p, stack, x, y, z, face, all) {
                return r;
            }
        }
        let clicked = self.get_block(x, y, z);
        if clicked == 78 && (self.get_block_metadata(x, y, z) & 7) < 1 {
            face = 1;
        } else if clicked != 106 && clicked != 31 && clicked != 32 {
            match face {
                0 => y -= 1,
                1 => y += 1,
                2 => z -= 1,
                3 => z += 1,
                4 => x -= 1,
                5 => x += 1,
                _ => {}
            }
        }
        if stack.size == 0 {
            return false;
        }
        // canUseItemOn: the abilities allow building
        // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
        if y == self.bounds.max_y - 1 && b.material.props().solid {
            return false;
        }
        if !self.can_place_among(block, x, y, z, face, p.base.id, others) {
            return false;
        }
        // getBlockMetadata(damage) (item_block_meta), then getPlacementMetadata
        let meta = match block {
            // (`bp_mushroom_silk`: the cap and stem items place their own look; off, 0 as in 1.6.4)
            99 | 100 => crate::bp_ext::mushroom::placed_meta(self.backports, stack.metadata),
            // (`bp_sponge`: the wet sponge item places a wet sponge)
            19 if self.backports.is(mc_backports::Feature::Sponge) => stack.metadata & 1,
            // (`bp_coarse_dirt`: the coarse dirt item places coarse dirt)
            3 => crate::bp_ext::coarse_dirt::placed_meta(self.backports.is(mc_backports::Feature::CoarseDirt), stack.metadata),
            _ => item_block_meta(block, stack.metadata),
        };
        let mut meta = self.placement_metadata(block, x, y, z, face, face_y, meta);
        if block == 96 && self.modern_trapdoors && face < 2 {
            meta = Self::modern_trapdoor_meta(face, p.base.yaw);
        }
        if self.set_block_with_metadata(x, y, z, block, meta, 3) {
            if self.get_block(x, y, z) == block {
                // (onPlaced(world, x, y, z, entity, item), then onPlaced(world, x, y, z, metadata): nothing)
                self.block_on_placed_by(block, x, y, z, p, stack);
                // TripwireHookBlock.onPlaced(world, x, y, z, metadata): updateState with the placement metadata
                if block == 131 {
                    self.hook_update_state(x, y, z, block, meta, false, -1, 0);
                }
            }
            self.place_sound(b, x, y, z);
            stack.size -= 1;
        }
        true
    }
}

impl World {
    /// `PlayerEntity.dropItem(whole)` (`ServerPlayNetworkHandler.handlePlayerHandAction` actions 3 and 4): the selected
    /// slot gives `whole && the selected stack exists ? its size : 1` (`PlayerInventory.removeItem`: the whole stack
    /// leaves the slot, otherwise `split`), and the stack is dropped as `dropItem(stack, false)`. An empty hand drops
    /// nothing.
    pub fn player_drop_selected_item(&mut self, p: &mut PlayerEntity, whole: bool) {
        let sel = p.held_idx();
        let amount = if whole { p.inventory.items[sel].as_ref().map_or(1, |s| s.size) } else { 1 };
        let Some(s) = p.inventory.items[sel].as_mut() else { return };
        let stack = if s.size <= amount {
            p.inventory.items[sel].take().expect("the stack in the slot")
        } else {
            // ItemStack.split(amount): a new stack with the same id, metadata and tag (copied), the rest stays
            let mut out = crate::item::ItemStack::new(s.id, amount, s.metadata);
            out.nbt = s.nbt.as_ref().map(|n| n.copy());
            s.size -= amount;
            out
        };
        self.player_drop_item(p, stack);
    }

    /// `PlayerEntity.dropItem(stack, false)`: an item entity at `y - 0.3F + getEyeHeight()`, thrown where the player looks at 0.3 with the player's Random scattering it, picked up after 40
    /// ticks; added to the world of a server (a client's player has an empty `spawnItem`: nothing is added there). (The server player's eye height is 1.62F.)
    pub fn player_drop_item(&mut self, p: &mut PlayerEntity, stack: crate::item::ItemStack) -> Option<u64> {
        if stack.size == 0 {
            return None;
        }
        self.bp_item_stat(p.base.id, crate::bp_ext::stats::DROPPED, stack.id, stack.size);
        // (`posY` is the feet of a server player, whose `yOffset` is 0; the client's body, which the sandbox drives, has 1.62:
        // `y - yOffset` is the same feet position)
        let y = p.base.y - p.base.eye_height as f64 - 0.3f32 as f64 + 1.62f32 as f64;
        let mut it = crate::entity::ItemEntity::new(p.base.x, y, p.base.z, stack);
        it.pickup_delay = 40;
        let pi = std::f32::consts::PI;
        let (yaw, pitch) = (p.base.yaw, p.living.pitch);
        let f = 0.3f32;
        let s = crate::math_helper::sin;
        let c = crate::math_helper::cos;
        it.base.velocity_x = (-s(yaw / 180.0f32 * pi) * c(pitch / 180.0f32 * pi) * f) as f64;
        it.base.velocity_z = (c(yaw / 180.0f32 * pi) * c(pitch / 180.0f32 * pi) * f) as f64;
        it.base.velocity_y = (-s(pitch / 180.0f32 * pi) * f + 0.1f32) as f64;
        let r = &p.living.random;
        let angle = r.next_float() * pi * 2.0f32;
        let g = 0.02f32 * r.next_float();
        it.base.velocity_x += mc_jvm::java_math::cos(angle as f64) * g as f64;
        it.base.velocity_y += ((r.next_float() - r.next_float()) * 0.1f32) as f64;
        it.base.velocity_z += mc_jvm::java_math::sin(angle as f64) * g as f64;
        // `LocalClientPlayerEntity.spawnItem` is empty: a client's `dropItem` makes the item (and draws the Random) but adds nothing to its world;
        // the server's item comes by packet
        if self.is_multiplayer {
            return None;
        }
        self.add_entity_id(Entity::Item(it))
    }
}


/// `ArmorItem`: (`slot` 0 helmet .. 3 boots, `protection`) of an armour item id (leather, chain, iron, diamond, gold).
pub fn armor_item(id: i32) -> Option<(usize, i32)> {
    if !(298..=317).contains(&id) {
        return None;
    }
    // protection by tier (cloth, chain, iron, diamond, gold; ids 298.. in that order) and slot
    const PROTECTION: [[i32; 4]; 5] = [[1, 3, 2, 1], [2, 5, 4, 1], [2, 6, 5, 2], [3, 8, 6, 3], [2, 5, 3, 1]];
    let tier = ((id - 298) / 4) as usize;
    let slot = ((id - 298) % 4) as usize;
    Some((slot, PROTECTION[tier][slot]))
}

/// A damage source the player can take (those without an attacker, and a mob's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayerDamage {
    /// `DamageSource.mob(mob)`: an entity damage source scaled with the difficulty, exhaustion 0.3; the attacker's id and
    /// position (the knockback points away from it).
    Mob { id: u64, x: f64, z: f64 },
    /// `DamageSource.arrow(arrow, shooter)` from a mob: a projectile source whose attacker is the shooter (set as the
    /// player's attacker, the knockback points away from it) but whose source entity is the arrow, so it is not scaled
    /// with the difficulty; exhaustion 0.3.
    /// `player`: the shooter is a player (D183: its blow is refused without pvp, it is the attacking player, a death is
    /// its kill).
    /// `living`: the attacker is a `LivingEntity` (false for a dispenser's arrow, which is its own attacker: `setAttacker` does not run,
    /// the record in the damage tracker is not a mob's).
    Arrow { shooter: u64, x: f64, z: f64, player: bool, living: bool },
    /// `DamageSource.player(attacker)` (D183): a player's blow (`PlayerEntity.attack`): an entity damage source "player"
    /// whose attacker is the player (not scaled with the difficulty), exhaustion 0.3; the attacker's id, position and
    /// display name (the attacker may be out of the entity map while it acts) and the display name of the stack it holds when
    /// that has one (`getDisplayItemInHand().getHoverName()`: the death message has an `.item` variant).
    Player { id: u64, x: f64, z: f64, name: &'static str, item: Option<&'static str> },
    /// `DamageSource.thorns(wearer)` (D196): an entity damage source "thorns" whose attacker is the player wearing the thorns
    /// (the id and position; the knockback points away from it); magic, but not bypassing armour; not scaled with the
    /// difficulty (the attacker is a player); exhaustion 0.3.
    /// `player`: the wearer is a player (D197: a mob in thorns armour is a living non-player, so the damage is scaled with
    /// the difficulty and no player is the attacker).
    Thorns { id: u64, x: f64, z: f64, player: bool },
    /// `DamageSource.fireball(fireball, shooter)`: a projectile source whose attacker is the shooter (like an arrow:
    /// not scaled with the difficulty), a fire source (fire resistance blocks it); exhaustion 0.3.
    /// `own`: 0 for a shooter that was a living entity; with no shooter (a dispenser's fire charge, a ghast gone) it is
    /// `DamageSource.fireball(fireball, null)` = `ProjectileDamageSource("onFire", fireball, fireball)`: the fireball is its own
    /// attacker (`shooter` is its id, `x` / `z` its position; not a living entity: `setAttacker` never runs, no revenge, the
    /// record in the damage tracker is not a mob's), 1 a large fireball, 2 a small one (the name in the death message).
    /// `player`: the shooter is a player (a ghast's fireball deflected by a player's blow: `ProjectileEntity.takeDamage` makes the
    /// attacker the shooter): the blow is refused without pvp, it is the attacking player (hit timer), a death is its kill.
    Fireball { shooter: u64, x: f64, z: f64, own: u8, player: bool },
    /// `DamageSource.thrown(snowball / egg / pearl, thrower)` at damage 0 (D141): a projectile source, not scaled; the
    /// damage is always 0 (a throwable hitting a player), so nothing but a sleeping player waking up happens. `player`:
    /// the thrower is a player (without pvp `ServerPlayerEntity.takeDamage` refuses it before that).
    Thrown { thrower: Option<u64>, player: bool },
    /// `DamageSource.explosion(explosion)`: scaled with the difficulty when its source is a living entity that is not a
    /// player (a creeper: the attacker, with its id and position, the knockback points away from it), exhaustion 0.3;
    /// without a source (primed TNT with no igniter) an anonymous source (also scaled with the difficulty; no
    /// attacker, no knockback).
    Explosion { source: Option<(u64, f64, f64)> },
    /// `DamageSource.explosion(explosion)` of a primed TNT lit by a player (D145): "explosion.player" with the player as
    /// the attacker (id and position; the knockback points away from it, from the victim itself when it lit the TNT);
    /// not scaled with the difficulty (the attacker is a player); exhaustion 0.3.
    PlayerExplosion { id: u64, x: f64, z: f64 },
    /// `DamageSource.OUT_OF_WORLD`: bypasses armour (no exhaustion) and invulnerability.
    OutOfWorld,
    /// `DamageSource.FALL`: bypasses armour.
    Fall,
    /// `DamageSource.FIRE` ("inFire"): standing in fire or lava; armour applies.
    Fire,
    /// `DamageSource.ON_FIRE`: burning, bypasses armour.
    OnFire,
    /// `DamageSource.LAVA`: armour applies.
    Lava,
    /// `DamageSource.IN_WALL`: suffocating, bypasses armour.
    InWall,
    /// `DamageSource.DROWN`: bypasses armour (and `markDamaged` is not called).
    Drown,
    /// `DamageSource.STARVE`: bypasses armour.
    Starve,
    /// `DamageSource.CACTUS`: armour applies.
    Cactus,
    /// `DamageSource.MAGIC` (poison): bypasses armour (no exhaustion).
    Magic,
    /// `DamageSource.magic(target, thrower)` ("indirectMagic", a splash potion of harming, D162): bypasses armour, the
    /// attacker is the thrower, a player (its id and position; the knockback points away from it); not scaled with the
    /// difficulty (the attacker is a player).
    IndirectMagic { thrower: u64, x: f64, z: f64, player: bool },
    /// `DamageSource.WITHER`: bypasses armour (no exhaustion), no attacker.
    Wither,
    /// `DamageSource.ANVIL` (a falling anvil): armour applies, no attacker.
    Anvil,
    /// `DamageSource.FALLING_BLOCK`: armour applies, no attacker.
    FallingBlock,
}

impl PlayerDamage {
    /// `DamageSource.name`.
    pub fn name(self) -> &'static str {
        match self {
            PlayerDamage::OutOfWorld => "outOfWorld",
            PlayerDamage::Fall => "fall",
            PlayerDamage::Mob { .. } => "mob",
            PlayerDamage::Arrow { .. } => "arrow",
            PlayerDamage::Player { .. } => "player",
            PlayerDamage::Thorns { .. } => "thorns",
            PlayerDamage::Fireball { own: 0, .. } => "fireball",
            PlayerDamage::Fireball { .. } => "onFire",
            PlayerDamage::Thrown { .. } => "thrown",
            PlayerDamage::Explosion { source: Some(_) } => "explosion.player",
            PlayerDamage::Explosion { source: None } => "explosion",
            PlayerDamage::PlayerExplosion { .. } => "explosion.player",
            PlayerDamage::Fire => "inFire",
            PlayerDamage::OnFire => "onFire",
            PlayerDamage::Lava => "lava",
            PlayerDamage::InWall => "inWall",
            PlayerDamage::Drown => "drown",
            PlayerDamage::Starve => "starve",
            PlayerDamage::Cactus => "cactus",
            PlayerDamage::Magic => "magic",
            PlayerDamage::IndirectMagic { .. } => "indirectMagic",
            PlayerDamage::Wither => "wither",
            PlayerDamage::Anvil => "anvil",
            PlayerDamage::FallingBlock => "fallingBlock",
        }
    }

    /// `DamageSource.bypassesArmor()` (those also have exhaustion 0 instead of 0.3).
    pub fn bypasses_armor(self) -> bool {
        matches!(self, PlayerDamage::OutOfWorld | PlayerDamage::Fall | PlayerDamage::OnFire | PlayerDamage::InWall | PlayerDamage::Drown | PlayerDamage::Starve | PlayerDamage::Magic | PlayerDamage::IndirectMagic { .. } | PlayerDamage::Wither)
    }

    /// `DamageSource.isFire()`.
    pub fn is_fire(self) -> bool {
        matches!(self, PlayerDamage::Fire | PlayerDamage::OnFire | PlayerDamage::Lava | PlayerDamage::Fireball { .. })
    }

    /// What the protection enchantments ask of the source (D197): out of the world, fire, `FALL`, explosive, projectile.
    pub fn flags(self) -> crate::entity::DamageFlags {
        crate::entity::DamageFlags {
            out_of_world: self == PlayerDamage::OutOfWorld,
            fire: self.is_fire(),
            fall: self == PlayerDamage::Fall,
            explosive: matches!(self, PlayerDamage::Explosion { .. } | PlayerDamage::PlayerExplosion { .. }),
            projectile: matches!(self, PlayerDamage::Arrow { .. } | PlayerDamage::Fireball { .. } | PlayerDamage::Thrown { .. }),
            arrow: matches!(self, PlayerDamage::Arrow { .. }),
            block: matches!(self, PlayerDamage::Anvil | PlayerDamage::FallingBlock),
        }
    }

    /// `source.getAttacker()`: the attacking entity's id (the mob, the arrow's shooter, the explosion's source).
    pub fn attacker(self) -> Option<u64> {
        match self {
            PlayerDamage::Mob { id, .. } => Some(id),
            PlayerDamage::Player { id, .. } => Some(id),
            PlayerDamage::Thorns { id, .. } => Some(id),
            PlayerDamage::Arrow { shooter, .. } => Some(shooter),
            PlayerDamage::Fireball { shooter, .. } => Some(shooter),
            PlayerDamage::Explosion { source: Some((id, _, _)) } => Some(id),
            PlayerDamage::PlayerExplosion { id, .. } => Some(id),
            PlayerDamage::IndirectMagic { thrower, .. } => Some(thrower),
            _ => None,
        }
    }

    /// `source.getAttacker() instanceof LivingEntity`.
    pub fn attacker_living(self) -> bool {
        !matches!(self, PlayerDamage::Arrow { living: false, .. } | PlayerDamage::Fireball { own: 1..=2, .. })
    }

    /// `source.getAttacker() instanceof PlayerEntity`.
    pub fn attacker_is_player(self) -> bool {
        // (the thrower is a player only when `player` says so)
        matches!(self, PlayerDamage::Player { .. } | PlayerDamage::Thorns { player: true, .. } | PlayerDamage::PlayerExplosion { .. } | PlayerDamage::IndirectMagic { player: true, .. } | PlayerDamage::Arrow { player: true, .. } | PlayerDamage::Fireball { player: true, .. } | PlayerDamage::Thrown { player: true, .. })
    }
}

impl World {
    /// `ServerPlayerEntity.takeDamage` -> `PlayerEntity.takeDamage` -> `LivingEntity.takeDamage`: spawn protection (not
    /// against the void), the difficulty scaling of a mob's damage, the damage-taken statistic (before the window), the
    /// invulnerability window, `applyDamage`, the attacker (`setAttacker`, the knockback away from it), the hurt status,
    /// `markDamaged`, the hurt or death sound (to the others), `die`.
    pub fn player_take_damage(&mut self, p: &mut PlayerEntity, source: PlayerDamage, mut amount: f32) -> bool {
        // isInvulnerable (the entity flag) / abilities.invulnerable unless the source bypasses it
        if p.base.invulnerable || p.abilities.invulnerable && source != PlayerDamage::OutOfWorld {
            return false;
        }
        // ServerPlayerEntity: spawn protection, but not against the void nor (on a dedicated server with pvp on: the
        // probe's) a fall (`isDedicated() && isPvpEnabled() && "fall"`: an integrated server's player is protected from falls too)
        if p.spawn_protection_ticks > 0 && source != PlayerDamage::OutOfWorld && !(self.dedicated && self.pvp && source == PlayerDamage::Fall) {
            return false;
        }
        // ServerPlayerEntity.takeDamage: an entity damage source whose attacker is a player (a blow, a shot, a throw, a
        // player's explosion or potion) needs `canAttack(player)` (this = the victim): false without pvp, and the victim's team
        // decides whether a member of its own may hurt it
        if source.attacker_is_player() {
            if !self.pvp {
                return false;
            }
            if self.scoreboard.has_teams() {
                let attacker = self.attacker_player_name(source);
                if !self.player_can_attack(&p.name, &attacker) {
                    return false;
                }
            }
        }
        p.living.far_from_player_ticks = 0;
        if p.living.health <= 0.0 {
            return false;
        }
        if p.living.sleeping {
            self.player_wake_up(p, true, true, false);
        }
        // DamageSource.isScaledWithDifficulty: a living attacker that is not a player
        if matches!(source, PlayerDamage::Mob { .. } | PlayerDamage::Explosion { .. } | PlayerDamage::Thorns { player: false, .. }) {
            if self.difficulty == 0 {
                amount = 0.0;
            }
            if self.difficulty == 1 {
                amount = amount / 2.0f32 + 1.0f32;
            }
            if self.difficulty == 3 {
                amount = amount * 3.0f32 / 2.0f32;
            }
        }
        if amount == 0.0 {
            return false;
        }
        // incrementStat(DAMAGE_TAKEN, Math.round(amount * 10)), before LivingEntity.takeDamage
        let id = p.base.id;
        self.entity_notify(EntityEvent::Stat { player: id, stat: 2021, amount: (amount * 10.0f32 + 0.5f32).floor() as i32 });
        // `LivingEntity.takeDamage`: `if (this.world.isMultiplayer) return false` - a client's body takes no damage (the void, a wall, the
        // water, a cactus, fire): its health is what the server's packet 8 says, and it does not die or drop its inventory by itself
        if self.is_multiplayer {
            return false;
        }
        p.living.far_from_player_ticks = 0;
        // LivingEntity.takeDamage: fire resistance
        if source.is_fire() && p.living.has_effect(super::effects::FIRE_RESISTANCE) {
            return false;
        }
        if matches!(source, PlayerDamage::Anvil | PlayerDamage::FallingBlock) && p.inventory.armor[3].is_some() {
            // the helmet takes `(int)(amount * 4.0F + random.nextFloat() * amount * 2.0F)` and the blow is softened (before the
            // invulnerability timer; the broken-item statistic goes out as the stack breaks)
            let wear = (amount * 4.0f32 + p.living.random.next_float() * amount * 2.0f32) as i32;
            let mut st = p.inventory.armor[3].take().expect("the helmet");
            let id = st.id;
            if self.stack_take_damage_and_break(p, &mut st, wear) {
                self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 16973824 + id, amount: 1 });
            }
            p.inventory.armor[3] = Some(st);
            amount *= 0.75f32;
        }
        let l = &mut p.living;
        l.walk_animation_speed = 1.5;
        let mut fresh = true;
        if l.invulnerable_timer as f32 > 20.0f32 / 2.0f32 {
            if amount <= l.last_damage_taken {
                return false;
            }
            let d = amount - l.last_damage_taken;
            self.player_apply_damage(p, source, d);
            p.living.last_damage_taken = amount;
            fresh = false;
        } else {
            l.last_damage_taken = amount;
            l.prev_health = l.health;
            l.invulnerable_timer = 20;
            self.player_apply_damage(p, source, amount);
            p.living.damaged_timer = 10;
            p.living.damaged_time = 10;
        }
        p.living.damaged_swing_dir = 0.0;
        // setAttacker(the attacking mob, or an arrow's shooter): a mob is not a player (no hit timer)
        if let Some(a) = source.attacker() {
            if source.attacker_living() {
                p.living.attacker = Some(a);
                p.living.last_attacked_time = p.base.ticks;
            }
            // a player attacker: the hit timer and the attacking player
            if source.attacker_is_player() {
                p.living.player_hit_timer = 100;
                p.living.attacking_player = Some(a);
            } else if source.attacker_living() && matches!(self.entity_or_ghost(a), Some(Entity::PathMob(wolf)) if wolf.kind == crate::entity::MobKind::Wolf && wolf.tame.tamed) {
                // `attacker instanceof WolfEntity && isTamed()`: playerHitTimer 100, attackingPlayer null
                p.living.player_hit_timer = 100;
                p.living.attacking_player = None;
            }
        }
        let nid = p.base.network_id;
        if fresh {
            self.entity_notify(EntityEvent::Status { entity: nid, status: 2 });
            // markDamaged: knockback resistance 0
            if source != PlayerDamage::Drown {
                p.base.damaged = p.living.random.next_double() >= 0.0;
            }
            match source {
                PlayerDamage::Mob { x, z, .. } | PlayerDamage::Player { x, z, .. } | PlayerDamage::Thorns { x, z, .. } | PlayerDamage::Arrow { x, z, .. } | PlayerDamage::Fireball { x, z, .. } | PlayerDamage::Explosion { source: Some((_, x, z)) } | PlayerDamage::PlayerExplosion { x, z, .. } | PlayerDamage::IndirectMagic { x, z, .. } => {
                    let mut dx = x - p.base.x;
                    let mut dz = z - p.base.z;
                    while dx * dx + dz * dz < 1.0E-4 {
                        dx = (self.math_random.next_double() - self.math_random.next_double()) * 0.01;
                        dz = (self.math_random.next_double() - self.math_random.next_double()) * 0.01;
                    }
                    p.living.damaged_swing_dir = (mc_jvm::strict_trig::atan2(dz, dx) * 180.0 / std::f32::consts::PI as f64) as f32 - p.base.yaw;
                    Self::living_knockback(&mut p.base, &mut p.living, dx, dz);
                }
                _ => p.living.damaged_swing_dir = ((self.math_random.next_double() * 2.0) as i32 * 180) as f32,
            }
        }
        if p.living.health <= 0.0 {
            if fresh {
                self.player_sound(p, "damage.hit");
            }
            self.player_die(p, source);
        } else if fresh {
            self.player_sound(p, "damage.hit");
        }
        true
    }

    /// `PlayerEntity.playSound(name, getSoundVolume(), getSoundPitch())`: to the other players.
    fn player_sound(&mut self, p: &mut PlayerEntity, name: &'static str) {
        let r = &p.living.random;
        let pitch = (r.next_float() - r.next_float()) * 0.2f32 + 1.0f32;
        let (x, y, z, nid) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z, p.base.network_id);
        self.entity_notify(EntityEvent::Sound { name, x, y, z, volume: 1.0f32, pitch, except: Some(nid) });
    }

    /// `PlayerEntity.applyDamage`: a sword block (not ported), the armour (a mob's damage is reduced by it; none worn),
    /// absorption first, then - with `addFatigue(source.getExhaustion())` first - health.
    fn player_apply_damage(&mut self, p: &mut PlayerEntity, source: PlayerDamage, mut damage: f32) {
        // (`isInvulnerable()` is the entity's own flag: a creative player's abilities were already checked by `takeDamage`, which
        // lets the void and /kill through - they reach here and kill)
        if p.base.invulnerable {
            return;
        }
        // DamageSource.getExhaustion: 0.3F, 0 for a source that bypasses armour
        let exhaustion = if source.bypasses_armor() { 0.0f32 } else { 0.3f32 };
        let stat_id = p.base.id;
        let mut before_armor = damage;
        if !source.bypasses_armor() {
            if damage > 0.0f32 && Self::player_sword_blocking(p) {
                let before = damage;
                damage = (1.0f32 + damage) * 0.5f32;
                before_armor = damage;
                // `bp_more_stats`: what the sword took off
                self.bp_stat(stat_id, crate::bp_ext::stats::DAMAGE_BLOCKED, crate::bp_ext::stats::tenths(before - damage));
            }
            // getDamageAfterArmor: (25 - armour protection) / 25, the armour worn out by the undiminished damage
            let protection = Self::armor_protection(p);
            let f = damage * (25 - protection) as f32;
            self.player_damage_armor(p, damage);
            damage = f / 25.0f32;
        }
        // getDamageAfterEffectsAndEnchantments: resistance; then, for a damage above 0, the enchantment protection of the
        // worn armour (D197: it draws from the static EnchantmentHelper.RANDOM)
        damage = p.living.damage_after_resistance(source == PlayerDamage::OutOfWorld, damage);
        if damage <= 0.0f32 {
            damage = 0.0f32;
        } else {
            damage = self.damage_after_protection(&p.inventory.armor, source.flags(), damage);
        }
        // `bp_more_stats`: what the armour, its enchantments and the resistance effect took off
        self.bp_stat(stat_id, crate::bp_ext::stats::DAMAGE_RESISTED, crate::bp_ext::stats::tenths((before_armor - damage).max(0.0)));
        let l = &mut p.living;
        let rest = (damage - l.absorption).max(0.0);
        let absorbed = damage - rest;
        l.absorption = (l.absorption - (damage - rest)).max(0.0);
        self.bp_stat(stat_id, crate::bp_ext::stats::DAMAGE_ABSORBED, crate::bp_ext::stats::tenths(absorbed));
        if rest != 0.0 {
            // addFatigue: not for an invulnerable player (returned above); HungerManager.addExhaustion caps at 40
            p.exhaustion = (p.exhaustion + exhaustion).min(40.0f32);
            let l = &mut p.living;
            let h = l.health;
            l.set_health(crate::math_helper::clamp_f(h - rest, 0.0, l.max_health));
            self.player_record_damage(p, source, h, rest);
        }
    }

    /// `ServerPlayerEntity.die(source)`: the death message, the inventory dropped (`dropAll`), the deaths statistic.
    fn player_die(&mut self, p: &mut PlayerEntity, source: PlayerDamage) {
        let id = p.base.id;
        let (key, attacker, item) = self.player_death_message(p, source);
        self.last_player_death = Some((key, attacker));
        self.entity_notify(EntityEvent::DeathMessage { key, player: id, attacker, item });
        // PlayerInventory.dropAll (unless the gamerule keepInventory is on): the main slots, then the armour, each dropItem(stack, true)
        if !self.game_rules.get_bool("keepInventory") {
            for i in 0..36 {
                if let Some(s) = p.inventory.items[i].take() {
                    self.player_drop_dead(p, s);
                }
            }
            for i in 0..4 {
                if let Some(s) = p.inventory.armor[i].take() {
                    self.player_drop_dead(p, s);
                }
            }
        }
        // the deathCount objectives, then getLastAttacker().takeKillScore(this, this.score)
        self.sb_player_died(&p.name);
        self.player_take_kill_score(p, source);
        self.entity_notify(EntityEvent::Stat { player: id, stat: 2022, amount: 1 });
        if self.more_stats() {
            let killer = self.last_attacker(p).map(|(_, k)| k);
            self.bp_player_died(id, killer);
        }
    }

    /// `PlayerEntity.dropItem(stack, true)`: scattered around the player by its Random, rising at 0.2.
    fn player_drop_dead(&mut self, p: &mut PlayerEntity, stack: crate::item::ItemStack) {
        if stack.size == 0 {
            return;
        }
        let y = p.base.y - 0.3f32 as f64 + 1.62f32 as f64;
        let mut it = crate::entity::ItemEntity::new(p.base.x, y, p.base.z, stack);
        it.pickup_delay = 40;
        let r = &p.living.random;
        let f = r.next_float() * 0.5f32;
        let g = r.next_float() * std::f32::consts::PI * 2.0f32;
        it.base.velocity_x = (-crate::math_helper::sin(g) * f) as f64;
        it.base.velocity_z = (crate::math_helper::cos(g) * f) as f64;
        it.base.velocity_y = 0.2f32 as f64;
        it.velocity_set = true;
        self.add_entity(Entity::Item(it));
    }
}


/// `FoodItem`s: (item, hunger points, saturation modifier, status effect, effect chance, always edible). The stew (282,
/// `StewItem`: a FoodItem 6 / 0.6F that leaves a bowl, see `player_finish_using`) and the golden apple (322, D148) are in.
const FOODS: [(i32, i32, f32, i32, f32, bool); 22] = [
    (260, 4, 0.3, 0, 0.0, false),
    (282, 6, 0.6, 0, 0.0, false),
    (297, 5, 0.6, 0, 0.0, false),
    (319, 3, 0.3, 0, 0.0, false),
    (320, 8, 0.8, 0, 0.0, false),
    // GoldenAppleItem 4 / 1.2F, always edible; its own `addEatEffects` (see `player_finish_using`)
    (322, 4, 1.2, 10, 1.0, true),
    (349, 2, 0.3, 0, 0.0, false),
    (350, 5, 0.6, 0, 0.0, false),
    (357, 2, 0.1, 0, 0.0, false),
    (360, 2, 0.3, 0, 0.0, false),
    (363, 3, 0.3, 0, 0.0, false),
    (364, 8, 0.8, 0, 0.0, false),
    (365, 2, 0.3, 17, 0.3, false),
    (366, 6, 0.6, 0, 0.0, false),
    (367, 4, 0.1, 17, 0.8, false),
    (375, 2, 0.8, 19, 1.0, false),
    (391, 4, 0.6, 0, 0.0, false),
    (392, 1, 0.3, 0, 0.0, false),
    (393, 6, 0.6, 0, 0.0, false),
    (394, 2, 0.3, 19, 0.6, false),
    (396, 6, 1.2, 0, 0.0, false),
    (400, 8, 0.3, 0, 0.0, false),
];

/// `FoodItem.setStatusEffect`'s duration (seconds) and multiplier (the amplifier) of a food.
fn food_effect_params(id: i32) -> (i32, i32) {
    match id {
        365 | 367 => (30, 0),
        375 | 394 => (5, 0),
        // the golden apple: regeneration, 5 seconds, multiplier 1
        322 => (5, 1),
        _ => panic!("the food {id} has no status effect"),
    }
}

/// The food properties of an item, if it is one of [`FOODS`].
pub fn food(id: i32) -> Option<(i32, f32, i32, f32, bool)> {
    FOODS.iter().find(|f| f.0 == id).map(|f| (f.1, f.2, f.3, f.4, f.5))
}

/// The items `use` (right-clicking the air) does something for that are not ported. The ids let through do nothing:
/// `Item.startUsing` (no override in their class chain), or an override that does nothing for the air (none of the
/// subclasses below with an override is among them). Audited against `Item.java` and each `startUsing` override (D136).
/// Handled before this check in `interact.rs`: the bow (261), the swords (267, 268, 272, 276, 283: `setItemInUse`
/// 72000) and the milk bucket (335: `setItemInUse` 32), the throwables (332, 344, 368: D141). The armour (298..=317,
/// D132) is let through as before.
/// Everything else (the other overrides) panics.
pub fn use_not_ported(id: i32) -> bool {
    id >= 256
        && !crate::fallback::is_placeholder_item(id)
        && food(id).is_none()
        && !matches!(
            id,
        256..=259 | 262..=266 | 269..=271 | 273..=275 | 277..=281 | 284..=296 | 318 | 321 | 323..=324 | 328..=331 |
        334 | 336..=343 | 345 | 347..=348 | 351..=356 | 358 | 359 | 361..=362 | 369..=372 | 376..=381 | 382 | 385 | 386 | 387 |
        388..=390 | 397 | 399 | 401..=408 | 417..=421 | 2256..=2267 | 2400..=2419
            | 261 | 267 | 268 | 272 | 276 | 283 | 298..=317 | 335 | 332 | 344 | 368 | 346
        )
}

impl World {
    /// `ItemStack.startUsing` -> `FoodItem.startUsing`: a player that can eat (`canEat`: not full or always edible,
    /// not invulnerable) starts using the stack for 32 ticks. True if it did.
    pub fn player_start_eating(&mut self, p: &mut PlayerEntity) -> bool {
        let sel = p.held_idx();
        let Some(id) = p.inventory.items[sel].as_ref().map(|s| s.id) else { return false };
        let Some((_, _, _, _, always)) = food(id) else { return false };
        if (always || p.food_level < 20) && !p.abilities.invulnerable {
            // setItemInUse (a new stack): the timer, the flag; ServerPlayerEntity: the eating animation to everyone
            if p.item_in_use != Some(sel) {
                p.item_in_use = Some(sel);
                p.item_use_timer = 32;
                p.base.using_item = true;
                self.entity_notify(EntityEvent::Animation { entity: p.base.network_id, action: 5 });
            }
            return true;
        }
        false
    }

    /// `SwordItem.startUsing` / `MilkBucketItem.startUsing`: `setItemInUse(stack, duration)` with no animation (the use
    /// action is BLOCK or DRINK; only EAT sends one, `ServerPlayerEntity.setItemInUse`). The stack stays where it is.
    pub fn player_start_using(p: &mut PlayerEntity, duration: i32) {
        let sel = p.held_idx();
        if p.item_in_use != Some(sel) {
            p.item_in_use = Some(sel);
            p.item_use_timer = duration;
            p.base.using_item = true;
        }
    }

    /// `clearItemInUse`.
    pub fn player_clear_item_in_use(p: &mut PlayerEntity) {
        p.item_in_use = None;
        p.item_use_timer = 0;
        p.base.using_item = false;
    }

    /// `PlayerEntity.onConsumeItem(stack, particles)` by the stack in `slot`: EAT (food) the particles and the eating
    /// sound, DRINK (the milk bucket) the drinking sound, BLOCK (a sword) and BOW nothing.
    pub(super) fn player_on_consume(&mut self, p: &mut PlayerEntity, slot: usize, particles: i32) {
        let Some(id) = p.inventory.items[slot].as_ref().map(|s| s.id) else { return };
        if food(id).is_some() {
            self.player_consume(p, particles, id);
        } else if id == 335 || id == 373 {
            self.player_drink_sound(p);
        }
    }

    /// `PlayerEntity.onConsumeItem` for DRINK: `playSound("random.drink", 0.5F, world.random.nextFloat() * 0.1F + 0.9F)`,
    /// to the others.
    pub(super) fn player_drink_sound(&mut self, p: &mut PlayerEntity) {
        let pitch = self.random.next_float() * 0.1f32 + 0.9f32;
        let (x, y, z, nid) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z, p.base.network_id);
        self.entity_notify(EntityEvent::Sound { name: "random.drink", x, y, z, volume: 0.5f32, pitch, except: Some(nid) });
    }

    /// `PlayerEntity.onConsumeItem(stack, particles)` for EAT, as the entity's own `Random` and `Math.random()` give it: for each
    /// particle `iconcrack_<item id>` from a point in front of the mouth (`(random - 0.5) * 0.3`, `-random * 0.6 - 0.3`, 0.6 ahead,
    /// turned by the pitch then the yaw, on the eyes: `y + getEyeHeight()` = `y + eye`) with a small upward velocity, then the
    /// arguments of the eating sound (volume, pitch). The particles go to `out`; the sound's values are returned.
    pub(crate) fn player_consume_draws(&mut self, p: &mut PlayerEntity, particles: i32, item: i32, eye: f32, out: &mut Vec<super::client_ticks::ClientParticle>) -> (f32, f32) {
        use crate::math_helper::{cos, sin};
        let pitch_rad = -p.living.pitch * std::f32::consts::PI / 180.0f32;
        let yaw_rad = -p.base.yaw * std::f32::consts::PI / 180.0f32;
        // Vec3d.rotateX / rotateY
        let rot_x = |v: (f64, f64, f64), a: f32| {
            let (c, s) = (cos(a) as f64, sin(a) as f64);
            (v.0, v.1 * c + v.2 * s, v.2 * c - v.1 * s)
        };
        let rot_y = |v: (f64, f64, f64), a: f32| {
            let (c, s) = (cos(a) as f64, sin(a) as f64);
            (v.0 * c + v.2 * s, v.1, v.2 * c - v.0 * s)
        };
        for _ in 0..particles {
            let vx = (p.living.random.next_float() as f64 - 0.5) * 0.1;
            let vy = self.math_random.next_double() * 0.1 + 0.1;
            let v = rot_y(rot_x((vx, vy, 0.0), pitch_rad), yaw_rad);
            let px = (p.living.random.next_float() as f64 - 0.5) * 0.3;
            let py = -(p.living.random.next_float() as f64) * 0.6 - 0.3;
            let a = rot_y(rot_x((px, py, 0.6), pitch_rad), yaw_rad);
            let pos = (a.0 + p.base.x, a.1 + (p.base.y + eye as f64), a.2 + p.base.z);
            out.push(super::client_ticks::ClientParticle { name: format!("iconcrack_{item}").into(), pos, vel: (v.0, v.1 + 0.05, v.2) });
        }
        let r = &p.living.random;
        let volume = 0.5f32 + 0.5f32 * r.next_int_bounded(2) as f32;
        let pitch = (r.next_float() - r.next_float()) * 0.2f32 + 1.0f32;
        (volume, pitch)
    }

    /// `PlayerEntity.onConsumeItem(stack, particles)` for food: each particle's draws (the player's Random, Math.random),
    /// then the eating sound (to the others).
    pub(super) fn player_consume(&mut self, p: &mut PlayerEntity, particles: i32, item: i32) {
        // (a client's body: `ClientPlayerEntity.getEyeHeight()` is 0.12 over its `y`, which is at the eyes; the server's addParticle is
        // an empty method, so only a client world shows the bits)
        let mut bits = Vec::new();
        let (volume, pitch) = self.player_consume_draws(p, particles, item, 0.12f32, &mut bits);
        if self.is_multiplayer {
            self.client_particles.extend(bits);
        }
        let (x, y, z, nid) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z, p.base.network_id);
        self.entity_notify(EntityEvent::Sound { name: "random.eat", x, y, z, volume, pitch, except: Some(nid) });
    }

    /// `ServerPlayerEntity.finishUsingItem` (status 9 to the player) -> `PlayerEntity.finishUsingItem`: the last bites,
    /// `FoodItem.finishUsing` (one fewer, the food, the burp - `World.playSound(Entity, ...)`: to everyone - , the effect
    /// roll), the emptied slot, `clearItemInUse`.
    pub(super) fn player_finish_using(&mut self, p: &mut PlayerEntity) {
        let id = p.base.id;
        self.entity_notify(EntityEvent::SelfStatus { player: id, status: 9 });
        let sel = p.item_in_use.expect("an item in use");
        if p.inventory.items[sel].as_ref().is_some_and(|s| s.id == 373) {
            // PotionItem.finishUsing (D162)
            self.player_finish_potion(p, sel);
            return;
        }
        if p.inventory.items[sel].as_ref().is_some_and(|s| s.id == 335) {
            // PlayerEntity.finishUsingItem: onConsumeItem (DRINK: the sound), then MilkBucketItem.finishUsing: one fewer
            // (not in creative), the status effects cleared (`clearStatusEffects`), an empty bucket left (`new ItemStack(Item.BUCKET)`, the slot is set to it), clearItemInUse
            self.player_drink_sound(p);
            let creative = p.abilities.creative_mode;
            self.player_clear_effects(p);
            let left = {
                let st = p.inventory.items[sel].as_mut().expect("the stack in use");
                if !creative {
                    st.size -= 1;
                }
                st.size
            };
            if left <= 0 {
                p.inventory.items[sel] = Some(crate::item::ItemStack::new(325, 1, 0));
            }
            Self::player_clear_item_in_use(p);
            return;
        }
        if p.inventory.items[sel].as_ref().is_some_and(|s| food(s.id).is_none()) {
            // a bow (or a sword) held for 72000 ticks: onConsumeItem does nothing, Item.finishUsing returns the stack unchanged
            Self::player_clear_item_in_use(p);
            return;
        }
        let eaten_id = p.inventory.items[sel].as_ref().map_or(0, |s| s.id);
        self.player_consume(p, 16, eaten_id);
        let st = p.inventory.items[sel].as_mut().expect("the stack in use");
        let eaten = st.id;
        let (hunger, modifier, effect, chance, _) = food(st.id).expect("food");
        st.size -= 1;
        // HungerManager.eat(hunger, modifier)
        p.food_level = (hunger + p.food_level).min(20);
        p.saturation = (p.saturation + hunger as f32 * modifier * 2.0f32).min(p.food_level as f32);
        let pitch = self.random.next_float() * 0.1f32 + 0.9f32;
        let (x, y, z) = (p.base.x, p.base.y - p.base.eye_height as f64, p.base.z);
        self.entity_notify(EntityEvent::Sound { name: "random.burp", x, y, z, volume: 0.5f32, pitch, except: None });
        // FoodItem.addEatEffects (GoldenAppleItem overrides it: the absorption always, an enchanted apple's four effects,
        // else the food's own roll)
        let meta = p.inventory.items[sel].as_ref().map_or(0, |s| s.metadata);
        let mut rolled = true;
        if eaten == 322 {
            self.player_add_effect(p, crate::entity::EffectInstance::new(super::effects::ABSORPTION, 2400, 0));
            if meta > 0 {
                self.player_add_effect(p, crate::entity::EffectInstance::new(super::effects::REGENERATION, 600, 4));
                self.player_add_effect(p, crate::entity::EffectInstance::new(super::effects::RESISTANCE, 6000, 0));
                self.player_add_effect(p, crate::entity::EffectInstance::new(super::effects::FIRE_RESISTANCE, 6000, 0));
                rolled = false;
            }
        }
        if rolled && effect > 0 && self.random.next_float() < chance {
            let (seconds, amplifier) = food_effect_params(eaten);
            self.player_add_effect(p, crate::entity::EffectInstance::new(effect, seconds * 20, amplifier));
        }
        if eaten == 282 {
            // StewItem.finishUsing: the food's stack (one fewer) is replaced by a new bowl, whatever is left of it
            p.inventory.items[sel] = Some(crate::item::ItemStack::new(281, 1, 0));
        } else if p.inventory.items[sel].as_ref().is_some_and(|s| s.size == 0) {
            p.inventory.items[sel] = None;
        }
        Self::player_clear_item_in_use(p);
    }
}
