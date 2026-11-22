//! The cave builder and the deep layer's stone mix (WG-F6, `docs/extensions/worldgen/PLAN.md` section 6, "cave builder" and "deep layer editor").
//!
//! * [`ExtraCarver`]: carvers that come in addition to vanilla's caves and ravines (`CarverConfig::extra`, off while the list is empty): large
//!   **caverns** (ellipsoid rooms with noisy walls), **noise caves** (the tunnels where two 3D noise fields are both near zero, "spaghetti") and
//!   vertical **shafts**. Each has a frequency, a size, a height range, a fill (air, or water / lava below a level) and a biome list.
//! * More kinds (WG-CAVES2, [`crate::cave_kinds`]): **cheese** caverns, **noodle** tunnels, layered **sheets**, **tube** networks, **rifts**, **geodes**,
//!   a **recipe** (a stack of noise layers you write) and **fluid zones**; every carver may also carry surface rules and a band biome.
//! * [`Fill`]: what carved cells below the fill level become. `CarverConfig::liquid` is the same choice for the vanilla caves and ravines
//!   (lava, as in 1.6.4).
//! * [`StoneMix`]: soft blotches of another block (gravel, dirt, obsidian ... any block the generator can place) in the stone of the deep band.
//! * Presets ([`CAVE_PRESETS`], [`apply_cave_preset`]): a whole carver config you can apply and then tweak, for the surface carvers and for the
//!   deep ones.
//!
//! Heights of the extra carvers count rows of the block array of the carvers they belong to: for the surface carvers that is the world's y; for
//! the deep ones (`deep.carvers`) it is `y + 128`, like every other height of the deep carvers.

use crate::cave_kinds::{NoiseLayer, RiftShape, CaveFace, CaveRule};
use crate::types::{CarverConfig, CaveConfig, RavineConfig};
use serde::{Deserialize, Serialize};

/// The kind of an extra carver.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtraKind {
    /// Large rooms: an ellipsoid with a flatter floor and a noisy wall. `frequency` = rooms per chunk (a start chunk draws them), `size` = the mean
    /// radius in blocks.
    #[default]
    Caverns,
    /// Tunnels where two 3D noise fields are both near zero. `frequency` = tunnels per 48 blocks (2 = twice as many, closer together), `size` = the
    /// tunnel radius in blocks.
    NoiseCaves,
    /// Vertical, slightly leaning shafts. `frequency` = shafts per chunk, `size` = the radius in blocks.
    Shafts,
    /// Big 3D-noise blobs with pillars left standing (WG-CAVES2). `frequency` = the share of the volume that is hollow, `size` = the blob radius,
    /// `pillars` = how many pillars stand in them.
    Cheese,
    /// Thin, winding tunnels (WG-CAVES2). `frequency` = tunnels per 30 blocks, `size` = the tunnel radius.
    Noodles,
    /// Wide, low, horizontal sheets (WG-CAVES2). `frequency` = the share of the area they cover, `size` = the half height of a sheet, `scale` = how
    /// wide, `spacing` = how far apart they stack.
    Sheets,
    /// A connected network of worm tubes with rooms at the junctions (WG-CAVES2). `frequency` = density (junctions per 40 blocks), `size` = the radius.
    Tubes,
    /// Rifts (WG-CAVES2): `variant` picks wide and shallow, deep and narrow, or branching. `frequency` = rifts per chunk, `size` = the half width.
    Rifts,
    /// Crystal rooms (WG-CAVES2): a hollow with a shell of `shell_block`, optionally lined with `crystal_block`. `frequency` = per chunk, `size` =
    /// the outer radius.
    Geode,
    /// A cave type you write: `recipe` is a stack of noise layers (WG-CAVES2). `frequency` and `size` are not used.
    Recipe,
    /// A flooded or lava zone (WG-CAVES2): inside big noise regions the air below `fill_level` becomes the fill. It carves nothing itself.
    /// `frequency` = the share of the area, `scale` = the width of a zone.
    FluidZone,
    /// Sculpted cave stamps (WG-T3): volumes and paths from the library, scattered on a lattice (`stamps`). `frequency` and `size` are not used.
    Stamps,
    /// The hollow of a volcano (WG-VOLC): a bell under the crater of the cone of a region, open at the crater, with ledges and a lava pool. It has
    /// no frequency or size of its own: see `cavity`; `min_y` is the bottom of the hollow.
    Cavity,
}

impl ExtraKind {
    pub const ALL: [ExtraKind; 13] = [
        ExtraKind::Caverns,
        ExtraKind::NoiseCaves,
        ExtraKind::Shafts,
        ExtraKind::Cheese,
        ExtraKind::Noodles,
        ExtraKind::Sheets,
        ExtraKind::Tubes,
        ExtraKind::Rifts,
        ExtraKind::Geode,
        ExtraKind::Recipe,
        ExtraKind::FluidZone,
        ExtraKind::Stamps,
        ExtraKind::Cavity,
    ];

