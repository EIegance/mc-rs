//! The server's side of protocol v2 (WG-D5, `mc_net::proto2`): the negotiation on `MCRS|Proto2`, the **vertical send window** (which
//! band sections a player has), the band block changes, and the v2 versions of the packets that carry a y in a byte.
//!
//! A vanilla-bounds world never gets here past the first `if`: no announcement, no window, not one extra byte.
//!
//! **Window rule** (a pure function, [`wanted`]): a band section is sent to a player while
//! * deep band (`sy < 0`): the player is within [`DEEP_ENTER_BLOCKS`] blocks of it vertically and within [`DEEP_CHUNKS`] chunks
//!   horizontally; it is dropped again past the larger keep distances (a hysteresis, so a player at the edge does not flip it).
//!   A player who is down in the Deep (below [`DEEP_FAR_ENTER_Y`], kept to [`DEEP_FAR_KEEP_Y`]) has it over the whole view distance
//!   (DEEP-FAR-RENDER: with 6 chunks the far Deep ended in a cut-away edge 100 blocks out while the core band went on to the view's edge);
//! * high band (`sy >= 16`): the player stands at y >= [`HIGH_ENTER_Y`] (dropped below [`HIGH_KEEP_Y`]), anywhere in the view distance, so
//!   the mountains one sees from the surface are there.
//!
//! * DEEP-EXPOSED-VIEW (a client that asked for it, [`V2Link::deep_view`]): a player above the Deep also has the Deep sections *under an opening* in
//!   the bedrock: a column whose height map has a cell under y 0 (a hole dug through the bedrock; [`open_low_of`]) and the 8 columns round it (a
//!   shaft's wall may stand in the next chunk), from section -1 down to one section under the hole's floor ([`open_bits`]), out to the view's edge.
//!   A world with no hole sends nothing more.
//!
//! The core band is always sent (the v1 packets), so a player in a cave still sees the surface chunks as before.

use mc_core::pos_hash::PosMap as HashMap;
use mc_core::world::World;
use mc_net::packets::CustomPayload;
use mc_net::packets_gen::{BlockUpdate, PlayerSleep, WorldEvent};
use mc_net::proto2 as p2;
use mc_net::proto2::WorldBounds;
use mc_net::JString;

use crate::{data, Net};

/// A deep section is first sent to a player within this many blocks of it vertically, ...
pub const DEEP_ENTER_BLOCKS: f64 = 64.0;
/// ... and dropped past this many.
pub const DEEP_KEEP_BLOCKS: f64 = 80.0;
/// A deep section is first sent within this many chunks (Chebyshev) of the player's column, ...
pub const DEEP_CHUNKS: i32 = 6;
/// ... and dropped past this many.
pub const DEEP_KEEP_CHUNKS: i32 = 7;
/// The high band is first sent to a player at or above this y, ...
pub const HIGH_ENTER_Y: f64 = 32.0;
/// ... and dropped when the player is below this y.
pub const HIGH_KEEP_Y: f64 = 16.0;
/// A player below this y has the Deep sections over the whole view distance (not only [`DEEP_CHUNKS`]), ...
pub const DEEP_FAR_ENTER_Y: f64 = -16.0;
/// ... and keeps them until he is above this y (a hysteresis: a player at the edge of the Deep does not make the whole ring come and go).
pub const DEEP_FAR_KEEP_Y: f64 = 16.0;
/// Columns whose band sections are sent (or dropped) per player and tick; the rest waits for the next tick.
pub const COLUMNS_PER_TICK: usize = 8;
/// DEEP-SLOW-CHUNKS: the same for a player who is down in the Deep or falling into it. The far ring is up to ~1700 columns at view distance 20: at 8 a
/// tick it took 10 s (20 s on a server under load) after a fall, the far Deep showing as the empty fog the whole time (user's flight recorder "Deep fall
/// chunk rendering": exactly 8 band packets in every busy tick, still arriving 10 s after the landing).
pub const DEEP_COLUMNS_PER_TICK: usize = 16;
/// DEEP-SLOW-CHUNKS: a player who sank at least this many blocks a tick since the last pass, below [`FALL_BELOW_Y`], is falling into the Deep: he has the far
/// ring from the first pass of the fall, not only below [`DEEP_FAR_ENTER_Y`] (a 40-block drop at terminal speed is 10 ticks: the ring was not started
/// before the landing).
pub const FALL_BLOCKS_PER_TICK: f64 = 1.5;
/// ... and only under this y (a fall from the high band starts nothing).
pub const FALL_BELOW_Y: f64 = 80.0;
/// Band sections whose light changed that are sent again per tick (the rest waits for the next tick).
pub const LIGHT_SECTIONS_PER_TICK: usize = 24;
/// The window is looked at again at least this often (ticks) when nothing moved.
pub const PASS_INTERVAL: i32 = 20;

