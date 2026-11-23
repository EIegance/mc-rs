//! Maps (D167): `EmptyMapItem.startUsing` (a new `map_N`), `SavedDataStorage.getNextCount("map")` (`idcounts.dat`),
//! `FilledMapItem` (`getSavedMapData`, `update`, the inventory tick, `getUpdatePacket`), `SavedMapData` (the colours, the
//! holders, the decorations, the update data of the map packet 131), bug-for-bug.
//!
//! A map over an unloaded chunk loads or generates it like vanilla (a world without a chunk source skips it as an `EmptyChunk`).
//! Not ported (panics): maps in creative mode, a 128 x 128 map whose colours are not 16384.
//! The maps (and the id counter) are shared by the dimensions (`mapStorage`): `Net::swap_to` carries them to the world in the slot.

use super::*;
use crate::entity::{Entity, PlayerEntity};
use crate::item::ItemStack;
use crate::math_helper::floor_d;

pub const FILLED_MAP: i32 = 358;
pub const EMPTY_MAP: i32 = 395;

/// `SavedMapData.Decoration`.
#[derive(Clone, Debug, PartialEq)]
pub struct MapDecoration {
    pub kind: i8,
    pub x: i8,
    pub z: i8,
    pub rotation: i8,
}

/// `SavedMapData.Holder`: what the map remembers of a player that holds (or sees) it.
#[derive(Clone, Debug)]
pub struct MapHolder {
    /// The entity id (the world's) of the player object the holder refers to (`Holder.player`: an object that was removed makes the holder
    /// go in `tickHolder`).
    pub player: u64,
    /// The player's network id: `holdersByPlayer` is a `HashMap<PlayerEntity, Holder>` and `Entity.equals` / `hashCode` are the entity id, so a
    /// respawned player (a new object with the old one's id) finds the old player's holder.
    pub nid: i32,
    pub dirty_min_y: [i32; 128],
    pub dirty_max_y: [i32; 128],
    next_dirty_pixel: i32,
    cooldown: i32,
    decorations: Option<Vec<u8>>,
    pub step: i32,
    dirty: bool,
}

impl MapHolder {
    fn new(player: u64, nid: i32) -> Self {
        Self { player, nid, dirty_min_y: [0; 128], dirty_max_y: [127; 128], next_dirty_pixel: 0, cooldown: 0, decorations: None, step: 0, dirty: false }
    }

    /// `Holder.getUpdateData(item)`: the scale first, then (every 5th call) the decorations when they changed, else one
    /// dirty column.
    fn update_data(&mut self, scale: i8, decorations: &[(String, MapDecoration)], in_frame: bool, colors: &[u8]) -> Option<Vec<u8>> {
        if !self.dirty {
            self.dirty = true;
            return Some(vec![2, scale as u8]);
        }
        self.cooldown -= 1;
        if self.cooldown < 0 {
            self.cooldown = 4;
            let mut out = vec![0u8; decorations.len() * 3 + 1];
            out[0] = 1;
            for (i, (_, d)) in decorations.iter().enumerate() {
                out[i * 3 + 1] = ((d.kind as i32) << 4 | d.rotation as i32 & 15) as u8;
                out[i * 3 + 2] = d.x as u8;
                out[i * 3 + 3] = d.z as u8;
            }
            let mut same = !in_frame;
            match &self.decorations {
                Some(old) if old.len() == out.len() => {
                    if out.iter().zip(old.iter()).any(|(a, b)| a != b) {
                        same = false;
                    }
                }
                _ => same = false,
            }
            if !same {
                self.decorations = Some(out.clone());
                return Some(out);
            }
        }
        let var10 = (self.next_dirty_pixel.wrapping_mul(11) % 128) as usize;
        self.next_dirty_pixel = self.next_dirty_pixel.wrapping_add(1);
        if self.dirty_min_y[var10] >= 0 {
            let len = (self.dirty_max_y[var10] - self.dirty_min_y[var10] + 1) as usize;
            let start = self.dirty_min_y[var10] as usize;
            let mut out = vec![0u8; len + 3];
            out[1] = var10 as u8;
            out[2] = start as u8;
            for i in 0..len {
                out[i + 3] = colors[(i + start) * 128 + var10];
            }
            self.dirty_max_y[var10] = -1;
            self.dirty_min_y[var10] = -1;
            return Some(out);
        }
        None
    }
}

/// `SavedMapData`.
#[derive(Clone, Debug)]
pub struct MapData {
    pub center_x: i32,
    pub center_z: i32,
    pub dimension: i8,
    pub scale: i8,
    pub colors: Vec<u8>,
    pub holders: Vec<MapHolder>,
    pub decorations: Vec<(String, MapDecoration)>,
    pub dirty: bool,
}

impl MapData {
    pub(crate) fn new() -> Self {
        Self { center_x: 0, center_z: 0, dimension: 0, scale: 0, colors: vec![0; 16384], holders: Vec::new(), decorations: Vec::new(), dirty: false }
    }

