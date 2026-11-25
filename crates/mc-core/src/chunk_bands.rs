//! `Chunk.ext`: the extension bands of a column in a world with taller / deeper bounds (WG-D2, `docs/extensions/worldgen/PLAN.md` section 3).
//!
//! The core band (sections 0..15, y 0..255) stays the vanilla `Chunk.sections` array. Everything else lives here, sparse:
//!
//! * the **deep band**, sections -8..-1 (y -128..-1): an absent section is *pristine* (regenerated from the world's stamp by the deep
//!   generator, WG-D8; until that exists it reads as air). Only sections that were changed ("dirty") are stored, even when they are empty
//!   again (an emptied section must not come back as stone).
//! * the **high band**, sections 16..31 (y 256..511): an absent section is air. Non-empty sections are stored.
//!
//! A chunk of a vanilla-bounds world has `ext == None` and every accessor takes the old path. In an extended world a chunk gets an `ExtBands`
//! (about 250 bytes) whether or not a band has content; a chunk whose bands are empty is saved exactly as a v1 chunk (see `chunk.rs`,
//! "Format v2").
//!
//! A band read from a v2 record stays as its compressed blob until someone needs it ([`Chunk::ensure_band`]): a column loaded for its core
//! band never inflates or parses the bands. A pending band is saved back as the same blob.

use crate::chunk::{Section, StoredTick};
use crate::nbt::NbtCompound;
use mc_worldgen_config::WorldBounds;

/// The deep band has at most this many sections (`WorldBounds` enforces the same).
pub const DEEP_SLOTS: usize = mc_worldgen_config::bounds::MAX_DEEP_SECTIONS as usize;
/// The high band has at most this many sections.
pub const HIGH_SLOTS: usize = mc_worldgen_config::bounds::MAX_HIGH_SECTIONS as usize;

/// One of the two extension bands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Band {
    Deep,
    High,
}

impl Band {
    /// The band a block y belongs to; `None` for the core band.
    #[inline]
    pub fn of_y(y: i32) -> Option<Band> {
        if y < 0 {
            Some(Band::Deep)
        } else if y >= 256 {
            Some(Band::High)
        } else {
            None
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Band::Deep => "deep",
            Band::High => "high",
        }
    }

    /// 0 for the deep band, 1 for the high band (the index of per-band arrays).
    #[inline]
    pub fn index(self) -> usize {
        match self {
            Band::Deep => 0,
            Band::High => 1,
        }
    }

    /// Both bands, deep first.
    pub const ALL: [Band; 2] = [Band::Deep, Band::High];
}

/// Per-band bookkeeping of the vertical loading (WG-D4, `world/band_load.rs`). Nothing here is a block; it says what state the band is in and
/// holds the content that is kept stored while nobody is near.
#[derive(Clone, Debug, Default)]
pub struct BandMeta {
    /// Entities of the band, as saved NBT, kept while the band sleeps. They are woken (made, added to the world) when the band is.
    pub dormant_entities: Vec<NbtCompound>,
    /// Pending block ticks of the band, kept while it sleeps (the delay is frozen, as for an unloaded chunk).
    pub dormant_ticks: Vec<StoredTick>,
    /// The band's entities, ticks and block entities are in the world (a player or a ticket is near).
    pub awake: bool,
    /// The light of the band was computed since it was loaded (a new, generated band is lit by its generator).
    pub lit: bool,
    /// Deep band: the pristine sections were made (WG-D8's generator; until then the stub of `DeepFill`).
    pub generated: bool,
    /// World time the band was last wanted by a player or a ticket.
    pub wanted_at: i64,
    /// World time something last used the band's blocks.
    pub touched: i64,
}

impl BandMeta {
    fn fresh() -> Self {
        Self { lit: true, ..Self::default() }
    }

    /// Something is kept for the band beyond its sections.
    pub fn has_dormant(&self) -> bool {
        !self.dormant_entities.is_empty() || !self.dormant_ticks.is_empty()
    }
}

/// What the world adds to a band's stored form when a chunk is written: the band's entities and ticks that live in the world (the
/// band is awake). A sleeping band keeps its own in [`BandMeta`].
#[derive(Clone, Debug, Default)]
pub struct LiveBand {
    pub entities: Vec<NbtCompound>,
    pub ticks: Vec<StoredTick>,
}

impl LiveBand {
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty() && self.ticks.is_empty()
    }
}

/// Where a band's sections are.
#[derive(Clone, Debug, Default)]
pub enum BandState {
    /// In memory (a new chunk, or a band that was read and parsed).
    #[default]
    Loaded,
    /// Read from a v2 record and not parsed yet: the stored blob (zlib NBT, see `chunk.rs`).
    Pending(Vec<u8>),
    /// The blob could not be parsed. It is kept as stored (never overwritten by an empty band); the band reads as air and refuses writes.
    Corrupt(Vec<u8>),
}