/// The vertical send window: whether section `sy` (signed index, outside the core band) is wanted by a player at height `py` whose column
/// is `chunk_dist` chunks (Chebyshev) from the section's column. `was_sent` selects the keep distances.
pub fn wanted(sy: i32, py: f64, chunk_dist: i32, was_sent: bool) -> bool {
    wanted_in(sy, py, chunk_dist, was_sent, 0)
}

/// [`wanted`] for a player whose view reaches `view` chunks: a player down in the Deep also has its sections farther out than
/// [`DEEP_CHUNKS`], out to the view's edge (`view` 0: the fixed radius only).
pub fn wanted_in(sy: i32, py: f64, chunk_dist: i32, was_sent: bool, view: i32) -> bool {
    wanted_fall(sy, py, chunk_dist, was_sent, view, false)
}

/// [`wanted_in`] for a player who may be `falling` into the Deep (the far ring is his from the first pass of the fall).
pub fn wanted_fall(sy: i32, py: f64, chunk_dist: i32, was_sent: bool, view: i32, falling: bool) -> bool {
    if (0..16).contains(&sy) {
        return true;
    }
    if sy < 0 {
        let (y0, y1) = ((sy * 16) as f64, (sy * 16 + 16) as f64);
        let gap = if py < y0 { y0 - py } else if py > y1 { py - y1 } else { 0.0 };
        let (blocks, chunks) = if was_sent { (DEEP_KEEP_BLOCKS, DEEP_KEEP_CHUNKS) } else { (DEEP_ENTER_BLOCKS, DEEP_CHUNKS) };
        let down = falling || py < if was_sent { DEEP_FAR_KEEP_Y } else { DEEP_FAR_ENTER_Y };
        gap <= blocks && chunk_dist <= if down { chunks.max(view) } else { chunks }
    } else {
        py >= if was_sent { HIGH_KEEP_Y } else { HIGH_ENTER_Y }
    }
}

/// DEEP-EXPOSED-VIEW: the lowest Deep section a column's opening shows: `heights` is the column's height map; a cell under y 0 means the sky
/// (or the room above the bedrock) reaches into the Deep there, down to the cell's first opaque block (`height - 1`). The section of that block
/// and one more under it (a slanted view sees a little to the side) are wanted; `None` for a column whose bedrock is closed.
pub fn open_low_of(heights: &[i32], min_section: i32) -> Option<i32> {
    let h = heights.iter().copied().min()?;
    (h < 0).then(|| (((h - 1) >> 4) - 1).max(min_section))
}

/// The sent-mask bits of the Deep sections `low..0`.
pub fn open_bits(low: i32) -> u64 {
    (low.max(-8)..0).fold(0, |m, sy| m | bit(sy))
}

/// The lowest Deep section column `(gx, gz)` is wanted down to because it, or one of the 8 columns round it, is open (`open`: per column).
pub fn open_low_near(open: &HashMap<(i32, i32), i32>, gx: i32, gz: i32) -> Option<i32> {
    let mut low: Option<i32> = None;
    for dx in -1..=1 {
        for dz in -1..=1 {
            if let Some(&l) = open.get(&(gx + dx, gz + dz)) {
                low = Some(low.map_or(l, |m| m.min(l)));
            }
        }
    }
    low
}