    pub fn title(self) -> &'static str {
        match self {
            ExtraKind::Caverns => "Large caverns",
            ExtraKind::NoiseCaves => "Noise caves",
            ExtraKind::Shafts => "Vertical shafts",
            ExtraKind::Cheese => "Cheese caverns",
            ExtraKind::Noodles => "Noodle tunnels",
            ExtraKind::Sheets => "Layered sheets",
            ExtraKind::Tubes => "Tube network",
            ExtraKind::Rifts => "Rifts",
            ExtraKind::Geode => "Crystal rooms",
            ExtraKind::Recipe => "Recipe",
            ExtraKind::FluidZone => "Fluid zones",
            ExtraKind::Stamps => "Sculpted stamps",
            ExtraKind::Cavity => "Volcano hollow",
        }
    }

    /// The range `frequency` may have (the validator and the Studio's control agree on it).
    pub fn frequency_range(self) -> (f64, f64) {
        match self {
            ExtraKind::Caverns => (0.0, 8.0),
            ExtraKind::NoiseCaves => (0.25, 4.0),
            ExtraKind::Shafts => (0.0, 4.0),
            ExtraKind::Cheese => (0.02, 0.6),
            ExtraKind::Noodles => (0.25, 4.0),
            ExtraKind::Sheets => (0.05, 1.0),
            ExtraKind::Tubes => (0.25, 3.0),
            ExtraKind::Rifts => (0.0, 2.0),
            ExtraKind::Geode => (0.0, 2.0),
            ExtraKind::Recipe => (0.0, 8.0),
            ExtraKind::FluidZone => (0.02, 1.0),
            ExtraKind::Stamps => (0.0, 8.0),
            ExtraKind::Cavity => (0.0, 0.0),
        }
    }

    /// The range `size` may have.
    pub fn size_range(self) -> (f64, f64) {
        match self {
            ExtraKind::Caverns => (3.0, 40.0),
            ExtraKind::NoiseCaves => (0.5, 8.0),
            ExtraKind::Shafts => (1.0, 10.0),
            ExtraKind::Cheese => (4.0, 40.0),
            ExtraKind::Noodles => (0.5, 3.0),
            ExtraKind::Sheets => (1.0, 8.0),
            ExtraKind::Tubes => (1.0, 6.0),
            ExtraKind::Rifts => (1.0, 16.0),
            ExtraKind::Geode => (4.0, 24.0),
            ExtraKind::Recipe => (0.0, 40.0),
            ExtraKind::FluidZone => (0.0, 40.0),
            ExtraKind::Stamps => (0.0, 40.0),
            ExtraKind::Cavity => (0.0, 0.0),
        }
    }

    /// The name in the config file.
    pub fn name(self) -> &'static str {
        match self {
            ExtraKind::Caverns => "caverns",
            ExtraKind::NoiseCaves => "noise_caves",
            ExtraKind::Shafts => "shafts",
            ExtraKind::Cheese => "cheese",
            ExtraKind::Noodles => "noodles",
            ExtraKind::Sheets => "sheets",
            ExtraKind::Tubes => "tubes",
            ExtraKind::Rifts => "rifts",
            ExtraKind::Geode => "geode",
            ExtraKind::Recipe => "recipe",
            ExtraKind::FluidZone => "fluid_zone",
            ExtraKind::Stamps => "stamps",
            ExtraKind::Cavity => "cavity",
        }
    }

    /// Whether the kind changes only the rows `min_y ..= max_y` of its carver (the WG-CAVES2 kinds do; the three F6 kinds reach past them with their shapes).
    pub fn clips_to_rows(self) -> bool {
        !matches!(self, ExtraKind::Caverns | ExtraKind::NoiseCaves | ExtraKind::Shafts)
    }

    /// Whether the kind is a noise field (cheese, noodles, sheets, recipe, fluid zone): its cells are a function of the position alone.
    pub fn is_field(self) -> bool {
        matches!(self, ExtraKind::Cheese | ExtraKind::Noodles | ExtraKind::Sheets | ExtraKind::Recipe | ExtraKind::FluidZone)
    }
}

/// What a carved cell below the fill level becomes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fill {
    /// Nothing: air (an extra carver's default).
    #[default]
    Air,
    Water,
    /// Flowing lava (the vanilla caves' default, see [`Fill::lava`]).
    Lava,
}

impl Fill {
    /// The default of `CarverConfig::liquid` (vanilla's carvers fill with lava).
    pub fn lava() -> Fill {
        Fill::Lava
    }
    pub fn is_lava(&self) -> bool {
        *self == Fill::Lava
    }
}

