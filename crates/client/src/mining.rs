//! `ClientPlayerInteractionManager`'s block mining (`startMiningBlock`, `tickBlockMining`, `stopMiningBlock`,
//! `finishMiningBlock`) over the local world, which plays the integrated server's part too: the block is removed with
//! `ServerPlayerInteractionManager.tryMineBlock`'s sequence (the held tool wears, `afterMinedByPlayer` drops the
//! items). The rules and numbers are mc-core's, verified against the original server (`player_mining_speed`,
//! `held_item_mine_block`, `player_after_mined`); this file is the client's state machine around them.
//!
//! Left out: the stepping sound every 4th mining tick (the chips of the block being hit and the break grid are the game's: `hit_particles`, `broken`)
//! and the arm swing; the packets (there is no network).

use mc_core::entity::PlayerEntity;
use mc_core::item::ItemStack;
use mc_core::world::{EntityEvent, World};

/// `SwordItem` ids: a creative player cannot break blocks with a sword in hand.
const SWORDS: [i32; 5] = [267, 268, 272, 276, 283];

/// The mining fields of `ClientPlayerInteractionManager` (`targetBlockX/Y/Z`, `miningTool`, `miningProgress`,
/// `miningSoundTimer`, `miningCooldown`, `isMiningBlock`) and the crack stage the world renderer shows.
#[derive(Clone, Debug)]
pub struct Mining {
    /// `targetBlockX/Y/Z` (y is -1 after a break).
    pub target: (i32, i32, i32),
    tool: Option<ItemStack>,
    pub progress: f32,
    sound_timer: f32,
    /// `miningCooldown`: ticks left before the next block (5 after a break).
    pub cooldown: i32,
    pub is_mining: bool,
    /// `WorldRenderer.updateBlockMiningProgress`: the block with a crack overlay and its stage (0..=9).
    pub crack: Option<((i32, i32, i32), i32)>,
    /// The blocks finished since the game last took them (x, y, z, id, metadata): the client's break effect (world event 2001).
    pub broken: Vec<(i32, i32, i32, i32, i32)>,
}

impl Default for Mining {
    fn default() -> Self {
        Self {
            target: (-1, -1, -1),
            tool: None,
            progress: 0.0,
            sound_timer: 0.0,
            cooldown: 0,
            is_mining: false,
            crack: None,
            broken: Vec::new(),
        }
    }
}

impl Mining {
    /// `World.updateBlockMiningProgress(id, x, y, z, progress)`: a stage outside 0..10 clears the overlay.
    fn set_crack(&mut self, pos: (i32, i32, i32), stage: i32) {
        self.crack = (0..10).contains(&stage).then_some((pos, stage));
    }

    /// `(int)(miningProgress * 10.0F) - 1`.
    fn stage(&self) -> i32 {
        (self.progress * 10.0f32) as i32 - 1
    }

    /// `isMiningBlock(x, y, z)`: the same block, and the same tool in hand as when it started.
    fn is_mining_at(&self, b: &PlayerEntity, x: i32, y: i32, z: i32) -> bool {
        let now = b
            .inventory
            .items
            .get(b.selected_slot as usize)
            .and_then(|s| s.as_ref());
        let same_tool = match (&self.tool, now) {
            (None, None) => true,
            (Some(t), Some(n)) => {
                n.id == t.id
                    && crate::player::same_tag(n, t)
                    && (n.max_damage() > 0 || n.metadata == t.metadata)
            }
            _ => false,
        };
        (x, y, z) == self.target && same_tool
    }

