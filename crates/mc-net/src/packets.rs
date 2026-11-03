//! The packets whose codecs are not plain field sequences: nullable fields, conditional parts, compressed data,
//! synced data, enums (`WorldGeneratorType`, `GameMode`). Each follows the decompiled class statement by statement.
#![allow(non_snake_case)]

use crate::*;
use mc_jvm::hash_map::JavaHashMap;

macro_rules! dump_fields {
    ($s:expr; $($f:ident),*) => {{
        let mut out = String::new();
        $( out.push_str(concat!(stringify!($f), "=")); out.push_str(&$s.$f.dump()); out.push(';'); )*
        out
    }};
}

/// A `java.util.List` dump (`list[a,b,]`).
pub fn dump_list<T: Dump>(v: &[T]) -> String {
    let mut s = String::from("list[");
    for x in v {
        s.push_str(&x.dump());
        s.push(',');
    }
    s.push(']');
    s
}

// ---- WorldGeneratorType / GameMode

/// `WorldGeneratorType` (instances by id; `byKey` ignores case).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GeneratorType {
    pub id: i32,
    pub key: &'static str,
    pub version: i32,
    pub visible: bool,
    pub versioned: bool,
}

pub const GEN_DEFAULT: GeneratorType = GeneratorType { id: 0, key: "default", version: 1, visible: true, versioned: true };
pub const GEN_FLAT: GeneratorType = GeneratorType { id: 1, key: "flat", version: 0, visible: true, versioned: false };
pub const GEN_LARGE_BIOMES: GeneratorType = GeneratorType { id: 2, key: "largeBiomes", version: 0, visible: true, versioned: false };
pub const GEN_DEFAULT_1_1: GeneratorType = GeneratorType { id: 8, key: "default_1_1", version: 0, visible: false, versioned: false };

impl GeneratorType {
    /// `byKey`: `BY_ID` order (default, flat, largeBiomes, default_1_1), `equalsIgnoreCase`.
    pub fn by_key(key: &JString) -> Option<GeneratorType> {
        [GEN_DEFAULT, GEN_FLAT, GEN_LARGE_BIOMES, GEN_DEFAULT_1_1]
            .into_iter()
            .find(|g| equals_ignore_case(key.units(), g.key))
    }
}

/// `String.equalsIgnoreCase` against an ASCII key (per char: equal, equal upper case, or equal lower case of the upper
/// case).
fn equals_ignore_case(a: &[u16], b: &str) -> bool {
    let b: Vec<u16> = b.encode_utf16().collect();
    if a.len() != b.len() {
        return false;
    }
    let up = |c: u16| -> u16 {
        match char::from_u32(c as u32) {
            Some(ch) => {
                let mut it = ch.to_uppercase();
                match (it.next(), it.next()) {
                    (Some(u), None) if (u as u32) < 0x10000 => u as u32 as u16,
                    _ => c,
                }
            }
            None => c,
        }
    };
    let low = |c: u16| -> u16 {
        match char::from_u32(c as u32) {
            Some(ch) => {
                let mut it = ch.to_lowercase();
                match (it.next(), it.next()) {
                    (Some(l), None) if (l as u32) < 0x10000 => l as u32 as u16,
                    _ => c,
                }
            }
            None => c,
        }
    };
    a.iter().zip(b.iter()).all(|(&x, &y)| x == y || up(x) == up(y) || low(up(x)) == low(up(y)))
}

impl Dump for GeneratorType {
    fn dump(&self) -> String {
        format!(
            "obj{{id={};key={};version={};visible={};versioned={};}}",
            self.id,
            JString(self.key.encode_utf16().collect()).dump(),
            self.version,
            self.visible.dump(),
            self.versioned.dump()
        )
    }
}

/// `WorldSettings.GameMode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameMode {
    NotSet,
    Survival,
    Creative,
    Adventure,
    /// The extension `spectator-mode` (SPECTATOR, not vanilla): id 3. A vanilla `byId` reads it as survival.
    Spectator,
}

impl GameMode {
    pub fn id(self) -> i32 {
        match self {
            GameMode::NotSet => -1,
            GameMode::Survival => 0,
            GameMode::Creative => 1,
            GameMode::Adventure => 2,
            GameMode::Spectator => 3,
        }
    }
    /// `byId`: the first mode with the id, else survival.
    pub fn by_id(id: i32) -> GameMode {
        [GameMode::NotSet, GameMode::Survival, GameMode::Creative, GameMode::Adventure, GameMode::Spectator]
            .into_iter()
            .find(|m| m.id() == id)
            .unwrap_or(GameMode::Survival)
    }
}

impl Dump for GameMode {
    fn dump(&self) -> String {
        match self {
            GameMode::NotSet => "NOT_SET",
            GameMode::Survival => "SURVIVAL",
            GameMode::Creative => "CREATIVE",
            GameMode::Adventure => "ADVENTURE",
            GameMode::Spectator => "SPECTATOR",
        }
        .into()
    }
}

// ---- synced data (entity metadata)

#[derive(Clone, Debug)]
pub enum SyncedValue {
    Byte(i8),
    Short(i16),
    Int(i32),
    Float(f32),
    Str(JString),
    Item(Option<NetItem>),
    Vec3i(i32, i32, i32),
}

/// `SyncedData.Entry`.
#[derive(Clone, Debug)]
pub struct SyncedEntry {
    pub type_: i32,
    pub id: i32,
    pub value: Option<SyncedValue>,
    pub dirty: bool,
}

impl Dump for SyncedEntry {
    fn dump(&self) -> String {
        let v = match &self.value {
            None => "null".to_string(),
            Some(SyncedValue::Byte(v)) => v.dump(),
            Some(SyncedValue::Short(v)) => v.dump(),
            Some(SyncedValue::Int(v)) => v.dump(),
            Some(SyncedValue::Float(v)) => v.dump(),
            Some(SyncedValue::Str(v)) => v.dump(),
            Some(SyncedValue::Item(v)) => v.dump(),
            Some(SyncedValue::Vec3i(x, y, z)) => format!("obj{{x={x};y={y};z={z};}}"),
        };
        format!("obj{{type={};id={};value={};dirty={};}}", self.type_, self.id, v, self.dirty.dump())
    }
}

/// `SyncedData.deserialize`: entries until a 127 byte; null (None) when there are none; an entry of type 7 consumes
/// nothing and is a null element.
pub fn synced_deserialize(r: &mut In) -> Result<Option<Vec<Option<SyncedEntry>>>, NetError> {
    let mut list: Option<Vec<Option<SyncedEntry>>> = None;
    let mut b = r.byte()?;
    while b != 127 {
        let l = list.get_or_insert_with(Vec::new);
        let t = ((b as i32) & 224) >> 5;
        let id = (b as i32) & 31;
        let value = match t {
            0 => Some(SyncedValue::Byte(r.byte()?)),
            1 => Some(SyncedValue::Short(r.short()?)),
            2 => Some(SyncedValue::Int(r.int()?)),
            3 => Some(SyncedValue::Float(r.float()?)),
            4 => Some(SyncedValue::Str(r.string(64)?)),
            5 => Some(SyncedValue::Item(r.item()?)),
            6 => {
                let (x, y, z) = (r.int()?, r.int()?, r.int()?);
                Some(SyncedValue::Vec3i(x, y, z))
            }
            _ => None,
        };
        l.push(value.map(|v| SyncedEntry { type_: t, id, value: Some(v), dirty: true }));
        b = r.byte()?;
    }
    Ok(list)
}