    /// `SavedMapData.update(byte[])`: what the client does with the map packet 131. Byte 0 is the kind: 0 = a run of colours down the
    /// column `data[1]` from row `data[2]`, 1 = the decorations (replaced; the names are `icon-<index>`), 2 = the scale. Any other kind
    /// changes nothing. A run that leaves the 128 x 128 array, an empty array or a run without its column and row is an
    /// `ArrayIndexOutOfBoundsException` in Java; the client must survive a malformed packet (crash audit 1115 #5), so it applies the
    /// part of a run that lies inside the array (Java writes the same cells before it throws) and ignores the rest.
    pub fn update(&mut self, data: &[u8]) {
        let Some(&kind) = data.first() else { return };
        if kind == 0 {
            if data.len() < 3 {
                return;
            }
            let x = data[1] as usize;
            let y = data[2] as usize;
            for i in 0..data.len() - 3 {
                let at = (i + y) * 128 + x;
                if at >= self.colors.len() {
                    break;
                }
                self.colors[at] = data[i + 3];
            }
            self.dirty = true;
        } else if kind == 1 {
            self.decorations.clear();
            for i in 0..(data.len() - 1) / 3 {
                let kind = (data[i * 3 + 1] as i8) >> 4;
                let x = data[i * 3 + 2] as i8;
                let z = data[i * 3 + 3] as i8;
                let rotation = (data[i * 3 + 1] & 15) as i8;
                self.decorations.push((format!("icon-{i}"), MapDecoration { kind, x, z, rotation }));
            }
        } else if kind == 2 {
            if let Some(&scale) = data.get(1) {
                self.scale = scale as i8;
            }
        }
    }

    fn holder_index(&self, nid: i32) -> Option<usize> {
        self.holders.iter().position(|h| h.nid == nid)
    }

    /// `addHolder(player)`: the holder, made if there is none yet.
    fn add_holder(&mut self, player: u64, nid: i32) -> usize {
        match self.holder_index(nid) {
            Some(i) => i,
            None => {
                self.holders.push(MapHolder::new(player, nid));
                self.holders.len() - 1
            }
        }
    }

    /// `markDirty(index, minY, maxY)`: every holder has the column's range widened.
    fn mark_dirty_column(&mut self, index: usize, min_y: i32, max_y: i32) {
        self.dirty = true;
        for h in &mut self.holders {
            if h.dirty_min_y[index] < 0 || h.dirty_min_y[index] > min_y {
                h.dirty_min_y[index] = min_y;
            }
            if h.dirty_max_y[index] < 0 || h.dirty_max_y[index] < max_y {
                h.dirty_max_y[index] = max_y;
            }
        }
    }

    /// `addDecoration(type, world, id, x, z, rotation)` of an Overworld map.
    #[allow(clippy::neg_cmp_op_on_partial_ord)]
    fn add_decoration(&mut self, kind: i32, id: &str, x: f64, z: f64, rotation: f64, day_time: i64) {
        let mut kind = kind;
        let var10 = 1i32 << self.scale;
        let var11 = (x - self.center_x as f64) as f32 / var10 as f32;
        let var12 = (z - self.center_z as f64) as f32 / var10 as f32;
        let mut var13 = ((var11 * 2.0f32) as f64 + 0.5) as i32 as i8;
        let mut var14 = ((var12 * 2.0f32) as f64 + 0.5) as i32 as i8;
        let var16 = 63i32;
        let mut var15: i8;
        if var11 >= -(var16 as f32) && var12 >= -(var16 as f32) && var11 <= var16 as f32 && var12 <= var16 as f32 {
            let mut rotation = rotation;
            rotation += if rotation < 0.0 { -8.0 } else { 8.0 };
            var15 = (rotation * 16.0 / 360.0) as i32 as i8;
            if self.dimension < 0 {
                // a map of the Nether turns with the time of day (`world.getData().getTimeOfDay()` of the holder's world)
                let t = (day_time / 10) as i32;
                var15 = (t.wrapping_mul(t).wrapping_mul(34187121).wrapping_add(t.wrapping_mul(121)) >> 15 & 15) as i8;
            }
        } else {
            if !(var11.abs() < 320.0f32) || !(var12.abs() < 320.0f32) {
                self.decorations.retain(|(k, _)| k != id);
                return;
            }
            kind = 6;
            var15 = 0;
            if var11 <= -(var16 as f32) {
                var13 = ((var16 * 2) as f64 + 2.5) as i32 as i8;
            }
            if var12 <= -(var16 as f32) {
                var14 = ((var16 * 2) as f64 + 2.5) as i32 as i8;
            }
            if var11 >= var16 as f32 {
                var13 = (var16 * 2 + 1) as i8;
            }
            if var12 >= var16 as f32 {
                var14 = (var16 * 2 + 1) as i8;
            }
        }
        let d = MapDecoration { kind: kind as i8, x: var13, z: var14, rotation: var15 };
        match self.decorations.iter_mut().find(|(k, _)| k == id) {
            Some(slot) => slot.1 = d,
            None => self.decorations.push((id.to_string(), d)),
        }
    }

