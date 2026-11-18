//! GP-3 C8: parallel entity prepare (`entity_parallel`, `docs/extensions/perf/ROADMAP.md` C8, `docs/decisions/pending/gp3-c8.md`).
//!
//! The entities of a frame cost the frame's thread about 6 us each (the renderer's pose and GL calls, the shadow, the model walk's ops) and about
//! 3 us more for the culling verdict. The renderer of a plain mob reads nothing the other entities change and its commands go to the emulator's
//! queue, so a worker thread can make them: it runs the very same renderer code ([`crate::entity_render::render_entity_ec`]) with a recording
//! context ([`Ec::Side`]) while the emulator records the commands the thread makes into a [`render_vk::emu::thread::SideRec`] (`Emu::side_begin`)
//! instead of queueing them. The frame's thread queues each recording in the order the entities are drawn ([`Frame::flush`], `Emu::side_replay`),
//! doing at the recorded places what only it can: binding a texture (it may load it) and the flight recorder's record. The emulator's worker then
//! sees the same commands in the same order as if the frame's thread had made them, so the frame is the same bytes.
//!
//! What goes to a worker is what [`eligible`] says: the entities `occlusion::skip_safe` allows (a renderer that sets every pose from the entity and
//! leaves nothing a later draw reads: the models a worker poses are its own, and a draw that is not made on the frame's thread changes nothing
//! the next one sees), of the mob kinds whose renderer uses nothing of the game but textures, the shadow's world reads and the light. Everything
//! else, and every entity a worker could not finish (a mesh it would have to compile, an unusual state), is drawn by the frame's thread as before,
//! in its place. What stays on the frame's thread always: the culling verdicts (their proof budget and memo make the answer depend on the order
//! they are asked in), the light at the entity (the dynamic lights' frame state), the flight recorder, the texture binds and the replay.

// (without the Vulkan renderer there is no emulator queue to record for: only the switch and the eligibility rule are compiled, unused)
#![cfg_attr(not(feature = "vulkan"), allow(dead_code))]

use render_gl::Tesselator;

use crate::entity_render::PlayerLook;
use crate::Ctx;

/// The places of a recording where the frame's thread acts (the low byte of a mark; the rest is an index into [`SideCtx`]'s lists).
pub const MARK_BIND: u32 = 1;
pub const MARK_FLIGHT: u32 = 2;
/// The item a mob holds (`equipment_render::mob_item_in_hand`) and a block a mob wears as a helmet (`item_in_hand`), drawn by the frame's thread.
pub const MARK_MOB_ITEM: u32 = 3;
pub const MARK_ITEM: u32 = 4;

/// What a worker thread's renderer uses in place of the game's [`Ctx`]: its own tesselator (the entity shadows), and the things it asks the
/// frame's thread to do at a place of its recording.
#[derive(Default)]
pub struct SideCtx {
    pub tess: Tesselator,
    /// The texture paths of the binds noted so far ([`MARK_BIND`]).
    pub strs: Vec<String>,
    /// The values the frame's thread needs at a mark ([`MARK_FLIGHT`]: the entity's light level).
    pub vals: Vec<i32>,
    /// The items it draws at a mark ([`MARK_MOB_ITEM`], [`MARK_ITEM`]).
    pub items: Vec<mc_core::item::ItemStack>,
}