/// The columns of the view square round (`pcx`, `pcz`), nearest (Chebyshev) first, so the budget of a pass goes to the columns the player
/// is in and next to before the far ring (a scan in x order spent it on the west edge first: after a fall or a teleport the Deep under the
/// player came last).
pub fn columns_nearest_first(pcx: i32, pcz: i32, v: i32) -> Vec<(i32, i32)> {
    let mut cols: Vec<(i32, i32)> = (pcx - v..=pcx + v).flat_map(|gx| (pcz - v..=pcz + v).map(move |gz| (gx, gz))).collect();
    cols.sort_by_key(|&(gx, gz)| {
        let (dx, dz) = (i64::from(gx - pcx), i64::from(gz - pcz));
        ((gx - pcx).abs().max((gz - pcz).abs()), dx * dx + dz * dz)
    });
    cols
}

/// Bit of section `sy` in a column's sent mask.
#[inline]
fn bit(sy: i32) -> u64 {
    1u64 << (sy + 8)
}

/// What the server knows about one player's protocol v2 state.
#[derive(Debug)]
pub struct V2Link {
    /// The client listed `MCRS|Proto2` in its REGISTER.
    pub registered: bool,
    /// The dimension the client's world is (a change resets everything below: it is a new world to the client).
    pub dim: i32,
    /// The bounds announced for that world (vanilla until something else was said).
    pub told: WorldBounds,
    /// The client echoed `told`: v2 packets may be sent.
    pub active: Option<WorldBounds>,
    /// Per column: the band sections the client has (bit `sy + 8`).
    pub sent: HashMap<(i32, i32), u64>,
    /// What the window pass last looked at: the player's chunk, section and the number of chunks it still waited for.
    last_key: Option<(i32, i32, i32, usize)>,
    last_pass: i32,
    /// A pass ran out of its per-tick budget.
    backlog: bool,
    /// DEEP-EXPOSED-VIEW: the client draws the Deep through an opening (its option; false until it says so).
    pub deep_view: bool,
    /// The player's y and the tick of the last window pass (the fall is read from it).
    prev_pass: Option<(f64, i32)>,
    /// The window of before DEEP-SLOW-CHUNKS (8 columns a tick, no fall look-ahead): a test's seam for the before / after numbers.
    pub legacy_window: bool,
}

impl Default for V2Link {
    fn default() -> Self {
        Self { registered: false, dim: 0, told: WorldBounds::VANILLA, active: None, sent: HashMap::default(), last_key: None, last_pass: i32::MIN / 2, backlog: false, deep_view: false, prev_pass: None, legacy_window: false }
    }
}

impl V2Link {
    /// The client has v2 for a world of these bounds.
    pub fn is_active_for(&self, b: WorldBounds) -> bool {
        self.active == Some(b) && !b.is_vanilla()
    }

    /// The number of band sections the client has of the column.
    pub fn sent_count(&self, key: (i32, i32)) -> u32 {
        self.sent.get(&key).map_or(0, |m| m.count_ones())
    }

    /// Whether the client has section `sy` of the column.
    pub fn has_section(&self, key: (i32, i32), sy: i32) -> bool {
        self.sent.get(&key).is_some_and(|m| m & bit(sy) != 0)
    }

    /// Forces the window pass at the next player tick.
    pub fn poke(&mut self) {
        self.last_key = None;
    }
}

impl Net {
    fn p2_send_payload(&mut self, idx: usize, data: Vec<u8>) {
        let tick = self.ticks;
        let size = data.len() as i32;
        self.send(idx, tick, &CustomPayload { channel: JString::from(p2::CHANNEL), size, data: Some(data) });
    }

    /// `REGISTER` from player `idx`: it listed `MCRS|Proto2`. Nothing is sent yet: the first player tick of a world with bands announces.
    pub(crate) fn proto2_register(&mut self, idx: usize, data: Option<&[u8]>) {
        if data.is_some_and(p2::registers) {
            let (ticks, hardening) = (self.ticks, self.hardening);
            let player = &mut self.players[idx];
            // (`server-hardening`, audit 1122 #5: a REGISTER listing the channel pokes the pass throttle like a toggle; the first one at join is free, a repeat is taken
            // once per `DEEP_TOGGLE_GAP` ticks)
            // (packets audit 1125 S1: a shorter gap without the switch)
            if player.v2.registered {
                if ticks.wrapping_sub(player.deep_toggle_tick) < crate::hardening::gap(hardening, crate::hardening::DEEP_TOGGLE_GAP) {
                    return;
                }
                player.deep_toggle_tick = ticks;
            }
            player.v2.registered = true;
            player.v2.poke();
        }
    }

