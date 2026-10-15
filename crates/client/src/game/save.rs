//! Saving the sandbox's world (D233): what the integrated server does when a single-player world is left (`MinecraftServer.saveAllWorlds`
//! and `PlayerManager.saveAll`) and now and then (every 900 ticks in the original; every 2400 here, a whole-world write is not
//! cheap): every loaded chunk of the three dimensions with its entities back to its region file, and level.dat with the time, the
//! weather, the rules and the player (the host's `Player` compound: position, dimension, inventory, health, food, experience,
//! abilities). A world that was left in the Nether or the End is entered there again.
//!
//! Not saved (not ported in the sandbox): the village, scoreboard and map data files, which stay as the save has them.

use super::*;
use mc_core::nbt::{self, NamedCompound, Nbt, NbtCompound};

/// The ticks between two saves while playing.
const AUTOSAVE_TICKS: u64 = 2400;

impl Game {
    /// True when this game has a save to write.
    pub fn has_save(&self) -> bool {
        self.save_dir.is_some() && self.world.is_some() && std::env::var_os("MC_NO_SAVE").is_none()
    }

    /// The autosave: every [`AUTOSAVE_TICKS`] ticks of play, not while riding (saving takes the rider off its vehicle).
    pub(super) fn autosave_due(&mut self) {
        if !self.has_save() || self.sim_ticks < self.last_save + AUTOSAVE_TICKS || self.riding() {
            return;
        }
        self.last_save = self.sim_ticks;
        match self.save_world(false) {
            Ok(()) => eprintln!("[client] saved the world"),
            Err(e) => self.say(format!("Saving the world failed: {e}")),
        }
    }

    /// Writes the world. `leaving`: the game is ending (the body leaves the vehicle it rides, so the vehicle is saved).
    pub fn save_world(&mut self, leaving: bool) -> Result<(), String> {
        if !self.has_save() {
            return Ok(());
        }
        let dir = self.save_dir.clone().expect("a save folder");
        if leaving {
            self.drop_player_entity();
        }
        // the player, as the integrated server's host writes it (nothing for a dead or sleeping one: the file keeps the last good one)
        let tag = {
            let player = self.player.clone();
            self.server_view(move |_, b| {
                if b.living.health <= 0.0 || b.living.sleeping || b.base.vehicle.is_some() {
                    return None;
                }
                std::mem::swap(&mut player.borrow_mut().inv, &mut b.inventory);
                b.selected_slot = player.borrow().selected as i32;
                let tag = mc_core::entity_nbt::write_player(b);
                std::mem::swap(&mut player.borrow_mut().inv, &mut b.inventory);
                Some(tag)
            })
            .flatten()
        };
        // the overworld's clock: the world in the slot, or the parked one's (it went on while the body was away)
        let clock = {
            let cur = self.world.as_ref().expect("the world");
            if cur.dimension == 0 {
                (cur.time, cur.day_time)
            } else {
                let away = (self.sim_ticks - self.left_overworld_at) as i64;
                (self.overworld_clock.0 + away, self.overworld_clock.1 + away)
            }
        };
        let mut worlds: Vec<&mut World> = Vec::new();
        worlds.extend(self.world.as_deref_mut());
        worlds.extend(self.others.iter_mut().map(|b| &mut **b));
        write_save(&dir, &mut worlds, clock, tag)
    }

    /// `--do state`: where the body is, its dimension, health, experience and the hotbar (the scripted save checks).
    pub fn script_state(&self) -> String {
        let hot: Vec<String> = {
            let p = self.player.borrow();
            (0..9).map(|i| p.inv.items[i].as_ref().map_or("-".to_string(), |s| format!("{}x{}", s.id, s.size))).collect()
        };
        let dim = self.world.as_ref().map_or(0, |w| w.dimension);
        let (health, xp) = self.body.as_ref().map_or((0.0, 0), |b| (b.living.health, b.xp_level));
        format!(
            "pos {:.3} {:.3} {:.3} yaw {:.1} pitch {:.1} dim {dim} health {health} xplevel {xp} creative {} hotbar [{}] selected {}",
            self.pos.0,
            self.pos.1 - 1.62,
            self.pos.2,
            self.yaw,
            self.pitch,
            self.player.borrow().creative,
            hot.join(" "),
            self.player.borrow().selected
        )
    }