/// The context an entity's renderer draws with: the game's, or a worker thread's recording.
pub enum Ec<'a> {
    Main(&'a mut Ctx),
    Side(&'a mut SideCtx),
}

/// The frame's thread is asked to act at this place of the recording.
fn side_mark(what: u32) {
    #[cfg(feature = "vulkan")]
    crate::vk_entity_sink::side_mark(what);
    #[cfg(not(feature = "vulkan"))]
    let _ = what;
}

/// A worker's renderer needs something only the frame's thread has: its recording is useless, the entity is drawn there.
#[cold]
#[track_caller]
pub fn side_abort() -> ! {
    #[cfg(feature = "vulkan")]
    render_vk::emu::thread::side_abort(std::panic::Location::caller());
    #[cfg(not(feature = "vulkan"))]
    unreachable!("an entity renderer ran on a recording context without the Vulkan renderer")
}

impl Ec<'_> {
    /// `Ctx::bind`: on a worker, the frame's thread binds the texture at this place of the recording.
    pub fn bind(&mut self, path: &str) {
        match self {
            Ec::Main(c) => c.bind(path),
            Ec::Side(s) => {
                let i = s.strs.len() as u32;
                s.strs.push(path.to_owned());
                side_mark(MARK_BIND | i << 8);
            }
        }
    }

    pub fn tess(&mut self) -> &mut Tesselator {
        match self {
            Ec::Main(c) => &mut c.tess,
            Ec::Side(s) => &mut s.tess,
        }
    }

    /// `Ctx::look`: the player being drawn (a worker draws none).
    pub fn look(&self) -> Option<PlayerLook> {
        match self {
            Ec::Main(c) => c.look,
            Ec::Side(_) => None,
        }
    }

    /// The whole game context, for the code that needs more than textures and a tesselator; a worker has none: its recording stops.
    #[track_caller]
    pub fn full(&mut self) -> &mut Ctx {
        match self {
            Ec::Main(c) => c,
            Ec::Side(_) => side_abort(),
        }
    }

    /// `equipment_render::mob_item_in_hand`: on a worker, the frame's thread draws the item at this place of the recording (it needs the game's atlas).
    pub fn mob_item_in_hand(&mut self, stack: &mc_core::item::ItemStack) {
        match self {
            Ec::Main(c) => crate::equipment_render::mob_item_in_hand(c, stack),
            Ec::Side(s) => {
                let i = s.items.len() as u32;
                s.items.push(stack.clone());
                side_mark(MARK_MOB_ITEM | i << 8);
            }
        }
    }

    /// `equipment_render::item_in_hand` (layer 0, no pulled bow): as [`Ec::mob_item_in_hand`].
    pub fn item_in_hand(&mut self, stack: &mc_core::item::ItemStack) {
        match self {
            Ec::Main(c) => crate::equipment_render::item_in_hand(c, stack, 0, None),
            Ec::Side(s) => {
                let i = s.items.len() as u32;
                s.items.push(stack.clone());
                side_mark(MARK_ITEM | i << 8);
            }
        }
    }

    pub fn is_side(&self) -> bool {
        matches!(self, Ec::Side(_))
    }

    /// The flight recorder's record of this entity's draw, made by the frame's thread at this place of the recording.
    pub fn mark_flight(&mut self, level: i32) {
        if let Ec::Side(s) = self {
            let i = s.vals.len() as u32;
            s.vals.push(level);
            side_mark(MARK_FLIGHT | i << 8);
        }
    }
}

/// `World.getRawBrightness(x, y, z, true)` (see `Game::raw_brightness`): the sky light less the ambient darkness or the block light, the brightest
/// neighbour for slabs, farmland and the two old stairs. One function for the frame's thread and the workers, over the chunks they are given.
#[allow(clippy::too_many_arguments)]
pub(crate) fn raw_brightness_in<'c>(
    chunk_at: impl Fn(i32, i32) -> Option<&'c mc_core::chunk::Chunk>,
    bounds: mc_core::worldgen_ext::WorldBounds,
    dark: i32,
    has_sky: bool,
    x: i32,
    y: i32,
    z: i32,
) -> i32 {
    // (the client relight's light, when the option is on and it has the chunk)
    let overlay = crate::client_light::read();
    let raw = |x: i32, y: i32, z: i32| -> i32 {
        if y < bounds.min_y {
            return 0;
        }
        if y >= bounds.max_y {
            return if has_sky && dark < 15 { 15 - dark } else { 0 };
        }
        let Some(c) = chunk_at(x >> 4, z >> 4) else { return 0 };
        if let Some((sky, blk)) = overlay.as_ref().and_then(|o| o.cell(x, y, z)) {
            return (if has_sky { sky - dark } else { 0 }).max(blk);
        }
        match c.section_at(y) {
            None => {
                // (WG-D6: a missing section below the core band is dark)
                if has_sky && dark < 15 && y >= 0 {
                    15 - dark
                } else {
                    0
                }
            }
            Some(sec) => {
                let sky = if has_sky { sec.get_sky_light(x & 15, y & 15, z & 15) - dark } else { 0 };
                sky.max(sec.get_block_light(x & 15, y & 15, z & 15))
            }
        }
    };
    let id = if bounds.contains_y(y) { chunk_at(x >> 4, z >> 4).map_or(0, |c| c.get_block(x & 15, y, z & 15)) } else { 0 };
    if matches!(id, 44 | 126 | 60 | 53 | 67) {
        [raw(x, y + 1, z), raw(x + 1, y, z), raw(x - 1, y, z), raw(x, y, z + 1), raw(x, y, z - 1)].into_iter().max().unwrap()
    } else {
        raw(x, y, z)
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------------
// the switch

use std::sync::atomic::{AtomicU64, Ordering};

/// The picture test's switch (`MC_GFX_DIFF=entity_parallel`): 0 the option decides, 1 off, 2 on.
static FORCE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Jobs handed to the workers, recordings queued, and entities drawn by the frame's thread after all (the picture gate's counts).
pub static SUBMITTED: AtomicU64 = AtomicU64::new(0);
pub static REPLAYED: AtomicU64 = AtomicU64::new(0);
pub static REDONE: AtomicU64 = AtomicU64::new(0);

/// `MC_GFX_DIFF=entity_parallel`: the switch held on or off whatever the option says.
pub fn force(on: bool) {
    FORCE.store(1 + u8::from(on), Ordering::Relaxed);
}

/// `entity_parallel` (the option: `MC_ENTITY_PAR` wins), or what the picture test forces.
pub fn enabled() -> bool {
    match FORCE.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => crate::ext_options::entity_parallel(),
    }
}