    /// `MCRS|Proto2` from player `idx`: the echo of the bounds announced; anything else is ignored.
    pub(crate) fn proto2_message(&mut self, idx: usize, data: Option<&[u8]>) {
        let (ticks, hardening) = (self.ticks, self.hardening);
        let player = &mut self.players[idx];
        let (v2, last, echo) = (&mut player.v2, &mut player.deep_toggle_tick, &mut player.bounds_echo_tick);
        if let Some([p2::VERSION, flags]) = data {
            let on = flags & p2::DEEP_VIEW_FLAG != 0;
            // (`server-hardening`: a toggle resets the pass throttle, so a client toggling every tick had a window pass every tick)
            if v2.registered && v2.deep_view != on && ticks.wrapping_sub(*last) >= crate::hardening::gap(hardening, crate::hardening::DEEP_TOGGLE_GAP) {
                *last = ticks;
                v2.deep_view = on;
                v2.poke();
            }
            return;
        }
        // (`server-hardening`, audit 1122 #5: the echo of bounds that are active already clears `sent` and so resends every band section: once is enough)
        // (packets audit 1125 S1: without the switch a repeat of the echo is taken once per `BOUNDS_ECHO_GAP` ticks)
        let repeat_ok = if hardening { v2.active != Some(v2.told) } else { v2.active != Some(v2.told) || ticks.wrapping_sub(*echo) >= crate::hardening::BOUNDS_ECHO_GAP };
        if v2.registered && data.and_then(p2::decode_bounds) == Some(v2.told) && !v2.told.is_vanilla() && repeat_ok {
            *echo = ticks;
            v2.active = Some(v2.told);
            v2.sent.clear();
            v2.poke();
        }
    }

    /// A column left the player's view: the client dropped the whole chunk, bands included.
    pub(crate) fn proto2_forget_column(&mut self, idx: usize, key: (i32, i32)) {
        self.players[idx].v2.sent.remove(&key);
    }

    /// A column left the player's view but the client keeps it (the far ring demoted it): its band sections are dropped first, so none stays stale
    /// once the server stops tracking them (audit 1115 #3). Then the column is forgotten.
    pub(crate) fn proto2_unload_column(&mut self, idx: usize, key: (i32, i32)) {
        let mask = self.players[idx].v2.sent.get(&key).copied().unwrap_or(0);
        if mask != 0 {
            let list: Vec<i8> = (0..64).filter(|b| mask >> b & 1 != 0).map(|b| (b - 8) as i8).collect();
            let tick = self.ticks;
            self.send(idx, tick, &p2::BandUnload { chunk_x: key.0, chunk_z: key.1, sections: list });
        }
        self.proto2_forget_column(idx, key);
    }

    /// Whether v2 packets can go to player `idx` in `world`.
    pub(crate) fn v2_to(&self, world: &World, idx: usize) -> bool {
        self.players[idx].v2.is_active_for(world.bounds())
    }

