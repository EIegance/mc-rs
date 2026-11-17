//! Rock formations (world gen presets 2, WG-FORM; plan section 3.5): sea stacks, pillars, spires, buttes, hoodoos, arches and boulders written
//! into the raw chunk on top of the finished surface.
//!
//! `GenConfig::formations` is a list; while it is empty the document, the hash and the generator are what they were. Placement is a pure lattice:
//! one candidate per `spacing` cell (accepted with `chance`), every number a SplitMix64 hash of the world seed, the formation's index and the
//! cell, never the generator `Random`. The ground under a candidate comes from the density grid corner of its column, so a chunk gets the same
//! formation whichever chunks were made before it.

use crate::surface2::{is_false, is_zero_u8, DistRange, DistanceCond, Strata, MAX_STRATA_BANDS};
use serde::{Deserialize, Serialize};

/// The most formation definitions a config may have.
pub const MAX_FORMATIONS: usize = 16;
pub const MIN_FORMATION_SPACING: u32 = 16;
pub const MAX_FORMATION_SPACING: u32 = 2048;
/// The widest radius (blocks) a formation may have.
pub const MAX_FORMATION_RADIUS: f32 = 48.0;
/// The tallest formation (blocks above its reference level).
pub const MAX_FORMATION_HEIGHT: f32 = 192.0;
/// The most distance conditions in one filter.
pub const MAX_FORMATION_DISTANCES: usize = 4;

/// The shape family of a formation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormationKind {
    /// A round column that narrows by `taper` towards a ragged top (sea stacks).
    Pillar,
    /// A needle: the radius falls to a point along a concave curve (`taper` = the curvature).
    Spire,
    /// Two legs and a curved bridge (rare).
    Arch,
    /// A wide flat-topped hill with steep walls and `steps` ledges.
    Butte,
    /// A thin neck with a wider cap.
    Hoodoo,
    /// A few overlapping balls squashed to the height.
    Boulder,
    /// A wind-cut whaleback (WG-PRESETS-E): a long streamlined hull with a blunt, steep windward nose, a tail that sinks into the ground and a
    /// waist undercut by `taper`. `span` is its length; every yardang of one definition points nearly the same way (the wind of that definition).
    Yardang,
    /// A low cone with a bowl in its top (WG-PRESETS-E): a spring mound, a fumarole, a tuff ring. `neck` is the bowl's radius as a share of the
    /// radius; with `pool` the bowl holds water or lava (`fluid`) to one block under the rim.
    Crater,
    /// A hole instead of a rock (WG-PRESETS-E): a round shaft cut into the ground that widens by `taper` into a bell lower down (a cenote, a
    /// doline). `height` is its depth below `height_from` (the y of its floor when absolute); with `pool` the lowest blocks hold water or lava;
    /// `top` dresses its floor. It is the one kind that removes ground: see [`FormationKind::carves`].
    Sinkhole,
}

impl FormationKind {
    pub const ALL: [FormationKind; 9] = [
        FormationKind::Pillar,
        FormationKind::Spire,
        FormationKind::Arch,
        FormationKind::Butte,
        FormationKind::Hoodoo,
        FormationKind::Boulder,
        FormationKind::Yardang,
        FormationKind::Crater,
        FormationKind::Sinkhole,
    ];

    /// Whether the kind removes ground instead of adding rock (the sinkhole). Such a formation never stands in water, leaves the columns under
    /// the sea or a river alone, and never touches bedrock or a fluid; the other kinds only fill air and water.
    pub fn carves(self) -> bool {
        self == FormationKind::Sinkhole
    }

    /// Whether the kind has a hollow that `pool` can fill.
    pub fn has_pool(self) -> bool {
        matches!(self, FormationKind::Crater | FormationKind::Sinkhole)
    }

    /// Whether the kind reads `span` (the gap of an arch, the length of a yardang).
    pub fn has_span(self) -> bool {
        matches!(self, FormationKind::Arch | FormationKind::Yardang)
    }