    /// `SavedMapData.readNbt(nbt)` as `SavedDataStorage.load` runs it: a missing key reads 0 (an empty array), a key of another
    /// type or an index outside an array is an exception that `load` catches (`printStackTrace`) AFTER the constructor made the
    /// data, so the map exists with what was read until then. A map that is not 128 x 128 is copied into the middle of the
    /// 16384 colours (`(128 - width) / 2`; the `||` of the bounds checks is always true, so a map wider or taller than 128, or
    /// a short colour array, throws at the first index outside an array). A 128 x 128 map keeps its colour array as it is.
    pub fn from_nbt(nbt: &crate::nbt::NbtCompound) -> Option<Self> {
        let mut d = Self::new();
        let _ = d.read_nbt_until_exception(nbt);
        Some(d)
    }

    fn read_nbt_until_exception(&mut self, nbt: &crate::nbt::NbtCompound) -> Option<()> {
        use crate::nbt::Nbt;
        let byte = |k: &str| match nbt.get(k) {
            None => Some(0i8),
            Some(Nbt::Byte(b)) => Some(*b),
            _ => None,
        };
        let int = |k: &str| match nbt.get(k) {
            None => Some(0i32),
            Some(Nbt::Int(b)) => Some(*b),
            _ => None,
        };
        let short = |k: &str| match nbt.get(k) {
            None => Some(0i16),
            Some(Nbt::Short(b)) => Some(*b),
            _ => None,
        };
        self.dimension = byte("dimension")?;
        self.center_x = int("xCenter")?;
        self.center_z = int("zCenter")?;
        self.scale = byte("scale")?.clamp(0, 4);
        let width = short("width")? as i32;
        let height = short("height")? as i32;
        let array = || match nbt.get("colors") {
            None => Some(Vec::new()),
            Some(Nbt::ByteArray(b)) => Some(b.clone()),
            _ => None,
        };
        if width == 128 && height == 128 {
            // (kept as it is, whatever its length: the original writes it back and only fails where it indexes past the end)
            self.colors = array()?;
        } else {
            let old = array()?;
            self.colors = vec![0u8; 16384];
            let (dx, dz) = ((128 - width) / 2, (128 - height) / 2);
            for y in 0..height {
                let row = y + dz;
                for x in 0..width {
                    let col = x + dx;
                    let (to, from) = (col as i64 + row as i64 * 128, x as i64 + y as i64 * width as i64);
                    // (the source is read first: an index outside either array is an ArrayIndexOutOfBoundsException)
                    if from < 0 || from >= old.len() as i64 || !(0..16384).contains(&to) {
                        return None;
                    }
                    self.colors[to as usize] = old[from as usize];
                }
            }
        }
        Some(())
    }

    /// `writeNbt`: the compound `SavedDataStorage.save` wraps in `data`.
    pub fn to_nbt(&self) -> crate::nbt::NbtCompound {
        use crate::nbt::Nbt;
        let mut c = crate::nbt::NbtCompound::new();
        c.put("dimension", Nbt::Byte(self.dimension));
        c.put("xCenter", Nbt::Int(self.center_x));
        c.put("zCenter", Nbt::Int(self.center_z));
        c.put("scale", Nbt::Byte(self.scale));
        c.put("width", Nbt::Short(128));
        c.put("height", Nbt::Short(128));
        c.put("colors", Nbt::ByteArray(self.colors.clone()));
        c
    }
}

/// The frame a map stack hangs in (`item.getItemFrame()`): its network id, block x / z and direction.
#[derive(Clone, Copy, Debug)]
pub struct MapFrame {
    pub network_id: i32,
    pub block_x: i32,
    pub block_z: i32,
    pub dir: i32,
}

/// What `tickHolder` reads of a player: who it is, whether it is gone, where it is and what it carries.
#[derive(Clone, Debug)]
pub struct MapPlayerView {
    pub id: u64,
    pub nid: i32,
    removed: bool,
    dimension: i32,
    x: f64,
    z: f64,
    yaw: f32,
    name: String,
    /// `(id, metadata)` of the armour and the main inventory's stacks.
    stacks: Vec<(i32, i32)>,
}

impl MapPlayerView {
    /// The view of a player (a player of another dimension, as the server keeps it for the maps' holders).
    pub fn of(p: &PlayerEntity) -> Self {
        Self {
            id: p.base.id,
            nid: p.base.network_id,
            removed: p.base.removed,
            dimension: p.base.dimension,
            x: p.base.x,
            z: p.base.z,
            yaw: p.base.yaw,
            name: p.name.to_string(),
            stacks: p.inventory.armor.iter().flatten().chain(p.inventory.items.iter().flatten()).map(|s| (s.id, s.metadata)).collect(),
        }
    }
}

