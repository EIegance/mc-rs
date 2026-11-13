//! The band biomes a client knows (WG-E2, `docs/extensions/worldgen/PLAN.md` section 4): the definitions the server sent over `MCRS|Biomes`
//! when the client joined a world with vertical biomes. The client's chunks hold only the cell ids (`Chunk::biome3d`); a lookup here turns an
//! id into the biome (climate, name) and the colours the renderers use. An id the server did not define reads as the column's biome.
//!
//! One list per process, replaced whole by [`set`] on a join: the mesher's worker threads read it without the world. A world without band
//! biomes never sets it, and no chunk of it has cells, so nothing here is ever asked.

use std::sync::{Arc, RwLock};

use crate::biome::Biome;
use crate::chunk::Chunk;

/// A band biome as the client sees it.
#[derive(Clone, Copy, Debug)]
pub struct ClientBand {
    pub biome: &'static Biome,
    /// `0xRRGGBB` colours (the tint of grass, foliage and water in the band, and the sky of a camera inside it).
    pub grass: u32,
    pub foliage: u32,
    pub water: u32,
    pub sky: u32,
    /// The fog's base colour (WG-F4).
    pub fog: u32,
}

/// Tests that set the (process-wide) list hold this for their whole run, so that two of them never see each other's definitions.
#[doc(hidden)]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

type BandList = Arc<Vec<(u8, ClientBand)>>;

static BANDS: RwLock<Option<BandList>> = RwLock::new(None);

/// How many times the list was replaced (ATM-2: whoever resolved biome names against it looks again when this moved).
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The number of [`set`] calls so far.
pub fn generation() -> u64 {
    GENERATION.load(std::sync::atomic::Ordering::Relaxed)
}

/// Replace the list (a join). An empty list clears it.
pub fn set(list: Vec<(u8, ClientBand)>) {
    *BANDS.write().unwrap_or_else(|e| e.into_inner()) = (!list.is_empty()).then(|| Arc::new(list));
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Forget every definition (a disconnect, a world without bands).
pub fn clear() {
    set(Vec::new());
}

/// The definition of the cell id, if the server sent one.
pub fn get(id: u8) -> Option<ClientBand> {
    let guard = BANDS.read().unwrap_or_else(|e| e.into_inner());
    guard.as_ref()?.iter().find(|(i, _)| *i == id).map(|(_, b)| *b)
}

/// `Biome.BY_ID[id]` for the biome byte of a client chunk column: the vanilla table, else a custom surface biome (WG-F1) the server defined, else
/// plains (an unregistered id, as in vanilla).
pub fn biome_of(id: u8) -> &'static Biome {
    Biome::by_id(i32::from(id)).or_else(|| get(id).map(|b| b.biome)).unwrap_or_else(|| Biome::get(1))
}

/// How many definitions are known.
pub fn count() -> usize {
    BANDS.read().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |l| l.len())
}

/// The band of the cell holding the local block (`lx`, `y`, `lz`) of a chunk, if the chunk has a cell there and its id is defined.
#[inline]
pub fn of_cell(chunk: &Chunk, lx: i32, y: i32, lz: i32) -> Option<ClientBand> {
    get(chunk.biome3d.as_ref()?.get(lx, y, lz)?)
}