    /// `MC_SANDBOX_PLAY=save:write` / `save:read:x,y,z` (D233): the save round trip in the real game. `write` puts a gold block and a
    /// diamond sword into the world, lifts the body, prints its state and saves (as leaving the world does); `read` (in a second run on
    /// the same save) prints the state the body came back with and the block.
    pub(super) fn play_save(&mut self, arg: &str) {
        let (phase, rest) = arg.split_once(':').unwrap_or((arg, ""));
        match (phase, self.age) {
            ("write", 40) => {
                let (x, y, z) = (self.pos.0.floor() as i32, self.pos.1.floor() as i32, self.pos.2.floor() as i32);
                if let Some(w) = self.world.as_mut() {
                    w.set_block_with_metadata(x + 2, y + 3, z, 41, 0, 3);
                }
                self.give(1, 276, 1, 0);
                self.give(2, 4, 33, 0);
                self.player.borrow_mut().select(1);
                if let Some(b) = self.body.as_mut() {
                    b.xp_level = 12;
                }
                self.pos.0 += 3.0;
                self.pos.1 += 25.0;
                self.yaw = 123.0;
                self.pitch = 17.0;
                self.sync_body();
                eprintln!("[save] block {} {} {}", x + 2, y + 3, z);
            }
            ("write", 45) => {
                eprintln!("[save] state {}", self.script_state());
                match self.save_world(true) {
                    Ok(()) => eprintln!("[save] written"),
                    Err(e) => eprintln!("[save] FAILED {e}"),
                }
            }
            // the same from the Nether: the body goes through a portal first and is saved there
            ("writenether", 40) => self.change_dimension(-1),
            // (out of the portal: a creative body in one goes back at once)
            ("writenether", 60) => {
                self.pos.0 += 5.0;
                self.pos.1 += 8.0;
                self.sync_body();
            }
            ("writenether", 160) => {
                eprintln!("[save] state {}", self.script_state());
                match self.save_world(true) {
                    Ok(()) => eprintln!("[save] written"),
                    Err(e) => eprintln!("[save] FAILED {e}"),
                }
            }
            ("read", 60) | ("readnether", 160) => {
                eprintln!("[save] state {}", self.script_state());
                let n: Vec<i32> = rest.split(',').filter_map(|v| v.parse().ok()).collect();
                if let (Some(w), [x, y, z]) = (self.world.as_mut(), n.as_slice()) {
                    eprintln!("[save] block at {x} {y} {z}: {}", w.get_block(*x, *y, *z));
                }
            }
            _ => {}
        }
    }

    /// The saved player, put into the body that was just made at the camera: the host's `Player` compound is read as
    /// `PlayerManager.readPlayerDataFromFile` does (the inventory goes to the sandbox's, the rest to the body).
    pub(super) fn restore_saved_player(&mut self) {
        let Some(tag) = self.saved_player.take() else { return };
        let player = self.player.clone();
        let read = self.server_view(move |_, b| {
            let r = catch_unwind(AssertUnwindSafe(|| mc_core::entity_nbt::read_player(b, &tag)));
            if !matches!(r, Ok(Some(()))) {
                return false;
            }
            let mut p = player.borrow_mut();
            std::mem::swap(&mut p.inv, &mut b.inventory);
            p.selected = b.selected_slot.clamp(0, 8) as usize;
            p.creative = b.abilities.creative_mode;
            true
        });
        if read != Some(true) {
            self.say("The saved player could not be read: a new one starts at the saved position.");
        }
    }
}

/// The save's files: every loaded chunk of the given worlds (their `storage` is where it goes) and level.dat as the save has it with
/// the running state put in - the overworld's clock (`time`, `day_time`), its spawn point, weather and rules, the player, `LastPlayed`.
/// The previous level.dat stays as level.dat_old.
pub(crate) fn write_save(dir: &std::path::Path, worlds: &mut [&mut World], clock: (i64, i64), player: Option<NbtCompound>) -> Result<(), String> {
    let mut errors = Vec::new();
    for w in worlds.iter_mut() {
        if let Err(e) = w.save_all_chunks() {
            errors.push(format!("chunks of dimension {}: {e}", w.dimension));
        }
    }
    let overworld = worlds.iter().find(|w| w.dimension == 0).map(|w| &**w);
    if let Err(e) = write_level_dat(dir, overworld, clock, player) {
        errors.push(format!("level.dat: {e}"));
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) }
}

fn write_level_dat(dir: &std::path::Path, overworld: Option<&World>, clock: (i64, i64), player: Option<NbtCompound>) -> Result<(), String> {
    let path = dir.join("level.dat");
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    let mut root = nbt::read_compressed(&bytes).map_err(|e| e.java_name())?;
    let mut data = root.compound.get_compound("Data").cloned().unwrap_or_default();
    data.put("Time", Nbt::Long(clock.0));
    data.put("DayTime", Nbt::Long(clock.1));
    data.put("LastPlayed", Nbt::Long(crate::time::now_ms()));
    if let Some(w) = overworld {
        data.put("SpawnX", Nbt::Int(w.spawn_point.0));
        data.put("SpawnY", Nbt::Int(w.spawn_point.1));
        data.put("SpawnZ", Nbt::Int(w.spawn_point.2));
        data.put("rainTime", Nbt::Int(w.weather.rain_time));
        data.put("raining", Nbt::Byte(w.weather.raining as i8));
        data.put("thunderTime", Nbt::Int(w.weather.thunder_time));
        data.put("thundering", Nbt::Byte(w.weather.thundering as i8));
        let mut rules = NbtCompound::new();
        for (k, v) in w.game_rules.iter() {
            rules.put(k.as_str(), Nbt::String(mc_jvm::JString::from(v.as_str())));
        }
        data.put("GameRules", Nbt::Compound(rules));
    }
    if let Some(p) = player {
        data.put("Player", Nbt::Compound(p));
    }
    root.compound.put("Data", Nbt::Compound(data));
    let raw = nbt::write(&NamedCompound { name: mc_jvm::JString::new(), compound: root.compound }).map_err(|e| format!("{e:?}"))?;
    let gz = mc_core::compression::gzip_compress(&raw);
    let _ = std::fs::copy(&path, dir.join("level.dat_old"));
    std::fs::write(&path, gz).map_err(|e| e.to_string())
}