/// A player as `tickHolder` sees it: one of this world (or the one being ticked), or one of another dimension.
#[derive(Clone, Copy)]
enum MapSeen<'a> {
    Here(&'a PlayerEntity),
    Away(&'a MapPlayerView),
}

impl MapSeen<'_> {
    fn nid(&self) -> i32 {
        match self {
            MapSeen::Here(p) => p.base.network_id,
            MapSeen::Away(v) => v.nid,
        }
    }

    fn removed(&self) -> bool {
        match self {
            MapSeen::Here(p) => p.base.removed,
            MapSeen::Away(v) => v.removed,
        }
    }

    fn dimension(&self) -> i32 {
        match self {
            MapSeen::Here(p) => p.base.dimension,
            MapSeen::Away(v) => v.dimension,
        }
    }

    fn name(&self) -> String {
        match self {
            MapSeen::Here(p) => p.name.to_string(),
            MapSeen::Away(v) => v.name.clone(),
        }
    }

    /// (x, z, yaw)
    fn place(&self) -> (f64, f64, f32) {
        match self {
            MapSeen::Here(p) => (p.base.x, p.base.z, p.base.yaw),
            MapSeen::Away(v) => (v.x, v.z, v.yaw),
        }
    }

    /// Whether the player carries a stack of the item (id and metadata) in the armour slots or the main inventory.
    fn carries(&self, item: &ItemStack) -> bool {
        match self {
            MapSeen::Here(p) => p.inventory.armor.iter().flatten().chain(p.inventory.items.iter().flatten()).any(|s| s.id == item.id && s.metadata == item.metadata),
            MapSeen::Away(v) => v.stacks.iter().any(|&(id, metadata)| id == item.id && metadata == item.metadata),
        }
    }
}

impl World {
    /// Whether a map has a holder that is the player `pid` (network id `nid`): the server keeps the view of a player of another dimension
    /// only for those (see [`World::foreign_map_players`]).
    pub fn map_has_holder(&self, pid: u64, nid: i32) -> bool {
        self.maps.values().any(|d| d.holders.iter().any(|h| h.player == pid && h.nid == nid))
    }