/// One extra carver (`CarverConfig::extra`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtraCarver {
    pub kind: ExtraKind,
    pub enabled: bool,
    /// How many: see [`ExtraKind`].
    pub frequency: f64,
    /// How big: see [`ExtraKind`].
    pub size: f64,
    /// The lowest and highest row it carves (the centre of a cavern, the bottom and top of a shaft, the range of a noise cave).
    pub min_y: i32,
    pub max_y: i32,
    /// Cells carved below `fill_level` become this (air above it).
    #[serde(default)]
    pub fill: Fill,
    #[serde(default)]
    pub fill_level: i32,
    /// Carve only in columns of these biomes (empty = everywhere). The deep carvers ignore the list: the deep band has no column biome.
    #[serde(default)]
    pub biomes: Vec<i32>,
    /// Cheese: how many pillars stand in the blobs (0 to 1). Left out of the hash at 0, like every WG-CAVES2 key at its default.
    #[serde(default)]
    pub pillars: f64,
    /// Sheets, fluid zones: how wide the features are, in blocks (0 = the kind's usual 56; 8 to 512).
    #[serde(default)]
    pub scale: f64,
    /// Sheets: the vertical distance between stacked sheets, in blocks (0 = 14; 4 to 64).
    #[serde(default)]
    pub spacing: f64,
    /// Rifts: wide and shallow, deep and narrow, or branching.
    #[serde(default)]
    pub variant: RiftShape,
    /// Crystal rooms: the block of the shell (1.6.4 id; 0 = none, which a crystal room does not allow) and its thickness in blocks (1 to 4).
    #[serde(default)]
    pub shell_block: i32,
    #[serde(default)]
    pub shell_thickness: f64,
    /// Crystal rooms: a block that lines the inside of the shell (0 = none) and the chance per lining cell (0 to 1).
    #[serde(default)]
    pub crystal_block: i32,
    #[serde(default)]
    pub crystal_chance: f64,
    /// Recipe: the layers (1 to [`crate::cave_kinds::MAX_CAVE_LAYERS`]).
    #[serde(default)]
    pub recipe: Vec<NoiseLayer>,
    /// Recipe (WG-T2): a node graph that makes the field instead of the layers (`recipe` is then empty).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph: Option<crate::graph::Graph>,
    /// Recipe (WG-LAYERS): the layers with masks, names and visibility that make the field instead of `recipe` / `graph` (both are then empty).
    /// Compiled into a node graph; a plain recipe converted with `ExtraCarver::to_cave_layers` carves the very same cells.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cave_layers: Vec<crate::layers::CaveLayer>,
    /// Blocks placed on the floors, ceilings and walls of what this carver made (any kind).
    #[serde(default)]
    pub rules: Vec<CaveRule>,
    /// The cells this carver makes get this band biome (its id in `band_biomes`): its fog, mobs and so on. `None` = the cells keep their own.
    #[serde(default)]
    pub band_biome: Option<i32>,
    /// Stamps (WG-T3): the scatter entries (1 to 8) of a `stamps` carver; volumes and paths from the library.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stamps: Vec<crate::stamps::StampScatter>,
    /// Where it appears (deep-carver rarity): `None` = everywhere, as before. Left out of the file and the hash while `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<CarverPlacement>,
    /// Cavity (WG-VOLC): the hollow of a volcano. Left out of the file and the hash while `None`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cavity: Option<crate::cone::Cavity>,
    /// Blocks this carver cuts besides stone, dirt and grass (WG-PRESETS-E; 1.6.4 ids, at most [`MAX_CARVES`]): with sand, snow or clay in the
    /// list its caves break through the surface of a biome made of them. Left out of the file and the hash while empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub carves: Vec<i32>,
    /// Rock rim: skip a cell with still or flowing water at its side (in its chunk), as the vanilla carvers skip every step that touches water.
    /// Without it a cell next to a lake, a tarn or the sea is carved into a water wall that floods at the first neighbour update (WORLDGEN-FIX-B).
    /// Every carver made by [`ExtraCarver::new`] (the presets, the Studio) has it on; a document without the key keeps the old behaviour (a world
    /// made before stays what it was); set it to false to turn it off for a carver. Left out of the file and the hash while off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dry_sides: bool,
}

/// The most extra blocks one carver may cut (`ExtraCarver::carves`).
pub const MAX_CARVES: usize = 8;

/// The rarity presets of the Studio's dropdown: label and `1 in N`.
pub const RARITY_PRESETS: [(&str, f64); 5] = [("Everywhere", 1.0), ("Common (1 in 2)", 2.0), ("Uncommon (1 in 4)", 4.0), ("Rare (1 in 10)", 10.0), ("Very rare (1 in 30)", 30.0)];

/// Where a carver appears: it is present in 1 in `one_in` regions (patches `region_size` blocks wide, cellular like biome regions), fading out over
/// `edge` blocks at the border of a region, only within `y_range`, and mutually exclusive with the other carvers of its `group`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CarverPlacement {
    /// 1 = everywhere (the default); N = in 1 of N regions. The presets are 2, 4, 10 and 30.
    #[serde(default = "CarverPlacement::default_one_in")]
    pub one_in: f64,
    /// The scale of the patches, in blocks (32 to 4096).
    #[serde(default = "CarverPlacement::default_region_size")]
    pub region_size: f64,
    /// Blocks over which the carver thins out inside the border of its region (0 = a hard wall).
    #[serde(default = "CarverPlacement::default_edge")]
    pub edge: f64,
    /// Only these rows (the units of `min_y` / `max_y`), inclusive; `None` = all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y_range: Option<[i32; 2]>,
    /// Carvers with the same non-empty group name never share a region: each region picks at most one of them. The regions of a group are the first
    /// member's `region_size`. The members with `one_in` above 1 get a `1 / one_in` share each (scaled down if they add up to more than 1); the
    /// members with `one_in` 1 ("everywhere") split the rest by `weight`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub group: String,
    /// The share among the "everywhere" members of a group (0.01 to 100).
    #[serde(default = "CarverPlacement::default_weight")]
    pub weight: f64,
}

impl Default for CarverPlacement {
    fn default() -> Self {
        Self { one_in: 1.0, region_size: 256.0, edge: 32.0, y_range: None, group: String::new(), weight: 1.0 }
    }
}

impl CarverPlacement {
    fn default_one_in() -> f64 {
        1.0
    }
    fn default_region_size() -> f64 {
        256.0
    }
    fn default_edge() -> f64 {
        32.0
    }
    fn default_weight() -> f64 {
        1.0
    }

