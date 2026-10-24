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
    /// The network id of the player's own entity (the key of its crack in `marks`).
    pub own_id: i32,
    /// `WorldRenderer.miningProgress`: the cracks of every player's block being broken (this player's made at once, below; the
    /// others' by packet 55).
    pub marks: super::mining_progress::MiningProgress,
    /// The blocks finished here since the game last took them (x, y, z, id, metadata): the break effect (world event 2001).
    pub broken: Vec<(i32, i32, i32, i32, i32)>,
    /// `miningSoundTimer`: the hit sound plays on every 4th tick of the dig.
    sound_timer: f32,
    /// The hit sounds of the dig since the game last took them (`soundEngine.play(stepSound, ...)`): name, x, y, z, volume, pitch.
    #[cfg(test)]
    pub hits: Vec<(&'static str, f32, f32, f32, f32, f32)>,
}

impl Default for Interaction {
    fn default() -> Self {
        Self { target: (-1, -1, -1), tool: None, progress: 0.0, cooldown: 0, mining: false, selected: 0, own_id: 0, marks: Default::default(), broken: Vec::new(), sound_timer: 0.0, #[cfg(test)] hits: Vec::new() }
    }
}

fn face_offset(face: usize) -> (i32, i32, i32) {
    [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)][face.min(5)]
}

impl Interaction {
    /// The interaction manager of the player with the network id `own_id`.
    pub fn new(own_id: i32) -> Self {
        Self { own_id, ..Self::default() }
    }

    /// The dig state for the flight recorder: target, progress, cooldown, whether it is mining.
    pub fn flight_state(&self) -> String {
        format!("{} at {},{},{} progress {:.3} cooldown {} slot {}", if self.mining { "mining" } else { "idle" }, self.target.0, self.target.1, self.target.2, self.progress, self.cooldown, self.selected)
    }

    /// SNDAUDIT trace (`dig=` of the `[p86]` line): `miningProgress`, `miningSoundTimer`, `miningCooldown`, `isMiningBlock` and the target cell, as the
    /// original's `SceneShot` reads them.
    pub fn dig_trace(&self) -> String {
        format!("{:?},{:?},{},{},{},{},{}", self.progress, self.sound_timer, self.cooldown, self.mining, self.target.0, self.target.1, self.target.2)
    }

    /// `world.updateBlockMiningProgress(player.networkId, x, y, z, stage)`.
    fn set_crack(&mut self, pos: (i32, i32, i32), stage: i32) {
        self.marks.update(self.own_id, pos, stage);
    }