fn synced_write_entry(w: &mut Out, e: Option<&SyncedEntry>) -> Result<(), NetError> {
    let e = e.ok_or(NetError::NullPointer)?;
    w.byte(((e.type_ << 5 | e.id & 31) & 0xFF) as i8);
    match (e.type_, &e.value) {
        (0, Some(SyncedValue::Byte(v))) => w.byte(*v),
        (1, Some(SyncedValue::Short(v))) => w.short(*v),
        (2, Some(SyncedValue::Int(v))) => w.int(*v),
        (3, Some(SyncedValue::Float(v))) => w.float(*v),
        (4, Some(SyncedValue::Str(v))) => w.string(v)?,
        (5, Some(SyncedValue::Item(v))) => w.item(v)?,
        // an item entry with no value yet (an empty item frame): Packet.writeItem(null)
        (5, None) => w.item(&None)?,
        (6, Some(SyncedValue::Vec3i(x, y, z))) => {
            w.int(*x);
            w.int(*y);
            w.int(*z);
        }
        (0..=6, None) => return Err(NetError::NullPointer),
        (0..=6, _) => return Err(NetError::Other("ClassCastException")),
        _ => {}
    }
    Ok(())
}

/// `SyncedData.serialize(List, DataOutput)`.
pub fn synced_serialize_list(w: &mut Out, list: &Option<Vec<Option<SyncedEntry>>>) -> Result<(), NetError> {
    if let Some(l) = list {
        for e in l {
            synced_write_entry(w, e.as_ref())?;
        }
    }
    w.byte(127);
    Ok(())
}

/// `SyncedData`: the entity's metadata, entries keyed by id in a `HashMap<Integer, Entry>` (its iteration order is
/// the serialization order). The entries live in `vals`, kept in that iteration order; `slot` maps an id to its
/// position, and `order` (a key-only `JavaHashMap`) is the oracle for the order, consulted only when an id is added.
#[derive(Clone, Debug)]
pub struct SyncedData {
    order: JavaHashMap<(), i32>,
    slot: [u8; 32],
    vals: Vec<SyncedEntry>,
    pub empty: bool,
    pub dirty: bool,
}

const NO_SLOT: u8 = 0xFF;

impl Default for SyncedData {
    fn default() -> Self {
        Self { order: JavaHashMap::new(), slot: [NO_SLOT; 32], vals: Vec::new(), empty: false, dirty: false }
    }
}

impl SyncedData {
    pub fn new() -> Self {
        Self { empty: true, ..Self::default() }
    }
    /// The position of a registered id.
    #[inline]
    fn pos(&self, id: i32) -> Option<usize> {
        if (0..32).contains(&id) {
            let s = self.slot[id as usize];
            if s != NO_SLOT {
                return Some(s as usize);
            }
        }
        None
    }
    /// `entries.put(id, entry)`: replaces in place, or adds the id and re-sorts the entries into the map's order.
    fn put(&mut self, id: i32, entry: SyncedEntry) {
        if let Some(i) = self.pos(id) {
            self.vals[i] = entry;
            return;
        }
        assert!((0..32).contains(&id), "a synced id outside 0..31 is not ported");
        self.order.insert(id, ());
        self.slot[id as usize] = self.vals.len() as u8;
        self.vals.push(entry);
        let mut old: Vec<Option<SyncedEntry>> = std::mem::take(&mut self.vals).into_iter().map(Some).collect();
        for (i, k) in self.order.key_list().into_iter().enumerate() {
            let at = self.slot[k as usize] as usize;
            self.vals.push(old[at].take().expect("one entry per id"));
            self.slot[k as usize] = i as u8;
        }
    }
    #[inline]
    fn entry_mut(&mut self, id: i32) -> &mut SyncedEntry {
        let i = self.pos(id).expect("a registered entry");
        &mut self.vals[i]
    }
    /// `register(id, value)`: the type from the value's class; ids above 31 and duplicates are errors.
    pub fn register(&mut self, id: i32, value: SyncedValue) -> Result<(), NetError> {
        let t = match &value {
            SyncedValue::Byte(_) => 0,
            SyncedValue::Short(_) => 1,
            SyncedValue::Int(_) => 2,
            SyncedValue::Float(_) => 3,
            SyncedValue::Str(_) => 4,
            SyncedValue::Item(_) => 5,
            SyncedValue::Vec3i(..) => 6,
        };
        if id > 31 || self.pos(id).is_some() {
            return Err(NetError::Other("IllegalArgumentException"));
        }
        self.put(id, SyncedEntry { type_: t, id, value: Some(value), dirty: true });
        self.empty = false;
        Ok(())
    }
    /// `add(type, id)`: an entry without a value yet (`new Entry(id, type, null)`: the arguments are swapped, so `type` is
    /// the entry's id and `id` its type).
    pub fn add(&mut self, id: i32, type_: i32) {
        self.put(id, SyncedEntry { type_, id, value: None, dirty: true });
        self.empty = false;
    }
    /// Whether `id` is registered.
    pub fn has(&self, id: i32) -> bool {
        self.pos(id).is_some()
    }
    pub fn is_empty(&self) -> bool {
        self.empty
    }
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }
    /// `update(id, value)`: stored (entry and data dirty) unless equal to the current value (`Object.equals`: floats by
    /// bits, items by identity - pass `item_changed` for an item value that is a different object).
    pub fn update(&mut self, id: i32, value: SyncedValue, item_changed: bool) {
        let i = self.pos(id).expect("a registered entry");
        let e = &mut self.vals[i];
        let same = match (&e.value, &value) {
            (Some(SyncedValue::Byte(a)), SyncedValue::Byte(b)) => a == b,
            (Some(SyncedValue::Short(a)), SyncedValue::Short(b)) => a == b,
            (Some(SyncedValue::Int(a)), SyncedValue::Int(b)) => a == b,
            (Some(SyncedValue::Float(a)), SyncedValue::Float(b)) => a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()),
            (Some(SyncedValue::Str(a)), SyncedValue::Str(b)) => a == b,
            (Some(SyncedValue::Item(_)), SyncedValue::Item(_)) => !item_changed,
            _ => false,
        };
        if !same {
            e.value = Some(value);
            e.dirty = true;
            self.dirty = true;
        }
    }
    /// The entry holds `value` without becoming dirty (Java's entry is the live object: an item stack that changes in
    /// place is what the next send shows).
    pub fn set_silent(&mut self, id: i32, value: SyncedValue) {
        self.entry_mut(id).value = Some(value);
    }
    /// `markDirty(id)`.
    pub fn mark_dirty(&mut self, id: i32) {
        self.entry_mut(id).dirty = true;
        self.dirty = true;
    }
    /// The current value of an entry.
    pub fn value(&self, id: i32) -> Option<&SyncedValue> {
        self.pos(id).and_then(|i| self.vals[i].value.as_ref())
    }
    /// `collectDirty()`: the dirty entries in map order (if the data is dirty), clearing both flags.
    pub fn collect_dirty(&mut self) -> Option<Vec<Option<SyncedEntry>>> {
        let mut out: Option<Vec<Option<SyncedEntry>>> = None;
        if self.dirty {
            for e in &mut self.vals {
                if e.dirty {
                    e.dirty = false;
                    out.get_or_insert_with(Vec::new).push(Some(e.clone()));
                }
            }
        }
        self.dirty = false;
        out
    }
    /// `getAll()`: every entry in map order (None when empty).
    pub fn get_all(&self) -> Option<Vec<Option<SyncedEntry>>> {
        if self.vals.is_empty() {
            None
        } else {
            Some(self.vals.iter().cloned().map(Some).collect())
        }
    }
    /// `serialize(DataOutput)`: the entries in map order, then 127.
    pub fn serialize(&self, w: &mut Out) -> Result<(), NetError> {
        for e in &self.vals {
            synced_write_entry(w, Some(e))?;
        }
        w.byte(127);
        Ok(())
    }
}

