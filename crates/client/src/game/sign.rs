//! The game's side of the sign editor (`ClientNetworkHandler.handleOpenSignEditor`, `InputClientPlayerEntity.openSignEditor`): the
//! block entity the packet names (the world's own, or a new `SignBlockEntity` the world does not hold), the screen's state shared
//! with the screen, and what the screen does to the world (the typed lines and the `editable` flag of the world's own block entity,
//! `markDirty`'s comparator update).

use super::Game;
use crate::block_renderer::{BlockView, ChunkMapView};
use crate::sign_screen::{Shared, SignSession};
use mc_core::block_entity::BlockEntity;
use mc_core::chunk::{BlockPos, Chunk};
use mc_core::pos_hash::ChunkMap;
use mc_core::world::World;
use mc_jvm::JString;
use std::cell::RefCell;
use std::rc::Rc;

/// What the packet asks the client to open.
pub enum SignOpen {
    /// The sign editor on this session.
    Sign(Shared),
    /// The command block editor (`CommandBlockScreen`) on the block entity at `pos`, with the command it holds.
    Command { pos: (i32, i32, i32), command: String },
}

/// What `getBlockEntity(x, y, z)` found.
enum Found {
    Sign([JString; 4]),
    Command(String),
    Other,
    Nothing,
}

/// `getBlockEntity(x, y, z)` of the world, or of the chunks of a viewed scene.
fn find(world: Option<&mut World>, view: &ChunkMap<Chunk>, x: i32, y: i32, z: i32) -> Found {
    let be = match world {
        Some(w) => w.get_block_entity(x, y, z).map(|b| &*b),
        None => view.get(&(x >> 4, z >> 4)).and_then(|c| c.block_entities.get(&BlockPos { x: x & 15, y, z: z & 15 })),
    };
    match be {
        Some(BlockEntity::Sign { lines, .. }) => Found::Sign(lines.clone()),
        Some(BlockEntity::Command { command, .. }) => Found::Command(command.to_string_lossy()),
        Some(_) => Found::Other,
        None => Found::Nothing,
    }
}

/// `handleOpenSignEditor`: the world's block entity at the place is edited; with none and `action` 0 a new sign is (the block change
/// usually comes after the packet). Nothing for another kind of block entity.
pub(crate) fn open(world: Option<&mut World>, view: &ChunkMap<Chunk>, action: i32, x: i32, y: i32, z: i32) -> Option<SignOpen> {
    let session = match find(world, view, x, y, z) {
        Found::Sign(lines) => SignSession::new(x, y, z, lines, true),
        Found::Command(command) => return Some(SignOpen::Command { pos: (x, y, z), command }),
        // (`openSignEditor` opens nothing for another kind of block entity)
        Found::Other => return None,
        Found::Nothing if action == 0 => SignSession::new(x, y, z, std::array::from_fn(|_| JString::new()), false),
        Found::Nothing => return None,
    };
    Some(SignOpen::Sign(Rc::new(RefCell::new(session))))
}

/// The sessions learn what the world has at their place, the world's own block entities take the lines and the flag, `markDirty` reaches
/// the comparators around, and a session whose screen is gone is let go (after one last copy).
pub(crate) fn refresh(mut world: Option<&mut World>, view: &ChunkMap<Chunk>, sessions: &mut Vec<Shared>) {
    for s in sessions.iter() {
        let (x, y, z) = {
            let s = s.borrow();
            (s.x, s.y, s.z)
        };
        let live = match world.as_deref_mut() {
            Some(w) => (w.get_block(x, y, z), w.get_block_metadata(x, y, z)),
            None => {
                let v = ChunkMapView::new(view, true);
                (v.get_block(x, y, z), v.get_metadata(x, y, z))
            }
        };
        let mut s = s.borrow_mut();
        s.live = live;
        if s.world_backed {
            if let Some(w) = world.as_deref_mut() {
                if let Some(BlockEntity::Sign { lines, editable, .. }) = w.get_block_entity(x, y, z) {
                    *lines = s.lines.clone();
                    *editable = s.editable;
                }
            }
        }
        if std::mem::take(&mut s.mark_dirty) {
            // `BlockEntity.markDirty`: `if (getBlock() != null) world.updateNeighborComparators(x, y, z, getBlock().id)`
            let id = s.block();
            if id > 0 && mc_core::block::by_id(id).is_some() {
                if let Some(w) = world.as_deref_mut() {
                    w.update_neighbor_comparators(x, y, z, id);
                }
            }
        }
    }
    sessions.retain(|s| !s.borrow().closed);
}

impl Game {
    /// `handleOpenSignEditor`.
    pub(crate) fn open_sign_editor(&mut self, action: i32, x: i32, y: i32, z: i32) {
        let Some(open) = open(self.world.as_deref_mut(), &self.view_chunks, action, x, y, z) else { return };
        if let SignOpen::Sign(s) = &open {
            self.sign_sessions.push(s.clone());
        }
        self.sign_request = Some(open);
        self.refresh_sign_sessions();
    }