    #[cfg(test)]
    /// The crack of this player's own block, as (block, stage).
    pub fn crack(&self) -> Option<((i32, i32, i32), i32)> {
        self.marks.of(self.own_id)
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

    fn held(b: &PlayerEntity) -> Option<&ItemStack> {
        b.inventory.items.get(b.selected_slot as usize).and_then(|s| s.as_ref())
    }

    /// `attackEntity(player, target)`: the slot the server must know, then the attack packet (the local `player.attack` is
    /// [`Entities::predict_attack`](super::entities::Entities::predict_attack), run by the game with the body; the swing is the caller's).
    pub fn attack_entity(&mut self, net: &mut Remote, slot: i32, target: i32) {
        self.update_slot(net, slot);
        net.send_interact_entity(target, 1);
    }

    /// `interactEntity(player, target)`: the slot, then the interact packet. (`player.interact(target)` on the client's own copy is
    /// [`Entities::predict_interact`](super::entities::Entities::predict_interact), run by the game with the body that holds the inventory.)
    pub fn interact_entity(&mut self, net: &mut Remote, slot: i32, target: i32) {
        self.update_slot(net, slot);
        net.send_interact_entity(target, 0);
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
    fn finish(&mut self, world: &mut World, b: &mut PlayerEntity, creative: bool, x: i32, y: i32, z: i32) -> bool {
        if creative && Self::held(b).is_some_and(|s| SWORDS.contains(&s.id)) {
            return false;
        }
        let id = world.chunk(x >> 4, z >> 4).map_or(0, |c| c.get_block(x & 15, y, z & 15));
        if id == 0 {
            return false;
        }
        let meta = world.chunk(x >> 4, z >> 4).map_or(0, |c| c.get_metadata(x & 15, y, z & 15));
        // `onPlayerDestroyBlock`: `world.doEvent(2001, ...)` on this side (the server's own goes to the others)
        self.broken.push((x, y, z, id, meta));
        crate::flight::event("dig", format_args!("finish {x},{y},{z} block {id}/{meta} removed here at once"));
        crate::sound::with(|e| crate::game::audio::block_break(e, id, x, y, z));
        chunks::set_block(world, x, y, z, 0, 0);
        self.target.1 = -1;
        // `if (!creative) { stack.mineBlock(world, block, x, y, z, player); if (stack.size == 0) player.clearItemInHand(); }`: the held tool wears
        // on this side as well (the server's slot update overwrites it), and a tool that breaks plays `random.break` (`LivingEntity.onBrokenItem`
        // -> `InputClientPlayerEntity.playSound`: heard here, the server's own goes to the others only)
        if !creative && Self::held(b).is_some() {
            world.held_item_mine_block(b, id);
            let sel = b.selected_slot as usize;
            if b.inventory.items[sel].as_ref().is_some_and(|s| s.size == 0) {
                b.inventory.items[sel] = None;
            }
        }
        true
    }

    /// `startMiningBlock(x, y, z, face)` (the click).
    #[allow(clippy::too_many_arguments)]
    pub fn start(&mut self, net: &mut Remote, world: &mut World, b: &mut PlayerEntity, creative: bool, x: i32, y: i32, z: i32, face: usize) {
        crate::flight::event("dig", format_args!("start {x},{y},{z} face {face} creative {creative} (was {})", self.flight_state()));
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
            if id > 0 && self.progress == 0.0 {
                // `Block.BY_ID[id].startMining(world, x, y, z, player)` on the client's own world: redstone ore sparks, a dragon egg's trail
                world.client_block_touched(x, y, z);
            }
            if id > 0 && world.client_player_mining_speed(b, x, y, z) >= 1.0 {
                self.finish(world, b, creative, x, y, z);
            } else {
                self.mining = true;
                self.target = (x, y, z);
                self.tool = Self::held(b).cloned();
                self.progress = 0.0;
                self.sound_timer = 0.0;
                let stage = self.stage();
                self.set_crack((x, y, z), stage);
            }
        }
    }

    /// `stopMiningBlock()`.
    pub fn stop(&mut self, net: &mut Remote) {
        if self.mining {
            crate::flight::event("dig", format_args!("stop ({})", self.flight_state()));
        }
        if self.mining {
            net.send_dig(1, self.target.0, self.target.1, self.target.2, -1);
        }
        self.mining = false;
        self.progress = 0.0;
        let t = self.target;
        self.set_crack(t, -1);
    }

    /// `tickBlockMining(x, y, z, face)`: one tick with the button down on a block.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(&mut self, net: &mut Remote, world: &mut World, b: &mut PlayerEntity, creative: bool, x: i32, y: i32, z: i32, face: usize) {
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
            self.progress += world.client_player_mining_speed(b, x, y, z);
            // `if (miningSoundTimer % 4.0F == 0.0F) soundEngine.play(stepSound, x + 0.5F, ..., (volume + 1) / 8, pitch * 0.5)`
            if self.sound_timer % 4.0f32 == 0.0f32 {
                if let Some(blk) = mc_core::block::by_id(id) {
                    let s = &blk.sounds;
                    let hit = (s.step_sound, x as f32 + 0.5f32, y as f32 + 0.5f32, z as f32 + 0.5f32, (s.volume + 1.0f32) / 8.0f32, s.pitch * 0.5f32);
                    // (played at once, as `tickBlockMining` does: the block's break sound comes after it in the same call)
                    crate::sound::with(|e| e.play(hit.0, hit.1, hit.2, hit.3, hit.4, hit.5));
                    #[cfg(test)]
                    self.hits.push(hit);
                }
            }
            self.sound_timer += 1.0f32;
            if self.progress >= 1.0 {
                self.mining = false;
                net.send_dig(2, x, y, z, face as i32);
                self.finish(world, b, creative, x, y, z);
                self.progress = 0.0;
                self.sound_timer = 0.0;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net_client::{conn::Connection, Settings};
    use mc_core::chunk::Chunk;
    use mc_net::In;
    use std::io::Read;
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    /// A `Remote` over a loopback socket and the server's end of it.
    fn remote() -> (Remote, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let conn = Connection::open("127.0.0.1", port).unwrap();
        let (peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let settings = Settings { language: "en_US".into(), view_distance: 8, chat_visibility: 0, chat_colors: true, difficulty: 1, show_cape: true, skin: None };
        (Remote::new(conn, "127.0.0.1", port as i32, "tester", settings), peer)
    }

    /// The packets the server's end received: `id: fields` (`Packet.dump`), the handshake first.
    fn received(net: &mut Remote, peer: &mut TcpStream) -> Vec<String> {
        net.flush();
        let mut bytes = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            match peer.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => bytes.extend_from_slice(&buf[..n]),
                Err(_) => break,
            }
        }
        let mut out = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            let id = bytes[at];
            let mut p = mc_net::create(id).expect("a known packet");
            let mut r = In::new(&bytes[at + 1..]);
            p.read(&mut r).expect("a whole packet");
            let used = bytes.len() - at - 1 - r.remaining();
            out.push(format!("{id}: {}", p.dump()));
            at += 1 + used;
        }
        out
    }