fn dump_synced_list(l: &Option<Vec<Option<SyncedEntry>>>) -> String {
    match l {
        None => "null".into(),
        Some(v) => dump_list(v),
    }
}

// ---- Login (1), PlayerRespawn (9)

#[derive(Clone, Debug, Default)]
pub struct Login {
    pub gameVersion: i32,
    pub generatorType: Option<GeneratorType>,
    pub hardcore: bool,
    pub gameMode: Option<GameMode>,
    pub dimension: i32,
    pub difficulty: i8,
    pub worldHeight: i8,
    pub maxPlayerCount: i8,
}
impl Packet for Login {
    fn id(&self) -> u8 {
        1
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.gameVersion = r.int()?;
        let key = r.string(16)?;
        self.generatorType = Some(GeneratorType::by_key(&key).unwrap_or(GEN_DEFAULT));
        let mut m = r.byte()? as i32;
        self.hardcore = (m & 8) == 8;
        m &= -9;
        self.gameMode = Some(GameMode::by_id(m));
        self.dimension = r.byte()? as i32;
        self.difficulty = r.byte()?;
        self.worldHeight = r.byte()?;
        self.maxPlayerCount = r.byte()?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.gameVersion);
        let key = self.generatorType.map(|g| g.key).unwrap_or("");
        w.string(&JString(key.encode_utf16().collect()))?;
        let mut m = self.gameMode.ok_or(NetError::NullPointer)?.id();
        if self.hardcore {
            m |= 8;
        }
        w.byte(m as i8);
        w.byte(self.dimension as i8);
        w.byte(self.difficulty);
        w.byte(self.worldHeight);
        w.byte(self.maxPlayerCount);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        let n = self.generatorType.map(|g| g.key.len() as i32).unwrap_or(0);
        Ok(6 + 2 * n + 4 + 4 + 1 + 1 + 1)
    }
    fn dump(&self) -> String {
        dump_fields!(self; gameVersion, generatorType, hardcore, gameMode, dimension, difficulty, worldHeight, maxPlayerCount)
    }
}

#[derive(Clone, Debug, Default)]
pub struct PlayerRespawn {
    pub dimension: i32,
    pub difficulty: i32,
    pub worldHeight: i32,
    pub gameMode: Option<GameMode>,
    pub generatorType: Option<GeneratorType>,
}
impl Packet for PlayerRespawn {
    fn id(&self) -> u8 {
        9
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.dimension = r.int()?;
        self.difficulty = r.byte()? as i32;
        self.gameMode = Some(GameMode::by_id(r.byte()? as i32));
        self.worldHeight = r.short()? as i32;
        let key = r.string(16)?;
        self.generatorType = Some(GeneratorType::by_key(&key).unwrap_or(GEN_DEFAULT));
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.dimension);
        w.byte(self.difficulty as i8);
        w.byte(self.gameMode.ok_or(NetError::NullPointer)?.id() as i8);
        w.short(self.worldHeight as i16);
        let g = self.generatorType.ok_or(NetError::NullPointer)?;
        w.string(&JString(g.key.encode_utf16().collect()))?;
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(8 + self.generatorType.map(|g| g.key.len() as i32).unwrap_or(0))
    }
    fn dump(&self) -> String {
        dump_fields!(self; dimension, difficulty, worldHeight, gameMode, generatorType)
    }
}

// ---- PlayerUse (15), AddEntity (23), AddPlayer (20), AddMob (24), AddPainting (25), RemoveEntities (29)

#[derive(Clone, Debug, Default)]
pub struct PlayerUse {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub face: i32,
    pub itemInHand: Option<NetItem>,
    pub faceX: f32,
    pub faceY: f32,
    pub faceZ: f32,
}
impl Packet for PlayerUse {
    fn id(&self) -> u8 {
        15
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.x = r.int()?;
        self.y = r.ubyte()?;
        self.z = r.int()?;
        self.face = r.ubyte()?;
        self.itemInHand = r.item()?;
        self.faceX = r.ubyte()? as f32 / 16.0f32;
        self.faceY = r.ubyte()? as f32 / 16.0f32;
        self.faceZ = r.ubyte()? as f32 / 16.0f32;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.x);
        w.byte(self.y as i8);
        w.int(self.z);
        w.byte(self.face as i8);
        w.item(&self.itemInHand)?;
        w.byte((self.faceX * 16.0f32) as i32 as i8);
        w.byte((self.faceY * 16.0f32) as i32 as i8);
        w.byte((self.faceZ * 16.0f32) as i32 as i8);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(19)
    }
    fn dump(&self) -> String {
        dump_fields!(self; x, y, z, face, itemInHand, faceX, faceY, faceZ)
    }
    fn exact_cursor(&self) -> Option<[f32; 3]> {
        Some([self.faceX, self.faceY, self.faceZ])
    }
}

impl PlayerUse {
    /// The cursor as the wire gives it back: `read` of what `write` made (`(int)(f * 16.0F)` as a byte, `/ 16.0F`).
    pub fn wire_cursor(c: [f32; 3]) -> [f32; 3] {
        c.map(|f| (f * 16.0f32) as i32 as i8 as u8 as f32 / 16.0f32)
    }
}

#[derive(Clone, Debug, Default)]
pub struct AddEntity {
    pub id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub velocityX: i32,
    pub velocityY: i32,
    pub velocityZ: i32,
    pub pitch: i32,
    pub yaw: i32,
    pub type_: i32,
    pub data: i32,
}
impl Packet for AddEntity {
    fn id(&self) -> u8 {
        23
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.id = r.int()?;
        self.type_ = r.byte()? as i32;
        self.x = r.int()?;
        self.y = r.int()?;
        self.z = r.int()?;
        self.pitch = r.byte()? as i32;
        self.yaw = r.byte()? as i32;
        self.data = r.int()?;
        if self.data > 0 {
            self.velocityX = r.short()? as i32;
            self.velocityY = r.short()? as i32;
            self.velocityZ = r.short()? as i32;
        }
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.id);
        w.byte(self.type_ as i8);
        w.int(self.x);
        w.int(self.y);
        w.int(self.z);
        w.byte(self.pitch as i8);
        w.byte(self.yaw as i8);
        w.int(self.data);
        if self.data > 0 {
            w.short(self.velocityX as i16);
            w.short(self.velocityY as i16);
            w.short(self.velocityZ as i16);
        }
        Ok(())
    }
    /// `21 + this.data > 0 ? 6 : 0` parses as `(21 + data) > 0 ? 6 : 0`.
    fn size(&self) -> Result<i32, NetError> {
        Ok(if 21i32.wrapping_add(self.data) > 0 { 6 } else { 0 })
    }
    fn dump(&self) -> String {
        let mut s = String::new();
        for (n, v) in [
            ("id", self.id),
            ("x", self.x),
            ("y", self.y),
            ("z", self.z),
            ("velocityX", self.velocityX),
            ("velocityY", self.velocityY),
            ("velocityZ", self.velocityZ),
            ("pitch", self.pitch),
            ("yaw", self.yaw),
            ("type", self.type_),
            ("data", self.data),
        ] {
            s.push_str(&format!("{n}={v};"));
        }
        s
    }
}

