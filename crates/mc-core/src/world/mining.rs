//! The world side of a player mining a block with an empty hand: `Block.getMiningSpeed(player, world, x, y, z)`
//! (`PlayerEntity.getMiningSpeed`, `canMineBlock`), `ServerPlayerInteractionManager.mineBlock` and
//! `Block.afterMinedByPlayer`. Blocks whose classes override a mining hook are not ported (they panic).

use super::*;
use crate::block_table::Material;
use crate::entity::{Entity, PlayerEntity};
use crate::math_helper::floor_d;

/// The block classes that override `startMining`, `beforeMinedByPlayer`, `onBroken`, `afterMinedByPlayer`,
/// `getMiningSpeed` or `getMiningTime`.
const OVERRIDING: [&str; 21] = [
    "BedBlock",
    "ButtonBlock",
    "CakeBlock",
    "DeadBushBlock",
    "DiodeBlock",
    "DoorBlock",
    "DragonEggBlock",
    "IceBlock",
    "InfestedBlock",
    "LeavesBlock",
    "NoteBlock",
    "PistonHeadBlock",
    "RedstoneOreBlock",
    "SkullBlock",
    "SnowLayerBlock",
    "StairsBlock",
    "TallPlantBlock",
    "TntBlock",
    "TrapdoorBlock",
    "TripwireBlock",
    "VineBlock",
];

fn props(id: i32) -> &'static crate::block::BlockProps {
    let b = crate::block::by_id(id).expect("a registered block");
    if OVERRIDING.contains(&b.class) || b.class.contains("Repeater") || b.class.contains("Comparator") {
        panic!("mining a {} is not ported", b.class);
    }
    b
}