    pub fn id(self) -> &'static str {
        match self {
            FormationKind::Pillar => "pillar",
            FormationKind::Spire => "spire",
            FormationKind::Arch => "arch",
            FormationKind::Butte => "butte",
            FormationKind::Hoodoo => "hoodoo",
            FormationKind::Boulder => "boulder",
            FormationKind::Yardang => "yardang",
            FormationKind::Crater => "crater",
            FormationKind::Sinkhole => "sinkhole",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            FormationKind::Pillar => "Pillar / sea stack",
            FormationKind::Spire => "Spire / needle",
            FormationKind::Arch => "Arch",
            FormationKind::Butte => "Butte / mesa spire",
            FormationKind::Hoodoo => "Hoodoo",
            FormationKind::Boulder => "Boulder",
            FormationKind::Yardang => "Yardang / wind ridge",
            FormationKind::Crater => "Crater / spring mound",
            FormationKind::Sinkhole => "Sinkhole / cenote",
        }
    }

    /// The taper the kind uses when the formation names none.
    pub fn default_taper(self) -> f32 {
        match self {
            FormationKind::Pillar => 0.35,
            FormationKind::Spire => 0.6,
            FormationKind::Arch => 0.0,
            FormationKind::Butte => 0.3,
            FormationKind::Hoodoo => 0.0,
            FormationKind::Boulder => 0.0,
            FormationKind::Yardang => 0.5,
            FormationKind::Crater => 0.0,
            FormationKind::Sinkhole => 0.4,
        }
    }
}

/// What a formation's pool holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormationFluid {
    #[default]
    Water,
    Lava,
}

impl FormationFluid {
    pub fn is_water(&self) -> bool {
        *self == FormationFluid::Water
    }

    /// The (still) fluid block.
    pub fn block(self) -> i32 {
        match self {
            FormationFluid::Water => 9,
            FormationFluid::Lava => 11,
        }
    }
}

/// The deepest pool of a crater or a sinkhole (blocks).
pub const MAX_FORMATION_POOL: u8 = 32;

/// What `height` is measured from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeightFrom {
    /// Blocks above the ground at the formation's centre (the sea floor for a sea stack).
    #[default]
    Ground,
    /// Blocks above the water surface (sea level), whatever the depth.
    Sea,
    /// The y of the top.
    Absolute,
}

/// Wobble of the walls and raggedness of the top: `scale` blocks per noise cell, `amount` 0..1 of the radius.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormationNoise {
    pub scale: f32,
    pub amount: f32,
}

/// What a formation is made of.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormationMaterial {
    /// Plain stone (1) (the strata of a custom biome apply on top where it has some).
    #[default]
    Stone,
    /// Rock strata of its own: the bands repeat with the height (so a mesa butte shows clay bands). Tilt, wobble and shuffle work as in a biome.
    Strata(Strata),
    /// One block.
    Block {
        block: i32,
        #[serde(default, skip_serializing_if = "is_zero_u8")]
        meta: u8,
    },
}

/// The dressing of the highest exposed block of a formation: `block` on top, `filler_block` for `depth - 1` blocks under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormationTop {
    pub block: i32,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub meta: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filler_block: Option<i32>,
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub filler_meta: u8,
    /// Blocks of dressing (top and filler), 1..=8.
    #[serde(default = "d_depth")]
    pub depth: i32,
}

fn d_depth() -> i32 {
    3
}

/// Where a formation may stand (placement masks). Every test that is absent passes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormationFilter {
    /// The biome of the centre column is one of these (empty = any).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub biomes: Vec<i32>,
    /// The centre lies in one of these regions (by `layers.regions[].name`; empty = anywhere).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regions: Vec<String>,
    /// Distance to the ocean (blocks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocean_distance: Option<DistRange>,
    /// Distance to any biome set: `{ "to": "land", "max": 40 }` keeps sea stacks near the coast, `{ "to": { "ids": [40] }, "max": 60 }` near a cliff biome.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub distance: Vec<DistanceCond>,
    /// The depth of the water over the ground at the centre (0 on land).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<DistRange>,
    /// The ground height (y) at the centre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground_y: Option<DistRange>,
    /// The steepest ground round the centre: the biggest height step (blocks) to a neighbouring 4-block grid column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slope_max: Option<f32>,
}