#[derive(Clone, Debug, Default)]
pub struct AddPlayer {
    pub id: i32,
    pub name: JString,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub yaw: i8,
    pub pitch: i8,
    pub itemInHand: i32,
    pub syncedData: Option<SyncedData>,
    pub dataEntries: Option<Vec<Option<SyncedEntry>>>,
}
impl Packet for AddPlayer {
    fn id(&self) -> u8 {
        20
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.id = r.int()?;
        self.name = r.string(16)?;
        self.x = r.int()?;
        self.y = r.int()?;
        self.z = r.int()?;
        self.yaw = r.byte()?;
        self.pitch = r.byte()?;
        self.itemInHand = r.short()? as i32;
        self.dataEntries = synced_deserialize(r)?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.id);
        w.string(&self.name)?;
        w.int(self.x);
        w.int(self.y);
        w.int(self.z);
        w.byte(self.yaw);
        w.byte(self.pitch);
        w.short(self.itemInHand as i16);
        self.syncedData.as_ref().ok_or(NetError::NullPointer)?.serialize(w)
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(28)
    }
    fn dump(&self) -> String {
        let mut s = dump_fields!(self; id, name, x, y, z, yaw, pitch, itemInHand);
        s.push_str("syncedData=null;");
        s.push_str(&format!("dataEntries={};", dump_synced_list(&self.dataEntries)));
        s
    }
}

#[derive(Clone, Debug, Default)]
pub struct AddMob {
    pub id: i32,
    pub type_: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub velocityX: i32,
    pub velocityY: i32,
    pub velocityZ: i32,
    pub yaw: i8,
    pub pitch: i8,
    pub headYaw: i8,
    pub syncedData: Option<SyncedData>,
    pub dataEntries: Option<Vec<Option<SyncedEntry>>>,
}
impl Packet for AddMob {
    fn id(&self) -> u8 {
        24
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.id = r.int()?;
        self.type_ = (r.byte()? as i32) & 255;
        self.x = r.int()?;
        self.y = r.int()?;
        self.z = r.int()?;
        self.yaw = r.byte()?;
        self.pitch = r.byte()?;
        self.headYaw = r.byte()?;
        self.velocityX = r.short()? as i32;
        self.velocityY = r.short()? as i32;
        self.velocityZ = r.short()? as i32;
        self.dataEntries = synced_deserialize(r)?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.id);
        w.byte((self.type_ & 0xFF) as i8);
        w.int(self.x);
        w.int(self.y);
        w.int(self.z);
        w.byte(self.yaw);
        w.byte(self.pitch);
        w.byte(self.headYaw);
        w.short(self.velocityX as i16);
        w.short(self.velocityY as i16);
        w.short(self.velocityZ as i16);
        self.syncedData.as_ref().ok_or(NetError::NullPointer)?.serialize(w)
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(26)
    }
    fn dump(&self) -> String {
        let mut s = String::new();
        for (n, v) in [("id", self.id), ("type", self.type_), ("x", self.x), ("y", self.y), ("z", self.z), ("velocityX", self.velocityX), ("velocityY", self.velocityY), ("velocityZ", self.velocityZ)] {
            s.push_str(&format!("{n}={v};"));
        }
        s.push_str(&dump_fields!(self; yaw, pitch, headYaw));
        s.push_str("syncedData=null;");
        s.push_str(&format!("dataEntries={};", dump_synced_list(&self.dataEntries)));
        s
    }
}

#[derive(Clone, Debug, Default)]
pub struct AddPainting {
    pub id: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub facing: i32,
    pub motive: JString,
}
impl Packet for AddPainting {
    fn id(&self) -> u8 {
        25
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.id = r.int()?;
        self.motive = r.string(13)?; // "SkullAndRoses".length()
        self.x = r.int()?;
        self.y = r.int()?;
        self.z = r.int()?;
        self.facing = r.int()?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.id);
        w.string(&self.motive)?;
        w.int(self.x);
        w.int(self.y);
        w.int(self.z);
        w.int(self.facing);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(24)
    }
    fn dump(&self) -> String {
        dump_fields!(self; id, x, y, z, facing, motive)
    }
}

#[derive(Clone, Debug, Default)]
pub struct RemoveEntities {
    pub ids: Option<Vec<i32>>,
}
impl Packet for RemoveEntities {
    fn id(&self) -> u8 {
        29
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        let n = r.byte()? as i32;
        if n < 0 {
            return Err(NetError::NegativeArraySize);
        }
        let mut ids = vec![0; n as usize];
        for v in ids.iter_mut() {
            *v = r.int()?;
        }
        self.ids = Some(ids);
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        let ids = self.ids.as_ref().ok_or(NetError::NullPointer)?;
        w.byte(ids.len() as i8);
        for v in ids {
            w.int(*v);
        }
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(1 + self.ids.as_ref().ok_or(NetError::NullPointer)?.len() as i32 * 4)
    }
    fn dump(&self) -> String {
        dump_fields!(self; ids)
    }
}

// ---- EntityData (40), EntityAttributes (44)

#[derive(Clone, Debug, Default)]
pub struct EntityData {
    pub id: i32,
    pub dataEntries: Option<Vec<Option<SyncedEntry>>>,
}
impl Packet for EntityData {
    fn id(&self) -> u8 {
        40
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.id = r.int()?;
        self.dataEntries = synced_deserialize(r)?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.id);
        synced_serialize_list(w, &self.dataEntries)
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(5)
    }
    fn dump(&self) -> String {
        format!("id={};dataEntries={};", self.id, dump_synced_list(&self.dataEntries))
    }
}

/// An `AttributeModifier` as the wire builds it: the name is fixed.
#[derive(Clone, Debug)]
pub struct AttrModifier {
    pub value: f64,
    pub operation: i32,
    pub id: (i64, i64),
}

/// `EntityAttributesPacket.Entry`.
#[derive(Clone, Debug)]
pub struct AttrEntry {
    pub id: JString,
    pub baseValue: f64,
    pub modifiers: Vec<AttrModifier>,
}

impl Dump for AttrEntry {
    fn dump(&self) -> String {
        let mut mods = String::from("list[");
        for m in &self.modifiers {
            mods.push_str(&format!(
                "obj{{value={};operation={};name={};id=obj{{mostSigBits={};leastSigBits={};}};serialized=z1;}},",
                m.value.dump(),
                m.operation,
                JString("Unknown synced attribute modifier".encode_utf16().collect()).dump(),
                m.id.0,
                m.id.1
            ));
        }
        mods.push(']');
        format!("obj{{id={};baseValue={};modifiers={};}}", self.id.dump(), self.baseValue.dump(), mods)
    }
}

#[derive(Clone, Debug, Default)]
pub struct EntityAttributes {
    pub id: i32,
    pub entries: Vec<AttrEntry>,
}
impl Packet for EntityAttributes {
    fn id(&self) -> u8 {
        44
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.id = r.int()?;
        let n = r.int()?;
        for _ in 0..n.max(0) {
            let name = r.string(64)?;
            let base = r.double()?;
            let count = r.short()? as i32;
            let mut mods = Vec::new();
            for _ in 0..count.max(0) {
                let (hi, lo) = (r.long()?, r.long()?);
                let value = r.double()?;
                let op = r.byte()? as i32;
                mods.push(AttrModifier { value, operation: op, id: (hi, lo) });
            }
            self.entries.push(AttrEntry { id: name, baseValue: base, modifiers: mods });
        }
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.id);
        w.int(self.entries.len() as i32);
        for e in &self.entries {
            w.string(&e.id)?;
            w.double(e.baseValue);
            w.short(e.modifiers.len() as i16);
            for m in &e.modifiers {
                w.long(m.id.0);
                w.long(m.id.1);
                w.double(m.value);
                w.byte(m.operation as i8);
            }
        }
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(8 + self.entries.len() as i32 * 24)
    }
    fn dump(&self) -> String {
        format!("id={};entries={};", self.id, dump_list(&self.entries))
    }
}