    /// A stone floor (y 0..=63) with leaves on top at (8, 64, 8) and a player standing next to it.
    fn setup() -> (World, PlayerEntity) {
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 128];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = 1;
                }
            }
        }
        blocks[8 << 11 | 8 << 7 | 64] = 18;
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
            }
        }
        let mut b = w.new_server_player("t", (6, 64, 8), 0, 0);
        b.base.eye_height = 1.62;
        b.living.sends_sounds = false;
        b.base.on_ground = true;
        b.base.x = 6.5;
        b.base.y = 64.0 + 1.62;
        b.base.z = 8.5;
        (w, b)
    }

    /// `ClientPlayerInteractionManager.startMiningBlock` (survival, no progress yet) calls `Block.startMining` on the client's world: redstone ore
    /// sparks (five `reddust` of its six faces) and lights; hitting it on goes on without it, and a creative click does not call it at all.
    #[test]
    fn hitting_redstone_ore_sparks_and_lights_it_once() {
        let (mut net, _peer) = remote();
        let (mut w, mut b) = setup();
        w.is_multiplayer = true;
        w.set_block_with_metadata(8, 65, 8, 73, 0, 3);
        let mut inter = Interaction::default();
        inter.start(&mut net, &mut w, &mut b, false, 8, 65, 8, 4);
        assert_eq!(w.get_block(8, 65, 8), 74, "the ore lights on the click");
        assert_eq!(w.client_particles.iter().filter(|p| p.name == "reddust").count(), 5, "{:?}", w.client_particles);
        w.client_particles.clear();
        inter.start(&mut net, &mut w, &mut b, false, 8, 65, 8, 4);
        assert!(w.client_particles.is_empty(), "the same block still being dug: no new start");
        // a creative click breaks it without `startMining`
        let mut w2 = setup().0;
        w2.is_multiplayer = true;
        w2.set_block_with_metadata(8, 65, 8, 73, 0, 3);
        let mut inter = Interaction::default();
        inter.start(&mut net, &mut w2, &mut b, true, 8, 65, 8, 4);
        assert!(w2.client_particles.is_empty());
    }

    #[test]
    fn a_creative_click_sends_the_dig_and_removes_the_block_here() {
        let (mut net, mut peer) = remote();
        let (mut w, mut b) = setup();
        let mut inter = Interaction::default();
        inter.start(&mut net, &mut w, &mut b, true, 8, 64, 8, 4);
        let got = received(&mut net, &mut peer);
        assert!(got[0].starts_with("2:"), "the handshake first: {got:?}");
        assert_eq!(got.len(), 2, "{got:?}");
        assert!(got[1] == "14: x=8;y=64;z=8;face=4;action=0;", "{got:?}");
        assert_eq!(w.get_block(8, 64, 8), 0, "the block goes at once on this side");
    }

    #[test]
    fn a_survival_dig_sends_start_then_finish_when_the_progress_is_full() {
        let (mut net, mut peer) = remote();
        let (mut w, mut b) = setup();
        let mut inter = Interaction::default();
        inter.start(&mut net, &mut w, &mut b, false, 8, 64, 8, 4);
        let mut ticks = 0;
        while w.get_block(8, 64, 8) != 0 {
            ticks += 1;
            assert!(ticks < 200, "never broke");
            inter.tick(&mut net, &mut w, &mut b, false, 8, 64, 8, 4);
        }
        let got = received(&mut net, &mut peer);
        let digs: Vec<&String> = got.iter().filter(|g| g.starts_with("14: ")).collect();
        assert_eq!(digs.len(), 2, "{got:?}");
        assert_eq!(digs[0], "14: x=8;y=64;z=8;face=4;action=0;");
        assert_eq!(digs[1], "14: x=8;y=64;z=8;face=4;action=2;");
    }

    /// P7-5b: `tickBlockMining` plays the block's step sound at (volume + 1) / 8, pitch * 0.5 on every 4th tick of the dig (the timer is
    /// checked before it is incremented, so the first tick after the click is one), and starts again after a finished block.
    #[test]
    fn a_dig_plays_the_hit_sound_every_fourth_tick() {
        let (mut net, _peer) = remote();
        let (mut w, mut b) = setup();
        let mut inter = Interaction::default();
        inter.start(&mut net, &mut w, &mut b, false, 8, 64, 8, 4);
        assert!(inter.hits.is_empty(), "the click itself plays nothing");
        let mut at = Vec::new();
        for t in 0..200 {
            if w.get_block(8, 64, 8) == 0 {
                break;
            }
            inter.tick(&mut net, &mut w, &mut b, false, 8, 64, 8, 4);
            if !inter.hits.is_empty() {
                at.push(t);
            }
            for h in inter.hits.drain(..) {
                assert_eq!(h, ("step.grass", 8.5, 64.5, 8.5, 0.25, 0.5));
            }
        }
        assert!(at.len() >= 2 && at[0] == 0 && at.windows(2).all(|p| p[1] - p[0] == 4), "{at:?}");
    }

    /// SNDAUDIT: the dig's hit sound is made inside `tickBlockMining`, before the block's break sound of the very same call (it used to be queued
    /// for the frame and came after it).
    #[test]
    fn the_hit_sound_comes_before_the_break_sound_of_the_same_tick() {
        crate::sound::install_test_engine_with(&["step/grass1.ogg", "dig/grass1.ogg"]);
        let (mut net, _peer) = remote();
        let (mut w, mut b) = setup();
        let mut inter = Interaction::default();
        inter.start(&mut net, &mut w, &mut b, false, 8, 64, 8, 4);
        // the tick that finishes the block is also a tick of the hit sound (the timer stands at a multiple of 4)
        inter.progress = 0.999;
        inter.sound_timer = 8.0;
        inter.tick(&mut net, &mut w, &mut b, false, 8, 64, 8, 4);
        assert_eq!(w.get_block(8, 64, 8), 0, "the block broke");
        assert_eq!(crate::sound::test_played_names(), ["step.grass", "dig.grass"]);
    }

    #[test]
    fn letting_go_aborts_the_dig_on_the_server() {
        let (mut net, mut peer) = remote();
        let (mut w, mut b) = setup();
        let mut inter = Interaction::default();
        inter.start(&mut net, &mut w, &mut b, false, 8, 63, 8, 1);
        inter.tick(&mut net, &mut w, &mut b, false, 8, 63, 8, 1);
        inter.stop(&mut net);
        let got = received(&mut net, &mut peer);
        let digs: Vec<&String> = got.iter().filter(|g| g.starts_with("14: ")).collect();
        assert_eq!(digs.len(), 2, "{got:?}");
        assert_eq!(digs[0], "14: x=8;y=63;z=8;face=1;action=0;");
        // (the abort carries face -1, an unsigned byte on the wire: `stopMiningBlock`)
        assert_eq!(digs[1], "14: x=8;y=63;z=8;face=255;action=1;");
    }

    /// A plateau of `floor` (y 0..=63) round the origin chunk and a player standing on it (`mining.rs`' sandbox tests had this set-up).
    fn plateau(floor: u8) -> (World, PlayerEntity) {
        let mut w = World::new(true);
        let mut blocks = vec![0u8; 16 * 16 * 256];
        for bx in 0..16 {
            for bz in 0..16 {
                for y in 0..64 {
                    blocks[bx << 11 | bz << 7 | y] = floor;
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

    fn hold(b: &mut PlayerEntity, id: Option<i32>) {
        b.selected_slot = 0;
        b.inventory.items[0] = id.map(|i| ItemStack::new(i, 1, 0));
    }

    /// Clicks and holds the button on the block (8, 63, 8) until it is gone: the number of ticks, the click's included.
    fn ticks_to_break(net: &mut Remote, w: &mut World, b: &mut PlayerEntity) -> i32 {
        let mut inter = Interaction::default();
        let mut n = 0;
        while w.get_block(8, 63, 8) != 0 {
            n += 1;
            assert!(n < 1000, "never broke");
            if n == 1 {
                inter.start(net, w, b, false, 8, 63, 8, 1);
            }
            inter.tick(net, w, b, false, 8, 63, 8, 1);
        }
        n
    }

    /// The vanilla figures: stone is 7.5 s by hand (the hand cannot harvest it), 1.15 s with a wooden pickaxe and 0.4 s with an iron one;
    /// dirt by hand 0.75 s (moved from the sandbox's `mining.rs`; `mc-server`'s `singleplayer_migrated::mining_figures` has the speeds).
    #[test]
    fn stone_and_dirt_take_the_vanilla_ticks() {
        for (floor, tool, ticks, name) in [(1u8, None, 150, "stone by hand"), (1, Some(270), 23, "stone, wooden pickaxe"), (1, Some(257), 8, "stone, iron pickaxe"), (3, None, 15, "dirt by hand")] {
            let (mut net, _peer) = remote();
            let (mut w, mut b) = plateau(floor);
            hold(&mut b, tool);
            let n = ticks_to_break(&mut net, &mut w, &mut b);
            assert!((ticks..=ticks + 1).contains(&n), "{name}: {n} ticks");
        }
    }

    /// P7-5c: `finishMiningBlock` wears the held tool on this side (the server's slot update overwrites it); a tool that breaks plays
    /// `random.break` at 0.8 here (`InputClientPlayerEntity.playSound`; the server's own sound goes to the others) and leaves the hand.
    #[test]
    fn a_tool_that_breaks_on_a_dig_is_heard_by_its_own_player() {
        let (mut net, _peer) = remote();
        let (mut w, mut b) = plateau(3);
        w.log_sounds = true;
        hold(&mut b, Some(270));
        // one point of wear left: the wooden pickaxe (59 uses) takes its last
        b.inventory.items[0].as_mut().unwrap().metadata = 59;
        let n = ticks_to_break(&mut net, &mut w, &mut b);
        assert!(n > 1);
        let breaks: Vec<_> = w
            .heard
            .iter()
            .filter_map(|e| match e {
                mc_core::world::EntityEvent::Sound { name: "random.break", volume, pitch, .. } => Some((*volume, *pitch)),
                _ => None,
            })
            .collect();
        assert_eq!(breaks.len(), 1, "{:?}", w.heard);
        assert_eq!(breaks[0].0, 0.8);
        assert!((0.8..1.2).contains(&breaks[0].1), "{breaks:?}");
        assert!(b.inventory.items[0].is_none(), "the broken tool leaves the hand");
        // a tool with wear to spare only wears
        let (mut w, mut b) = plateau(3);
        w.log_sounds = true;
        hold(&mut b, Some(270));
        ticks_to_break(&mut net, &mut w, &mut b);
        assert_eq!(b.inventory.items[0].as_ref().map(|s| s.metadata), Some(1));
        assert!(!w.heard.iter().any(|e| matches!(e, mc_core::world::EntityEvent::Sound { name: "random.break", .. })));
    }

    #[test]
    fn the_crack_stage_follows_the_progress() {
        let (mut net, _peer) = remote();
        let (mut w, mut b) = plateau(1);
        hold(&mut b, Some(257));
        let mut m = Interaction::default();
        m.start(&mut net, &mut w, &mut b, false, 8, 63, 8, 1);
        assert_eq!(m.crack(), None, "stage -1 at the start");
        m.tick(&mut net, &mut w, &mut b, false, 8, 63, 8, 1);
        m.tick(&mut net, &mut w, &mut b, false, 8, 63, 8, 1);
        // two ticks of 0.1333: 0.2667 -> (int)(2.667) - 1 = 1
        assert_eq!(m.crack(), Some(((8, 63, 8), 1)));
        m.stop(&mut net);
        assert_eq!(m.crack(), None);
        assert_eq!(m.progress, 0.0);
    }

    #[test]
    fn the_cooldown_after_a_break_is_five_ticks() {
        let (mut net, _peer) = remote();
        let (mut w, mut b) = plateau(3);
        hold(&mut b, None);
        let mut m = Interaction::default();
        m.start(&mut net, &mut w, &mut b, false, 8, 63, 8, 1);
        loop {
            m.tick(&mut net, &mut w, &mut b, false, 8, 63, 8, 1);
            if m.cooldown == 5 {
                break;
            }
        }
        assert_eq!(w.get_block(8, 63, 8), 0);
        for left in (0..5).rev() {
            m.tick(&mut net, &mut w, &mut b, false, 8, 62, 8, 1);
            assert_eq!(m.cooldown, left);
            assert_eq!(w.get_block(8, 62, 8), 3, "still there during the cooldown");
        }
    }

    /// An instant block (tall grass) sets no cooldown: the button held after the click goes on with the next block every tick, one per tick, and the hold
    /// of the click's own tick works on the crosshair the tick began with (the block the click broke: air by now, which `tickBlockMining` starts mining).
    /// The whole tick, with the pick before the click and the hold before the player's update, is `tools/scripts/check_dig_hold.py` against the original.
    #[test]
    fn instant_blocks_go_one_per_tick_while_the_button_is_held() {
        let (mut net, _peer) = remote();
        let (mut w, mut b) = plateau(2);
        hold(&mut b, None);
        for x in 8..=11 {
            chunks::set_block(&mut w, x, 63, 8, 31, 1);
        }
        let gone = |w: &mut World| (8..=11).map(|x| u8::from(w.get_block(x, 63, 8) == 0)).collect::<Vec<_>>();
        let mut m = Interaction::default();
        // the tick of the click: the click breaks the crosshair's block; the hold is on the same crosshair, now air
        m.start(&mut net, &mut w, &mut b, false, 8, 63, 8, 1);
        m.tick(&mut net, &mut w, &mut b, false, 8, 63, 8, 1);
        assert_eq!(gone(&mut w), vec![1, 0, 0, 0]);
        assert_eq!(m.cooldown, 0, "no cooldown after an instant break");
        // the next ticks: the pick finds the next block each time
        for (tick, x) in (9..=11).enumerate() {
            m.tick(&mut net, &mut w, &mut b, false, x, 63, 8, 1);
            let mut want = vec![1; 2 + tick];
            want.resize(4, 0);
            assert_eq!(gone(&mut w), want, "tick {}", tick + 2);
            assert_eq!(m.cooldown, 0);
        }
    }

    #[test]
    fn creative_breaks_at_once_and_every_five_ticks() {
        let (mut net, _peer) = remote();
        let (mut w, mut b) = plateau(1);
        hold(&mut b, None);
        let mut m = Interaction::default();
        m.start(&mut net, &mut w, &mut b, true, 8, 63, 8, 1);
        assert_eq!(w.get_block(8, 63, 8), 0);
        // the click's own tick (handleMouseDown follows handleMouseClick in the same tick)
        m.tick(&mut net, &mut w, &mut b, true, 8, 62, 8, 1);
        assert_eq!(w.get_block(8, 62, 8), 1);
        let mut broke_at = Vec::new();
        for t in 1..=11 {
            let before = w.get_block(8, 62, 8);
            m.tick(&mut net, &mut w, &mut b, true, 8, 62, 8, 1);
            if before != 0 && w.get_block(8, 62, 8) == 0 {
                broke_at.push(t);
                w.set_block_with_metadata(8, 62, 8, 1, 0, 3);
            }
        }
        assert_eq!(broke_at, vec![5, 11]); // after a break the cooldown is 5 and counts from the next tick
    }

    #[test]
    fn placing_sends_the_slot_then_the_use_with_the_stack_and_the_cursor() {
        let (mut net, mut peer) = remote();
        let mut inter = Interaction::default();
        let held = Some(ItemStack::new(4, 12, 0));
        inter.use_block(&mut net, 3, &held, 8, 63, 8, 1, (0.25, 1.0, 0.75));
        // the same slot again: no second slot packet
        inter.use_block(&mut net, 3, &held, 8, 63, 8, 1, (0.25, 1.0, 0.75));
        let got = received(&mut net, &mut peer);
        let after: Vec<&String> = got.iter().skip(1).collect();
        assert_eq!(after.len(), 3, "{got:?}");
        assert_eq!(after[0], "16: slot=3;");
        // the block clicked, the stack held (id 4, 12 of it, damage 0) and where on the face (0.25, 1.0, 0.75 as float bits)
        assert_eq!(after[1], "15: x=8;y=63;z=8;face=1;itemInHand=item(4,12,0,-);faceX=f3e800000;faceY=f3f800000;faceZ=f3f400000;");
        assert_eq!(after[2], after[1]);
    }

    #[test]
    fn an_item_used_in_the_air_is_the_minus_one_position_and_face_255() {
        let (mut net, mut peer) = remote();
        let mut inter = Interaction::default();
        inter.use_item(&mut net, 0, &Some(ItemStack::new(261, 1, 0)));
        let got = received(&mut net, &mut peer);
        let u = got.iter().find(|g| g.starts_with("15: ")).expect("the use");
        // (-1, -1, -1 and face 255: the y goes out as an unsigned byte)
        assert_eq!(u, "15: x=-1;y=255;z=-1;face=255;itemInHand=item(261,1,0,-);faceX=f00000000;faceY=f00000000;faceZ=f00000000;");
        inter.stop_using(&mut net, 0);
        let got = received(&mut net, &mut peer);
        assert!(got.iter().any(|g| g == "14: x=0;y=0;z=0;face=255;action=5;"), "{got:?}");
    }

    /// The click on a mooshroom (`interactEntity`): the slot and the interact packet go out (the client's own run of `interact` is
    /// `predict_interact`, tested in `predict.rs`).
    #[test]
    fn interacting_with_a_mooshroom_sends_the_slot_and_the_interact_packet() {
        let (mut net, mut peer) = remote();
        let mut inter = Interaction::default();
        assert!(net.entities.add_mob(7, 96, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
        inter.interact_entity(&mut net, 4, 7);
        inter.interact_entity(&mut net, 4, 7);
        inter.interact_entity(&mut net, 3, 7);
        let got = received(&mut net, &mut peer);
        assert_eq!(got.iter().filter(|g| g.starts_with("7: ")).count(), 3, "{got:?}");
        assert!(got.iter().any(|g| g == "16: slot=3;"), "{got:?}");
        assert!(net.entities.map.contains_key(&7), "the packet alone removes nothing");
    }
    /// The plateau with still water (9) over it from y 64 to 69: the player's eyes (y + 0.12) are in the water.
    fn pool(floor: u8) -> (World, PlayerEntity) {
        let (mut w, b) = plateau(floor);
        for y in 64..70 {
            for x in 0..16 {
                for z in 0..16 {
                    chunks::set_block(&mut w, x, y, z, 9, 0);
                }
            }
        }
        (w, b)
    }

    /// The speed of the stone block under the player, as the client's player computes it.
    fn speed(w: &mut World, b: &PlayerEntity) -> f32 {
        w.client_player_mining_speed(b, 8, 63, 8)
    }

    fn near(a: f32, b: f32, what: &str) {
        assert!((a - b).abs() <= b.abs() * 1e-5, "{what}: {a} vs {b}");
    }

    fn enchant(s: &mut ItemStack, id: i32, level: i32) {
        mc_core::enchant::add_enchantment(s, id, level);
    }

    /// P7-3: mining under water. The client's `y` is at the eyes and `getEyeHeight()` is 0.12F: the water test is `y + 0.12`.
    /// Applying the server's rule (`y` at the feet, 1.62) to the client's body looked 3.24 blocks over the feet and never found
    /// the water: the client dug five times too fast and finished first.
    #[test]
    fn mining_speed_cases_water_air_ground_aqua_affinity_efficiency() {
        let (mut w, mut b) = plateau(1);
        hold(&mut b, Some(257));
        let air = speed(&mut w, &b);
        // not on the ground: a fifth
        b.base.on_ground = false;
        near(speed(&mut w, &b), air / 5.0f32, "");
        b.base.on_ground = true;
        // under water
        let (mut w, mut b) = pool(1);
        hold(&mut b, Some(257));
        near(speed(&mut w, &b), air / 5.0f32, "on the ground in water");
        b.base.on_ground = false;
        near(speed(&mut w, &b), air / 5.0f32 / 5.0f32, "swimming");
        b.base.on_ground = true;
        // the eyes over the surface: dry
        b.base.y = 70.0 + 1.62;
        near(speed(&mut w, &b), air, "head out of the water");
        b.base.y = 64.0 + 1.62;
        // aqua affinity on a worn helmet
        let mut helmet = ItemStack::new(298, 1, 0);
        enchant(&mut helmet, 6, 1);
        b.inventory.armor[3] = Some(helmet);
        near(speed(&mut w, &b), air, "aqua affinity");
        b.inventory.armor[3] = None;
        // efficiency III on the pickaxe
        let mut pick = ItemStack::new(257, 1, 0);
        enchant(&mut pick, 32, 3);
        b.inventory.items[0] = Some(pick.clone());
        let (mut dry, mut db) = plateau(1);
        db.inventory.items[0] = Some(pick);
        db.selected_slot = 0;
        let eff_air = speed(&mut dry, &db);
        assert!(eff_air > air * 2.0, "{eff_air} {air}");
        near(speed(&mut w, &b), eff_air / 5.0f32, "efficiency under water");
    }

    /// The client and the server agree on the speed of a swimmer (the server's player has `y` at the feet, `getEyeHeight()` 1.62).
    #[test]
    fn the_client_and_the_server_agree_under_water() {
        let (mut w, mut b) = pool(1);
        hold(&mut b, Some(257));
        let client = speed(&mut w, &b);
        let mut server = b.clone();
        server.base.y -= 1.62;
        server.base.eye_height = 0.0;
        assert_eq!(w.player_mining_speed(&server, 8, 63, 8), client);
    }

    /// P7-3: the dig takes as many ticks under water as the server counts (5 times the air's), not the air's.
    #[test]
    fn a_dig_under_water_takes_five_times_the_ticks() {
        let (mut net, _peer) = remote();
        let (mut w, mut b) = plateau(1);
        hold(&mut b, Some(257));
        let dry = ticks_to_break(&mut net, &mut w, &mut b);
        let (mut w, mut b) = pool(1);
        hold(&mut b, Some(257));
        let wet = ticks_to_break(&mut net, &mut w, &mut b);
        assert!(wet >= dry * 5 - 4, "{dry} dry, {wet} wet");
    }

    /// P7-4: the own crack is in the progress map with the other players' (packet 55), each under its entity id.
    #[test]
    fn the_own_crack_is_in_the_progress_map_with_the_others() {
        let (mut net, _peer) = remote();
        let (mut w, mut b) = plateau(1);
        hold(&mut b, Some(257));
        let mut m = Interaction::new(5);
        m.marks.update(9, (1, 63, 1), 3);
        m.start(&mut net, &mut w, &mut b, false, 8, 63, 8, 1);
        m.tick(&mut net, &mut w, &mut b, false, 8, 63, 8, 1);
        m.tick(&mut net, &mut w, &mut b, false, 8, 63, 8, 1);
        assert_eq!(m.marks.of(5), Some(((8, 63, 8), 1)));
        assert_eq!(m.marks.of(9), Some(((1, 63, 1), 3)));
        m.stop(&mut net);
        assert_eq!(m.marks.of(5), None);
        assert_eq!(m.marks.of(9), Some(((1, 63, 1), 3)), "the other player's crack stays");
    }
}