    /// `SavedDataStorage.getNextCount("map")`: the next id, and the counters go to `data/idcounts.dat` at once (an uncompressed
    /// compound of shorts; a failure is only reported, as the original prints its stack trace and goes on).
    pub fn saved_data_count_map(&mut self) -> i32 {
        let v = match self.map_count {
            None => 0i16,
            Some(c) => c.wrapping_add(1),
        };
        self.map_count = Some(v);
        if let Some(file) = &self.id_counts_file {
            let mut c = NbtCompound::new();
            c.put("map", crate::nbt::Nbt::Short(v));
            let result = crate::nbt::write_ref(&mc_jvm::JString::new(), &c)
                .map_err(|e| format!("{e:?}"))
                .and_then(|raw| file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| crate::atomic_io::write_atomic(file.as_ref(), &raw)).map_err(|e| e.to_string()));
            if let Err(e) = result {
                eprintln!("Failed to save idcounts.dat: {e}");
            }
        }
        v as i32
    }

    /// `FilledMapItem.getMapData(id, world)` (the client's `handleMapData`): the data of `map_<id>`, an empty one made (and kept) when
    /// the client has none yet.
    pub fn client_map_data(&mut self, id: i16) -> &mut MapData {
        self.maps.entry(id as i32).or_insert_with(MapData::new)
    }

    /// `FilledMapItem.getSavedMapData(stack, world)`: the id of the data of `map_<damage>`; one that does not exist is
    /// made (a map of scale 3 around the spawn) and takes a new id, which the stack's damage becomes.
    fn map_saved_data(&mut self, stack: &mut ItemStack) -> i32 {
        if self.maps.contains_key(&stack.metadata) {
            return stack.metadata;
        }
        let n = self.saved_data_count_map();
        stack.metadata = n.max(0);
        let mut d = MapData::new();
        d.scale = 3;
        let size = 128 * (1i32 << d.scale);
        // Math.round(float): (int)Math.floor(f + 0.5F)
        let round = |f: f32| (f + 0.5f32).floor() as i32;
        d.center_x = round(self.spawn_point.0 as f32 / size as f32).wrapping_mul(size);
        // (`Math.round(world.getData().getSpawnZ() / var5)`: an int division, truncating toward zero, then `Math.round(float)`)
        d.center_z = round((self.spawn_point.2.wrapping_div(size)) as f32).wrapping_mul(size);
        d.dimension = self.dimension as i8;
        d.dirty = true;
        self.maps.insert(stack.metadata, d);
        stack.metadata
    }

    /// `FilledMapItem.onResult(stack, world, player)` of a map the zoom recipe made (`map_is_scaling`): the data of the map
    /// the stack names (made when it has none), then a new map one scale up around the same centre, under the next id
    /// (`stack.setDamage`). Returns the stack's new damage.
    pub fn map_on_result(&mut self, stack: &ItemStack) -> i32 {
        let mut st = stack.clone();
        // (`getSavedMapData` makes no data on a client - `!world.isMultiplayer` - and `onResult` then reads `scale` of null)
        assert!(!self.is_multiplayer || self.maps.contains_key(&st.metadata), "FilledMapItem.onResult of a map the client has no data of (NullPointerException) is not ported");
        let key = self.map_saved_data(&mut st);
        let (scale, center_x, center_z, dimension) = {
            let d = &self.maps[&key];
            (d.scale, d.center_x, d.center_z, d.dimension)
        };
        // (a client's id counter is not the server's: it starts at 0 and never reads idcounts.dat, so a guessed id would overwrite
        // a map the client has, the held one included; the predicted map takes the first id past the client's own, and the
        // server's packets bring its data under the server's id)
        let n = if self.is_multiplayer { self.maps.keys().next_back().map_or(0, |&m| m + 1) } else { self.saved_data_count_map() };
        st.metadata = n.max(0);
        let mut d = MapData::new();
        d.scale = (scale + 1).min(4);
        d.center_x = center_x;
        d.center_z = center_z;
        d.dimension = dimension;
        d.dirty = true;
        self.maps.insert(st.metadata, d);
        st.metadata
    }

    /// `EmptyMapItem.startUsing(stack, world, player)`: a new map around the player, the empty map(s) used up; the stack
    /// that results (the filled map when the last empty one was used) or `stack` itself.
    pub fn player_use_empty_map(&mut self, p: &mut PlayerEntity) -> bool {
        self.use_empty_map(p, true)
    }

    /// The same `EmptyMapItem.startUsing` on the CLIENT's world and player (`ClientPlayerInteractionManager.useItem`): the stack handed back is
    /// stored as it is, a creative player's old size and damage are not put back (that is the server's `ServerPlayerInteractionManager.useItem`).
    pub fn client_use_empty_map(&mut self, p: &mut PlayerEntity) -> bool {
        self.use_empty_map(p, false)
    }

    fn use_empty_map(&mut self, p: &mut PlayerEntity, server: bool) -> bool {
        let sel = p.held_idx();
        let n = self.saved_data_count_map();
        let filled = ItemStack::new(FILLED_MAP, 1, n);
        let mut d = MapData::new();
        d.scale = 0;
        let size = 128 * (1i32 << d.scale);
        // Math.round(double) is a long: (long)Math.floor(a + 0.5)
        let round = |a: f64| (a + 0.5).floor() as i64;
        d.center_x = (round(p.base.x / size as f64) * size as i64) as i32;
        d.center_z = (round(p.base.z / size as f64) * size as i64) as i32;
        d.dimension = self.dimension as i8;
        d.dirty = true;
        self.maps.insert(n.max(0), d);
        let stack = p.inventory.items[sel].as_mut().expect("the held empty map");
        let (old_size, old_damage) = (stack.size, stack.metadata);
        stack.size -= 1;
        if stack.size <= 0 {
            // (ServerPlayerInteractionManager.useItem, creative: the new stack gets the old size)
            let mut filled = filled;
            if server && p.abilities.creative_mode {
                super::tools::creative_use_item_restore(&mut filled, old_size, old_damage);
            }
            p.inventory.items[sel] = Some(filled);
            return true;
        }
        let mut copy = filled.copy();
        if !p.inventory.add_item(&mut copy, p.abilities.creative_mode) {
            self.player_drop_item(p, filled);
        }
        if server && p.abilities.creative_mode {
            let st = p.inventory.items[sel].as_mut().expect("the held empty map");
            st.size = old_size;
        }
        true
    }

    /// `PlayerInventory.tick()` for one slot: `FilledMapItem.tick(stack, world, player, slot, selected)`.
    pub fn map_item_tick(&mut self, p: &mut PlayerEntity, slot: usize, selected: bool) {
        // FilledMapItem.tick: `if (!world.isMultiplayer)` - a client's maps are what packet 131 says
        if self.is_multiplayer {
            return;
        }
        let Some(mut stack) = p.inventory.items[slot].clone() else { return };
        if stack.id != FILLED_MAP {
            return;
        }
        let key = self.map_saved_data(&mut stack);
        p.inventory.items[slot].as_mut().expect("the stack").metadata = stack.metadata;
        self.map_tick_holder(Some(p), key, p.base.id, &stack, None);
        if selected {
            self.map_update(key, p);
        }
    }

    /// `FilledMapItem.getUpdatePacket(stack, world, player)` for a stack in the player's inventory: the update data, or
    /// none. A map without data of its own gets it made here too (the stack's damage changes).
    pub fn map_update_data(&mut self, p: &mut PlayerEntity, slot: usize) -> Option<(i16, Vec<u8>)> {
        let mut stack = p.inventory.items[slot].clone()?;
        if stack.id != FILLED_MAP {
            return None;
        }
        let key = self.map_saved_data(&mut stack);
        p.inventory.items[slot].as_mut().expect("the stack").metadata = stack.metadata;
        let data = self.maps.get_mut(&key).expect("map data");
        let i = data.holder_index(p.base.network_id)?;
        let mut holder = data.holders[i].clone();
        let out = holder.update_data(data.scale, &data.decorations, false, &data.colors);
        data.holders[i] = holder;
        out.map(|d| (stack.metadata as i16, d))
    }

    /// The tracker's part for an item frame holding a map (every 10th tick): for each player of the world
    /// (`tickHolder(player, stack)`, then `getUpdatePacket`): the player's entity id, the map id and the update data.
    pub fn map_frame_tick(&mut self, frame: u64, players: &[u64]) -> Vec<(u64, i16, Vec<u8>)> {
        let Some(Entity::Hanging(mut h)) = self.entity_map.remove(&frame) else { return Vec::new() };
        let info = MapFrame { network_id: h.base.network_id, block_x: h.block_x, block_z: h.block_z, dir: h.dir };
        let mut out = Vec::new();
        if let crate::entity::HangingKind::ItemFrame { item: Some(stack), .. } = &mut h.kind {
            if stack.id == FILLED_MAP {
                let key = self.map_saved_data(stack);
                for &pid in players {
                    // (only the players of this world are holders: an id of another world's player is none here)
                    if !matches!(self.entity_map.get(&pid), Some(Entity::Player(_))) {
                        continue;
                    }
                    self.map_tick_holder(None, key, pid, stack, Some(info));
                    let nid = match self.entity_map.get(&pid) {
                        Some(Entity::Player(p)) => p.base.network_id,
                        _ => continue,
                    };
                    let data = self.maps.get_mut(&key).expect("map data");
                    if let Some(i) = data.holder_index(nid) {
                        let mut holder = data.holders[i].clone();
                        if let Some(d) = holder.update_data(data.scale, &data.decorations, true, &data.colors) {
                            out.push((pid, stack.metadata as i16, d));
                        }
                        data.holders[i] = holder;
                    }
                }
            }
        }
        self.entity_map.insert(frame, Entity::Hanging(h));
        out
    }

    /// `ItemFrameEntity.removeItem(item)`: a map's decoration of the frame goes.
    pub fn map_frame_remove_item(&mut self, stack: &ItemStack, frame_network_id: i32) {
        if stack.id == FILLED_MAP {
            let mut s = stack.clone();
            let key = self.map_saved_data(&mut s);
            let name = format!("frame-{frame_network_id}");
            self.maps.get_mut(&key).expect("map data").decorations.retain(|(k, _)| *k != name);
        }
    }

    /// The player `pid` (network id `nid`) as `tickHolder` sees it: the player being ticked (`cur`, live), the world's entity, or - the maps
    /// being the dimensions' common storage and a holder a Java object that lives wherever its player is - a player of another dimension
    /// (`World::foreign_map_players`, kept by the server): its object is the same one, its state as of its last tick.
    fn map_player<'a>(entity_map: &'a crate::pos_hash::PosMap<u64, Entity>, cur: Option<&'a PlayerEntity>, foreign: &'a [MapPlayerView], pid: u64, nid: i32) -> Option<MapSeen<'a>> {
        if let Some(c) = cur {
            if c.base.id == pid && c.base.network_id == nid {
                return Some(MapSeen::Here(c));
            }
        }
        // (the ids are each world's own: an entity of this world with that id is the player only when the network id says so)
        match entity_map.get(&pid) {
            Some(Entity::Player(p)) if p.base.network_id == nid => Some(MapSeen::Here(p)),
            _ => foreign.iter().find(|p| p.id == pid && p.nid == nid).map(MapSeen::Away),
        }
    }

    /// The network id of the player of this world `pid` (the one being ticked or in the map).
    fn map_nid_of(entity_map: &crate::pos_hash::PosMap<u64, Entity>, cur: Option<&PlayerEntity>, pid: u64) -> Option<i32> {
        if let Some(c) = cur {
            if c.base.id == pid {
                return Some(c.base.network_id);
            }
        }
        match entity_map.get(&pid) {
            Some(Entity::Player(p)) => Some(p.base.network_id),
            _ => None,
        }
    }

    /// `SavedMapData.tickHolder(player, item)`.
    fn map_tick_holder(&mut self, cur: Option<&PlayerEntity>, key: i32, player: u64, item: &ItemStack, frame: Option<MapFrame>) {
        let em = &self.entity_map;
        let foreign = &self.foreign_map_players[..];
        let day_time = self.day_time;
        let data = self.maps.get_mut(&key).expect("map data");
        let me = Self::map_player(em, cur, foreign, player, Self::map_nid_of(em, cur, player).expect("the player of the holder")).expect("the player of the holder");
        if data.holder_index(me.nid()).is_none() {
            data.holders.push(MapHolder::new(player, me.nid()));
        }
        if !me.carries(item) {
            let name = me.name();
            data.decorations.retain(|(k, _)| *k != name);
        }
        let mut i = 0;
        while i < data.holders.len() {
            let (pid, pnid) = (data.holders[i].player, data.holders[i].nid);
            let view = Self::map_player(em, cur, foreign, pid, pnid);
            let keep = match view {
                Some(v) => !v.removed() && (v.carries(item) || frame.is_some()),
                None => false,
            };
            if keep {
                let v = view.expect("a holder's player");
                if frame.is_none() && v.dimension() == data.dimension as i32 {
                    let name = v.name();
                    let (x, z, yaw) = v.place();
                    data.add_decoration(0, &name, x, z, yaw as f64, day_time);
                }
            } else {
                data.holders.remove(i);
            }
            // (the list is walked by index and an entry that goes is not made up for: the next one is skipped)
            i += 1;
        }
        if let Some(f) = frame {
            data.add_decoration(1, &format!("frame-{}", f.network_id), f.block_x as f64, f.block_z as f64, (f.dir * 90) as f64, day_time);
        }
    }

    /// A player's entity id changed with its dimension (`PlayerManager.changeDimension` moves the same object): the holders of the maps
    /// it holds follow it.
    pub fn map_player_moved(&mut self, old: u64, new: u64) {
        for d in self.maps.values_mut() {
            for h in d.holders.iter_mut() {
                if h.player == old {
                    h.player = new;
                }
            }
        }
    }

    /// `FilledMapItem.update(world, entity, data)` for a player: the map repainted a few columns at a time around the
    /// player.
    fn map_update(&mut self, key: i32, p: &PlayerEntity) {
        let mut data = self.maps.remove(&key).expect("map data");
        if self.dimension == data.dimension as i32 {
            self.map_paint(&mut data, p);
        }
        self.maps.insert(key, data);
    }

    #[allow(clippy::if_same_then_else)]
    fn map_paint(&mut self, data: &mut MapData, p: &PlayerEntity) {
        let no_sky = !self.has_sky_light;
        let var4 = 128i32;
        let var5 = 128i32;
        let var6 = 1i32 << data.scale;
        let var7 = data.center_x;
        let var8 = data.center_z;
        let var9 = floor_d(p.base.x - var7 as f64) / var6 + var4 / 2;
        let var10 = floor_d(p.base.z - var8 as f64) / var6 + var5 / 2;
        let mut var11 = 128 / var6;
        if no_sky {
            var11 /= 2;
        }
        let hi = data.add_holder(p.base.id, p.base.network_id);
        data.holders[hi].step += 1;
        let step = data.holders[hi].step;
        // (packed ice, `bp_packed_ice`: ice's colour, though its material is dirt's)
        let block_color = |id: i32| -> i32 { if id == crate::bp_ext::blocks::PACKED_ICE { 5 } else { crate::block::by_id(id).expect("a registered block").material.props().map_color } };
        let liquid = |id: i32| -> bool { crate::block::by_id(id).expect("a registered block").material.props().liquid };
        for var13 in (var9 - var11 + 1)..(var9 + var11) {
            if (var13 & 15) != (step & 15) {
                continue;
            }
            let mut var14 = 255i32;
            let mut var15 = 0i32;
            let mut var16 = 0.0f64;
            for var18 in (var10 - var11 - 1)..(var10 + var11) {
                if var13 >= 0 && var18 >= -1 && var13 < var4 && var18 < var5 {
                    let var19 = var13 - var9;
                    let var20 = var18 - var10;
                    let var21 = var19 * var19 + var20 * var20 > (var11 - 2) * (var11 - 2);
                    let var22 = (var7 / var6 + var13 - var4 / 2) * var6;
                    let var23 = (var8 / var6 + var18 - var5 / 2) * var6;
                    let mut var24 = [0i32; 256];
                    let (cx, cz) = (var22 >> 4, var23 >> 4);
                    // `world.getChunk(x, z)` loads or generates the chunk (the server's `forceLoad`); a world without a chunk source
                    // answers the `EmptyChunk` for a missing one, and the whole block of the pixel is skipped (`if (!chunk.isEmpty())`)
                    if self.source.is_none() && !self.is_chunk_loaded_at(cx, cz) {
                        continue;
                    }
                    if self.source.is_some() {
                        self.chunk_at(cx, cz);
                    }
                    let var26 = var22 & 15;
                    let var27 = var23 & 15;
                    let mut var28 = 0i32;
                    let mut var29 = 0.0f64;
                    if no_sky {
                        // a world without sky: dirt or stone by a hash of the position, at a height of 100
                        let mut var31 = var22.wrapping_add(var23.wrapping_mul(231871));
                        var31 = var31.wrapping_mul(var31).wrapping_mul(31287121).wrapping_add(var31.wrapping_mul(11));
                        if (var31 >> 20 & 1) == 0 {
                            var24[3] += 10;
                        } else {
                            var24[1] += 10;
                        }
                        var29 = 100.0;
                    }
                    for var41 in 0..(if no_sky { 0 } else { var6 }) {
                        for var32 in 0..var6 {
                            let chunk = self.chunk_at(cx, cz);
                            let mut var33 = chunk.get_height(var41 + var26, var32 + var27) + 1;
                            let mut var34 = 0i32;
                            if var33 > 1 {
                                loop {
                                    let mut var35 = true;
                                    var34 = chunk.get_block(var41 + var26, var33 - 1, var32 + var27);
                                    if var34 == 0 {
                                        var35 = false;
                                    } else if var33 > 0 && var34 > 0 && block_color(var34) == 0 {
                                        var35 = false;
                                    }
                                    if !var35 {
                                        var33 -= 1;
                                        if var33 <= 0 {
                                            break;
                                        }
                                        var34 = chunk.get_block(var41 + var26, var33 - 1, var32 + var27);
                                    }
                                    if !(var33 > 0 && !var35) {
                                        break;
                                    }
                                }
                                if var33 > 0 && var34 != 0 && liquid(var34) {
                                    let mut var36 = var33 - 1;
                                    loop {
                                        let var37 = chunk.get_block(var41 + var26, var36, var32 + var27);
                                        var36 -= 1;
                                        var28 += 1;
                                        if !(var36 > 0 && var37 != 0 && liquid(var37)) {
                                            break;
                                        }
                                    }
                                }
                            }
                            var29 += var33 as f64 / (var6 * var6) as f64;
                            var24[var34 as usize] += 1;
                        }
                    }
                    let var39 = var28 / (var6 * var6);
                    let mut var42 = 0i32;
                    let mut var43 = 0usize;
                    for (var44, &n) in var24.iter().enumerate() {
                        if n > var42 {
                            var43 = var44;
                            var42 = n;
                        }
                    }
                    let parity = (var13 + var18) & 1;
                    let mut var45 = (var29 - var16) * 4.0 / (var6 + 4) as f64 + (parity as f64 - 0.5) * 0.4;
                    let mut var47 = 1i32;
                    if var45 > 0.6 {
                        var47 = 2;
                    }
                    if var45 < -0.6 {
                        var47 = 0;
                    }
                    let mut var48 = 0i32;
                    if var43 > 0 {
                        let c = block_color(var43 as i32);
                        if c == 12 {
                            var45 = var39 as f64 * 0.1 + parity as f64 * 0.2;
                            var47 = 1;
                            if var45 < 0.5 {
                                var47 = 2;
                            }
                            if var45 > 0.9 {
                                var47 = 0;
                            }
                        }
                        var48 = c;
                    }
                    var16 = var29;
                    if var18 >= 0 && var19 * var19 + var20 * var20 < var11 * var11 && (!var21 || parity != 0) {
                        let idx = (var13 + var18 * var4) as usize;
                        let var51 = data.colors[idx] as i8 as i32;
                        let var38 = (var48 * 4 + var47) as i8;
                        if var51 != var38 as i32 {
                            if var14 > var18 {
                                var14 = var18;
                            }
                            if var15 < var18 {
                                var15 = var18;
                            }
                            data.colors[idx] = var38 as u8;
                        }
                    }
                }
            }
            if var14 <= var15 {
                data.mark_dirty_column(var13 as usize, var14, var15);
            }
        }
    }
}

