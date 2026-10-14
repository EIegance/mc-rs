//! `ClientPlayerInteractionManager` for a multiplayer game: the mining state machine (`startMiningBlock`, `tickBlockMining`,
//! `stopMiningBlock`) that sends the dig packets (14) as vanilla does, the client's own removal of a finished block, the
//! use packets (15) and the slot the server must know (16). Placing a block is the server's: the block appears with its update.

use super::chunks;
use super::Remote;
use mc_core::entity::PlayerEntity;
use mc_core::item::ItemStack;
use mc_core::world::World;

/// `SwordItem` ids: a creative player cannot break blocks with a sword in hand.
const SWORDS: [i32; 5] = [267, 268, 272, 276, 283];

pub struct Interaction {
    target: (i32, i32, i32),
    tool: Option<ItemStack>,
    progress: f32,
    cooldown: i32,
    mining: bool,
    /// `selectedHotbarSlot`: the slot the server was told.
    selected: i32,
    /// The block with a crack overlay and its stage (0..=9).
    pub crack: Option<((i32, i32, i32), i32)>,
}

impl Default for Interaction {
    fn default() -> Self {
        Self { target: (-1, -1, -1), tool: None, progress: 0.0, cooldown: 0, mining: false, selected: 0, crack: None }
    }
}

fn face_offset(face: usize) -> (i32, i32, i32) {
    [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)][face.min(5)]
}

impl Interaction {
    fn set_crack(&mut self, pos: (i32, i32, i32), stage: i32) {
        self.crack = (0..10).contains(&stage).then_some((pos, stage));
    }

    fn stage(&self) -> i32 {
        (self.progress * 10.0f32) as i32 - 1
    }

    /// `updateSelectedHotbarSlot`.
    pub fn update_slot(&mut self, net: &mut Remote, slot: i32) {
        if slot != self.selected {
            self.selected = slot;
            net.send_slot(slot);
        }
    }

    fn held<'a>(b: &'a PlayerEntity) -> Option<&'a ItemStack> {
        b.inventory.items.get(b.selected_slot as usize).and_then(|s| s.as_ref())
    }

    /// `isMiningBlock(x, y, z)`: the same block with the same tool in hand.
    fn is_mining_at(&self, b: &PlayerEntity, x: i32, y: i32, z: i32) -> bool {
        let now = Self::held(b);
        let same = match (&self.tool, now) {
            (None, None) => true,
            (Some(t), Some(n)) => n.id == t.id && crate::player::same_tag(n, t) && (n.max_damage() > 0 || n.metadata == t.metadata),
            _ => false,
        };
        (x, y, z) == self.target && same
    }

    /// `World.extinguishFire(player, x, y, z, face)`.
    fn extinguish_fire(world: &mut World, x: i32, y: i32, z: i32, face: usize) -> bool {
        let (dx, dy, dz) = face_offset(face);
        let (fx, fy, fz) = (x + dx, y + dy, z + dz);
        if world.chunk(fx >> 4, fz >> 4).is_some_and(|c| c.get_block(fx & 15, fy, fz & 15) == 51) {
            chunks::set_block(world, fx, fy, fz, 0, 0);
            true
        } else {
            false
        }
    }

    /// `finishMiningBlock`: the block goes at once on this side (the server confirms with its own update).
    fn finish(&mut self, world: &mut World, b: &PlayerEntity, creative: bool, x: i32, y: i32, z: i32) -> bool {
        if creative && Self::held(b).is_some_and(|s| SWORDS.contains(&s.id)) {
            return false;
        }
        let id = world.chunk(x >> 4, z >> 4).map_or(0, |c| c.get_block(x & 15, y, z & 15));
        if id == 0 {
            return false;
        }
        chunks::set_block(world, x, y, z, 0, 0);
        self.target.1 = -1;
        true
    }

    /// `startMiningBlock(x, y, z, face)` (the click).
    #[allow(clippy::too_many_arguments)]
    pub fn start(&mut self, net: &mut Remote, world: &mut World, b: &PlayerEntity, creative: bool, x: i32, y: i32, z: i32, face: usize) {
        if creative {
            net.send_dig(0, x, y, z, face as i32);
            if !Self::extinguish_fire(world, x, y, z, face) {
                self.finish(world, b, creative, x, y, z);
            }
            self.cooldown = 5;
        } else if !self.mining || !self.is_mining_at(b, x, y, z) {
            if self.mining {
                net.send_dig(1, self.target.0, self.target.1, self.target.2, face as i32);
            }
            net.send_dig(0, x, y, z, face as i32);
            let id = world.chunk(x >> 4, z >> 4).map_or(0, |c| c.get_block(x & 15, y, z & 15));
            if id > 0 && world.player_mining_speed(b, x, y, z) >= 1.0 {
                self.finish(world, b, creative, x, y, z);
            } else {
                self.mining = true;
                self.target = (x, y, z);
                self.tool = Self::held(b).cloned();
                self.progress = 0.0;
                let stage = self.stage();
                self.set_crack((x, y, z), stage);
            }
        }
    }

    /// `stopMiningBlock()`.
    pub fn stop(&mut self, net: &mut Remote) {
        if self.mining {
            net.send_dig(1, self.target.0, self.target.1, self.target.2, -1);
        }
        self.mining = false;
        self.progress = 0.0;
        self.crack = None;
    }

    /// `tickBlockMining(x, y, z, face)`: one tick with the button down on a block.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(&mut self, net: &mut Remote, world: &mut World, b: &PlayerEntity, creative: bool, x: i32, y: i32, z: i32, face: usize) {
        if self.cooldown > 0 {
            self.cooldown -= 1;
        } else if creative {
            self.cooldown = 5;
            net.send_dig(0, x, y, z, face as i32);
            if !Self::extinguish_fire(world, x, y, z, face) {
                self.finish(world, b, creative, x, y, z);
            }
        } else if self.is_mining_at(b, x, y, z) {
            let id = world.chunk(x >> 4, z >> 4).map_or(0, |c| c.get_block(x & 15, y, z & 15));
            if id == 0 {
                self.mining = false;
                return;
            }
            self.progress += world.player_mining_speed(b, x, y, z);
            if self.progress >= 1.0 {
                self.mining = false;
                net.send_dig(2, x, y, z, face as i32);
                self.finish(world, b, creative, x, y, z);
                self.progress = 0.0;
                self.cooldown = 5;
            }
            let (t, stage) = (self.target, self.stage());
            self.set_crack(t, stage);
        } else {
            self.start(net, world, b, creative, x, y, z, face);
        }
    }

    /// `useBlock`: the click on a block face (what the server places or opens), with the held stack.
    #[allow(clippy::too_many_arguments)]
    pub fn use_block(&mut self, net: &mut Remote, slot: i32, held: &Option<ItemStack>, x: i32, y: i32, z: i32, face: usize, cursor: (f32, f32, f32)) {
        self.update_slot(net, slot);
        net.send_use(x, y, z, face as i32, held, cursor);
    }

    /// `useItem`: the item used in the air (`-1, -1, -1`, face 255).
    pub fn use_item(&mut self, net: &mut Remote, slot: i32, held: &Option<ItemStack>) {
        self.update_slot(net, slot);
        net.send_use(-1, -1, -1, 255, held, (0.0, 0.0, 0.0));
    }

    /// `stopUsingHand`: the button released while an item is used (food, a bow).
    pub fn stop_using(&mut self, net: &mut Remote, slot: i32) {
        self.update_slot(net, slot);
        net.send_dig(5, 0, 0, 0, 255);
    }
}