    /// The window pass of player `idx` (called from its tick): announces the world's bounds when they changed, then sends and drops band
    /// sections so the client has what the window wants.
    pub(crate) fn proto2_tick(&mut self, world: &mut World, idx: usize, pos: (f64, f64, f64)) {
        let bounds = world.bounds();
        if !self.players[idx].v2.registered {
            return;
        }
        let dim = self.players[idx].dim;
        if self.players[idx].v2.dim != dim {
            // another world: a new `ClientWorld` with vanilla bounds and nothing in it
            let v2 = &mut self.players[idx].v2;
            v2.dim = dim;
            v2.told = WorldBounds::VANILLA;
            v2.active = None;
            v2.sent.clear();
            v2.poke();
        }
        if self.players[idx].v2.told != bounds {
            let v2 = &mut self.players[idx].v2;
            v2.told = bounds;
            v2.active = None;
            v2.sent.clear();
            self.p2_send_payload(idx, p2::encode_bounds(bounds));
            return;
        }
        if !self.players[idx].v2.is_active_for(bounds) {
            return;
        }
        let (pcx, pcz) = ((pos.0 as i32) >> 4, (pos.2 as i32) >> 4);
        let psy = (pos.1.floor() as i32) >> 4;
        let waiting = self.players[idx].pending_chunks.len();
        let tick = self.ticks;
        let key = Some((pcx, pcz, psy, waiting));
        {
            let v2 = &mut self.players[idx].v2;
            if v2.last_key == key && !v2.backlog && tick.wrapping_sub(v2.last_pass) < PASS_INTERVAL {
                return;
            }
            v2.last_key = key;
            v2.last_pass = tick;
            v2.backlog = false;
        }
        let eid = self.players[idx].eid;
        let v = self.chunk_map.view_distance;
        let (min_s, max_s) = (bounds.min_section(), bounds.max_section());
        let band_sections = || (min_s..0).chain(16..max_s);
        // (DEEP-EXPOSED-VIEW: the columns of the view with an opening through the bedrock, from the height maps; none unless the client asked)
        let mut open: HashMap<(i32, i32), i32> = HashMap::default();
        if self.players[idx].v2.deep_view {
            for gx in pcx - v - 1..=pcx + v + 1 {
                for gz in pcz - v - 1..=pcz + v + 1 {
                    if let Some(low) = world.chunk(gx, gz).and_then(|c| open_low_of(&c.height_map, min_s)) {
                        open.insert((gx, gz), low);
                    }
                }
            }
        }
        // (DEEP-SLOW-CHUNKS: sinking fast under y 80 is a fall into the Deep; the far ring starts with it, and goes out faster)
        let falling = {
            let v2 = &mut self.players[idx].v2;
            let falling = !v2.legacy_window && pos.1 < FALL_BELOW_Y && v2.prev_pass.is_some_and(|(y, t)| (y - pos.1) / f64::from((tick - t).max(1)) >= FALL_BLOCKS_PER_TICK);
            v2.prev_pass = Some((pos.1, tick));
            falling
        };
        let deep_fast = !self.players[idx].v2.legacy_window && (falling || pos.1 < DEEP_FAR_KEEP_Y);
        let mut budget = if deep_fast { DEEP_COLUMNS_PER_TICK } else { COLUMNS_PER_TICK };
        for (gx, gz) in columns_nearest_first(pcx, pcz, v) {
            {
                let col = (gx, gz);
                let in_view = self.chunk_map.holders.get(&col).is_some_and(|h| h.players.contains(&eid)) && !self.players[idx].pending_chunks.contains(&col);
                if !in_view {
                    continue;
                }
                let dist = (gx - pcx).abs().max((gz - pcz).abs());
                let had = self.players[idx].v2.sent.get(&col).copied().unwrap_or(0);
                // the window, by geometry alone
                let mut window = 0u64;
                for sy in band_sections() {
                    if wanted_fall(sy, pos.1, dist, had & bit(sy) != 0, v, falling) {
                        window |= bit(sy);
                    }
                }
                if let Some(low) = open_low_near(&open, gx, gz) {
                    window |= open_bits(low);
                }
                if window == 0 && had == 0 {
                    continue;
                }
                // what exists in the column among them (a stored band is parsed now)
                let mut exists = 0u64;
                if window != 0 {
                    // (WG-D4: the bands of the window are made readable by the world - parsed, the deep stub made, lit - not woken)
                    for band in mc_core::chunk_bands::Band::ALL {
                        if band_sections().any(|sy| window & bit(sy) != 0 && mc_core::chunk_bands::Band::of_y(sy << 4) == Some(band)) {
                            world.make_band_readable(gx, gz, band);
                        }
                    }
                    let Some(chunk) = world.chunk(gx, gz) else { continue };
                    for sy in band_sections() {
                        if window & bit(sy) != 0 && chunk.section_at(sy << 4).is_some_and(|s| !s.is_empty() || s.carries_light(sy)) {
                            exists |= bit(sy);
                        }
                    }
                    // (LOD-HIGH-PENDING: a column whose core reaches the ceiling and whose high band is bare gets an open-sky air section 16 as the
                    // "nothing above" marker: the client otherwise waits for a band that never comes; `send_band_sections` makes the section)
                    if window & bit(16) != 0 && exists & bit(16) == 0 && chunk.section_at(256).is_none() && chunk.high_band_bare() {
                        exists |= bit(16);
                    }
                }
                let to_send = exists & !had;
                let to_drop = had & !window;
                if to_send == 0 && to_drop == 0 {
                    continue;
                }
                if budget == 0 {
                    self.players[idx].v2.backlog = true;
                    continue;
                }
                budget -= 1;
                if to_drop != 0 {
                    let list: Vec<i8> = band_sections().filter(|&sy| to_drop & bit(sy) != 0).map(|sy| sy as i8).collect();
                    self.send(idx, tick, &p2::BandUnload { chunk_x: gx, chunk_z: gz, sections: list });
                }
                if to_send != 0 {
                    let list: Vec<i32> = band_sections().filter(|&sy| to_send & bit(sy) != 0).collect();
                    self.send_band_sections(world, idx, col, &list);
                }
                let m = self.players[idx].v2.sent.entry(col).or_insert(0);
                *m = (*m & !to_drop) | to_send;
                if *m == 0 {
                    self.players[idx].v2.sent.remove(&col);
                }
            }
        }
    }