    /// `World.extinguishFire(player, x, y, z, face)`: the fire next to the clicked face is put out, with world event 1004 (the
    /// fizz) as the server's broadcast makes it. `local`: the client's own `instaMineBlock` (creative) makes the same event
    /// first, so the creative player hears two fizzes, as in the original's single player.
    fn extinguish_fire(w: &mut World, mut x: i32, mut y: i32, mut z: i32, face: usize, local: bool) -> bool {
        match face {
            0 => y -= 1,
            1 => y += 1,
            2 => z -= 1,
            3 => z += 1,
            4 => x -= 1,
            5 => x += 1,
            _ => {}
        }
        if w.get_block(x, y, z) == 51 {
            if local {
                // `doEvent(player, 1004, ...)` on the client: the fizz is played here
                w.entity_notify(EntityEvent::WorldEvent { event: 1004, x, y, z, data: 0, except: None });
            }
            // the server's `doEvent(null, 1004, ...)`: every player hears it
            w.entity_notify(EntityEvent::WorldEvent { event: 1004, x, y, z, data: 0, except: None });
            w.set_block_with_metadata(x, y, z, 0, 0, 3);
            true
        } else {
            false
        }
    }

    /// `ClientPlayerInteractionManager.finishMiningBlock(x, y, z, face)` and, in survival, the server's
    /// `tryMineBlock`: the block goes, the tool wears, the drops spawn. The body's inventory is the player's.
    pub fn finish(
        &mut self,
        w: &mut World,
        b: &mut PlayerEntity,
        creative: bool,
        x: i32,
        y: i32,
        z: i32,
    ) -> bool {
        let id = w.get_block(x, y, z);
        if id == 0 {
            return false;
        }
        let sel = b.selected_slot as usize;
        if creative
            && b.inventory.items[sel]
                .as_ref()
                .is_some_and(|s| SWORDS.contains(&s.id))
        {
            return false;
        }
        let meta = w.get_block_metadata(x, y, z);
        // doEvent 2001: the break sound, and the grid of fragments the game makes from `broken`
        self.broken.push((x, y, z, id, meta));
        crate::sound::with(|e| crate::game::audio::block_break(e, id, x, y, z));
        self.target.1 = -1;
        if creative {
            // the creative server's tryMineBlock: beforeMinedByPlayer (a skull is marked, the piston behind a head goes),
            // then the removal; nothing drops
            w.creative_before_mined(x, y, z, id, meta);
            return w.set_block_with_metadata(x, y, z, 0, 0, 3);
        }
        let removed = w.player_mine_block_p(b, x, y, z);
        // the held item: canMineBlock decided before it wears; ItemStack.mineBlock; an emptied stack leaves the hand
        let held = b.inventory.items[sel].clone();
        let can = World::player_can_mine_with(held.as_ref(), id);
        if held.is_some() {
            w.held_item_mine_block(b, id);
            if b.inventory.items[sel].as_ref().is_some_and(|s| s.size == 0) {
                b.inventory.items[sel] = None;
            }
        }
        if removed && can {
            // afterMinedByPlayer: fatigue (not for an invulnerable player), then the drops
            w.player_after_mined(b, x, y, z, id, meta);
        }
        removed
    }