impl FormationFilter {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// One kind of formation and where it stands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Formation {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    pub kind: FormationKind,
    /// A hidden formation stays in the document and the hash but is not generated.
    #[serde(default, skip_serializing_if = "is_false")]
    pub hidden: bool,
    /// Lattice cell size (blocks): at most one candidate per cell.
    #[serde(default = "d_spacing")]
    pub spacing: u32,
    /// The chance (0..=1) that a cell has a candidate (before the filter).
    #[serde(default = "d_chance")]
    pub chance: f32,
    /// Radius range (blocks); a leg's radius for an arch, the cap's for a hoodoo.
    #[serde(default = "d_radius")]
    pub radius: [f32; 2],
    /// Height range (blocks), measured from `height_from`.
    #[serde(default = "d_height")]
    pub height: [f32; 2],
    #[serde(default)]
    pub height_from: HeightFrom,
    /// How much the radius shrinks towards the top (0..=1; absent = the kind's own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taper: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub noise: Option<FormationNoise>,
    #[serde(default)]
    pub material: FormationMaterial,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<FormationTop>,
    /// Blocks the body reaches below the ground at its centre, so it meets uneven ground (0..=32).
    #[serde(default = "d_foot")]
    pub foot: i32,
    /// An arch's distance between the legs (blocks).
    #[serde(default = "d_span")]
    pub span: [f32; 2],
    /// A butte's ledges (1..=8).
    #[serde(default = "d_steps")]
    pub steps: u8,
    /// A hoodoo's neck radius as a share of the cap's (0.2..=0.9); a crater's bowl radius as a share of the radius.
    #[serde(default = "d_neck")]
    pub neck: f32,
    /// Crater, sinkhole (WG-PRESETS-E): blocks of fluid in the hollow (0 = dry; at most [`MAX_FORMATION_POOL`]). A crater's bowl is then one
    /// block deeper than its pool (the fluid stands one block under the rim); a sinkhole's lowest rows fill. Left out of the file and the hash at 0.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub pool: u8,
    /// What the pool holds. Left out of the file and the hash while it is water.
    #[serde(default, skip_serializing_if = "FormationFluid::is_water")]
    pub fluid: FormationFluid,
    #[serde(default, skip_serializing_if = "FormationFilter::is_default")]
    pub filter: FormationFilter,
}

fn d_spacing() -> u32 {
    96
}
fn d_chance() -> f32 {
    0.5
}
fn d_radius() -> [f32; 2] {
    [3.0, 7.0]
}
fn d_height() -> [f32; 2] {
    [8.0, 20.0]
}
fn d_foot() -> i32 {
    4
}
fn d_span() -> [f32; 2] {
    [8.0, 16.0]
}
fn d_steps() -> u8 {
    3
}
fn d_neck() -> f32 {
    0.55
}