    /// Whether the carver is limited to regions (a rarity above 1 or a group); a y range alone is not.
    pub fn uses_regions(&self) -> bool {
        self.one_in > 1.0 || !self.group.is_empty()
    }

    /// Whether this placement changes nothing (the Studio stores `None` instead).
    pub fn is_inert(&self) -> bool {
        !self.uses_regions() && self.y_range.is_none()
    }
}

impl ExtraCarver {
    /// A new carver of this kind with its usual numbers; `deep` gives the numbers of a deep carver (rows from y -128).
    pub fn new(kind: ExtraKind, deep: bool) -> Self {
        let (min_y, max_y, fill_level) = if deep { (6, 100, 24) } else { (8, 60, 12) };
        let (frequency, size) = match kind {
            ExtraKind::Caverns => (0.06, if deep { 20.0 } else { 14.0 }),
            ExtraKind::NoiseCaves => (1.0, 3.0),
            ExtraKind::Shafts => (0.04, 3.5),
            ExtraKind::Cheese => (0.16, if deep { 14.0 } else { 10.0 }),
            ExtraKind::Noodles => (1.0, 1.1),
            ExtraKind::Sheets => (0.4, 2.5),
            ExtraKind::Tubes => (1.0, 2.5),
            ExtraKind::Rifts => (0.04, 2.5),
            ExtraKind::Geode => (0.03, 9.0),
            ExtraKind::Recipe => (1.0, 1.0),
            ExtraKind::FluidZone => (0.3, 1.0),
            ExtraKind::Stamps => (0.0, 0.0),
            ExtraKind::Cavity => (0.0, 0.0),
        };
        let (min_y, max_y) = match (kind, deep) {
            (ExtraKind::Cavity, _) => (18, 250),
            (ExtraKind::Shafts, false) => (6, 100),
            (ExtraKind::NoiseCaves, false) => (6, 70),
            (ExtraKind::NoiseCaves, true) => (6, 110),
            (ExtraKind::Cheese | ExtraKind::Noodles | ExtraKind::Tubes | ExtraKind::Recipe | ExtraKind::Stamps, false) => (6, 56),
            (ExtraKind::Cheese | ExtraKind::Noodles | ExtraKind::Tubes | ExtraKind::Recipe | ExtraKind::Stamps, true) => (6, 110),
            (ExtraKind::Sheets, false) => (8, 56),
            (ExtraKind::Sheets, true) => (8, 100),
            (ExtraKind::Rifts, false) => (8, 60),
            (ExtraKind::Rifts, true) => (6, 112),
            (ExtraKind::Geode, false) => (10, 48),
            (ExtraKind::Geode, true) => (12, 100),
            (ExtraKind::FluidZone, false) => (4, 40),
            (ExtraKind::FluidZone, true) => (4, 60),
            _ => (min_y, max_y),
        };
        let fill_level = if kind == ExtraKind::FluidZone { if deep { 36 } else { 24 } } else { fill_level };
        let fill = match kind {
            ExtraKind::FluidZone => {
                if deep {
                    Fill::Lava
                } else {
                    Fill::Water
                }
            }
            _ if deep => Fill::Lava,
            _ => Fill::Air,
        };
        let mut e = Self {
            kind,
            enabled: true,
            frequency,
            size,
            min_y,
            max_y,
            fill,
            fill_level,
            biomes: Vec::new(),
            pillars: 0.0,
            scale: 0.0,
            spacing: 0.0,
            variant: RiftShape::Narrow,
            shell_block: 0,
            shell_thickness: 0.0,
            crystal_block: 0,
            crystal_chance: 0.0,
            recipe: Vec::new(),
            graph: None,
            cave_layers: Vec::new(),
            rules: Vec::new(),
            band_biome: None,
            stamps: Vec::new(),
            placement: None,
            cavity: None,
            carves: Vec::new(),
            dry_sides: true,
        };
        match kind {
            ExtraKind::Cavity => e.cavity = Some(crate::cone::Cavity::new(crate::cone::ConeSpec::default())),
            ExtraKind::Cheese => e.pillars = 0.5,
            ExtraKind::Geode => {
                e.shell_block = 49;
                e.shell_thickness = 2.0;
                e.crystal_block = 89;
                e.crystal_chance = 0.06;
            }
            ExtraKind::Recipe => {
                // a blobby cave with a winding tunnel network added to it: a starting point to edit
                let mut blobs = crate::cave_kinds::NoiseLayer::blobs(24.0, 0.62);
                blobs.warp = 6.0;
                let mut worms = crate::cave_kinds::NoiseLayer::blobs(18.0, 0.94);
                worms.octaves = 1;
                worms.ridge = true;
                worms.op = crate::cave_kinds::Combine::Max;
                e.recipe = vec![blobs, worms];
            }
            _ => {}
        }
        e
    }

    /// The half width of a rift, in blocks (`size` is the half width of the deep and narrow ones; wide rifts are two and a half times as wide).
    pub fn rift_half_width(&self) -> f64 {
        match self.variant {
            RiftShape::Wide => self.size * 2.5,
            _ => self.size,
        }
    }