/// (jobs handed over, recordings queued).
pub fn counts() -> (u64, u64) {
    (SUBMITTED.load(Ordering::Relaxed), REPLAYED.load(Ordering::Relaxed))
}

/// Whether a worker may draw this entity (see the module comment).
pub fn eligible(e: &mc_core::entity::Entity, target: Option<u64>) -> bool {
    use mc_core::entity::{Entity, MobKind as K};
    let l = match e {
        Entity::PathMob(m)
            if matches!(
                m.kind,
                K::Zombie
                    | K::ZombiePigman
                    | K::Skeleton
                    | K::Creeper
                    | K::Spider
                    | K::CaveSpider
                    | K::Cow
                    | K::Pig
                    | K::Sheep
                    | K::Chicken
                    | K::Squid
                    | K::Blaze
                    | K::Silverfish
                    | K::Villager
                    | K::Wolf
                    | K::Ocelot
                    | K::Ghast
            ) =>
        {
            &m.living
        }
        Entity::Bat(b) => &b.living,
        _ => return false,
    };
    // (VOX fisher: a fisherman at its spot draws its bobber and line with the game's context, `entity_render::render_vox_bobber`)
    if matches!(e, Entity::PathMob(m) if m.kind == K::Villager && m.vil.vox.as_deref().is_some_and(|v| v.hook != 0)) {
        return false;
    }
    // (a burning mob draws its flames with the game's context: the block atlas and its tesselator; the item a mob holds is drawn at its place of the
    // recording by the frame's thread, except a skull on its head)
    !crate::entity_render::is_on_fire(e) && l.equipment[4].as_ref().is_none_or(|h| h.id < 256) && crate::occlusion::skip_safe(e, target)
}

/// What a frame's jobs read of the game (the pointers stay valid until the [`Frame`] is dropped).
pub struct FrameSetup<'a> {
    /// The world the shadows fall on and the light is read from, and what `Game::raw_brightness` reads of the game.
    pub chunks: &'a mc_core::pos_hash::ChunkMap<mc_core::chunk::Chunk>,
    pub has_sky: bool,
    pub dark: i32,
    pub bounds: mc_core::worldgen_ext::WorldBounds,
    pub dimension: i32,
    /// The scalars of the entity `View`.
    pub cam: (f64, f64, f64),
    pub partial: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub fancy: bool,
    pub display_gui: bool,
    pub camera: (f64, f64, f64),
    pub target: Option<u64>,
    pub perspective: i32,
    /// The frame's tesselator offset (a worker's own starts from it).
    pub tess_offset: (f64, f64, f64),
}