// ---- chunks: WorldChunk (51), BlocksUpdate (52), WorldChunks (56)

/// One `Inflater.inflate(out)` call; a corrupt stream is `IOException("Bad compressed data format")`.
fn inflate_into(input: &[u8], out: &mut [u8]) -> Result<(), NetError> {
    // HZ-4: the in-memory connection stores the data (a marker byte, then the bytes); a zlib stream never starts with 0
    // (its first byte has the method 8 in the low nibble)
    if input.first() == Some(&RAW_CHUNK_MARKER) {
        let raw = &input[1..];
        if raw.len() > out.len() {
            return Err(NetError::Io);
        }
        out[..raw.len()].copy_from_slice(raw);
        return Ok(());
    }
    mc_core::compression::inflate_once(input, out).map(|_| ()).map_err(|_| NetError::Io)
}

/// HZ-4: the first byte of chunk data that is not compressed (see [`inflate_into`]).
pub const RAW_CHUNK_MARKER: u8 = 0;

/// How many bytes after the id the chunk packet `id` (51 or 56) takes, read from its header without inflating the data: the client cuts the packet
/// out of its receive buffer with this and hands the bytes to a decoder thread. `Ok(None)`: the packet is not all here yet (what [`Packet::read`]
/// reports as `Eof`); `Err`: the header is one that `read` refuses (the same error, found before the data is looked at).
pub fn chunk_packet_len(id: u8, b: &[u8]) -> Result<Option<usize>, NetError> {
    let be32 = |at: usize| i32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let total = match id {
        // chunkX, chunkZ, full, sections, upper, compressedSize, then the data
        51 => {
            if b.len() < 17 {
                return Ok(None);
            }
            let size = be32(13);
            if size < 0 {
                return Err(NetError::Other("IndexOutOfBoundsException"));
            }
            17 + size as usize
        }
        // n, size, light, then the data, then 12 bytes of header for each chunk
        56 => {
            if b.len() < 7 {
                return Ok(None);
            }
            let n = i16::from_be_bytes([b[0], b[1]]);
            let size = be32(2);
            if n < 0 {
                return Err(NetError::NegativeArraySize);
            }
            if size < 0 {
                return Err(NetError::Other("IndexOutOfBoundsException"));
            }
            7 + size as usize + 12 * n as usize
        }
        _ => return Err(NetError::Io),
    };
    Ok((b.len() >= total).then_some(total))
}

#[derive(Clone, Debug, Default)]
pub struct WorldChunk {
    pub chunkX: i32,
    pub chunkZ: i32,
    pub sectionsWithData: i32,
    pub sectionsWithBlockIdsUpper: i32,
    pub compressedData: Option<Vec<u8>>,
    pub data: Option<Vec<u8>>,
    pub full: bool,
    pub compressedSize: i32,
}
impl Packet for WorldChunk {
    fn id(&self) -> u8 {
        51
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.chunkX = r.int()?;
        self.chunkZ = r.int()?;
        self.full = r.boolean()?;
        self.sectionsWithData = r.short()? as i32;
        self.sectionsWithBlockIdsUpper = r.short()? as i32;
        self.compressedSize = r.int()?;
        if self.compressedSize < 0 {
            return Err(NetError::Other("IndexOutOfBoundsException"));
        }
        let buffer = r.fully(self.compressedSize)?;
        let mut count = 0;
        for k in 0..16 {
            count += (self.sectionsWithData >> k) & 1;
        }
        let mut size = 12288i32.wrapping_mul(count);
        if self.full {
            size = size.wrapping_add(256);
        }
        if size < 0 {
            return Err(NetError::NegativeArraySize);
        }
        let mut data = vec![0u8; size as usize];
        inflate_into(&buffer, &mut data)?;
        self.data = Some(data);
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.chunkX);
        w.int(self.chunkZ);
        w.boolean(self.full);
        w.short((self.sectionsWithData & 65535) as i16);
        w.short((self.sectionsWithBlockIdsUpper & 65535) as i16);
        w.int(self.compressedSize);
        let c = self.compressedData.as_ref().ok_or(NetError::NullPointer)?;
        if self.compressedSize < 0 || self.compressedSize as usize > c.len() {
            return Err(NetError::Other("IndexOutOfBoundsException"));
        }
        w.bytes(&c[..self.compressedSize as usize]);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(17i32.wrapping_add(self.compressedSize))
    }
    fn dump(&self) -> String {
        dump_fields!(self; chunkX, chunkZ, sectionsWithData, sectionsWithBlockIdsUpper, compressedData, data, full, compressedSize)
    }
}

#[derive(Clone, Debug, Default)]
pub struct BlocksUpdate {
    pub chunkX: i32,
    pub chunkZ: i32,
    pub updates: Option<Vec<u8>>,
    pub blockChangeCount: i32,
}
impl Packet for BlocksUpdate {
    fn id(&self) -> u8 {
        52
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.chunkX = r.int()?;
        self.chunkZ = r.int()?;
        self.blockChangeCount = (r.short()? as i32) & 0xffff;
        let n = r.int()?;
        if n > 0 {
            self.updates = Some(r.fully(n)?);
        }
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.chunkX);
        w.int(self.chunkZ);
        w.short(self.blockChangeCount as i16);
        match &self.updates {
            Some(u) => {
                w.int(u.len() as i32);
                w.bytes(u);
            }
            None => w.int(0),
        }
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(10i32.wrapping_add(self.blockChangeCount.wrapping_mul(4)))
    }
    fn dump(&self) -> String {
        dump_fields!(self; chunkX, chunkZ, updates, blockChangeCount)
    }
}

#[derive(Clone, Debug, Default)]
pub struct WorldChunks {
    pub chunkX: Option<Vec<i32>>,
    pub chunkZ: Option<Vec<i32>>,
    pub sections: Option<Vec<i32>>,
    pub sectionsWithBlockIdsUpper: Option<Vec<i32>>,
    pub compressedData: Option<Vec<u8>>,
    pub data: Option<Vec<Option<Vec<u8>>>>,
    pub size: i32,
    pub light: bool,
}
impl Packet for WorldChunks {
    fn id(&self) -> u8 {
        56
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        let n = r.short()? as i32;
        self.size = r.int()?;
        self.light = r.boolean()?;
        if n < 0 {
            return Err(NetError::NegativeArraySize);
        }
        let n = n as usize;
        let (mut cx, mut cz, mut sec, mut up) = (vec![0; n], vec![0; n], vec![0; n], vec![0; n]);
        let mut data: Vec<Option<Vec<u8>>> = vec![None; n];
        if self.size < 0 {
            return Err(NetError::Other("IndexOutOfBoundsException"));
        }
        let buffer = r.fully(self.size)?;
        let total = 196864i32.wrapping_mul(n as i32);
        if total < 0 {
            return Err(NetError::NegativeArraySize);
        }
        if total > (1 << 28) {
            return Err(NetError::OutOfMemory); // beyond any plausible default heap
        }
        let mut inflated = vec![0u8; total as usize];
        inflate_into(&buffer, &mut inflated)?;
        let mut off = 0usize;
        for i in 0..n {
            cx[i] = r.int()?;
            cz[i] = r.int()?;
            sec[i] = r.short()? as i32;
            up[i] = r.short()? as i32;
            let (mut c7, mut c8) = (0, 0);
            for k in 0..16 {
                c7 += (sec[i] >> k) & 1;
                c8 += (up[i] >> k) & 1;
            }
            let base = 2048 * 4 * c7 + 256;
            let mut total = base + 2048 * c8;
            if self.light {
                total += 2048 * c7;
            }
            if off + total as usize > inflated.len() {
                return Err(NetError::ArrayIndexOutOfBounds);
            }
            data[i] = Some(inflated[off..off + total as usize].to_vec());
            off += total as usize;
        }
        self.chunkX = Some(cx);
        self.chunkZ = Some(cz);
        self.sections = Some(sec);
        self.sectionsWithBlockIdsUpper = Some(up);
        self.data = Some(data);
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        let cx = self.chunkX.as_ref().ok_or(NetError::NullPointer)?;
        w.short(cx.len() as i16);
        w.int(self.size);
        w.boolean(self.light);
        let c = self.compressedData.as_ref().ok_or(NetError::NullPointer)?;
        if self.size < 0 || self.size as usize > c.len() {
            return Err(NetError::Other("IndexOutOfBoundsException"));
        }
        w.bytes(&c[..self.size as usize]);
        let cz = self.chunkZ.as_ref().ok_or(NetError::NullPointer)?;
        let sec = self.sections.as_ref().ok_or(NetError::NullPointer)?;
        let up = self.sectionsWithBlockIdsUpper.as_ref().ok_or(NetError::NullPointer)?;
        for (i, &x) in cx.iter().enumerate() {
            w.int(x);
            w.int(*cz.get(i).ok_or(NetError::ArrayIndexOutOfBounds)?);
            w.short((sec.get(i).ok_or(NetError::ArrayIndexOutOfBounds)? & 65535) as i16);
            w.short((up.get(i).ok_or(NetError::ArrayIndexOutOfBounds)? & 65535) as i16);
        }
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        let n = self.chunkX.as_ref().ok_or(NetError::NullPointer)?.len() as i32;
        Ok(6i32.wrapping_add(self.size).wrapping_add(12i32.wrapping_mul(n)))
    }
    fn dump(&self) -> String {
        dump_fields!(self; chunkX, chunkZ, sections, sectionsWithBlockIdsUpper, compressedData, data, size, light)
    }
}