impl World {
    /// `Entity.isSubmergedIn(Material.WATER)` for a server player (`ServerPlayerEntity.getEyeHeight()`: 1.62F).
    pub(super) fn player_submerged_in_water(&mut self, p: &PlayerEntity) -> bool {
        let eye = p.base.y + 1.62f32 as f64;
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
        let b = props(self.get_block(x, y, z));
        let hardness = b.mining_time;
        if hardness < 0.0f32 {
            return 0.0f32;
        }
        // inventory.getMiningSpeed(block): the held item's (1 for an empty hand); efficiency needs enchantments
        let held = p.inventory.items.get(p.selected_slot as usize).and_then(|s| s.as_ref());
        let mut speed = held.map_or(1.0f32, |h| crate::tool_table::tool_for(h.id, b.id).0);
        if speed > 1.0f32 && held.is_some_and(|h| h.nbt.is_some()) {
            panic!("enchanted tools are not ported");
        }
        if self.player_submerged_in_water(p) {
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

    /// `PlayerEntity.canMineBlock(block)` (`PlayerInventory.canMineBlock`): the material needs no tool, or the held item
    /// can mine it.
    pub fn player_can_mine_with(held: Option<&crate::item::ItemStack>, id: i32) -> bool {
        crate::block::by_id(id).is_some_and(|b| b.material.props().tool_not_required)
            || held.is_some_and(|h| crate::tool_table::tool_for(h.id, id).1)
    }

    /// `Item.mineBlock(stack, world, block, x, y, z, player)` for the held stack (tools: 1 damage unless the block breaks
    /// at once, swords 2, shears 1 on their blocks); true when the item counts as used. Returns (used, broken).
    pub fn held_item_mine_block(&mut self, p: &mut PlayerEntity, block: i32) -> (bool, bool) {
        let sel = p.selected_slot as usize;
        let Some(id) = p.inventory.items[sel].as_ref().map(|s| s.id) else { return (false, false) };
        let hardness = crate::block::by_id(block).map_or(0.0, |b| b.mining_time);
        let (used, damage) = match id {
            256..=258 | 269..=271 | 273..=275 | 277..=279 | 284..=286 => (true, if hardness != 0.0f32 { 1 } else { 0 }),
            267 | 268 | 272 | 276 | 283 => (true, if hardness != 0.0f32 { 2 } else { 0 }),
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
        if p.abilities.creative_mode {
            return false;
        }
        let Some(st) = p.inventory.items[sel].as_mut() else { return false };
        let props = crate::item::by_id(st.id).expect("a registered item");
        if !(props.max_damage > 0 && !props.has_custom_data) {
            return false;
        }
        if st.nbt.is_some() {
            panic!("damaging an enchanted item is not ported");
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
        let st = p.inventory.items[sel].as_mut().unwrap();
        st.size -= 1;
        if st.size < 0 {
            st.size = 0;
        }
        st.metadata = 0;
        true
    }

    /// `Block.startMining(world, x, y, z, player)`: nothing for the ported blocks.
    pub fn player_start_mining(&mut self, x: i32, y: i32, z: i32) {
        props(self.get_block(x, y, z));
    }

    /// `ServerPlayerInteractionManager.mineBlock(x, y, z)`: (beforeMinedByPlayer: nothing) the block is removed
    /// (`removeBlock`, flags 3), (onBroken: nothing). True if it was removed.
    pub fn player_mine_block(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        if id != 0 {
            props(id);
        }
        self.set_block_with_metadata(x, y, z, 0, 0, 3)
    }

    /// `Block.afterMinedByPlayer(world, player, x, y, z, metadata)` after the stat (the caller sends it): fatigue, then
    /// the drops (no silk touch, fortune 0).
    pub fn player_after_mined(&mut self, p: &mut PlayerEntity, x: i32, y: i32, z: i32, id: i32, meta: i32) {
        props(id);
        if !p.abilities.invulnerable {
            p.exhaustion = (p.exhaustion + 0.025f32).min(40.0f32);
        }
        self.drop_items(x, y, z, id, meta);
    }
}

/// The classes that override `Block.use` (right-clicking them does something).
const USABLE: [&str; 34] = [
    "AnvilBlock", "BeaconBlock", "BedBlock", "BrewingStandBlock", "ButtonBlock", "StoneButtonBlock", "WoodenButtonBlock",
    "CakeBlock", "CauldronBlock", "CommandBlock", "ComparatorBlock", "DispenserBlock",
    "DropperBlock", "DoorBlock", "DragonEggBlock", "EnchantingTableBlock", "EnderChestBlock", "FenceBlock",
    "FenceGateBlock", "FlowerPotBlock", "FurnaceBlock", "HopperBlock", "JukeboxBlock", "LeverBlock", "MovingBlock",
    "NoteBlock", "PistonBaseBlock", "RedstoneOreBlock", "RepeaterBlock", "StairsBlock", "TntBlock", "TrapdoorBlock",
    "DaylightDetectorBlock", "TrappedChestBlock",
];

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
}

/// Plain block classes whose `BlockItem` placement has no overrides (`getPlacementMetadata`, `onPlaced`,
/// `canBePlaced`).
const PLACEABLE: [&str; 8] = ["Block", "DirtBlock", "GrassBlock", "StoneBlock", "SandBlock", "GravelBlock", "GlassBlock", "OreBlock"];

impl World {
    /// `Block.BY_ID[id].use(...)` for a block that is right-clicked: nothing for the plain blocks; a crafting table
    /// opens its menu (`openCraftingTableMenu`, the server's part).
    pub fn block_use(&mut self, x: i32, y: i32, z: i32) -> BlockUse {
        let id = self.get_block(x, y, z);
        if id > 0 {
            let b = crate::block::by_id(id).expect("a registered block");
            if b.class == "CraftingTableBlock" {
                return BlockUse::OpenCraftingTable;
            }
            if b.class == "ChestBlock" {
                // ChestBlock.use: true; the menu opens if getInventory finds one
                return match self.chest_menu_inventory(x, y, z) {
                    Some(inv) => BlockUse::OpenChest(inv),
                    None => BlockUse::Used,
                };
            }
            if USABLE.contains(&b.class) {
                panic!("using a {} is not ported", b.class);
            }
        }
        BlockUse::Nothing
    }

    /// `World.isUnobstructed(box, ignore)`: no entity that blocks building (living ones, falling blocks, primed TNT)
    /// is in the box.
    fn is_unobstructed(&self, b: &crate::entity::Aabb, ignore: u64) -> bool {
        for id in self.entities_in_box(None, b) {
            let Some(e) = self.entity_map.get(&id) else { continue };
            let blocks = matches!(e, Entity::Player(_) | Entity::PathMob(_) | Entity::Bat(_) | Entity::FallingBlock(_) | Entity::PrimedTnt(_));
            if !e.base().removed && blocks && id != ignore {
                return false;
            }
        }
        true
    }

    /// `World.canPlace(block, x, y, z, false, face, entity, item)` for a plain block.
    fn can_place(&mut self, block: i32, x: i32, y: i32, z: i32, ignore: u64) -> bool {
        let existing = self.get_block(x, y, z);
        if let Some(b) = self.collision_shape(block, x, y, z) {
            if !self.is_unobstructed(&b, ignore) {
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
        // canBePlaced -> canPlaceAt: air or a replaceable material
        let at = self.get_block(x, y, z);
        block > 0 && ex.is_none() && (at == 0 || crate::block::by_id(at).is_some_and(|b| b.material.props().replaceable))
    }

    /// `BlockItem.useOn(stack, player, world, x, y, z, face, ...)` for a plain block item (the item's id is the block's).
    pub fn block_item_use_on(&mut self, p: &PlayerEntity, stack: &mut crate::item::ItemStack, mut x: i32, mut y: i32, mut z: i32, face: i32) -> bool {
        let block = stack.id;
        let b = match crate::block::by_id(block) {
            Some(b) if block < 256 && PLACEABLE.contains(&b.class) && block != 35 && block != 159 => b,
            _ => panic!("placing item {block} is not ported"),
        };
        let clicked = self.get_block(x, y, z);
        if clicked == 78 && (self.get_block_metadata(x, y, z) & 7) < 1 {
            // (a thin snow layer is replaced: face 1)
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
        if !p.abilities.may_build {
            panic!("adventure-mode placement is not ported");
        }
        if y == 255 && b.material.props().solid {
            return false;
        }
        if !self.can_place(block, x, y, z, p.base.id) {
            return false;
        }
        // getBlockMetadata(damage): 0 for a plain BlockItem; getPlacementMetadata: unchanged
        if self.set_block_with_metadata(x, y, z, block, 0, 3) {
            // (onPlaced, both: nothing for these blocks)
            let s = &b.sounds;
            self.entity_notify(EntityEvent::Sound {
                name: s.place_sound,
                x: (x as f32 + 0.5f32) as f64,
                y: (y as f32 + 0.5f32) as f64,
                z: (z as f32 + 0.5f32) as f64,
                volume: (s.volume + 1.0f32) / 2.0f32,
                pitch: s.pitch * 0.8f32,
                except: None,
            });
            stack.size -= 1;
        }
        true
    }
}

impl World {
    /// `PlayerEntity.dropItem(stack, false)`: an item entity at `y - 0.3F + getEyeHeight()`, thrown where the player looks at 0.3 with the player's Random scattering it, picked up after 40
    /// ticks; added to the world (the `stat.drop` statistic is local). (The server player's eye height is 1.62F.)
    pub fn player_drop_item(&mut self, p: &mut PlayerEntity, stack: crate::item::ItemStack) {
        if stack.size == 0 {
            return;
        }
        let y = p.base.y - 0.3f32 as f64 + 1.62f32 as f64;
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
        it.base.velocity_x += mc_jvm::strict_trig::cos(angle as f64) * g as f64;
        it.base.velocity_y += ((r.next_float() - r.next_float()) * 0.1f32) as f64;
        it.base.velocity_z += mc_jvm::strict_trig::sin(angle as f64) * g as f64;
        self.add_entity(Entity::Item(it));
    }
}


/// A damage source the player can take (only those without an attacker are ported).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlayerDamage {
    /// `DamageSource.OUT_OF_WORLD`: bypasses armour (no exhaustion) and invulnerability.
    OutOfWorld,
    /// `DamageSource.FALL`: bypasses armour.
    Fall,
}

impl PlayerDamage {
    fn name(self) -> &'static str {
        match self {
            PlayerDamage::OutOfWorld => "death.attack.outOfWorld",
            PlayerDamage::Fall => "death.attack.fall",
        }
    }
}

impl World {
    /// `ServerPlayerEntity.takeDamage` -> `PlayerEntity.takeDamage` -> `LivingEntity.takeDamage` for a source with no
    /// attacker: spawn protection (not against the void), the invulnerability window, `applyDamage` (the damage-taken
    /// stat), the hurt status, `markDamaged`, the hurt or death sound (to the others), `die`.
    pub fn player_take_damage(&mut self, p: &mut PlayerEntity, source: PlayerDamage, amount: f32) -> bool {
        // isInvulnerable (the entity flag) / abilities.invulnerable unless the source bypasses it
        if p.base.invulnerable || p.abilities.invulnerable && source != PlayerDamage::OutOfWorld {
            return false;
        }
        // ServerPlayerEntity: spawn protection (pvp and fall: not the case)
        if p.spawn_protection_ticks > 0 && source != PlayerDamage::OutOfWorld {
            return false;
        }
        let l = &mut p.living;
        l.far_from_player_ticks = 0;
        if l.health <= 0.0 {
            return false;
        }
        if amount == 0.0 {
            return false;
        }
        l.walk_animation_speed = 1.5;
        let mut fresh = true;
        if l.invulnerable_timer as f32 > 20.0f32 / 2.0f32 {
            if amount <= l.last_damage_taken {
                return false;
            }
            let d = amount - l.last_damage_taken;
            self.player_apply_damage(p, d);
            p.living.last_damage_taken = amount;
            fresh = false;
        } else {
            p.living.last_damage_taken = amount;
            p.living.prev_health = p.living.health;
            p.living.invulnerable_timer = 20;
            self.player_apply_damage(p, amount);
            p.living.damaged_timer = 10;
            p.living.damaged_time = 10;
        }
        p.living.damaged_swing_dir = 0.0;
        let nid = p.base.network_id;
        if fresh {
            self.entity_notify(EntityEvent::Status { entity: nid, status: 2 });
            // markDamaged: knockback resistance 0
            p.living.random.next_double();
            p.base.damaged = true;
            p.living.damaged_swing_dir = ((self.math_random.next_double() * 2.0) as i32 * 180) as f32;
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

    /// `PlayerEntity.applyDamage` for a source that bypasses armour: absorption first, then health, the damage tracker
    /// (its death message) and the damage-taken statistic (tenths, rounded).
    fn player_apply_damage(&mut self, p: &mut PlayerEntity, damage: f32) {
        if p.abilities.invulnerable {
            return;
        }
        let l = &mut p.living;
        let rest = (damage - l.absorption).max(0.0);
        l.absorption = (l.absorption - (damage - rest)).max(0.0);
        if rest != 0.0 {
            // addFatigue(source.getExhaustion()): 0 for these sources
            let h = l.health;
            l.health = (h - rest).clamp(0.0, l.max_health);
            if rest < 3.4028235E37f32 {
                let id = p.base.id;
                self.entity_notify(EntityEvent::Stat { player: id, stat: 2021, amount: (rest * 10.0f32 + 0.5f32).floor() as i32 });
            }
        }
    }

    /// `ServerPlayerEntity.die(source)`: the death message, the inventory dropped (`dropAll`), the deaths statistic.
    fn player_die(&mut self, p: &mut PlayerEntity, source: PlayerDamage) {
        let id = p.base.id;
        self.entity_notify(EntityEvent::DeathMessage { key: source.name(), player: id });
        // (keepInventory is off) PlayerInventory.dropAll: the main slots, then the armour, each dropItem(stack, true)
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
        // (no scoreboard objectives, no attacker)
        self.entity_notify(EntityEvent::Stat { player: id, stat: 2022, amount: 1 });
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