    /// Sends whole band sections of a column (and the block entities in them) to player `idx`. The sections must exist.
    pub(crate) fn send_band_sections(&mut self, world: &mut World, idx: usize, col: (i32, i32), list: &[i32]) {
        let tick = self.ticks;
        let Some(chunk) = world.chunk(col.0, col.1) else { return };
        let mut secs: Vec<(i32, &mc_core::chunk::Section)> = list.iter().filter_map(|&sy| chunk.section_at(sy << 4).map(|s| (sy, s))).collect();
        // (the "nothing above y 255" marker of a bare high band, see the window pass)
        let marker = (list.contains(&16) && chunk.section_at(256).is_none() && chunk.high_band_bare()).then(|| mc_core::chunk_bands::new_band_section(16, world.has_sky_light));
        if let Some(m) = &marker {
            secs.push((16, m));
        }
        if secs.is_empty() {
            return;
        }
        let present: Vec<i32> = secs.iter().map(|&(sy, _)| sy).collect();
        // (SHARED-CHUNK-PACKETS: players that are sent the same sections share the compression)
        assert!(secs.len() <= p2::MAX_SECTIONS);
        let raw = p2::encode_sections(&secs, world.has_sky_light);
        let pkt = p2::BandSections {
            chunk_x: col.0,
            chunk_z: col.1,
            has_sky: world.has_sky_light,
            count: secs.len() as u8,
            raw_len: raw.len() as i32,
            compressed: self.band_compressed(idx, &raw),
        };
        self.send(idx, tick, &pkt);
        let (x0, z0) = (col.0 * 16, col.1 * 16);
        for sy in present {
            for (bx, by, bz) in data::block_entities_in(world, x0, sy * 16, z0, x0 + 16, sy * 16 + 16, z0 + 16) {
                if let Some(p) = data::block_entity_packet(world, bx, by, bz) {
                    self.send(idx, tick, p.as_ref());
                }
            }
        }
    }

    /// DEEP-BLOCK-LAG: the light alone of band sections of a column the player holds (`BandLight`). The sections' blocks are not sent: the player's own
    /// placed / broken blocks (and every change still on its way) are newer than the server's state at this tick, and a whole section would put them back.
    pub(crate) fn send_band_light(&mut self, world: &mut World, idx: usize, col: (i32, i32), list: &[i32]) {
        let tick = self.ticks;
        let Some(chunk) = world.chunk(col.0, col.1) else { return };
        let secs: Vec<(i32, &mc_core::chunk::Section)> = list.iter().filter_map(|&sy| chunk.section_at(sy << 4).map(|s| (sy, s))).collect();
        if secs.is_empty() {
            return;
        }
        assert!(secs.len() <= p2::MAX_SECTIONS);
        let pkt = p2::BandLight::build(col.0, col.1, &secs, world.has_sky_light);
        self.send(idx, tick, &pkt);
    }