// ---- Explosion (60)

/// `BlockPos` (final x, y, z).
#[derive(Clone, Copy, Debug)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}
impl Dump for BlockPos {
    fn dump(&self) -> String {
        format!("obj{{x={};y={};z={};}}", self.x, self.y, self.z)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Explosion {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub power: f32,
    pub damagedBlocks: Option<Vec<BlockPos>>,
    pub playerVelocityX: f32,
    pub playerVelocityY: f32,
    pub playerVelocityZ: f32,
}
impl Packet for Explosion {
    fn id(&self) -> u8 {
        60
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.x = r.double()?;
        self.y = r.double()?;
        self.z = r.double()?;
        self.power = r.float()?;
        let n = r.int()?;
        if n < 0 {
            return Err(NetError::Other("IllegalArgumentException"));
        }
        let (bx, by, bz) = (self.x as i32, self.y as i32, self.z as i32);
        let mut list = Vec::new();
        for _ in 0..n {
            let x = (r.byte()? as i32).wrapping_add(bx);
            let y = (r.byte()? as i32).wrapping_add(by);
            let z = (r.byte()? as i32).wrapping_add(bz);
            list.push(BlockPos { x, y, z });
        }
        self.damagedBlocks = Some(list);
        self.playerVelocityX = r.float()?;
        self.playerVelocityY = r.float()?;
        self.playerVelocityZ = r.float()?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.double(self.x);
        w.double(self.y);
        w.double(self.z);
        w.float(self.power);
        let list = self.damagedBlocks.as_ref().ok_or(NetError::NullPointer)?;
        w.int(list.len() as i32);
        let (bx, by, bz) = (self.x as i32, self.y as i32, self.z as i32);
        for p in list {
            w.byte(p.x.wrapping_sub(bx) as i8);
            w.byte(p.y.wrapping_sub(by) as i8);
            w.byte(p.z.wrapping_sub(bz) as i8);
        }
        w.float(self.playerVelocityX);
        w.float(self.playerVelocityY);
        w.float(self.playerVelocityZ);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        let n = self.damagedBlocks.as_ref().ok_or(NetError::NullPointer)?.len() as i32;
        Ok(32 + n * 3 + 3)
    }
    fn dump(&self) -> String {
        let mut s = String::new();
        s.push_str(&dump_fields!(self; x, y, z, power));
        s.push_str(&match &self.damagedBlocks {
            None => "damagedBlocks=null;".to_string(),
            Some(l) => format!("damagedBlocks={};", dump_list(l)),
        });
        s.push_str(&dump_fields!(self; playerVelocityX, playerVelocityY, playerVelocityZ));
        s
    }
}

// ---- menus and small ones

#[derive(Clone, Debug, Default)]
pub struct OpenInventoryMenu {
    pub menuId: i32,
    pub type_: i32,
    pub displayName: JString,
    pub size: i32,
    pub hasCustomName: bool,
    pub ownerId: i32,
}
impl Packet for OpenInventoryMenu {
    fn id(&self) -> u8 {
        100
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.menuId = (r.byte()? as i32) & 255;
        self.type_ = (r.byte()? as i32) & 255;
        self.displayName = r.string(32)?;
        self.size = (r.byte()? as i32) & 255;
        self.hasCustomName = r.boolean()?;
        if self.type_ == 11 {
            self.ownerId = r.int()?;
        }
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.byte((self.menuId & 0xFF) as i8);
        w.byte((self.type_ & 0xFF) as i8);
        w.string(&self.displayName)?;
        w.byte((self.size & 0xFF) as i8);
        w.boolean(self.hasCustomName);
        if self.type_ == 11 {
            w.int(self.ownerId);
        }
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        let n = self.displayName.len() as i32;
        Ok(if self.type_ == 11 { 8 + n } else { 4 + n })
    }
    fn dump(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!("menuId={};type={};", self.menuId, self.type_));
        s.push_str(&dump_fields!(self; displayName, size, hasCustomName, ownerId));
        s
    }
}

#[derive(Clone, Debug, Default)]
pub struct InventoryMenuContent {
    pub menuId: i32,
    pub items: Option<Vec<Option<NetItem>>>,
}
impl Packet for InventoryMenuContent {
    fn id(&self) -> u8 {
        104
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.menuId = r.byte()? as i32;
        let n = r.short()? as i32;
        if n < 0 {
            return Err(NetError::NegativeArraySize);
        }
        let mut items = Vec::new();
        for _ in 0..n {
            items.push(r.item()?);
        }
        self.items = Some(items);
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.byte(self.menuId as i8);
        let items = self.items.as_ref().ok_or(NetError::NullPointer)?;
        w.short(items.len() as i16);
        for i in items {
            w.item(i)?;
        }
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(3 + self.items.as_ref().ok_or(NetError::NullPointer)?.len() as i32 * 5)
    }
    fn dump(&self) -> String {
        dump_fields!(self; menuId, items)
    }
}

#[derive(Clone, Debug, Default)]
pub struct SignUpdate {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub lines: Option<Vec<JString>>,
}
impl Packet for SignUpdate {
    fn id(&self) -> u8 {
        130
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.x = r.int()?;
        self.y = r.short()? as i32;
        self.z = r.int()?;
        let mut lines = Vec::new();
        for _ in 0..4 {
            lines.push(r.string(15)?);
        }
        self.lines = Some(lines);
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.x);
        w.short(self.y as i16);
        w.int(self.z);
        let lines = self.lines.as_ref().ok_or(NetError::NullPointer)?;
        for i in 0..4 {
            w.string(lines.get(i).ok_or(NetError::ArrayIndexOutOfBounds)?)?;
        }
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        let lines = self.lines.as_ref().ok_or(NetError::NullPointer)?;
        let mut n = 0;
        for i in 0..4 {
            n += lines.get(i).ok_or(NetError::ArrayIndexOutOfBounds)?.len() as i32;
        }
        Ok(n)
    }
    fn dump(&self) -> String {
        dump_fields!(self; x, y, z, lines)
    }
}