impl BandState {
    pub fn blob(&self) -> Option<&[u8]> {
        match self {
            BandState::Loaded => None,
            BandState::Pending(b) | BandState::Corrupt(b) => Some(b),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExtBands {
    pub(crate) bounds: WorldBounds,
    /// Index `section + 8` (section -8..-1).
    deep: [Option<Box<Section>>; DEEP_SLOTS],
    /// Index `section - 16` (section 16..31).
    high: [Option<Box<Section>>; HIGH_SLOTS],
    /// Bit `section + 8`: the deep section is stored (changed since it was generated).
    deep_dirty: u8,
    pub(crate) deep_state: BandState,
    pub(crate) high_state: BandState,
    /// Vertical loading state per band, `Band::index`.
    pub(crate) meta: [BandMeta; 2],
}

impl ExtBands {
    pub fn new(bounds: WorldBounds) -> Self {
        Self {
            bounds,
            deep: Default::default(),
            high: Default::default(),
            deep_dirty: 0,
            deep_state: BandState::Loaded,
            high_state: BandState::Loaded,
            meta: [BandMeta::fresh(), BandMeta::fresh()],
        }
    }

    pub fn meta(&self, band: Band) -> &BandMeta {
        &self.meta[band.index()]
    }

    pub fn meta_mut(&mut self, band: Band) -> &mut BandMeta {
        &mut self.meta[band.index()]
    }

    /// The band's sections are in memory and consistent: parsed, its pristine sections made, its light computed.
    #[inline]
    pub fn is_ready(&self, band: Band) -> bool {
        let m = &self.meta[band.index()];
        matches!(self.state(band), BandState::Loaded) && m.lit && (band == Band::High || m.generated)
    }

    /// Drop every section of the band from memory (it was saved as a blob, or is pristine and will be generated again).
    pub(crate) fn clear_band(&mut self, band: Band) {
        match band {
            Band::Deep => {
                self.deep = Default::default();
                self.deep_dirty = 0;
            }
            Band::High => self.high = Default::default(),
        }
    }

    pub fn bounds(&self) -> WorldBounds {
        self.bounds
    }

    /// Never loses data: the bounds become the union of the old and the given ones.
    pub fn widen(&mut self, b: WorldBounds) {
        self.bounds = WorldBounds { min_y: self.bounds.min_y.min(b.min_y), max_y: self.bounds.max_y.max(b.max_y) };
    }

    pub fn state(&self, band: Band) -> &BandState {
        match band {
            Band::Deep => &self.deep_state,
            Band::High => &self.high_state,
        }
    }

    pub(crate) fn state_mut(&mut self, band: Band) -> &mut BandState {
        match band {
            Band::Deep => &mut self.deep_state,
            Band::High => &mut self.high_state,
        }
    }

    /// The band has a stored blob nobody parsed yet.
    pub fn is_pending(&self, band: Band) -> bool {
        matches!(self.state(band), BandState::Pending(_))
    }

    /// Both bands are parsed (or never had a blob).
    pub fn all_loaded(&self) -> bool {
        matches!(self.deep_state, BandState::Loaded) && matches!(self.high_state, BandState::Loaded)
    }

    #[inline]
    fn slot(&self, sy: i32) -> Option<&Option<Box<Section>>> {
        if sy < 0 {
            let i = sy + DEEP_SLOTS as i32;
            (i >= 0 && sy >= self.bounds.min_section()).then(|| &self.deep[i as usize])
        } else if sy >= 16 {
            let i = (sy - 16) as usize;
            (i < HIGH_SLOTS && sy < self.bounds.max_section()).then(|| &self.high[i])
        } else {
            None
        }
    }

    /// The band of signed section `sy` is parsed (its sections are in memory, or absent for good): the deep band also needs its pristine
    /// sections made. The light engine reads and writes only such bands (an unparsed one is "frozen", see `world/light_engine.rs`).
    #[inline]
    pub fn band_parsed(&self, sy: i32) -> bool {
        match Band::of_y(sy << 4) {
            Some(Band::Deep) => matches!(self.deep_state, BandState::Loaded) && self.meta[Band::Deep.index()].generated,
            Some(Band::High) => matches!(self.high_state, BandState::Loaded),
            None => true,
        }
    }

    /// Every section in memory, deep to high, mutably, for a light write (a deep section is NOT marked changed).
    pub fn sections_light_mut(&mut self) -> impl Iterator<Item = (i32, &mut Section)> {
        let deep = self.deep.iter_mut().enumerate().filter_map(|(i, s)| s.as_deref_mut().map(|s| (i as i32 - DEEP_SLOTS as i32, s)));
        let high = self.high.iter_mut().enumerate().filter_map(|(i, s)| s.as_deref_mut().map(|s| (i as i32 + 16, s)));
        deep.chain(high)
    }

    /// The signed section index is inside the bounds and in one of the two bands.
    pub(crate) fn section_slot_exists(&self, sy: i32) -> bool {
        self.slot(sy).is_some()
    }

    /// The section with signed index `sy` (-8..-1 deep, 16..31 high), if it exists in memory.
    #[inline]
    pub fn section(&self, sy: i32) -> Option<&Section> {
        self.slot(sy).and_then(|s| s.as_deref())
    }

    /// Mutable access to an existing section. A deep section handed out mutably counts as changed (it is stored from now on).
    pub fn section_mut(&mut self, sy: i32) -> Option<&mut Section> {
        if matches!(self.state(Band::of_y(sy << 4)?), BandState::Corrupt(_)) {
            return None;
        }
        self.slot(sy)?.as_ref()?;
        if sy < 0 {
            self.deep_dirty |= 1 << (sy + DEEP_SLOTS as i32);
            self.deep[(sy + DEEP_SLOTS as i32) as usize].as_deref_mut()
        } else {
            self.high[(sy - 16) as usize].as_deref_mut()
        }
    }

    /// Mutable access to an existing section for a light write: unlike [`ExtBands::section_mut`] it does not mark a deep section changed.
    pub fn section_light_mut(&mut self, sy: i32) -> Option<&mut Section> {
        if matches!(self.state(Band::of_y(sy << 4)?), BandState::Corrupt(_)) {
            return None;
        }
        self.slot(sy)?.as_ref()?;
        if sy < 0 {
            self.deep[(sy + DEEP_SLOTS as i32) as usize].as_deref_mut()
        } else {
            self.high[(sy - 16) as usize].as_deref_mut()
        }
    }

    /// The section with signed index `sy`, created (air, `has_sky_light`: a high section starts with full sky light, a deep one with
    /// none) when it does not exist. `None` outside the bounds or in a corrupt band. A deep section counts as changed.
    pub fn section_or_create(&mut self, sy: i32, has_sky_light: bool) -> Option<&mut Section> {
        self.slot(sy)?;
        if matches!(self.state(Band::of_y(sy << 4)?), BandState::Corrupt(_)) {
            return None;
        }
        if sy < 0 {
            let i = (sy + DEEP_SLOTS as i32) as usize;
            self.deep_dirty |= 1 << i;
            Some(self.deep[i].get_or_insert_with(|| Box::new(new_band_section(sy, has_sky_light))).as_mut())
        } else {
            Some(self.high[(sy - 16) as usize].get_or_insert_with(|| Box::new(new_band_section(sy, has_sky_light))).as_mut())
        }
    }

    /// Put a section made by the generator: a deep one is *pristine* (not stored while it is not changed), a high one is stored when it is not
    /// empty. Returns false outside the bounds.
    pub fn insert_generated(&mut self, sy: i32, section: Section) -> bool {
        if self.slot(sy).is_none() {
            return false;
        }
        if sy < 0 {
            let i = (sy + DEEP_SLOTS as i32) as usize;
            self.deep[i] = Some(Box::new(section));
            self.deep_dirty &= !(1 << i);
        } else {
            self.high[(sy - 16) as usize] = Some(Box::new(section));
        }
        true
    }

    /// Put a section read from storage (deep: it was stored, so it is dirty).
    pub(crate) fn insert_stored(&mut self, sy: i32, section: Section) -> bool {
        if self.slot(sy).is_none() {
            return false;
        }
        if sy < 0 {
            let i = (sy + DEEP_SLOTS as i32) as usize;
            self.deep[i] = Some(Box::new(section));
            self.deep_dirty |= 1 << i;
        } else {
            self.high[(sy - 16) as usize] = Some(Box::new(section));
        }
        true
    }

    /// Drop the section from memory (a client whose vertical window moved on; the server never calls it). True when there was one.
    pub fn remove_section(&mut self, sy: i32) -> bool {
        if self.slot(sy).is_none() {
            return false;
        }
        if sy < 0 {
            let i = (sy + DEEP_SLOTS as i32) as usize;
            self.deep_dirty &= !(1 << i);
            self.deep[i].take().is_some()
        } else {
            self.high[(sy - 16) as usize].take().is_some()
        }
    }

    /// The deep section is stored (changed since generated).
    pub fn is_dirty(&self, sy: i32) -> bool {
        sy < 0 && sy >= -(DEEP_SLOTS as i32) && self.deep_dirty & (1 << (sy + DEEP_SLOTS as i32)) != 0
    }

    /// The sections of a band that are saved: deep = the dirty ones (empty or not), high = the non-empty ones. In section order.
    pub fn stored_sections(&self, band: Band) -> Vec<(i32, &Section)> {
        match band {
            Band::Deep => (0..DEEP_SLOTS)
                .filter(|&i| self.deep_dirty & (1 << i) != 0)
                .filter_map(|i| self.deep[i].as_deref().map(|s| (i as i32 - DEEP_SLOTS as i32, s)))
                .collect(),
            Band::High => (0..HIGH_SLOTS)
                .filter_map(|i| self.high[i].as_deref().filter(|s| !s.is_empty()).map(|s| (i as i32 + 16, s)))
                .collect(),
        }
    }

    /// Every section in memory, deep to high.
    pub fn sections(&self) -> impl Iterator<Item = (i32, &Section)> {
        let deep = self.deep.iter().enumerate().filter_map(|(i, s)| s.as_deref().map(|s| (i as i32 - DEEP_SLOTS as i32, s)));
        let high = self.high.iter().enumerate().filter_map(|(i, s)| s.as_deref().map(|s| (i as i32 + 16, s)));
        deep.chain(high)
    }

    /// Something of this band is saved (stored sections, the blob it has not parsed, or its dormant entities and ticks).
    pub fn band_has_content(&self, band: Band) -> bool {
        self.state(band).blob().is_some() || !self.stored_sections(band).is_empty() || self.meta(band).has_dormant()
    }

    /// Any section of the band is in memory.
    pub fn has_sections(&self, band: Band) -> bool {
        match band {
            Band::Deep => self.deep.iter().any(|s| s.is_some()),
            Band::High => self.high.iter().any(|s| s.is_some()),
        }
    }

    /// The signed section indexes of a band inside the bounds, bottom to top.
    pub fn band_sections(&self, band: Band) -> std::ops::Range<i32> {
        match band {
            Band::Deep => self.bounds.min_section()..0,
            Band::High => 16..self.bounds.max_section(),
        }
    }

    /// Either band has something to save: the chunk is written as v2.
    pub fn has_content(&self) -> bool {
        self.band_has_content(Band::Deep) || self.band_has_content(Band::High)
    }

    /// The `offset_y` of the highest non-empty high section, if any.
    pub fn highest_high_offset(&self) -> Option<i32> {
        (0..HIGH_SLOTS).rev().find(|&i| self.high[i].as_deref().is_some_and(|s| !s.is_empty())).map(|i| (i as i32 + 16) << 4)
    }
}

/// A section the bands create when a block is first written there: air; sky light is full above the core band (open sky) and zero below.
pub fn new_band_section(sy: i32, has_sky_light: bool) -> Section {
    let mut s = Section::new(sy << 4, has_sky_light);
    if has_sky_light && sy >= 16 {
        if let Some(sky) = s.sky_light.as_mut() {
            sky.fill(0xFF);
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_follow_the_bounds() {
        let mut e = ExtBands::new(WorldBounds { min_y: -32, max_y: 320 });
        assert!(e.section_or_create(-2, true).is_some());
        assert!(e.section_or_create(-3, true).is_none(), "below the bottom");
        assert!(e.section_or_create(19, true).is_some());
        assert!(e.section_or_create(20, true).is_none(), "above the top");
        assert!(e.section_or_create(5, true).is_none(), "the core band is not here");
        assert!(e.section(-2).is_some() && e.section(19).is_some() && e.section(-1).is_none());
    }

    #[test]
    fn deep_is_stored_only_when_changed_high_only_when_not_empty() {
        let mut e = ExtBands::new(WorldBounds::TALL);
        assert!(e.insert_generated(-3, Section::new(-48, true)));
        assert!(e.stored_sections(Band::Deep).is_empty(), "a generated, untouched deep section costs nothing");
        assert!(!e.has_content());
        e.section_or_create(-4, true).unwrap();
        assert_eq!(e.stored_sections(Band::Deep).iter().map(|(sy, _)| *sy).collect::<Vec<_>>(), vec![-4], "an emptied-but-touched deep section is kept");
        e.section_mut(-3).unwrap();
        assert_eq!(e.stored_sections(Band::Deep).len(), 2, "mutable access marks it changed");
        e.section_or_create(17, true).unwrap();
        assert!(e.stored_sections(Band::High).is_empty(), "an empty high section is air");
        e.section_or_create(17, true).unwrap().set_block(1, 2, 3, 1);
        assert_eq!(e.stored_sections(Band::High).len(), 1);
        assert_eq!(e.highest_high_offset(), Some(272));
    }

    #[test]
    fn new_sections_have_the_right_sky() {
        let mut e = ExtBands::new(WorldBounds::TALL);
        assert_eq!(e.section_or_create(20, true).unwrap().get_sky_light(0, 0, 0), 15);
        assert_eq!(e.section_or_create(-1, true).unwrap().get_sky_light(0, 0, 0), 0);
        assert!(e.section_or_create(21, false).unwrap().sky_light.is_none());
    }
}