impl Formation {
    /// A formation of this kind with the numbers that read well for it.
    pub fn new(kind: FormationKind) -> Self {
        let mut f = Self {
            name: String::new(),
            kind,
            hidden: false,
            spacing: d_spacing(),
            chance: d_chance(),
            radius: d_radius(),
            height: d_height(),
            height_from: HeightFrom::Ground,
            taper: None,
            noise: Some(FormationNoise { scale: 6.0, amount: 0.18 }),
            material: FormationMaterial::Stone,
            top: None,
            foot: d_foot(),
            span: d_span(),
            steps: d_steps(),
            neck: d_neck(),
            pool: 0,
            fluid: FormationFluid::Water,
            filter: FormationFilter::default(),
        };
        match kind {
            FormationKind::Pillar => {}
            FormationKind::Spire => {
                f.radius = [3.0, 6.0];
                f.height = [18.0, 40.0];
            }
            FormationKind::Arch => {
                f.spacing = 256;
                f.chance = 0.3;
                f.radius = [2.0, 3.5];
                f.height = [14.0, 24.0];
                f.foot = 6;
            }
            FormationKind::Butte => {
                f.spacing = 192;
                f.chance = 0.6;
                f.radius = [10.0, 24.0];
                f.height = [16.0, 40.0];
                f.foot = 10;
                f.noise = Some(FormationNoise { scale: 10.0, amount: 0.12 });
            }
            FormationKind::Hoodoo => {
                f.spacing = 64;
                f.radius = [3.0, 5.0];
                f.height = [8.0, 18.0];
            }
            FormationKind::Boulder => {
                f.spacing = 32;
                f.chance = 0.35;
                f.radius = [2.0, 4.0];
                f.height = [2.0, 5.0];
                f.foot = 1;
                f.material = FormationMaterial::Block { block: 48, meta: 0 };
                f.noise = None;
            }
            FormationKind::Yardang => {
                f.spacing = 48;
                f.chance = 0.6;
                f.radius = [2.5, 4.5];
                f.height = [5.0, 10.0];
                f.span = [16.0, 32.0];
                f.material = FormationMaterial::Block { block: 24, meta: 0 };
                f.noise = Some(FormationNoise { scale: 7.0, amount: 0.15 });
            }
            FormationKind::Crater => {
                f.spacing = 80;
                f.chance = 0.5;
                f.radius = [5.0, 9.0];
                f.height = [3.0, 7.0];
                f.neck = 0.5;
                f.foot = 6;
                f.noise = Some(FormationNoise { scale: 8.0, amount: 0.2 });
            }
            FormationKind::Sinkhole => {
                f.spacing = 96;
                f.chance = 0.5;
                f.radius = [4.0, 7.0];
                f.height = [10.0, 22.0];
                f.foot = 0;
                f.noise = Some(FormationNoise { scale: 6.0, amount: 0.15 });
            }
        }
        f
    }

    /// The taper the shape uses.
    pub fn taper_or_default(&self) -> f32 {
        self.taper.unwrap_or_else(|| self.kind.default_taper())
    }

    /// How far from the centre column the formation can reach (blocks): the generator visits the lattice cells this close to a chunk.
    pub fn reach(&self) -> i32 {
        let wobble = 1.0 + self.noise.map_or(0.0, |n| n.amount.max(0.0));
        let r = self.radius[1].max(self.radius[0]) * wobble;
        let extra = match self.kind {
            FormationKind::Arch => self.span[1].max(self.span[0]) * 0.5 + r + 2.0,
            FormationKind::Boulder => r * 1.9,
            // (the hull is at most its half length from the centre along the wind and one radius across)
            FormationKind::Yardang => (self.span[1].max(self.span[0]) * 0.5).max(r) + r + 2.0,
            // (the bell is up to `1 + 1.5 taper` radii wide, the mouth flares by a quarter)
            FormationKind::Sinkhole => r * (1.0 + 1.5 * self.taper_or_default().clamp(0.0, 1.0)).max(1.3) + 1.0,
            _ => r,
        };
        extra.ceil() as i32 + 2
    }

    /// The blocks the formation places (ids), for the validator and the surface check.
    pub fn blocks(&self) -> Vec<i32> {
        let mut v = Vec::new();
        match &self.material {
            // (a sinkhole has no body: only its floor dressing is placed)
            _ if self.kind.carves() => {}
            FormationMaterial::Stone => v.push(1),
            FormationMaterial::Strata(s) => v.extend(s.bands.iter().map(|b| b.block)),
            FormationMaterial::Block { block, .. } => v.push(*block),
        }
        if let Some(t) = &self.top {
            v.push(t.block);
            v.extend(t.filler_block);
        }
        v
    }
}