    /// How many chunks around the chunk a start of this carver can lie (0 for the kinds that have no starts: they are a function of the position).
    pub fn reach_chunks(&self) -> i32 {
        match self.kind {
            ExtraKind::Caverns => ((self.size * 1.3 * 1.3 + 2.0) / 16.0).ceil() as i32,
            ExtraKind::Shafts => ((self.size * 1.4 + 0.12 * 72.0 + 2.0) / 16.0).ceil() as i32,
            ExtraKind::Rifts => {
                let long = if self.variant == RiftShape::Branching { RIFT_BRANCHED_REACH } else { RIFT_REACH };
                ((long + self.rift_half_width() * 1.3 + 3.0) / 16.0).ceil() as i32
            }
            ExtraKind::Geode => ((self.size * 1.3 * 1.15 + 3.0) / 16.0).ceil() as i32,
            _ => 0,
        }
    }
}

/// The last row a surface rule may name in a deep carver (the deep column has 128 rows).
const DEEP_LAST_ROW: i32 = 126;

/// The farthest a rift's path reaches from its start (blocks), and with its branches.
pub const RIFT_REACH: f64 = 125.0;
pub const RIFT_BRANCHED_REACH: f64 = 180.0;

/// A blotch of another block in the stone of the deep band: where a smooth 3D noise is high, the stone is `block` instead.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoneMix {
    pub block: i32,
    /// About this share of the stone in the height range becomes `block` (0 to 1).
    pub fraction: f64,
    /// The width of a blotch in blocks (8 or more).
    pub scale: f64,
    /// World y values (`-128..=-1`); the blotches lie in `min_y ..= max_y`.
    pub min_y: i32,
    pub max_y: i32,
}

impl StoneMix {
    pub fn new(block: i32, fraction: f64, scale: f64, min_y: i32, max_y: i32) -> Self {
        Self { block, fraction, scale, min_y, max_y }
    }
}

/// A named carver config: how a cave world is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CavePreset {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// Made for the deep band (WG-CAVES2): the surface page does not list it, and applying it there gives `None`.
    pub deep_only: bool,
}

/// The presets a page lists: the deep page all of them, the surface page the ones that are not deep only.
pub fn presets_for(deep: bool) -> impl Iterator<Item = &'static CavePreset> {
    CAVE_PRESETS.iter().filter(move |p| deep || !p.deep_only)
}

pub const CAVE_PRESETS: [CavePreset; 18] = [
    CavePreset { id: "vanilla", title: "Vanilla", description: "The 1.6.4 caves and ravines, nothing added.", deep_only: false },
    CavePreset { id: "sparse", title: "Sparse", description: "A third of the caves and half the ravines: mostly solid ground.", deep_only: false },
    CavePreset { id: "swiss-cheese", title: "Swiss cheese", description: "Many round holes of 3 to 8 blocks everywhere, vanilla caves a bit rarer.", deep_only: false },
    CavePreset { id: "big-caverns", title: "Big caverns", description: "Huge halls of 14 to 26 blocks with lava lakes at the bottom, fewer tunnels.", deep_only: false },
    CavePreset { id: "long-tunnels", title: "Long tunnels", description: "Long, winding noise tunnels and wider ravines; the vanilla caves stay.", deep_only: false },
    CavePreset { id: "flooded", title: "Flooded", description: "Caves and ravines are full of water below a level instead of lava, with flooded halls.", deep_only: false },
    CavePreset { id: "shafts", title: "Vertical shafts", description: "Vanilla caves plus deep vertical shafts that join the levels.", deep_only: false },
    CavePreset { id: "solid", title: "Solid", description: "No caves and no ravines.", deep_only: false },
    CavePreset { id: "lush-grottos", title: "Lush grottos", description: "Rare mossy caverns with grass floors, clay-bottomed pools and mushrooms; the vanilla caves stay.", deep_only: false },
    CavePreset { id: "lava-tubes", title: "Lava tubes", description: "Long round tunnels of 3 to 5 blocks with gravel floors and lava pooling in the low parts of some regions; the vanilla caves stay.", deep_only: false },
    CavePreset { id: "echoing-chasms", title: "Echoing chasms", description: "Few but deep and narrow rifts open to the sky, with hidden water in their walls and side passages; no ravines.", deep_only: false },
    // WG-PRESETS-C (PRESETS-3): two simple cave worlds and two experimental ones, no special blocks
    CavePreset { id: "winding-caverns", title: "Winding caverns", description: "Long winding spaghetti tunnels that join small rooms, vanilla caves a little rarer; plain stone, nothing special.", deep_only: false },
    CavePreset { id: "cheese-hollows", title: "Cheese hollows", description: "Big hollow chambers with pillars near the surface, thin noodle passages between them, gravel on some floors.", deep_only: false },
    CavePreset { id: "underground-rivers", title: "Underground rivers", description: "Round tunnels at one level whose low parts fill with water: rivers and lakes to boat through under the ground, sand and clay beds.", deep_only: false },
    CavePreset { id: "cathedral-halls", title: "Cathedral halls", description: "Tall, narrow halls like slot canyons under the ground, with a few light wells open to the sky; vanilla caves stay.", deep_only: false },
    CavePreset { id: "deep-cheese-noodles", title: "Deep: cheese + noodles", description: "Big hollow cheese caverns with pillars, thin winding noodle tunnels, gravel floors; vanilla caves a bit rarer.", deep_only: true },
    CavePreset { id: "deep-crystal-halls", title: "Deep: crystal halls", description: "Large halls with glowstone in the ceilings and obsidian crystal rooms lined with glowstone.", deep_only: true },
    CavePreset { id: "deep-lava-lakes", title: "Deep: lava lakes", description: "Wide low sheets and big caverns flooded with lava, netherrack patches on the floors, lava zones in the old caves.", deep_only: true },
];