#[derive(Clone, Debug, Default)]
pub struct MapData {
    pub type_: i16,
    pub id: i16,
    pub data: Option<Vec<u8>>,
}
impl Packet for MapData {
    fn id(&self) -> u8 {
        131
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.type_ = r.short()?;
        self.id = r.short()?;
        let n = r.ushort()?;
        self.data = Some(r.fully(n)?);
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.short(self.type_);
        w.short(self.id);
        let d = self.data.as_ref().ok_or(NetError::NullPointer)?;
        w.short(d.len() as i16);
        w.bytes(d);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(4 + self.data.as_ref().ok_or(NetError::NullPointer)?.len() as i32)
    }
    fn dump(&self) -> String {
        format!("type={};id={};data={};", self.type_, self.id, self.data.dump())
    }
}

#[derive(Clone, Debug, Default)]
pub struct BlockEntityUpdate {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub type_: i32,
    pub nbt: Option<nbt::NamedCompound>,
}
impl Packet for BlockEntityUpdate {
    fn id(&self) -> u8 {
        132
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.x = r.int()?;
        self.y = r.short()? as i32;
        self.z = r.int()?;
        self.type_ = r.byte()? as i32;
        self.nbt = r.compound()?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.int(self.x);
        w.short(self.y as i16);
        w.int(self.z);
        w.byte(self.type_ as i8);
        w.compound(&self.nbt)
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(25)
    }
    fn dump(&self) -> String {
        format!("x={};y={};z={};type={};nbt={};", self.x, self.y, self.z, self.type_, self.nbt.dump())
    }
}

#[derive(Clone, Debug, Default)]
pub struct PlayerAbilities {
    pub invulnerable: bool,
    pub flying: bool,
    pub allowFlying: bool,
    pub creativeMode: bool,
    pub flySpeed: f32,
    pub walkSpeed: f32,
}
impl Packet for PlayerAbilities {
    fn id(&self) -> u8 {
        202
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        let f = r.byte()? as i32;
        self.invulnerable = (f & 1) > 0;
        self.flying = (f & 2) > 0;
        self.allowFlying = (f & 4) > 0;
        self.creativeMode = (f & 8) > 0;
        self.flySpeed = r.float()?;
        self.walkSpeed = r.float()?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        let mut f = 0i32;
        if self.invulnerable {
            f = ((f | 1) as i8) as i32;
        }
        if self.flying {
            f = ((f | 2) as i8) as i32;
        }
        if self.allowFlying {
            f = ((f | 4) as i8) as i32;
        }
        if self.creativeMode {
            f = ((f | 8) as i8) as i32;
        }
        w.byte(f as i8);
        w.float(self.flySpeed);
        w.float(self.walkSpeed);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(2)
    }
    fn dump(&self) -> String {
        dump_fields!(self; invulnerable, flying, allowFlying, creativeMode, flySpeed, walkSpeed)
    }
}