/// The problems of `formations` as `(path, message)` (paths start with `formations`). `known_biome` says whether a biome id is vanilla or defined,
/// `region_known` whether a region of that name exists.
pub fn problems(list: &[Formation], known_biome: &dyn Fn(i32) -> bool, region_known: &dyn Fn(&str) -> bool) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut put = |p: String, m: String| out.push((p, m));
    if list.len() > MAX_FORMATIONS {
        put("formations".into(), format!("at most {MAX_FORMATIONS} formations (got {})", list.len()));
    }
    let range = |r: &[f32; 2], lo: f32, hi: f32| r.iter().all(|v| v.is_finite()) && r[0] >= lo && r[1] >= r[0] && r[1] <= hi;
    let dist_ok = |r: &DistRange| [r.min, r.max].iter().flatten().all(|v| v.is_finite() && *v >= -4096.0 && *v <= 4096.0) && !matches!((r.min, r.max), (Some(a), Some(b)) if a > b);
    for (i, f) in list.iter().enumerate() {
        let p = format!("formations[{i}]");
        if f.name.chars().count() > 40 {
            put(format!("{p}.name"), "at most 40 characters".into());
        }
        if !(MIN_FORMATION_SPACING..=MAX_FORMATION_SPACING).contains(&f.spacing) {
            put(format!("{p}.spacing"), format!("must be between {MIN_FORMATION_SPACING} and {MAX_FORMATION_SPACING} blocks (got {})", f.spacing));
        }
        if !(f.chance.is_finite() && (0.0..=1.0).contains(&f.chance)) {
            put(format!("{p}.chance"), format!("must be between 0 and 1 (got {})", f.chance));
        }
        if !range(&f.radius, 1.0, MAX_FORMATION_RADIUS) {
            put(format!("{p}.radius"), format!("must be [min, max] blocks with 1 <= min <= max <= {MAX_FORMATION_RADIUS} (got {:?})", f.radius));
        }
        let (hlo, hhi) = if f.height_from == HeightFrom::Absolute { (1.0, 511.0) } else { (1.0, MAX_FORMATION_HEIGHT) };
        if !range(&f.height, hlo, hhi) {
            put(format!("{p}.height"), format!("must be [min, max] with {hlo} <= min <= max <= {hhi} (got {:?})", f.height));
        }
        if let Some(t) = f.taper {
            if !(t.is_finite() && (0.0..=1.0).contains(&t)) {
                put(format!("{p}.taper"), format!("must be between 0 and 1 (got {t})"));
            }
        }
        if let Some(n) = &f.noise {
            if !(n.scale.is_finite() && (1.0..=128.0).contains(&n.scale)) {
                put(format!("{p}.noise.scale"), format!("must be between 1 and 128 blocks (got {})", n.scale));
            }
            if !(n.amount.is_finite() && (0.0..=1.0).contains(&n.amount)) {
                put(format!("{p}.noise.amount"), format!("must be between 0 and 1 (got {})", n.amount));
            }
        }
        if !(0..=32).contains(&f.foot) {
            put(format!("{p}.foot"), format!("must be between 0 and 32 blocks (got {})", f.foot));
        }
        if f.kind.has_span() && !range(&f.span, 4.0, 64.0) {
            put(format!("{p}.span"), format!("must be [min, max] blocks with 4 <= min <= max <= 64 (got {:?})", f.span));
        }
        if f.pool > MAX_FORMATION_POOL {
            put(format!("{p}.pool"), format!("must be between 0 and {MAX_FORMATION_POOL} blocks (got {})", f.pool));
        }
        if !f.kind.has_pool() && (f.pool != 0 || f.fluid != FormationFluid::Water) {
            put(format!("{p}.pool"), "only a crater or a sinkhole has a pool".into());
        }
        if !(1..=8).contains(&f.steps) {
            put(format!("{p}.steps"), format!("must be between 1 and 8 (got {})", f.steps));
        }
        if !(f.neck.is_finite() && (0.2..=0.9).contains(&f.neck)) {
            put(format!("{p}.neck"), format!("must be between 0.2 and 0.9 (got {})", f.neck));
        }
        // the lattice must be wide enough that the cells a chunk visits stay few
        if f.reach() > 4 * f.spacing as i32 {
            put(format!("{p}.spacing"), format!("too tight for the size: a formation reaches {} blocks, so the spacing must be at least {}", f.reach(), (f.reach() + 3) / 4));
        }
        match &f.material {
            FormationMaterial::Strata(s) => {
                if s.bands.is_empty() || s.bands.len() > MAX_STRATA_BANDS {
                    put(format!("{p}.material.strata.bands"), format!("1 to {MAX_STRATA_BANDS} bands (got {})", s.bands.len()));
                }
                for (j, b) in s.bands.iter().enumerate() {
                    if !crate::validate::is_generatable_block(b.block) {
                        put(format!("{p}.material.strata.bands[{j}].block"), format!("block {} can not be placed by world generation", b.block));
                    }
                    if !(1..=crate::surface2::MAX_BAND_THICKNESS).contains(&b.thickness) {
                        put(format!("{p}.material.strata.bands[{j}].thickness"), format!("must be between 1 and {} (got {})", crate::surface2::MAX_BAND_THICKNESS, b.thickness));
                    }
                    if b.meta > 15 {
                        put(format!("{p}.material.strata.bands[{j}].meta"), format!("must be between 0 and 15 (got {})", b.meta));
                    }
                }
            }
            FormationMaterial::Block { block, meta } => {
                if !crate::validate::is_generatable_block(*block) {
                    put(format!("{p}.material.block.block"), format!("block {block} can not be placed by world generation"));
                }
                if *meta > 15 {
                    put(format!("{p}.material.block.meta"), format!("must be between 0 and 15 (got {meta})"));
                }
            }
            FormationMaterial::Stone => {}
        }
        if let Some(t) = &f.top {
            if !crate::validate::is_generatable_block(t.block) {
                put(format!("{p}.top.block"), format!("block {} can not be placed by world generation", t.block));
            }
            if let Some(fb) = t.filler_block {
                if !crate::validate::is_generatable_block(fb) {
                    put(format!("{p}.top.filler_block"), format!("block {fb} can not be placed by world generation"));
                }
            }
            if t.meta > 15 || t.filler_meta > 15 {
                put(format!("{p}.top.meta"), "metadata must be between 0 and 15".into());
            }
            if !(1..=8).contains(&t.depth) {
                put(format!("{p}.top.depth"), format!("must be between 1 and 8 (got {})", t.depth));
            }
        }
        let fl = &f.filter;
        for (j, &b) in fl.biomes.iter().enumerate() {
            if !known_biome(b) {
                put(format!("{p}.filter.biomes[{j}]"), format!("unknown biome id {b}"));
            }
        }
        for (j, r) in fl.regions.iter().enumerate() {
            if !region_known(r) {
                put(format!("{p}.filter.regions[{j}]"), format!("no region named \"{r}\" in layers.regions"));
            }
        }
        for (name, r) in [("ocean_distance", &fl.ocean_distance), ("depth", &fl.depth), ("ground_y", &fl.ground_y)] {
            if let Some(r) = r {
                if !dist_ok(r) {
                    put(format!("{p}.filter.{name}"), "a range needs finite numbers with min <= max".into());
                }
            }
        }
        if fl.distance.len() > MAX_FORMATION_DISTANCES {
            put(format!("{p}.filter.distance"), format!("at most {MAX_FORMATION_DISTANCES} conditions (got {})", fl.distance.len()));
        }
        for (j, d) in fl.distance.iter().enumerate() {
            if !dist_ok(&d.range()) {
                put(format!("{p}.filter.distance[{j}]"), "a range needs finite numbers with min <= max".into());
            }
            if d.range().cap() > crate::surface2::MAX_DISTANCE + 8.0 {
                put(format!("{p}.filter.distance[{j}]"), format!("distances beyond {} blocks are not measured", crate::surface2::MAX_DISTANCE));
            }
            if let crate::surface2::DistanceTarget::Ids(ids) = &d.to {
                if ids.is_empty() || ids.iter().any(|&b| !known_biome(b)) {
                    put(format!("{p}.filter.distance[{j}].to"), "needs a list of known biome ids".into());
                }
            }
        }
        if let Some(r) = &fl.ocean_distance {
            if r.cap() > crate::surface2::MAX_DISTANCE + 8.0 {
                put(format!("{p}.filter.ocean_distance"), format!("distances beyond {} blocks are not measured", crate::surface2::MAX_DISTANCE));
            }
        }
        if let Some(s) = fl.slope_max {
            if !(s.is_finite() && (0.0..=256.0).contains(&s)) {
                put(format!("{p}.filter.slope_max"), format!("must be between 0 and 256 blocks (got {s})"));
            }
        }
    }
    out
}