/// The carver config of a preset: `base` is the config being edited (vanilla's or the deep default); the preset changes the caves, ravines,
/// liquid and extra carvers and keeps the reach and the heights of the base. `None` for an unknown id.
pub fn apply_cave_preset(base: &CarverConfig, id: &str, deep: bool) -> Option<CarverConfig> {
    let reference = if deep { crate::types::DeepConfig::default().carvers } else { CarverConfig::default() };
    let mut k = CarverConfig { extra: Vec::new(), liquid: Fill::Lava, ..reference.clone() };
    // (the preset starts from the reference numbers, so applying it twice, or after tweaks, gives the same result; the base only supplies the reach)
    k.range = base.range;
    let cave = |k: &CarverConfig| k.caves;
    let ravine = |k: &CarverConfig| k.ravines;
    let r_deep = |a: f64, b: f64| if deep { b } else { a };
    if !deep && CAVE_PRESETS.iter().any(|p| p.id == id && p.deep_only) {
        return None;
    }
    match id {
        "vanilla" => {}
        "sparse" => {
            k.caves = CaveConfig { rarity: cave(&k).rarity * 3.0, ..cave(&k) };
            k.ravines = RavineConfig { rarity: ravine(&k).rarity * 2.0, ..ravine(&k) };
        }
        "swiss-cheese" => {
            k.caves = CaveConfig { rarity: cave(&k).rarity * 1.6, ..cave(&k) };
            let mut c = ExtraCarver::new(ExtraKind::Caverns, deep);
            c.frequency = r_deep(2.0, 2.5);
            c.size = 5.0;
            c.min_y = if deep { 6 } else { 10 };
            c.max_y = if deep { 110 } else { 70 };
            k.extra.push(c);
        }
        "big-caverns" => {
            k.caves = CaveConfig { rarity: cave(&k).rarity * 1.5, ..cave(&k) };
            let mut c = ExtraCarver::new(ExtraKind::Caverns, deep);
            c.frequency = r_deep(0.12, 0.14);
            c.size = r_deep(20.0, 24.0);
            c.fill = Fill::Lava;
            c.fill_level = r_deep(14.0, 26.0) as i32;
            k.extra.push(c);
        }
        "long-tunnels" => {
            k.ravines = RavineConfig { rarity: ravine(&k).rarity * 0.6, ..ravine(&k) };
            let mut c = ExtraCarver::new(ExtraKind::NoiseCaves, deep);
            c.frequency = 1.4;
            c.size = 2.6;
            k.extra.push(c);
        }
        "flooded" => {
            k.liquid = Fill::Water;
            k.lava_level = r_deep(46.0, 60.0) as i32;
            let mut c = ExtraCarver::new(ExtraKind::Caverns, deep);
            c.fill = Fill::Water;
            c.fill_level = k.lava_level;
            c.frequency = 0.1;
            k.extra.push(c);
        }
        "shafts" => {
            let mut c = ExtraCarver::new(ExtraKind::Shafts, deep);
            c.frequency = 0.08;
            k.extra.push(c);
        }
        "solid" => {
            k.caves.enabled = false;
            k.ravines.enabled = false;
        }
        "lush-grottos" => {
            // (WG-PRESETS-B) rare cheese caverns with a mossy, grassy floor; water pools with a clay bottom in the low parts of some regions
            let (lo, hi) = if deep { (30, 90) } else { (30, 55) };
            let mut cheese = ExtraCarver::new(ExtraKind::Cheese, deep);
            cheese.frequency = 0.07;
            cheese.size = r_deep(11.0, 13.0);
            cheese.pillars = 0.3;
            cheese.min_y = lo;
            cheese.max_y = hi;
            cheese.rules.push(CaveRule::new(82, CaveFace::Floor, 0.7, lo, lo + 8));
            cheese.rules.push(CaveRule::new(2, CaveFace::Floor, 0.85, lo, hi));
            cheese.rules.push(CaveRule::new(48, CaveFace::Wall, 0.3, lo, hi));
            let mut shrooms = CaveRule::new(39, CaveFace::Floor, 0.03, lo, hi);
            shrooms.inside = true;
            cheese.rules.push(shrooms);
            let mut pools = ExtraCarver::new(ExtraKind::FluidZone, deep);
            pools.fill = Fill::Water;
            pools.frequency = 0.35;
            pools.scale = 64.0;
            pools.min_y = lo - 2;
            pools.max_y = hi;
            pools.fill_level = lo + 6;
            k.extra.extend([cheese, pools]);
        }
        "lava-tubes" => {
            // (WG-PRESETS-B) a sparse network of round tubes, gravel floors, lava in the low parts of some regions
            let (lo, hi) = if deep { (20, 80) } else { (12, 40) };
            let mut tubes = ExtraCarver::new(ExtraKind::Tubes, deep);
            tubes.frequency = 1.4;
            tubes.size = 2.4;
            tubes.min_y = lo;
            tubes.max_y = hi;
            tubes.fill = Fill::Air;
            tubes.rules.push(CaveRule::new(13, CaveFace::Floor, 0.55, lo, hi));
            let mut lava = ExtraCarver::new(ExtraKind::FluidZone, deep);
            lava.fill = Fill::Lava;
            lava.frequency = 0.25;
            lava.scale = 96.0;
            lava.min_y = r_deep(4.0, 6.0) as i32;
            lava.max_y = hi;
            lava.fill_level = r_deep(15.0, 30.0) as i32;
            k.extra.extend([tubes, lava]);
        }
        "echoing-chasms" => {
            // (WG-PRESETS-B) deep, narrow rifts from the depths to the open air, a few with side passages; water hides in the walls
            k.ravines.enabled = false;
            let mut chasm = ExtraCarver::new(ExtraKind::Rifts, deep);
            chasm.variant = crate::cave_kinds::RiftShape::Narrow;
            chasm.frequency = 0.025;
            chasm.size = 3.5;
            chasm.min_y = r_deep(10.0, 6.0) as i32;
            chasm.max_y = r_deep(130.0, 112.0) as i32;
            let top = chasm.max_y;
            chasm.rules.push(CaveRule::new(9, CaveFace::Wall, 0.0008, 12, top));
            let mut side = chasm.clone();
            side.variant = crate::cave_kinds::RiftShape::Branching;
            side.frequency = 0.01;
            k.extra.extend([chasm, side]);
        }
        "winding-caverns" => {
            // (WG-PRESETS-C) spaghetti: long ridge tunnels and small rooms, nothing else
            k.caves = CaveConfig { rarity: cave(&k).rarity * 1.4, ..cave(&k) };
            let (lo, hi) = if deep { (6, 100) } else { (8, 72) };
            let mut tunnels = ExtraCarver::new(ExtraKind::NoiseCaves, deep);
            tunnels.frequency = 1.1;
            tunnels.size = 2.2;
            tunnels.min_y = lo;
            tunnels.max_y = hi;
            let mut rooms = ExtraCarver::new(ExtraKind::Caverns, deep);
            rooms.frequency = 0.07;
            rooms.size = 9.0;
            rooms.min_y = lo + 4;
            rooms.max_y = hi - 20;
            k.extra.extend([tunnels, rooms]);
        }
        "cheese-hollows" => {
            // (WG-PRESETS-C) hollow chambers with pillars, noodles between them, gravel on some floors
            k.caves = CaveConfig { rarity: cave(&k).rarity * 1.3, ..cave(&k) };
            let (lo, hi) = if deep { (10, 100) } else { (14, 58) };
            let mut cheese = ExtraCarver::new(ExtraKind::Cheese, deep);
            cheese.frequency = 0.12;
            cheese.size = r_deep(12.0, 14.0);
            cheese.pillars = 0.4;
            cheese.min_y = lo;
            cheese.max_y = hi;
            cheese.rules.push(CaveRule::new(13, CaveFace::Floor, 0.3, lo, hi));
            let mut noodles = ExtraCarver::new(ExtraKind::Noodles, deep);
            noodles.frequency = 0.8;
            noodles.size = 1.0;
            noodles.min_y = lo - 4;
            noodles.max_y = hi + 6;
            k.extra.extend([cheese, noodles]);
        }
        "underground-rivers" => {
            // (WG-PRESETS-C) round tunnels at one level, water in their low parts; sand, clay and gravel beds
            let (lo, hi) = if deep { (30, 70) } else { (22, 46) };
            let level = r_deep(29.0, 37.0) as i32;
            let mut rivers = ExtraCarver::new(ExtraKind::Tubes, deep);
            rivers.frequency = 0.9;
            rivers.size = 2.8;
            rivers.min_y = lo;
            rivers.max_y = hi;
            rivers.fill = Fill::Water;
            rivers.fill_level = level;
            rivers.rules.push(CaveRule::new(82, CaveFace::Floor, 0.25, lo, level - 2));
            rivers.rules.push(CaveRule::new(12, CaveFace::Floor, 0.5, lo, hi));
            rivers.rules.push(CaveRule::new(13, CaveFace::Floor, 0.3, lo, hi));
            let mut lakes = ExtraCarver::new(ExtraKind::FluidZone, deep);
            lakes.fill = Fill::Water;
            lakes.frequency = 0.4;
            lakes.scale = 128.0;
            lakes.min_y = lo - 2;
            lakes.max_y = hi;
            lakes.fill_level = level + 2;
            k.extra.extend([rivers, lakes]);
        }
        "cathedral-halls" => {
            // (WG-PRESETS-C) tall narrow halls: the ridge of a noise stretched along y, limited to some regions by a second noise; light wells
            let (lo, hi) = if deep { (14, 96) } else { (12, 64) };
            let mut halls = ExtraCarver::new(ExtraKind::Recipe, deep);
            halls.min_y = lo;
            halls.max_y = hi;
            let mut sheet = NoiseLayer::blobs(26.0, 0.86);
            sheet.scale = [26.0, 150.0, 26.0];
            sheet.ridge = true;
            sheet.warp = 8.0;
            sheet.gain = 6.0;
            sheet.fade_in = Some(crate::cave_kinds::YFade { from: lo, to: lo + 6 });
            sheet.fade_out = Some(crate::cave_kinds::YFade { from: hi - 10, to: hi });
            let mut zones = NoiseLayer::blobs(180.0, 0.5);
            zones.scale = [180.0, 180.0, 180.0];
            zones.octaves = 1;
            zones.op = crate::cave_kinds::Combine::Min;
            halls.recipe = vec![sheet, zones];
            halls.rules.push(CaveRule::new(13, CaveFace::Floor, 0.25, lo, hi));
            let mut wells = ExtraCarver::new(ExtraKind::Shafts, deep);
            wells.frequency = 0.02;
            wells.size = 2.5;
            wells.min_y = hi - 20;
            wells.max_y = if deep { DEEP_LAST_ROW } else { 110 };
            k.extra.extend([halls, wells]);
        }
        "deep-cheese-noodles" => {
            k.caves = CaveConfig { rarity: cave(&k).rarity * 1.5, ..cave(&k) };
            let mut cheese = ExtraCarver::new(ExtraKind::Cheese, true);
            cheese.frequency = 0.18;
            cheese.size = 13.0;
            cheese.min_y = 8;
            cheese.max_y = 104;
            cheese.fill_level = 20;
            cheese.rules.push(CaveRule::new(13, CaveFace::Floor, 0.35, 1, DEEP_LAST_ROW));
            let mut noodles = ExtraCarver::new(ExtraKind::Noodles, true);
            noodles.frequency = 1.3;
            noodles.size = 1.0;
            noodles.min_y = 6;
            noodles.max_y = 112;
            noodles.fill_level = 20;
            k.extra.extend([cheese, noodles]);
        }
        "deep-crystal-halls" => {
            let mut hall = ExtraCarver::new(ExtraKind::Caverns, true);
            hall.frequency = 0.09;
            hall.size = 18.0;
            hall.fill_level = 20;
            hall.rules.push(CaveRule::new(89, CaveFace::Ceiling, 0.03, 1, DEEP_LAST_ROW));
            let mut rooms = ExtraCarver::new(ExtraKind::Geode, true);
            rooms.frequency = 0.06;
            rooms.size = 10.0;
            rooms.fill = Fill::Air;
            k.extra.extend([hall, rooms]);
        }
        "deep-lava-lakes" => {
            k.caves = CaveConfig { rarity: cave(&k).rarity * 1.3, ..cave(&k) };
            let mut sheets = ExtraCarver::new(ExtraKind::Sheets, true);
            sheets.frequency = 0.5;
            sheets.size = 4.0;
            sheets.scale = 80.0;
            sheets.min_y = 8;
            sheets.max_y = 70;
            sheets.fill_level = 30;
            let mut floor = CaveRule::new(87, CaveFace::Floor, 0.5, 1, DEEP_LAST_ROW);
            floor.threshold = 0.5;
            floor.scale = 10.0;
            sheets.rules.push(floor);
            let mut halls = ExtraCarver::new(ExtraKind::Caverns, true);
            halls.frequency = 0.1;
            halls.size = 20.0;
            halls.fill_level = 30;
            let mut zones = ExtraCarver::new(ExtraKind::FluidZone, true);
            zones.frequency = 0.35;
            zones.fill_level = 34;
            k.extra.extend([sheets, halls, zones]);
        }
        _ => return None,
    }
    Some(k)
}