    /// WG-D5b: the band sections whose light was written this tick (a torch, a roof over the high band's sky, the light that spilled across a
    /// section edge) go (as `BandLight`, the light alone) to the players that have them. The client relights a block change itself, but it cannot know the light of a
    /// section it lacks or of one next to a section that arrived with the change, so the server's values are the truth. Players that
    /// do not have a section yet get it with the window pass (an air section that carries light counts as existing). Called once a tick
    /// after the block changes went out; with no v2 player the record is dropped.
    pub(crate) fn proto2_send_band_light(&mut self, world: &mut World) {
        if world.bounds().is_vanilla() {
            return;
        }
        world.band_light_track = true;
        if !self.players.iter().any(|p| p.v2.active.is_some()) {
            world.clear_band_light_dirty();
            return;
        }
        let marks = world.take_band_light_dirty(LIGHT_SECTIONS_PER_TICK);
        if marks.is_empty() {
            return;
        }
        let mut columns: Vec<((i32, i32), Vec<i32>)> = Vec::new();
        for (cx, cz, sy) in marks {
            match columns.iter_mut().find(|(k, _)| *k == (cx, cz)) {
                Some((_, l)) => l.push(sy),
                None => columns.push(((cx, cz), vec![sy])),
            }
        }
        for (col, sections) in columns {
            let Some(holder) = self.chunk_map.holders.get(&col) else { continue };
            for eid in holder.players.clone() {
                let Some(idx) = self.players.iter().position(|p| p.eid == eid) else { continue };
                if self.players[idx].pending_chunks.contains(&col) || !self.v2_to(world, idx) {
                    continue;
                }
                let have: Vec<i32> = sections.iter().copied().filter(|&sy| self.players[idx].v2.has_section(col, sy)).collect();
                if !have.is_empty() {
                    self.send_band_light(world, idx, col, &have);
                }
            }
        }
    }

    // ---- the v2 versions of the packets that carry a y in a byte

    /// `BlockUpdatePacket(x, y, z, world)` to one player: a row of the core band is the v1 packet; a band row goes to a v2 client as
    /// `BlockChangeV2` and to nobody else (a v1 packet would write the block at `y & 255`).
    pub(crate) fn send_block_update(&mut self, world: &mut World, idx: usize, x: i32, y: i32, z: i32) {
        let tick = self.ticks;
        if (0..256).contains(&y) || world.bounds().is_vanilla() {
            let pkt = BlockUpdate { x, y, z, block: world.get_block(x, y, z), metadata: world.get_block_metadata(x, y, z) };
            self.send(idx, tick, &pkt);
        } else if self.v2_to(world, idx) {
            let pkt = p2::BlockChangeV2 { x, y, z, block: world.get_block(x, y, z), metadata: world.get_block_metadata(x, y, z) };
            self.send(idx, tick, &pkt);
        }
    }

    /// A `WorldEventPacket` to one player (same rule as [`Net::send_block_update`]).
    pub(crate) fn send_world_event(&mut self, world: &World, idx: usize, p: WorldEvent) {
        let tick = self.ticks;
        if (0..256).contains(&p.y) || world.bounds().is_vanilla() {
            self.send(idx, tick, &p);
        } else if self.v2_to(world, idx) {
            self.send(idx, tick, &p2::EffectV2 { event: p.event, x: p.x, y: p.y, z: p.z, data: p.data, global: p.global });
        }
    }

    /// A `PlayerSleepPacket` to one player (same rule).
    pub(crate) fn send_sleep(&mut self, world: &World, idx: usize, p: PlayerSleep) {
        let tick = self.ticks;
        if (0..256).contains(&p.y) || world.bounds().is_vanilla() {
            self.send(idx, tick, &p);
        } else if self.v2_to(world, idx) {
            self.send(idx, tick, &p2::UseBedV2 { id: p.id, action: p.action, x: p.x, y: p.y, z: p.z });
        }
    }

    /// `DigV2` / `PlaceV2` from player `idx`: only a client that negotiated v2 for this world may send them.
    pub(crate) fn v2_input_allowed(&self, world: &World, idx: usize) -> bool {
        self.v2_to(world, idx)
    }
}

#[cfg(test)]
mod tests;