    /// The screen to open for the last packet 133, if any; resets.
    pub fn take_sign_request(&mut self) -> Option<SignOpen> {
        self.sign_request.take()
    }

    /// The signs of the world and their text (`x,y,z:line|line|line|line`, `;` between), for the scripted `dump`.
    pub fn sign_dump(&self) -> String {
        let Some(w) = self.world.as_ref() else { return String::new() };
        let mut v = Vec::new();
        for (k, c) in w.chunk_map().iter() {
            for (p, e) in c.block_entities.iter() {
                if let BlockEntity::Sign { lines, .. } = e {
                    let text: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
                    v.push(format!("{},{},{}:{}", k.0 * 16 + p.x, p.y, k.1 * 16 + p.z, text.join("|")));
                }
            }
        }
        v.sort();
        v.join(";")
    }

    /// Each frame and tick (see [`refresh`]).
    pub fn refresh_sign_sessions(&mut self) {
        if !self.sign_sessions.is_empty() {
            refresh(self.world.as_deref_mut(), &self.view_chunks, &mut self.sign_sessions);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net_client::block_entities::apply_sign;
    use crate::net_client::chunks::set_block;
    use crate::player::{NetOut, SandboxPlayer};
    use crate::screen::Screen;
    use crate::sign_screen::SignEditScreen;
    use mc_net::packets::SignUpdate;

    const STANDING: i32 = 63;
    const WALL: i32 = 68;

    /// The client world of a login: one empty chunk at 0, 0.
    fn client() -> World {
        let mut w = World::new(true);
        w.empty_for_missing = true;
        w.is_multiplayer = true;
        w.track_dirty = true;
        w.insert_chunk(Chunk::empty(0, 0));
        w
    }

    fn lines_of(w: &mut World, x: i32, y: i32, z: i32) -> (Vec<String>, bool) {
        match w.get_block_entity(x, y, z) {
            Some(BlockEntity::Sign { lines, editable, .. }) => (lines.iter().map(|l| l.to_string()).collect(), *editable),
            other => panic!("no sign: {other:?}"),
        }
    }

    fn packet(x: i32, y: i32, z: i32, lines: [&str; 4]) -> SignUpdate {
        SignUpdate { x, y, z, lines: Some(lines.iter().map(|l| JString::from(*l)).collect()) }
    }

    /// `getBlock()` and `getBlockMetadata()` of the session's block entity.
    fn block_meta(s: &Shared) -> (i32, i32) {
        let mut s = s.borrow_mut();
        (s.block(), s.meta())
    }

    fn sign_of(open: Option<SignOpen>) -> Shared {
        match open {
            Some(SignOpen::Sign(s)) => s,
            Some(SignOpen::Command { .. }) => panic!("not a sign"),
            None => panic!("nothing opened"),
        }
    }

    /// The packet comes before the block change (vanilla sends 133 at once and the block at the end of the tick): the editor is on a new
    /// block entity of its own, the world's sign made afterwards keeps its empty text and editable flag until the server's packet 130 (after
    /// Done) writes the text into it.
    #[test]
    fn a_sign_placed_on_a_server_is_edited_on_a_block_entity_the_world_does_not_hold_yet() {
        let mut w = client();
        let view = ChunkMap::default();
        let s = sign_of(open(Some(&mut w), &view, 0, 5, 64, 5));
        assert!(!s.borrow().world_backed);
        let sessions = &mut vec![s.clone()];
        let player = Rc::new(RefCell::new(SandboxPlayer::new()));
        player.borrow_mut().net = true;
        let mut screen = SignEditScreen::new(s.clone(), player.clone());
        s.borrow_mut().init();
        // (air so far: the first look at the metadata caches 0)
        refresh(Some(&mut w), &view, sessions);
        assert_eq!(block_meta(&s), (0, 0));
        // the block change: a standing sign, rotation 6
        set_block(&mut w, 5, 64, 5, STANDING, 6);
        refresh(Some(&mut w), &view, sessions);
        assert_eq!(block_meta(&s), (STANDING, 0), "the metadata was read while it was air");
        for c in "Hello".chars() {
            s.borrow_mut().key_pressed(c, 0);
        }
        refresh(Some(&mut w), &view, sessions);
        // the world's own sign has nothing yet; a 130 meanwhile is not the screen's business
        assert_eq!(lines_of(&mut w, 5, 64, 5), (vec![String::new(); 4], true));
        screen.removed();
        refresh(Some(&mut w), &view, sessions);
        assert!(sessions.is_empty(), "the session is let go after the screen");
        let out = player.borrow_mut().net_out.pop().expect("packet 130");
        let NetOut::SignUpdate { x, y, z, lines } = out else { panic!("{out:?}") };
        assert_eq!((x, y, z), (5, 64, 5));
        assert_eq!(lines[0].to_string(), "Hello");
        // the server's echo reaches the world's sign (editable: it was never edited here)
        assert_eq!(apply_sign(&mut w, &packet(5, 64, 5, ["Hello", "", "", ""])), None);
        assert_eq!(lines_of(&mut w, 5, 64, 5).0[0], "Hello");
    }

    /// A packet 133 for a sign the world has (the block change came first): the typed lines are the world's own, 130 is kept out while
    /// the screen is open, and the flag is back when it closes.
    #[test]
    fn a_sign_the_world_has_is_edited_in_place_and_is_not_editable_by_packets_meanwhile() {
        let mut w = client();
        let view = ChunkMap::default();
        set_block(&mut w, 2, 70, 3, WALL, 4);
        assert_eq!(apply_sign(&mut w, &packet(2, 70, 3, ["old", "", "", ""])), None);
        let s = sign_of(open(Some(&mut w), &view, 0, 2, 70, 3));
        assert!(s.borrow().world_backed);
        assert_eq!(s.borrow().lines[0].to_string(), "old");
        let sessions = &mut vec![s.clone()];
        let player = Rc::new(RefCell::new(SandboxPlayer::new()));
        let mut screen = SignEditScreen::new(s.clone(), player);
        s.borrow_mut().init();
        s.borrow_mut().key_pressed('!', 0);
        refresh(Some(&mut w), &view, sessions);
        assert_eq!(lines_of(&mut w, 2, 70, 3), (vec!["old!".to_string(), String::new(), String::new(), String::new()], false));
        // a sign packet while the editor is open does not change it (`isEditable`)
        assert_eq!(apply_sign(&mut w, &packet(2, 70, 3, ["server", "", "", ""])), None);
        assert_eq!(lines_of(&mut w, 2, 70, 3).0[0], "old!");
        // the world's block is what the screen draws
        assert_eq!(block_meta(&s), (WALL, 4));
        screen.removed();
        refresh(Some(&mut w), &view, sessions);
        assert_eq!(lines_of(&mut w, 2, 70, 3), (vec!["old!".to_string(), String::new(), String::new(), String::new()], true));
        assert!(sessions.is_empty());
    }

    #[test]
    fn nothing_is_opened_without_a_block_entity_unless_the_action_is_0_and_a_command_block_opens_its_editor() {
        let mut w = client();
        let view = ChunkMap::default();
        assert!(open(Some(&mut w), &view, 1, 5, 64, 5).is_none());
        assert!(open(Some(&mut w), &view, 0, 5, 64, 5).is_some());
        // another block entity (a chest) opens no sign editor
        set_block(&mut w, 6, 64, 6, 54, 2);
        assert!(open(Some(&mut w), &view, 0, 6, 64, 6).is_none());
        set_block(&mut w, 7, 64, 7, 137, 0);
        match open(Some(&mut w), &view, 0, 7, 64, 7) {
            Some(SignOpen::Command { pos, command }) => assert_eq!((pos, command.as_str()), ((7, 64, 7), "")),
            _ => panic!("the command block editor"),
        }
        // (a command the block entity holds is the editor's text)
        if let Some(BlockEntity::Command { command, .. }) = w.get_block_entity(7, 64, 7) {
            *command = JString::from("say hi");
        }
        match open(Some(&mut w), &view, 1, 7, 64, 7) {
            Some(SignOpen::Command { command, .. }) => assert_eq!(command, "say hi"),
            _ => panic!("the command block editor"),
        }
    }

    /// A viewed scene (no world, only chunks): the sign's own block entity from the chunks, the block and metadata read from them.
    #[test]
    fn a_viewed_scene_edits_the_sign_of_its_chunks() {
        let mut w = client();
        set_block(&mut w, 9, 4, 9, STANDING, 5);
        assert_eq!(apply_sign(&mut w, &packet(9, 4, 9, ["a", "b", "c", "d"])), None);
        let view = w.chunk_map().clone();
        let s = sign_of(open(None, &view, 0, 9, 4, 9));
        let sessions = &mut vec![s.clone()];
        refresh(None, &view, sessions);
        assert_eq!(s.borrow().lines.iter().map(|l| l.to_string()).collect::<Vec<_>>(), ["a", "b", "c", "d"]);
        assert_eq!(block_meta(&s), (STANDING, 5));
    }

    /// `markDirty` of Done: the comparators next to the sign hear about it (a wall sign on a block with a comparator beside it).
    #[test]
    fn done_marks_the_block_entity_dirty_once() {
        let mut w = client();
        let view = ChunkMap::default();
        set_block(&mut w, 2, 70, 3, WALL, 4);
        let s = sign_of(open(Some(&mut w), &view, 0, 2, 70, 3));
        let sessions = &mut vec![s.clone()];
        s.borrow_mut().done();
        assert!(s.borrow().mark_dirty);
        refresh(Some(&mut w), &view, sessions);
        assert!(!s.borrow().mark_dirty);
    }
}