impl crate::crafting::MapAccess for World {
    fn backports(&self) -> mc_backports::Backports {
        self.backports
    }

    fn saved_map_scale(&mut self, stack: &mut ItemStack) -> Option<i8> {
        // (`getSavedMapData` of a client world: the data it has, none made - `UpscaleMapRecipe.matches` then says no)
        if self.is_multiplayer {
            return self.maps.get(&stack.metadata).map(|d| d.scale);
        }
        let key = self.map_saved_data(stack);
        Some(self.maps[&key].scale)
    }
}

#[cfg(test)]
mod foreign_view_tests;

#[cfg(test)]
mod update_tests {
    use super::*;

    /// Crash audit 1115 #5: packet 131 data that is empty, short, or runs past the 128 x 128 array was an `assert!` on the main thread.
    #[test]
    fn a_malformed_map_packet_does_not_panic_and_keeps_what_fits() {
        let mut m = MapData::new();
        for bad in [&[][..], &[0][..], &[0, 1][..], &[2][..], &[9, 9, 9][..]] {
            m.update(bad);
        }
        assert!(m.colors.iter().all(|&c| c == 0) && m.scale == 0);
        // a run from row 200 is outside the array
        m.update(&[0, 0, 200, 1]);
        assert!(m.colors.iter().all(|&c| c == 0));
        // a run that starts inside and leaves the array keeps the cells that fit (row 127: one cell, the second one is outside)
        m.update(&[0, 5, 127, 7, 8]);
        assert_eq!(m.colors[127 * 128 + 5], 7);
        assert_eq!(m.colors.iter().filter(|&&c| c != 0).count(), 1);
        m.update(&[2, 3]);
        assert_eq!(m.scale, 3);
    }
}