#[cfg(feature = "vulkan")]
mod pool;
#[cfg(feature = "vulkan")]
pub use pool::Frame;

/// Without the Vulkan renderer there is no emulator queue to record for: no frame uses workers.
#[cfg(not(feature = "vulkan"))]
pub struct Frame;

#[cfg(not(feature = "vulkan"))]
impl Frame {
    pub fn new(_: FrameSetup) -> Option<Frame> {
        None
    }
    pub fn offer(&self, _: &mut Ctx, _: &crate::entity_render::View, _: &mc_core::entity::Entity, _: i32) -> bool {
        false
    }
    pub fn flush(&self, _: &mut Ctx, _: &crate::entity_render::View) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entity(line: &str) -> mc_core::entity::Entity {
        use crate::scene_entities::{make, pin, Spec};
        let mut w = mc_core::world::World::new(true);
        for cx in 0..4 {
            for cz in 0..4 {
                w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
            }
        }
        let s = Spec::parse(1, line);
        let mut e = make(&mut w, &s);
        pin(&mut e, &s);
        e
    }

    #[test]
    fn only_plain_mobs_go_to_the_workers() {
        for line in ["zombie 10 64 10", "skeleton 10 64 10", "creeper 10 64 10", "spider 10 64 10", "pig 10 64 10", "cow 10 64 10", "sheep 10 64 10", "chicken 10 64 10", "villager 10 64 10", "wolf 10 64 10", "bat 10 64 10"] {
            assert!(eligible(&entity(line), None), "{line} is drawn by a worker");
        }
        for line in [
            "enderman 10 64 10 block=2",  // the renderer's shared Random
            "slime 10 64 10 size=2",      // leaves GL_NORMALIZE on
            "horse 10 64 10",             // keeps animation tracks
            "wither 10 64 10",            // the boss bar
            "player 10 64 10",            // the skin and the cape
            "pig 10 64 10 cname=Wilbur",  // a name tag
            "bat 10 64 10 roosting=1",    // leaves the wings' angle to the bats drawn after it
            "zombie 10 64 10 burning=1",  // the flames use the game's atlas and tesselator
            "item 10 64 10 id=1 count=1", // not a mob
        ] {
            let e = entity(line);
            assert!(!eligible(&e, None), "{line} is drawn by the frame's thread");
        }
        // the entity the view ray points at keeps its name tag
        let z = entity("zombie 10 64 10");
        assert!(!eligible(&z, Some(z.base().id)));
        assert!(eligible(&z, Some(z.base().id + 1)));
        // what a mob holds, and a block on its head, is drawn at its place of the recording by the frame's thread; a skull on its head with the game's context
        let mut held = entity("skeleton 10 64 10");
        if let mc_core::entity::Entity::PathMob(m) = &mut held {
            m.living.equipment[0] = Some(mc_core::item::ItemStack::new(261, 1, 0));
            m.living.equipment[4] = Some(mc_core::item::ItemStack::new(86, 1, 0));
        }
        assert!(eligible(&held, None), "a skeleton with its bow and a pumpkin");
        if let mc_core::entity::Entity::PathMob(m) = &mut held {
            m.living.equipment[4] = Some(mc_core::item::ItemStack::new(397, 1, 0));
        }
        assert!(!eligible(&held, None), "a skull on the head");
    }

    #[test]
    fn a_side_context_notes_its_binds_and_values() {
        // (no emulator in this test: the places are noted in the lists, which is what the frame's thread reads at them)
        let mut sc = SideCtx::default();
        let mut ec = Ec::Side(&mut sc);
        assert!(ec.is_side() && ec.look().is_none());
        ec.bind("textures/entity/zombie/zombie.png");
        ec.bind("textures/misc/shadow.png");
        ec.mark_flight(15728880);
        assert_eq!(sc.strs, ["textures/entity/zombie/zombie.png", "textures/misc/shadow.png"]);
        assert_eq!(sc.vals, [15728880]);
    }

    #[test]
    fn the_game_context_is_asked_of_a_side_context_by_an_unwind() {
        let mut sc = SideCtx::default();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut ec = Ec::Side(&mut sc);
            let _ = ec.full();
        }));
        assert!(r.is_err(), "a recording has no game context to give");
    }
}