/// The ids of the presets, vanilla first.
pub fn cave_preset_ids() -> impl Iterator<Item = &'static str> {
    CAVE_PRESETS.iter().map(|p| p.id)
}

/// Which preset a carver config is (exactly), if any: the Studio shows its name in the dropdown.
pub fn matching_cave_preset(k: &CarverConfig, deep: bool) -> Option<&'static str> {
    cave_preset_ids().find(|id| apply_cave_preset(k, id, deep).is_some_and(|p| &p == k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_vanilla_preset_is_the_default_and_every_preset_resolves() {
        let d = CarverConfig::default();
        assert_eq!(apply_cave_preset(&d, "vanilla", false).unwrap(), d);
        let dd = crate::types::DeepConfig::default().carvers;
        assert_eq!(apply_cave_preset(&dd, "vanilla", true).unwrap(), dd);
        for p in CAVE_PRESETS {
            assert_eq!(apply_cave_preset(&d, p.id, false).is_some(), !p.deep_only, "{}", p.id);
            assert!(apply_cave_preset(&dd, p.id, true).is_some(), "{}", p.id);
        }
        assert_eq!(presets_for(false).count(), 15);
        assert_eq!(presets_for(true).count(), 18);
        assert!(apply_cave_preset(&d, "nope", false).is_none());
    }

    #[test]
    fn presets_are_recognised_and_apply_is_idempotent() {
        let d = CarverConfig::default();
        for (deep, base) in [(false, &d), (true, &crate::types::DeepConfig::default().carvers)] {
            for p in presets_for(deep) {
                let k = apply_cave_preset(base, p.id, deep).unwrap();
                assert_eq!(matching_cave_preset(&k, deep), Some(p.id));
                assert_eq!(apply_cave_preset(&k, p.id, deep).unwrap(), k);
            }
        }
        let mut k = apply_cave_preset(&d, "big-caverns", false).unwrap();
        k.extra[0].size += 1.0;
        assert_eq!(matching_cave_preset(&k, false), None);
    }

    #[test]
    fn reach_covers_the_shapes() {
        assert_eq!(ExtraCarver::new(ExtraKind::NoiseCaves, false).reach_chunks(), 0);
        assert!(ExtraCarver::new(ExtraKind::Caverns, false).reach_chunks() >= 2);
        let mut big = ExtraCarver::new(ExtraKind::Caverns, false);
        big.size = 40.0;
        assert!(big.reach_chunks() as f64 * 16.0 >= 40.0 * 1.3 * 1.3);
    }
}