#[derive(Clone, Debug, Default)]
pub struct CommandSuggestions {
    pub command: JString,
}
impl Packet for CommandSuggestions {
    fn id(&self) -> u8 {
        203
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.command = r.string(32767)?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        let n = self.command.len().min(32767);
        w.string(&JString(self.command.units()[..n].to_vec()))
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(2 + self.command.len() as i32 * 2)
    }
    fn dump(&self) -> String {
        dump_fields!(self; command)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ClientSettings {
    pub language: JString,
    pub viewDistance: i32,
    pub chatVisibility: i32,
    pub chatColors: bool,
    pub difficulty: i32,
    pub showCape: bool,
}
impl Packet for ClientSettings {
    fn id(&self) -> u8 {
        204
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.language = r.string(7)?;
        self.viewDistance = r.byte()? as i32;
        let v = r.byte()? as i32;
        self.chatVisibility = v & 7;
        self.chatColors = (v & 8) == 8;
        self.difficulty = r.byte()? as i32;
        self.showCape = r.boolean()?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.string(&self.language)?;
        w.byte(self.viewDistance as i8);
        w.byte((self.chatVisibility | (self.chatColors as i32) << 3) as i8);
        w.byte(self.difficulty as i8);
        w.boolean(self.showCape);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(7)
    }
    fn dump(&self) -> String {
        dump_fields!(self; language, viewDistance, chatVisibility, chatColors, difficulty, showCape)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScoreboardScore {
    pub owner: JString,
    pub objective: JString,
    pub score: i32,
    pub updateMode: i32,
}
impl Packet for ScoreboardScore {
    fn id(&self) -> u8 {
        207
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.owner = r.string(16)?;
        self.updateMode = r.byte()? as i32;
        if self.updateMode != 1 {
            self.objective = r.string(16)?;
            self.score = r.int()?;
        }
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.string(&self.owner)?;
        w.byte(self.updateMode as i8);
        if self.updateMode != 1 {
            w.string(&self.objective)?;
            w.int(self.score);
        }
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(2 + self.owner.len() as i32 + 2 + self.objective.len() as i32 + 4 + 1)
    }
    fn dump(&self) -> String {
        dump_fields!(self; owner, objective, score, updateMode)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Team {
    pub name: JString,
    pub displayName: JString,
    pub prefix: JString,
    pub suffix: JString,
    pub members: Vec<JString>,
    pub action: i32,
    pub flags: i32,
}
impl Packet for Team {
    fn id(&self) -> u8 {
        209
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.name = r.string(16)?;
        self.action = r.byte()? as i32;
        if self.action == 0 || self.action == 2 {
            self.displayName = r.string(32)?;
            self.prefix = r.string(16)?;
            self.suffix = r.string(16)?;
            self.flags = r.byte()? as i32;
        }
        if self.action == 0 || self.action == 3 || self.action == 4 {
            let n = r.short()? as i32;
            for _ in 0..n.max(0) {
                self.members.push(r.string(16)?);
            }
        }
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.string(&self.name)?;
        w.byte(self.action as i8);
        if self.action == 0 || self.action == 2 {
            w.string(&self.displayName)?;
            w.string(&self.prefix)?;
            w.string(&self.suffix)?;
            w.byte(self.flags as i8);
        }
        if self.action == 0 || self.action == 3 || self.action == 4 {
            w.short(self.members.len() as i16);
            for m in &self.members {
                w.string(m)?;
            }
        }
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(3 + self.name.len() as i32)
    }
    fn dump(&self) -> String {
        format!(
            "name={};displayName={};prefix={};suffix={};members={};action={};flags={};",
            self.name.dump(),
            self.displayName.dump(),
            self.prefix.dump(),
            self.suffix.dump(),
            dump_list(&self.members),
            self.action,
            self.flags
        )
    }
}

#[derive(Clone, Debug, Default)]
pub struct CustomPayload {
    pub channel: JString,
    pub size: i32,
    pub data: Option<Vec<u8>>,
}
impl Packet for CustomPayload {
    fn id(&self) -> u8 {
        250
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.channel = r.string(20)?;
        self.size = r.short()? as i32;
        if self.size > 0 && self.size < 32767 {
            self.data = Some(r.fully(self.size)?);
        }
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.string(&self.channel)?;
        w.short(self.size as i16);
        if let Some(d) = &self.data {
            w.bytes(d);
        }
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(2i32.wrapping_add(self.channel.len() as i32 * 2).wrapping_add(2).wrapping_add(self.size))
    }
    fn dump(&self) -> String {
        dump_fields!(self; channel, size, data)
    }
}

#[derive(Clone, Debug, Default)]
pub struct ClientReply {
    pub reply: Vec<u8>,
    pub nonce: Vec<u8>,
}
impl Packet for ClientReply {
    fn id(&self) -> u8 {
        252
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.reply = r.data()?;
        self.nonce = r.data()?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.data(&self.reply)?;
        w.data(&self.nonce)
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(2 + self.reply.len() as i32 + 2 + self.nonce.len() as i32)
    }
    fn dump(&self) -> String {
        format!("reply={};nonce={};key=null;", self.reply.dump(), self.nonce.dump())
    }
}

/// One DER element: (tag, content, bytes consumed). Definite lengths only (what `DerValue` accepts for a key).
fn der_element(b: &[u8]) -> Option<(u8, &[u8], usize)> {
    let tag = *b.first()?;
    let l0 = *b.get(1)? as usize;
    let (len, hdr) = if l0 < 0x80 {
        (l0, 2)
    } else {
        let n = l0 & 0x7f;
        if n == 0 || n > 4 {
            return None;
        }
        let mut len = 0usize;
        for i in 0..n {
            len = (len << 8) | *b.get(2 + i)? as usize;
        }
        (len, 2 + n)
    };
    let content = b.get(hdr..hdr.checked_add(len)?)?;
    Some((tag, content, hdr + len))
}

fn der_encode(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let n = content.len();
    if n < 0x80 {
        out.push(n as u8);
    } else if n < 0x100 {
        out.extend_from_slice(&[0x81, n as u8]);
    } else if n < 0x10000 {
        out.extend_from_slice(&[0x82, (n >> 8) as u8, n as u8]);
    } else {
        out.extend_from_slice(&[0x83, (n >> 16) as u8, (n >> 8) as u8, n as u8]);
    }
    out.extend_from_slice(content);
    out
}

/// A big-endian unsigned magnitude with leading zeros removed.
fn trim_zeros(b: &[u8]) -> &[u8] {
    let i = b.iter().position(|&x| x != 0).unwrap_or(b.len());
    &b[i..]
}

/// `EncryptionUtils.generatePublicKey(bytes)`: `KeyFactory.getInstance("RSA").generatePublic(new
/// X509EncodedKeySpec(bytes))`; returns the key's `getEncoded()` (the canonical DER re-encoding of the parsed
/// modulus and exponent), or `None` where the original catches the exception and returns null. Approximation: a key
/// is accepted when it is a well-formed `SubjectPublicKeyInfo` with `rsaEncryption`, positive modulus and exponent,
/// the modulus 512 to 16384 bits (`RSAKeyFactory.checkRSAProviderKeyLengths`).
pub fn generate_public_key(bytes: &[u8]) -> Option<Vec<u8>> {
    let (t, spki, used) = der_element(bytes)?;
    if t != 0x30 || used != bytes.len() {
        return None;
    }
    let (t, alg, n1) = der_element(spki)?;
    if t != 0x30 {
        return None;
    }
    // rsaEncryption 1.2.840.113549.1.1.1, parameters NULL
    let (ot, oid, n_oid) = der_element(alg)?;
    if ot != 6 || oid != [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01] {
        return None;
    }
    let rest = &alg[n_oid..];
    if !rest.is_empty() && rest != [5, 0] {
        return None;
    }
    let (bt, bits, n2) = der_element(&spki[n1..])?;
    if bt != 3 || n1 + n2 != spki.len() || bits.first() != Some(&0) {
        return None;
    }
    let (kt, key, kn) = der_element(&bits[1..])?;
    if kt != 0x30 || kn != bits.len() - 1 {
        return None;
    }
    let (it, modulus, m_used) = der_element(key)?;
    let (et, exponent, e_used) = der_element(&key[m_used..])?;
    if it != 2 || et != 2 || m_used + e_used != key.len() || modulus.is_empty() || exponent.is_empty() {
        return None;
    }
    if modulus[0] & 0x80 != 0 || exponent[0] & 0x80 != 0 {
        return None; // negative
    }
    let (m, e) = (trim_zeros(modulus), trim_zeros(exponent));
    let m_bits = if m.is_empty() { 0 } else { m.len() * 8 - m[0].leading_zeros() as usize };
    if !(512..=16384).contains(&m_bits) || e.is_empty() {
        return None;
    }
    let int = |mag: &[u8]| {
        let mut v = Vec::new();
        if mag[0] & 0x80 != 0 {
            v.push(0);
        }
        v.extend_from_slice(mag);
        der_encode(2, &v)
    };
    let mut seq = int(m);
    seq.extend(int(e));
    let mut bit = vec![0u8];
    bit.extend(der_encode(0x30, &seq));
    let mut spki_out = der_encode(0x30, &[&der_encode(6, oid)[..], &[5, 0]].concat());
    spki_out.extend(der_encode(3, &bit));
    Some(der_encode(0x30, &spki_out))
}

/// `KeyPacket`: `publicKey` holds the key's encoded form (`getEncoded()`), None for a null key.
#[derive(Clone, Debug, Default)]
pub struct Key {
    pub key: JString,
    pub publicKey: Option<Vec<u8>>,
    pub nonce: Vec<u8>,
}
impl Packet for Key {
    fn id(&self) -> u8 {
        253
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.key = r.string(20)?;
        self.publicKey = generate_public_key(&r.data()?);
        self.nonce = r.data()?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.string(&self.key)?;
        w.data(self.publicKey.as_ref().ok_or(NetError::NullPointer)?)?;
        w.data(&self.nonce)
    }
    fn size(&self) -> Result<i32, NetError> {
        let k = self.publicKey.as_ref().ok_or(NetError::NullPointer)?.len() as i32;
        Ok(2 + self.key.len() as i32 * 2 + 2 + k + 2 + self.nonce.len() as i32)
    }
    fn dump(&self) -> String {
        let pk = match &self.publicKey {
            None => "null".to_string(),
            Some(b) => format!("pk({})", hex(b)),
        };
        format!("key={};publicKey={};nonce={};", self.key.dump(), pk, self.nonce.dump())
    }
}

#[derive(Clone, Debug, Default)]
pub struct PingHost {
    pub protocol: i32,
    pub address: Option<JString>,
    pub port: i32,
}
impl Packet for PingHost {
    fn id(&self) -> u8 {
        254
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        // outer try: the first byte; inner try: the legacy ping fields (any failure leaves the address empty)
        match r.byte() {
            Err(_) => {
                self.protocol = 0;
                self.address = Some(JString::default());
            }
            Ok(p) => {
                self.protocol = p as i32;
                let mut inner = || -> Result<(), NetError> {
                    r.byte()?;
                    r.string(255)?;
                    r.short()?;
                    self.protocol = r.byte()? as i32;
                    if self.protocol >= 73 {
                        self.address = Some(r.string(255)?);
                        self.port = r.int()?;
                    }
                    Ok(())
                };
                if inner().is_err() {
                    self.address = Some(JString::default());
                }
            }
        }
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        w.byte(1);
        w.byte(250u8 as i8);
        w.string(&JString("MC|PingHost".encode_utf16().collect()))?;
        let a = self.address.as_ref().ok_or(NetError::NullPointer)?;
        w.short((3 + 2 * a.len() as i32 + 4) as i16);
        w.byte(self.protocol as i8);
        w.string(a)?;
        w.int(self.port);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(3 + self.address.as_ref().ok_or(NetError::NullPointer)?.len() as i32 * 2 + 4)
    }
    fn dump(&self) -> String {
        dump_fields!(self; protocol, address, port)
    }
}