    /// `startMiningBlock(x, y, z, face)` (the click).
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        &mut self,
        w: &mut World,
        b: &mut PlayerEntity,
        creative: bool,
        x: i32,
        y: i32,
        z: i32,
        face: usize,
    ) {
        if creative {
            if !Self::extinguish_fire(w, x, y, z, face, true) {
                self.finish(w, b, creative, x, y, z);
            }
            self.cooldown = 5;
        } else if !self.is_mining || !self.is_mining_at(b, x, y, z) {
            // (the server: a block being mined is abandoned, the new one starts and puts out a fire beside it)
            Self::extinguish_fire(w, x, y, z, face, false);
            let id = w.get_block(x, y, z);
            if id > 0 && self.progress == 0.0 {
                w.player_start_mining(b, x, y, z);
            }
            if id > 0 && w.player_mining_speed(b, x, y, z) >= 1.0 {
                self.finish(w, b, creative, x, y, z);
            } else {
                self.is_mining = true;
                self.target = (x, y, z);
                self.tool = b
                    .inventory
                    .items
                    .get(b.selected_slot as usize)
                    .and_then(|s| s.clone());
                self.progress = 0.0;
                self.sound_timer = 0.0;
                let stage = self.stage();
                self.set_crack((x, y, z), stage);
            }
        }
    }

    /// `stopMiningBlock()`: the button is up, or the crosshair left the blocks.
    pub fn stop(&mut self) {
        self.is_mining = false;
        self.progress = 0.0;
        self.crack = None;
    }

    /// `tickBlockMining(x, y, z, face)`: one tick with the button down on a block.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        w: &mut World,
        b: &mut PlayerEntity,
        creative: bool,
        x: i32,
        y: i32,
        z: i32,
        face: usize,
    ) {
        if self.cooldown > 0 {
            self.cooldown -= 1;
        } else if creative {
            self.cooldown = 5;
            if !Self::extinguish_fire(w, x, y, z, face, true) {
                self.finish(w, b, creative, x, y, z);
            }
        } else if self.is_mining_at(b, x, y, z) {
            let id = w.get_block(x, y, z);
            if id == 0 {
                self.is_mining = false;
                return;
            }
            self.progress += w.player_mining_speed(b, x, y, z);
            if self.sound_timer % 4.0 == 0.0 {
                crate::sound::with(|e| crate::game::audio::mining_hit(e, id, x, y, z));
            }
            self.sound_timer += 1.0;
            if self.progress >= 1.0 {
                self.is_mining = false;
                self.finish(w, b, creative, x, y, z);
                self.progress = 0.0;
                self.sound_timer = 0.0;
                self.cooldown = 5;
            }
            let (t, stage) = (self.target, self.stage());
            self.set_crack(t, stage);
        } else {
            self.start(w, b, creative, x, y, z, face);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::chunk::Chunk;

    /// A world with a stone plateau (y 0..=63) around the origin chunk and a player standing on it.
    fn setup(floor: i32) -> (World, PlayerEntity) {
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = floor as u8;
                }
            }
        }
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        let mut b = w.new_server_player("t", (8, 64, 8), 0, 0);
        b.base.eye_height = 1.62;
        b.living.sends_sounds = false;
        b.base.on_ground = true;
        b.base.x = 8.5;
        b.base.y = 64.0 + 1.62;
        b.base.z = 8.5;
        (w, b)
    }

    /// Clicks and holds the button on the block (8, 63, 8) until it is gone: the number of ticks, the click's included.
    fn ticks_to_break(w: &mut World, b: &mut PlayerEntity) -> i32 {
        let mut m = Mining::default();
        let mut n = 0;
        while w.get_block(8, 63, 8) != 0 {
            n += 1;
            assert!(n < 1000, "never broke");
            if n == 1 {
                m.start(w, b, false, 8, 63, 8, 1);
            }
            m.tick(w, b, false, 8, 63, 8, 1);
        }
        n
    }

    /// The first tick count that reaches 1.0 when the speed is added each tick, in f32 like `miningProgress`.
    fn expected_ticks(speed: f32) -> i32 {
        let (mut p, mut n) = (0.0f32, 0);
        while p < 1.0 {
            p += speed;
            n += 1;
        }
        n
    }

    fn hold(b: &mut PlayerEntity, id: Option<i32>) {
        b.selected_slot = 0;
        b.inventory.items[0] = id.map(|i| ItemStack::new(i, 1, 0));
    }

    #[test]
    fn stone_by_hand_and_with_pickaxes() {
        for (tool, ticks, name) in [
            (None, 150, "hand"),
            (Some(270), 23, "wooden pickaxe"),
            (Some(257), 8, "iron pickaxe"),
        ] {
            let (mut w, mut b) = setup(1);
            hold(&mut b, tool);
            let speed = w.player_mining_speed(&b, 8, 63, 8);
            let n = ticks_to_break(&mut w, &mut b);
            assert_eq!(
                n,
                expected_ticks(speed),
                "{name}: {n} ticks for speed {speed}"
            );
            // the vanilla figures: stone is 7.5 s by hand (the hand cannot harvest it), 1.15 s with wood, 0.4 s with iron
            assert!((ticks..=ticks + 1).contains(&n), "{name}: {n} ticks");
            eprintln!("stone with {name}: speed {speed} -> {n} ticks");
        }
    }

    #[test]
    fn dirt_by_hand() {
        let (mut w, mut b) = setup(3);
        hold(&mut b, None);
        let speed = w.player_mining_speed(&b, 8, 63, 8);
        let n = ticks_to_break(&mut w, &mut b);
        assert_eq!(n, expected_ticks(speed));
        assert!((15..=16).contains(&n), "{n} ticks");
        eprintln!("dirt by hand: speed {speed} -> {n} ticks");
    }

    #[test]
    fn crack_stage_follows_the_progress() {
        let (mut w, mut b) = setup(1);
        hold(&mut b, Some(257));
        let mut m = Mining::default();
        m.start(&mut w, &mut b, false, 8, 63, 8, 1);
        assert_eq!(m.crack, None, "stage -1 at the start");
        m.tick(&mut w, &mut b, false, 8, 63, 8, 1);
        m.tick(&mut w, &mut b, false, 8, 63, 8, 1);
        // two ticks of 0.1333: 0.2667 -> (int)(2.667) - 1 = 1
        assert_eq!(m.crack, Some(((8, 63, 8), 1)));
        m.stop();
        assert_eq!(m.crack, None);
        assert_eq!(m.progress, 0.0);
    }

    /// P22: a creative break of a mob head or of a piston head drops nothing (`SkullBlock` and `PistonHeadBlock`
    /// `beforeMinedByPlayer`: the skull is marked, the piston behind the head is removed with no drop); the same breaks in
    /// survival drop the skull, and the piston (its base, extended) behind the head.
    #[test]
    fn creative_breaks_of_heads_drop_nothing() {
        let items = |w: &World| -> Vec<(i32, i32)> {
            w.entities()
                .filter_map(|e| match e {
                    mc_core::entity::Entity::Item(i) => Some((i.stack.id, i.stack.size)),
                    _ => None,
                })
                .collect()
        };
        for creative in [true, false] {
            // a mob head on the floor (metadata 1)
            let (mut w, mut b) = setup(1);
            hold(&mut b, None);
            w.set_block_with_metadata(8, 64, 8, 144, 1, 2);
            assert!(Mining::default().finish(&mut w, &mut b, creative, 8, 64, 8));
            assert_eq!(w.get_block(8, 64, 8), 0);
            let expect = if creative { vec![] } else { vec![(397, 1)] };
            assert_eq!(items(&w), expect, "a skull, creative {creative}");
            // a piston extended upwards (metadata 9) with its head on it (metadata 1)
            let (mut w, mut b) = setup(1);
            hold(&mut b, None);
            // a redstone block under the base first: the powered piston stays extended when it is placed
            w.set_block_with_metadata(8, 63, 10, 152, 0, 2);
            w.set_block_with_metadata(8, 64, 10, 33, 9, 2);
            w.set_block_with_metadata(8, 65, 10, 34, 1, 2);
            assert_eq!((w.get_block(8, 64, 10), w.get_block_metadata(8, 64, 10)), (33, 9), "placed, creative {creative}");
            // (the finish's result is false in the creative case, as vanilla's: the base's removal updates the head, which
            // removes itself, so the head's own removeBlock changes nothing and mineBlock returns false)
            Mining::default().finish(&mut w, &mut b, creative, 8, 65, 10);
            assert_eq!(w.get_block(8, 65, 10), 0, "the head is gone");
            assert_eq!(w.get_block(8, 64, 10), 0, "the piston behind it is gone, creative {creative}");
            let expect = if creative { vec![] } else { vec![(33, 1)] };
            assert_eq!(items(&w), expect, "a piston, creative {creative}");
        }
    }

    #[test]
    fn a_break_drops_and_wears_the_tool_and_waits_five_ticks() {
        let (mut w, mut b) = setup(1);
        hold(&mut b, Some(270));
        let n = ticks_to_break(&mut w, &mut b);
        assert!(n > 0);
        // the pickaxe lost one point of durability
        assert_eq!(b.inventory.items[0].as_ref().map(|s| s.metadata), Some(1));
        // cobblestone item entity
        let drops: Vec<_> = w
            .entities()
            .filter_map(|e| {
                if let mc_core::entity::Entity::Item(i) = e {
                    Some((i.stack.id, i.stack.size))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(drops, vec![(4, 1)]);
        // by hand, stone drops nothing (canMineBlock is false)
        let (mut w, mut b) = setup(1);
        hold(&mut b, None);
        ticks_to_break(&mut w, &mut b);
        assert_eq!(w.entities().count(), 0);
    }

    #[test]
    fn the_cooldown_after_a_break_is_five_ticks() {
        let (mut w, mut b) = setup(3);
        hold(&mut b, None);
        let mut m = Mining::default();
        m.start(&mut w, &mut b, false, 8, 63, 8, 1);
        loop {
            m.tick(&mut w, &mut b, false, 8, 63, 8, 1);
            if m.cooldown == 5 {
                break;
            }
        }
        assert_eq!(w.get_block(8, 63, 8), 0);
        for left in (0..5).rev() {
            m.tick(&mut w, &mut b, false, 8, 62, 8, 1);
            assert_eq!(m.cooldown, left);
            assert_eq!(w.get_block(8, 62, 8), 3, "still there during the cooldown");
        }
    }

    #[test]
    fn creative_breaks_at_once_and_every_five_ticks() {
        let (mut w, mut b) = setup(1);
        hold(&mut b, None);
        let mut m = Mining::default();
        m.start(&mut w, &mut b, true, 8, 63, 8, 1);
        assert_eq!(w.get_block(8, 63, 8), 0);
        // the click's own tick (handleMouseDown follows handleMouseClick in the same tick)
        m.tick(&mut w, &mut b, true, 8, 62, 8, 1);
        assert_eq!(w.get_block(8, 62, 8), 1);
        let mut broke_at = Vec::new();
        for t in 1..=11 {
            let before = w.get_block(8, 62, 8);
            m.tick(&mut w, &mut b, true, 8, 62, 8, 1);
            if before != 0 && w.get_block(8, 62, 8) == 0 {
                broke_at.push(t);
                w.set_block_with_metadata(8, 62, 8, 1, 0, 3);
            }
        }
        assert_eq!(broke_at, vec![5, 11]); // after a break the cooldown is 5 and counts from the next tick
                                           // creative: no drops
        assert_eq!(w.entities().count(), 0);
    }

    /// The fizz of a fire put out by a click: world event 1004 twice in creative (the client's own `instaMineBlock` first),
    /// once in survival (the server's broadcast only), and none when there is no fire beside the face.
    #[test]
    fn a_fire_put_out_makes_the_fizz_event() {
        let fizzes = |w: &World| w.entity_events.iter().filter(|e| matches!(e, EntityEvent::WorldEvent { event: 1004, x: 8, y: 64, z: 8, data: 0, .. })).count();
        // a stone plateau up to y 63; the fire is on it at y 64, and the click is on the stone's top face (face 1)
        let (mut w, _b) = setup(1);
        w.log_changes = true;
        w.set_block_with_metadata(8, 64, 8, 51, 0, 3);
        assert!(!Mining::extinguish_fire(&mut w, 8, 62, 8, 1, true), "the fire is not two cells up");
        assert_eq!(fizzes(&w), 0);
        assert!(Mining::extinguish_fire(&mut w, 8, 63, 8, 1, true));
        assert_eq!(fizzes(&w), 2, "creative: the local event and the server's");
        assert_eq!(w.get_block(8, 64, 8), 0);
        w.entity_events.clear();
        w.set_block_with_metadata(8, 64, 8, 51, 0, 3);
        assert!(Mining::extinguish_fire(&mut w, 8, 63, 8, 1, false));
        assert_eq!(fizzes(&w), 1, "survival: the server's broadcast alone");
    }
}
