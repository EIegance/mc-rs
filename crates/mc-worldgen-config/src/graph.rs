//! Node graphs (world gen project, WG-T2): a small, versioned graph that a custom biome (`BandBiome::graph`, terrain) or a recipe carver
//! (`ExtraCarver::graph`, caves) holds instead of the fixed shaping terms / recipe layers. The generator compiles it once into a flat
//! register program and evaluates it directly (`mc-core::worldgen_graph`); the World Studio edits the same data on a canvas.
//!
//! * **Data, not code.** A node is `{ id, kind, p: {number params}, curve: [points], in: {socket: node id} }`; the table of kinds, sockets and
//!   parameter ranges is [`NodeKind::spec`] (the validator, the Studio rows and the compiler all read it). `ui` (node positions) is editor
//!   only and leaves the content hash.
//! * **Terrain graphs** work per ground column in blocks (offsets from the biome's own height, see [`NodeKind::OutGround`]); **cave graphs** work
//!   per block on the CAVES2 grid and carve where the output is above zero ([`NodeKind::OutAir`]).
//! * **Conversion.** [`Graph::from_shaping`] / [`Graph::from_layers`] turn the classic fields into a graph that generates the same chunks, bit
//!   for bit: the nodes call the same functions in the same order and precision (hence nodes like `rise` and `peak`, which wrap one classic term).

use crate::cave_kinds::{Combine, NoiseLayer};
use crate::shaping::{BiomeShaping, CurveInput, CurvePoint, Easing, MAX_CURVE_POINTS};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The only graph format version so far.
pub const GRAPH_VERSION: u32 = 1;
/// The most nodes in one graph.
pub const MAX_GRAPH_NODES: usize = 48;
/// The most noise-like nodes (`noise`, `noise3`, `cells`) in one graph.
pub const MAX_NOISE_NODES: usize = 8;
/// The most `scatter` nodes in one graph.
pub const MAX_SCATTER_NODES: usize = 4;

/// Where a graph is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    Terrain,
    Cave,
    Both,
}

impl Domain {
    fn allows(self, d: Domain) -> bool {
        self == Domain::Both || self == d
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    BiomeHeight,
    BiomeRoughness,
    InteriorDistance,
    /// WG-REGION: blocks from the nearest ocean column (a distance field of the noise-biome grid).
    OceanDistance,
    /// WG-REGION: a field of the region the column lies in (radial, edge, axis, along, inside).
    RegionField,
    /// WG-VOLC: the height of a volcano cone at the column (blocks), around the centre of the region the column lies in.
    Cone,
    Position,
    Constant,
    Noise,
    Noise3,
    Cells,
    Curve,
    Terrace,
    Cliff,
    Remap,
    Abs,
    Ridge,
    FadeY,
    Add,
    Subtract,
    Multiply,
    Min,
    Max,
    Mix,
    HeightMask,
    SlopeMask,
    NoiseMask,
    Rise,
    Peak,
    /// WG-T3: scattered sculpted stamps (`Node::stamps`): heights in blocks in a terrain graph, the depth inside the stamp in a cave graph.
    Scatter,
    OutGround,
    OutAir,
}

/// One number parameter of a node kind.
#[derive(Clone, Copy, Debug)]
pub struct ParamSpec {
    pub key: &'static str,
    pub label: &'static str,
    pub tip: &'static str,
    pub default: f64,
    pub lo: f64,
    pub hi: f64,
    /// Named values `0, 1, 2 ...` (a drop-down in the Studio); empty = a plain number.
    pub choices: &'static [&'static str],
    /// May be absent (the node then does without it, or uses its own default noted in the tip).
    pub optional: bool,
    /// Whole numbers only.
    pub int: bool,
}

const fn pn(key: &'static str, label: &'static str, default: f64, lo: f64, hi: f64, tip: &'static str) -> ParamSpec {
    ParamSpec { key, label, tip, default, lo, hi, choices: &[], optional: false, int: false }
}
const fn pi(key: &'static str, label: &'static str, default: f64, lo: f64, hi: f64, tip: &'static str) -> ParamSpec {
    ParamSpec { key, label, tip, default, lo, hi, choices: &[], optional: false, int: true }
}
const fn po(key: &'static str, label: &'static str, default: f64, lo: f64, hi: f64, tip: &'static str) -> ParamSpec {
    ParamSpec { key, label, tip, default, lo, hi, choices: &[], optional: true, int: true }
}
/// An optional number parameter (absent = the node does without it).
const fn pof(key: &'static str, label: &'static str, default: f64, lo: f64, hi: f64, tip: &'static str) -> ParamSpec {
    ParamSpec { key, label, tip, default, lo, hi, choices: &[], optional: true, int: false }
}
const fn pc(key: &'static str, label: &'static str, default: f64, choices: &'static [&'static str], tip: &'static str) -> ParamSpec {
    ParamSpec { key, label, tip, default, lo: 0.0, hi: (choices.len() - 1) as f64, choices, optional: false, int: true }
}

/// One input socket of a node kind.
#[derive(Clone, Copy, Debug)]
pub struct InputSpec {
    pub name: &'static str,
    pub label: &'static str,
    pub required: bool,
}

const fn inp(name: &'static str, label: &'static str, required: bool) -> InputSpec {
    InputSpec { name, label, required }
}

/// What a node kind is: its place in the add menu, its sockets and its parameters.
#[derive(Clone, Copy, Debug)]
pub struct KindSpec {
    pub title: &'static str,
    pub group: &'static str,
    pub tip: &'static str,
    pub domain: Domain,
    pub inputs: &'static [InputSpec],
    pub params: &'static [ParamSpec],
    /// Holds a list of curve points (`Node::curve`).
    pub curve: bool,
}

const IN: &[InputSpec] = &[inp("in", "In", true)];
const AB: &[InputSpec] = &[inp("a", "A", true), inp("b", "B", true)];
const BIG: f64 = 100_000.0;

impl NodeKind {
    pub const ALL: [NodeKind; 32] = [
        NodeKind::BiomeHeight,
        NodeKind::BiomeRoughness,
        NodeKind::InteriorDistance,
        NodeKind::OceanDistance,
        NodeKind::RegionField,
        NodeKind::Cone,
        NodeKind::Position,
        NodeKind::Constant,
        NodeKind::Noise,
        NodeKind::Noise3,
        NodeKind::Cells,
        NodeKind::Curve,
        NodeKind::Terrace,
        NodeKind::Cliff,
        NodeKind::Remap,
        NodeKind::Abs,
        NodeKind::Ridge,
        NodeKind::FadeY,
        NodeKind::Add,
        NodeKind::Subtract,
        NodeKind::Multiply,
        NodeKind::Min,
        NodeKind::Max,
        NodeKind::Mix,
        NodeKind::HeightMask,
        NodeKind::SlopeMask,
        NodeKind::NoiseMask,
        NodeKind::Rise,
        NodeKind::Peak,
        NodeKind::Scatter,
        NodeKind::OutGround,
        NodeKind::OutAir,
    ];

    /// Noise-like: sampled on the generator's grid, at most [`MAX_NOISE_NODES`] per graph.
    pub fn is_noise(self) -> bool {
        matches!(self, NodeKind::Noise | NodeKind::Noise3 | NodeKind::Cells)
    }

    pub fn is_output(self) -> bool {
        matches!(self, NodeKind::OutGround | NodeKind::OutAir)
    }

    /// The table row of the kind.
    pub fn spec(self) -> &'static KindSpec {
        use Domain::*;
        match self {
            NodeKind::BiomeHeight => {
                const S: KindSpec = KindSpec { title: "Biome height", group: "Inputs", tip: "The column's centre height in blocks (the blend of the biomes round it) before this graph moves it.", domain: Terrain, inputs: &[], params: &[], curve: false };
                &S
            }
            NodeKind::BiomeRoughness => {
                const S: KindSpec = KindSpec { title: "Biome roughness", group: "Inputs", tip: "The column's height variation (how rough the ground is, 0.3 on plains).", domain: Terrain, inputs: &[], params: &[], curve: false };
                &S
            }
            NodeKind::InteriorDistance => {
                const S: KindSpec = KindSpec {
                title: "Interior distance",
                group: "Inputs",
                tip: "How many blocks the column lies inside this biome (distance to the nearest column of another biome), 0 in columns of other biomes.",
                domain: Terrain,
                inputs: &[],
                params: &[pn("cap", "Cap (blocks)", 128.0, 4.0, 512.0, "The distance field stops growing here (use at least the full-rise distance of a Rise node).")],
                curve: false,
            };
                &S
            }
            NodeKind::OceanDistance => {
                const S: KindSpec = KindSpec {
                    title: "Ocean distance",
                    group: "Inputs",
                    tip: "How many blocks the column lies from the nearest ocean column (0 in the ocean itself), capped.",
                    domain: Terrain,
                    inputs: &[],
                    params: &[pn("cap", "Cap (blocks)", 128.0, 4.0, 512.0, "The distance field stops growing here (use at least the widest range you read).")],
                    curve: false,
                };
                &S
            }
            NodeKind::RegionField => {
                const S: KindSpec = KindSpec {
                    title: "Region field",
                    group: "Inputs",
                    tip: "A per-column field of the region the column lies in: radial (0 centre .. 1 edge), edge (blocks to the edge), axis (signed blocks from the ridge line), along (0..1 along it), inside (feathered 0..1). Outside every region: radial 1, the rest 0.",
                    domain: Terrain,
                    inputs: &[],
                    params: &[
                        pc("field", "Field", 0.0, &["Radial", "Edge", "Axis", "Along", "Inside"], "Which field."),
                        pi("region", "Region (0 = any)", 0.0, 0.0, 12.0, "Which region definition (1 = the first in layers.regions); 0 = whichever region the column is in."),
                    ],
                    curve: false,
                };
                &S
            }
            NodeKind::Cone => {
                const S: KindSpec = KindSpec {
                    title: "Volcano cone",
                    group: "Shape",
                    tip: "The height of a volcano cone (blocks above the ground) around the centre of the region the column lies in: a gradual rise, a crater bowl, radial gullies. 0 outside the region.",
                    domain: Terrain,
                    inputs: &[],
                    params: &[
                        pi("region", "Region (0 = any)", 0.0, 0.0, 12.0, "Which region definition (1 = the first in layers.regions); 0 = whichever region the column is in."),
                        pn("radius_lo", "Smallest radius (blocks)", 190.0, 24.0, 2000.0, "The radius of the foot of the smallest volcano."),
                        pn("radius_hi", "Largest radius (blocks)", 280.0, 24.0, 2000.0, "The radius of the foot of the largest volcano."),
                        pn("height_lo", "Lowest rim (blocks)", 105.0, 8.0, 480.0, "The height of the crater rim of the lowest volcano."),
                        pn("height_hi", "Highest rim (blocks)", 150.0, 8.0, 480.0, "The height of the crater rim of the highest volcano."),
                        pn("profile", "Slope curve", 1.7, 1.0, 3.0, "1 = a straight cone; more = steep near the top, easing out into the plain."),
                        pn("crater_radius", "Crater radius (blocks)", 26.0, 2.0, 400.0, "The radius of the crater bowl."),
                        pn("crater_depth", "Crater depth (blocks)", 34.0, 0.0, 300.0, "How far the crater floor lies under the rim."),
                        pi("gullies", "Gullies", 14.0, 0.0, 40.0, "Radial grooves down the flanks."),
                        pn("gully_depth", "Gully depth (blocks)", 5.0, 0.0, 40.0, "How deep the grooves are."),
                        pn("roughness", "Roughness", 0.12, 0.0, 0.4, "How irregular the foot is (0 = a circle)."),
                    ],
                    curve: false,
                };
                &S
            }
            NodeKind::Position => {
                const S: KindSpec = KindSpec { title: "Position", group: "Inputs", tip: "A world coordinate in blocks (Y is the row of the carver's block array, caves only).", domain: Both, inputs: &[], params: &[pc("axis", "Axis", 0.0, &["X", "Y", "Z"], "Which coordinate.")], curve: false };
                &S
            }
            NodeKind::Constant => {
                const S: KindSpec = KindSpec { title: "Constant", group: "Inputs", tip: "A fixed number.", domain: Both, inputs: &[], params: &[pn("value", "Value", 0.0, -BIG, BIG, "The number.")], curve: false };
                &S
            }
            NodeKind::Noise => {
                const S: KindSpec = KindSpec {
                title: "Noise",
                group: "Noise",
                tip: "Fractal noise over the ground plane, about -1 to 1, times the amplitude. Ridged = sharp crests (1 - |n|) squared, billow = rounded humps |n|.",
                domain: Terrain,
                inputs: &[],
                params: &[
                    pc("shape", "Shape", 0.0, &["Plain", "Ridged", "Billow"], "Plain keeps the sign; ridged and billow are 0 to 1 times the amplitude."),
                    pn("scale", "Scale (blocks)", 128.0, 16.0, 4096.0, "Wavelength of the largest feature; each octave halves it."),
                    pi("octaves", "Octaves", 3.0, 1.0, 6.0, "Layers of noise."),
                    pn("amplitude", "Amplitude", 1.0, -512.0, 512.0, "Multiplies the noise (blocks when it feeds the height)."),
                    po("seed", "Seed variant", 0.0, 0.0, 1_000_000.0, "Two noises with the same variant are the same noise. Absent = a variant of its own."),
                    pof("warp", "Warp (blocks)", 0.0, 0.0, 128.0, "Domain warp: the sampling position is pushed around by up to this many blocks, so ridges bend and valleys meander. Absent = none."),
                ],
                curve: false,
            };
                &S
            }
            NodeKind::Noise3 => {
                const S: KindSpec = KindSpec {
                title: "Noise 3D",
                group: "Noise",
                tip: "Smooth value noise 0 to 1 (the cave recipe layers' noise), sampled every 4 blocks and interpolated.",
                domain: Cave,
                inputs: &[],
                params: &[
                    pn("scale_x", "Scale X (blocks)", 24.0, 4.0, 1024.0, "Blocks per noise feature along x."),
                    pn("scale_y", "Scale Y (blocks)", 16.0, 4.0, 1024.0, "Blocks per noise feature along y; tall = columns, short = layers."),
                    pn("scale_z", "Scale Z (blocks)", 24.0, 4.0, 1024.0, "Blocks per noise feature along z."),
                    pi("octaves", "Octaves", 2.0, 1.0, 4.0, "Each octave has half the scale and weight."),
                    pn("warp", "Warp (blocks)", 0.0, 0.0, 64.0, "Pushes the sampling position around by up to this many blocks."),
                    po("seed", "Seed variant", 0.0, 0.0, 1_000_000.0, "Two noises with the same variant are the same noise. Absent = a variant of its own."),
                ],
                curve: false,
            };
                &S
            }
            NodeKind::Cells => {
                const S: KindSpec = KindSpec {
                title: "Cells",
                group: "Noise",
                tip: "Voronoi distance: 0 at the heart of each cell, 1 at its border. Cracked and blobby shapes.",
                domain: Terrain,
                inputs: &[],
                params: &[pn("scale", "Cell size (blocks)", 128.0, 16.0, 4096.0, "Distance between cell centres."), po("seed", "Seed variant", 0.0, 0.0, 1_000_000.0, "Absent = a variant of its own.")],
                curve: false,
            };
                &S
            }
            NodeKind::Curve => {
                const S: KindSpec = KindSpec { title: "Curve", group: "Shape", tip: "Maps the input through a piecewise-linear curve (flat beyond the first and last point).", domain: Both, inputs: IN, params: &[pc("smooth", "Joined by", 0.0, &["Straight lines", "Smooth curve"], "Straight lines between the points, or a smooth curve that never overshoots them.")], curve: true };
                &S
            }
            NodeKind::Terrace => {
                const S: KindSpec = KindSpec {
                title: "Terrace",
                group: "Shape",
                tip: "Snaps the input to steps. 'Classic' reads the input as a height offset of the stretched world (what the biome's Terraces term does).",
                domain: Terrain,
                inputs: IN,
                params: &[
                    pn("step", "Step", 8.0, 2.0, 64.0, "Height of one step."),
                    pn("smoothness", "Smoothness", 0.25, 0.0, 1.0, "0 = flat treads and sheer risers, 1 = no terracing left."),
                    pc("world", "Reads", 0.0, &["Plain value", "Classic (offset)"], "Classic: the input is an offset from the biome height in the stretched world."),
                ],
                curve: false,
            };
                &S
            }
            NodeKind::Cliff => {
                const S: KindSpec = KindSpec {
                title: "Cliff",
                group: "Shape",
                tip: "Steps the ground by a height where the input noise (-1 to 1) crosses a level.",
                domain: Terrain,
                inputs: IN,
                params: &[
                    pn("threshold", "Threshold", 0.5, 0.0, 1.0, "The noise level (0 to 1) of the cliff."),
                    pn("height", "Step height", 20.0, -256.0, 256.0, "How high the step is (negative = a drop)."),
                    pn("sharpness", "Sharpness", 0.8, 0.0, 1.0, "0 = a gentle slope, 1 = a sheer face."),
                ],
                curve: false,
            };
                &S
            }
            NodeKind::Remap => {
                const S: KindSpec = KindSpec {
                title: "Remap",
                group: "Shape",
                tip: "Maps the input range linearly onto an output range.",
                domain: Both,
                inputs: IN,
                params: &[
                    pn("in_lo", "From", -1.0, -BIG, BIG, "Input value that becomes 'To' low."),
                    pn("in_hi", "To", 1.0, -BIG, BIG, "Input value that becomes 'To' high."),
                    pn("out_lo", "Out low", 0.0, -BIG, BIG, "Output at the low input."),
                    pn("out_hi", "Out high", 1.0, -BIG, BIG, "Output at the high input."),
                    pc("clamp", "Clamp", 1.0, &["No", "Yes"], "Hold the output inside its range."),
                ],
                curve: false,
            };
                &S
            }
            NodeKind::Abs => {
                const S: KindSpec = KindSpec { title: "Absolute", group: "Shape", tip: "|x|", domain: Both, inputs: IN, params: &[], curve: false };
                &S
            }
            NodeKind::Ridge => {
                const S: KindSpec = KindSpec { title: "Ridge", group: "Shape", tip: "Folds a 0 to 1 value into a ridge: 1 - |2x - 1| (thin sheets where x is 0.5).", domain: Both, inputs: IN, params: &[], curve: false };
                &S
            }
            NodeKind::FadeY => {
                const S: KindSpec = KindSpec {
                title: "Fade by height",
                group: "Shape",
                tip: "A 0 to 1 ramp over the rows: weak low down and growing to full (fade in), full low down and dying out higher up (fade out), or both.",
                domain: Cave,
                inputs: &[],
                params: &[
                    po("in_from", "Fade in from row", 0.0, -64.0, 4096.0, "Strength 0 here ..."),
                    po("in_to", "Fade in to row", 10.0, -64.0, 4096.0, "... and 1 here and above."),
                    po("out_from", "Fade out from row", 50.0, -64.0, 4096.0, "Full strength up to here ..."),
                    po("out_to", "Fade out to row", 60.0, -64.0, 4096.0, "... and gone from here up."),
                ],
                curve: false,
            };
                &S
            }
            NodeKind::Add => {
                const S: KindSpec = KindSpec { title: "Add", group: "Combine", tip: "A + B", domain: Both, inputs: AB, params: &[], curve: false };
                &S
            }
            NodeKind::Subtract => {
                const S: KindSpec = KindSpec { title: "Subtract", group: "Combine", tip: "Terrain: A - B. Caves: A minus the positive part of B (pillars and walls inside a cave).", domain: Both, inputs: AB, params: &[], curve: false };
                &S
            }
            NodeKind::Multiply => {
                const S: KindSpec = KindSpec { title: "Multiply", group: "Combine", tip: "A x B", domain: Both, inputs: AB, params: &[], curve: false };
                &S
            }
            NodeKind::Min => {
                const S: KindSpec = KindSpec { title: "Min", group: "Combine", tip: "The smaller of A and B (caves: carved only where both are).", domain: Both, inputs: AB, params: &[], curve: false };
                &S
            }
            NodeKind::Max => {
                const S: KindSpec = KindSpec { title: "Max", group: "Combine", tip: "The larger of A and B (caves: carved where either is).", domain: Both, inputs: AB, params: &[], curve: false };
                &S
            }
            NodeKind::Mix => {
                const S: KindSpec = KindSpec { title: "Mix", group: "Combine", tip: "A where the mask is 0, B where it is 1, blended between.", domain: Both, inputs: &[inp("a", "A", true), inp("b", "B", true), inp("mask", "Mask", true)], params: &[], curve: false };
                &S
            }
            NodeKind::HeightMask => {
                const S: KindSpec = KindSpec {
                title: "Height mask",
                group: "Masks",
                tip: "1 while the input is between Low and High, easing to 0 over the falloff outside.",
                domain: Both,
                inputs: IN,
                params: &[pn("lo", "Low", 60.0, -BIG, BIG, "Lower end of the range."), pn("hi", "High", 120.0, -BIG, BIG, "Upper end of the range."), pn("falloff", "Falloff", 16.0, 0.0, BIG, "Width of the ramps outside the range.")],
                curve: false,
            };
                &S
            }
            NodeKind::SlopeMask => {
                const S: KindSpec = KindSpec {
                title: "Slope mask",
                group: "Masks",
                tip: "1 where the input changes between this much and that much per block of distance (the steepness of a height), 0 elsewhere.",
                domain: Terrain,
                inputs: IN,
                params: &[pn("lo", "From slope", 0.5, 0.0, 64.0, "Per block."), pn("hi", "To slope", 4.0, 0.0, 64.0, "Per block."), pn("softness", "Softness", 0.25, 0.0, 64.0, "Width of the ramps.")],
                curve: false,
            };
                &S
            }
            NodeKind::NoiseMask => {
                const S: KindSpec = KindSpec {
                title: "Threshold mask",
                group: "Masks",
                tip: "0 below the threshold, 1 above, smoothly over the softness. Feed it a noise for patches.",
                domain: Both,
                inputs: IN,
                params: &[pn("threshold", "Threshold", 0.0, -BIG, BIG, "The level."), pn("softness", "Softness", 0.2, 0.0001, BIG, "Width of the transition.")],
                curve: false,
            };
                &S
            }
            NodeKind::Rise => {
                const S: KindSpec = KindSpec {
                title: "Interior rise",
                group: "Shape",
                tip: "Lifts the ground the deeper inside the biome a column lies: nothing up to Start, the full height from Full on. Optional crags noise makes the summit rougher.",
                domain: Terrain,
                inputs: &[inp("dist", "Distance", true), inp("crags", "Crags noise", false)],
                params: &[
                    pn("start", "Start (blocks)", 16.0, 0.0, 512.0, "Interior distance where the rise begins."),
                    pn("full", "Full (blocks)", 96.0, 4.0, 512.0, "Interior distance of the full rise."),
                    pn("height", "Height (blocks)", 60.0, -512.0, 512.0, "Lift at full rise."),
                    pc("easing", "Easing", 1.0, &["Linear", "Smoothstep", "Ease in", "Ease out", "Ease in-out", "Exponential", "Custom curve"], "How the rise eases in. Custom uses the node's curve (0 to 1 -> 0 to 1)."),
                    pn("sharpness", "Sharpness", 0.0, 0.0, 1.0, "Keeps the flanks lower and the last stretch steeper."),
                    pn("crag_amp", "Crag amplitude", 0.0, -512.0, 512.0, "Blocks of crags at full rise (needs the crags input: a plain noise)."),
                    pc("crag_ridged", "Crag shape", 1.0, &["Billow", "Ridged"], "Ridged crests or rounded humps."),
                ],
                curve: true,
            };
                &S
            }
            NodeKind::Peak => {
                const S: KindSpec = KindSpec {
                title: "Peak height",
                group: "Shape",
                tip: "Lifts the ground until the crests reach a height. 'Lift' passes the lifted offset on; 'Gap' gives the shortfall that the ground output turns into extra roughness. Use one of each with the same input.",
                domain: Terrain,
                inputs: IN,
                params: &[pi("y", "Peak y", 120.0, 0.0, 2048.0, "The height (y) the crests should reach."), pc("out", "Gives", 0.0, &["Lift", "Gap"], "Lift = the new offset, Gap = the shortfall (blocks, 0 when reached).")],
                curve: false,
            };
                &S
            }
            NodeKind::Scatter => {
                const S: KindSpec = KindSpec {
                    title: "Stamps",
                    group: "Stamps",
                    tip: "Sculpted stamps from the library, scattered on a lattice. Terrain: the stamps' heights in blocks (add them to the ground). Caves: how deep inside a stamp the block lies (above 0 = inside), 16 at most. The optional mask (0 to 1) scales the terrain heights.",
                    domain: Both,
                    inputs: &[inp("mask", "Mask", false)],
                    params: &[],
                    curve: false,
                };
                &S
            }
            NodeKind::OutGround => {
                const S: KindSpec = KindSpec {
                title: "Ground output",
                group: "Outputs",
                tip: "The ground of the biome. Height is the offset from the biome height in blocks (or the height itself); the optional sockets add roughness, damping and overhang. Weighted by the biome's share like the shaping terms.",
                domain: Terrain,
                inputs: &[inp("height", "Height", true), inp("gap", "Peak gap", false), inp("damp", "Flatten noise", false), inp("overhang", "Overhang", false)],
                params: &[
                    pc("mode", "Height is", 1.0, &["An offset (blocks)", "The ground height (y)"], "Offset: added to the biome height. Ground height: the absolute height of the ground."),
                    pc("warp_smooth", "Height warp joined by", 0.0, &["Straight lines", "Smooth curve"], "How the height warp curve below joins its points."),
                ],
                curve: true,
            };
                &S
            }
            NodeKind::OutAir => {
                const S: KindSpec = KindSpec {
                title: "Air output",
                group: "Outputs",
                tip: "The cave field: a cell is carved where it is above zero.",
                domain: Cave,
                inputs: &[inp("field", "Field", true)],
                params: &[],
                curve: false,
            };
                &S
            }
        }
    }
}

/// One node of a graph.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    /// Stable within the graph, never reused.
    pub id: u16,
    pub kind: NodeKind,
    /// The number parameters (see [`NodeKind::spec`]); an absent key is the spec's default (or off for an optional parameter).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub p: BTreeMap<String, f64>,
    /// The points of a curve (`curve`, `rise` custom easing, the ground output's y warp).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub curve: Vec<CurvePoint>,
    /// Socket name -> the node whose value feeds it.
    #[serde(default, rename = "in", skip_serializing_if = "BTreeMap::is_empty")]
    pub inputs: BTreeMap<String, u16>,
    /// The scatter entries of a `scatter` node (WG-T3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stamps: Vec<crate::stamps::StampScatter>,
}

impl Node {
    pub fn new(id: u16, kind: NodeKind) -> Self {
        Self { id, kind, p: BTreeMap::new(), curve: Vec::new(), inputs: BTreeMap::new(), stamps: Vec::new() }
    }

    /// A parameter: the node's own value, else the spec's default (0 for an unknown key).
    pub fn param(&self, key: &str) -> f64 {
        self.p.get(key).copied().unwrap_or_else(|| self.kind.spec().params.iter().find(|s| s.key == key).map_or(0.0, |s| s.default))
    }

    /// An optional parameter: `Some` only while the node holds it.
    pub fn opt(&self, key: &str) -> Option<f64> {
        self.p.get(key).copied()
    }

    fn with(mut self, p: &[(&str, f64)], inputs: &[(&str, u16)]) -> Self {
        self.p = p.iter().map(|(k, v)| ((*k).to_string(), *v)).collect();
        self.inputs = inputs.iter().map(|(k, v)| ((*k).to_string(), *v)).collect();
        self
    }
}

/// A node graph (`BandBiome::graph`, `ExtraCarver::graph`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    /// The format version ([`GRAPH_VERSION`]).
    pub v: u32,
    pub nodes: Vec<Node>,
    /// Editor only (not hashed): node id -> canvas position.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub ui: BTreeMap<String, [i32; 2]>,
}

impl Graph {
    pub fn new(nodes: Vec<Node>) -> Self {
        Self { v: GRAPH_VERSION, nodes, ui: BTreeMap::new() }
    }

    /// A text of everything the generator reads of the graph (not the node positions): for change detection.
    pub fn key(&self) -> String {
        format!("{}:{:?}", self.v, self.nodes)
    }

    pub fn node(&self, id: u16) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// The output node (the first of its kind).
    pub fn output(&self) -> Option<&Node> {
        self.nodes.iter().find(|n| n.kind.is_output())
    }

    /// The next free node id (above every id used).
    pub fn next_id(&self) -> u16 {
        self.nodes.iter().map(|n| n.id).max().map_or(1, |m| m.saturating_add(1))
    }

    /// The nodes the output depends on, inputs first (depth first from the output in socket order, so the order is fixed); `Err` names a cycle
    /// or a missing node.
    pub fn eval_order(&self) -> Result<Vec<usize>, String> {
        let out = self.nodes.iter().position(|n| n.kind.is_output()).ok_or("the graph has no output node")?;
        let index: BTreeMap<u16, usize> = self.nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        let mut state = vec![0u8; self.nodes.len()];
        let mut order = Vec::new();
        // iterative DFS (a graph is at most 48 nodes, but fuzzed input may be deep)
        let mut stack: Vec<(usize, usize)> = vec![(out, 0)];
        state[out] = 1;
        while let Some(&mut (i, ref mut k)) = stack.last_mut() {
            let n = &self.nodes[i];
            let sockets = n.kind.spec().inputs;
            if *k < sockets.len() {
                let name = sockets[*k].name;
                *k += 1;
                if let Some(&src) = n.inputs.get(name) {
                    let j = *index.get(&src).ok_or_else(|| format!("node {} reads node {src}, which does not exist", n.id))?;
                    match state[j] {
                        0 => {
                            state[j] = 1;
                            stack.push((j, 0));
                        }
                        1 => return Err(format!("node {} is part of a cycle", self.nodes[j].id)),
                        _ => {}
                    }
                }
            } else {
                state[i] = 2;
                order.push(i);
                stack.pop();
            }
        }
        Ok(order)
    }

    /// Whether the value of node `id` depends on the position alone (noise, cells, curves, math, constants), not on the biome's height, its
    /// roughness, the interior distance or the stretched world.
    pub fn position_only(&self, id: u16) -> bool {
        let mut seen = std::collections::BTreeSet::new();
        let mut stack = vec![id];
        while let Some(i) = stack.pop() {
            if !seen.insert(i) {
                continue;
            }
            let Some(n) = self.node(i) else { continue };
            if matches!(n.kind, NodeKind::BiomeHeight | NodeKind::BiomeRoughness | NodeKind::InteriorDistance | NodeKind::OceanDistance | NodeKind::RegionField | NodeKind::Cone | NodeKind::Rise | NodeKind::Peak) || (n.kind == NodeKind::Terrace && n.param("world") == 1.0) {
                return false;
            }
            stack.extend(n.inputs.values().copied());
        }
        true
    }

    /// The widest interior distance (blocks) the graph reads (`None` without an interior distance node the output depends on).
    pub fn interior_cap(&self) -> Option<f32> {
        let order = self.eval_order().ok()?;
        order
            .into_iter()
            .map(|i| &self.nodes[i])
            .filter(|n| n.kind == NodeKind::InteriorDistance)
            .map(|n| (n.param("cap") as f32).clamp(4.0, crate::shaping::MAX_INTERIOR))
            .fold(None, |m: Option<f32>, v| Some(m.map_or(v, |m| m.max(v))))
    }

    /// WG-REGION: the widest ocean distance (blocks) the graph reads (`None` without an ocean distance node).
    pub fn ocean_cap(&self) -> Option<f32> {
        let order = self.eval_order().ok()?;
        order
            .into_iter()
            .map(|i| &self.nodes[i])
            .filter(|n| n.kind == NodeKind::OceanDistance)
            .map(|n| (n.param("cap") as f32).clamp(4.0, crate::shaping::MAX_INTERIOR))
            .fold(None, |m: Option<f32>, v| Some(m.map_or(v, |m| m.max(v))))
    }

    /// WG-REGION: whether the graph reads a region field.
    pub fn reads_regions(&self) -> bool {
        self.eval_order().is_ok_and(|o| o.into_iter().any(|i| matches!(self.nodes[i].kind, NodeKind::RegionField | NodeKind::Cone)))
    }

    /// The problems of the graph as `(path under the graph, message)`; empty = valid. `domain` is [`Domain::Terrain`] or [`Domain::Cave`].
    pub fn problems(&self, domain: Domain) -> Vec<(String, String)> {
        self.problems_limited(domain, MAX_GRAPH_NODES, MAX_NOISE_NODES)
    }

    /// [`problems`](Self::problems) with other size limits (a graph compiled from a layer stack may be bigger than a hand-built one).
    pub fn problems_limited(&self, domain: Domain, max_nodes: usize, max_noise: usize) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut err = |p: String, m: String| out.push((p, m));
        if self.v != GRAPH_VERSION {
            err("v".into(), format!("graph format {} is not known (this version reads {GRAPH_VERSION})", self.v));
        }
        if self.nodes.len() > max_nodes {
            err("nodes".into(), format!("at most {max_nodes} nodes (got {})", self.nodes.len()));
        }
        if self.nodes.iter().filter(|n| n.kind.is_noise()).count() > max_noise {
            err("nodes".into(), format!("at most {max_noise} noise nodes"));
        }
        if self.nodes.iter().filter(|n| n.kind == NodeKind::Scatter).count() > MAX_SCATTER_NODES {
            err("nodes".into(), format!("at most {MAX_SCATTER_NODES} stamp nodes"));
        }
        let mut ids = std::collections::BTreeSet::new();
        for n in &self.nodes {
            if !ids.insert(n.id) {
                err("nodes".into(), format!("node id {} is used twice", n.id));
            }
        }
        let outs = self.nodes.iter().filter(|n| n.kind.is_output()).count();
        if outs != 1 {
            err("nodes".into(), format!("a graph needs exactly one output node (got {outs})"));
        }
        let want_out = if domain == Domain::Terrain { NodeKind::OutGround } else { NodeKind::OutAir };
        for (i, n) in self.nodes.iter().enumerate() {
            let p = format!("nodes[{i}]");
            let spec = n.kind.spec();
            if !spec.domain.allows(domain) {
                err(p.clone(), format!("a {} node belongs in a {} graph", spec.title, if spec.domain == Domain::Terrain { "terrain" } else { "cave" }));
            }
            if n.kind.is_output() && n.kind != want_out {
                err(p.clone(), format!("a {} graph ends in a {}", if domain == Domain::Terrain { "terrain" } else { "cave" }, want_out.spec().title));
            }
            for (k, v) in &n.p {
                let Some(ps) = spec.params.iter().find(|s| s.key == k) else {
                    err(format!("{p}.p.{k}"), format!("a {} node has no parameter '{k}'", spec.title));
                    continue;
                };
                if !v.is_finite() || *v < ps.lo || *v > ps.hi {
                    err(format!("{p}.p.{k}"), format!("{} must be between {} and {} (got {v})", ps.label, ps.lo, ps.hi));
                } else if ps.int && v.fract() != 0.0 {
                    err(format!("{p}.p.{k}"), format!("{} must be a whole number (got {v})", ps.label));
                }
            }
            if n.kind == NodeKind::Scatter {
                if n.stamps.is_empty() {
                    err(format!("{p}.stamps"), "a stamp node needs at least one stamp entry".into());
                }
                for (path, m) in crate::stamps::list_problems(&format!("{p}.stamps"), &n.stamps) {
                    err(path, m);
                }
            } else if !n.stamps.is_empty() {
                err(format!("{p}.stamps"), format!("a {} node has no stamp entries", spec.title));
            }
            if n.kind == NodeKind::FadeY {
                for (a, b) in [("in_from", "in_to"), ("out_from", "out_to")] {
                    match (n.opt(a), n.opt(b)) {
                        (Some(x), Some(y)) if x >= y => err(format!("{p}.p.{b}"), format!("{a} ({x}) must be below {b} ({y})")),
                        (Some(_), None) | (None, Some(_)) => err(format!("{p}.p.{a}"), format!("{a} and {b} go together")),
                        _ => {}
                    }
                }
            }
            if n.kind == NodeKind::Position && domain == Domain::Terrain && n.param("axis") == 1.0 {
                err(format!("{p}.p.axis"), "a terrain graph works per column: it has no Y".into());
            }
            for (sock, src) in &n.inputs {
                if !spec.inputs.iter().any(|s| s.name == sock) {
                    err(format!("{p}.in.{sock}"), format!("a {} node has no socket '{sock}'", spec.title));
                } else if *src == n.id {
                    err(format!("{p}.in.{sock}"), "a node cannot read itself".into());
                } else if !ids.contains(src) {
                    err(format!("{p}.in.{sock}"), format!("node {src} does not exist"));
                } else if self.node(*src).is_some_and(|s| s.kind.is_output()) {
                    err(format!("{p}.in.{sock}"), "the output node has no value to read".into());
                }
            }
            for s in spec.inputs.iter().filter(|s| s.required) {
                if !n.inputs.contains_key(s.name) {
                    err(format!("{p}.in.{}", s.name), format!("the {} socket of a {} node needs a connection", s.label, spec.title));
                }
            }
            if n.curve.len() > MAX_CURVE_POINTS {
                err(format!("{p}.curve"), format!("at most {MAX_CURVE_POINTS} points"));
            }
            if (n.kind == NodeKind::Curve && n.curve.is_empty()) || (n.kind == NodeKind::Rise && n.param("easing") == 6.0 && n.curve.is_empty()) {
                err(format!("{p}.curve"), "needs at least one point".into());
            }
            if !n.curve.is_empty() && !spec.curve {
                err(format!("{p}.curve"), format!("a {} node has no curve", spec.title));
            }
            for (j, c) in n.curve.iter().enumerate() {
                if !c.at.is_finite() || !c.offset.is_finite() || c.at.abs() > 1.0e5 || c.offset.abs() > 1.0e5 {
                    err(format!("{p}.curve[{j}]"), "must be finite numbers within +-100000".into());
                }
            }
            if n.curve.windows(2).any(|w| w[0].at > w[1].at) {
                err(format!("{p}.curve"), "points must be sorted by 'at'".into());
            }
            if n.kind == NodeKind::SlopeMask && n.inputs.get("in").is_some_and(|src| !self.position_only(*src)) {
                err(format!("{p}.in.in"), "a slope mask reads values that depend on the position alone (noise, cells, curves, math), not the biome height, roughness or interior distance".into());
            }
            if n.kind == NodeKind::OutGround && n.curve.len() > 1 {
                // a height warp may rise at most 0.95 blocks per block (as a classic y curve), or the world folds over itself
                let hc = crate::shaping::HeightCurve { input: CurveInput::Y, scale: 0.0, octaves: 0, points: n.curve.clone(), smooth: n.param("warp_smooth") == 1.0 };
                for i in 1..n.curve.len() {
                    let (a, b) = (n.curve[i - 1], n.curve[i]);
                    let slope = if hc.smooth && b.at > a.at { hc.segment_max_slope(i - 1) } else { (b.offset - a.offset) as f64 / ((b.at - a.at) as f64).max(1e-6) };
                    if slope > 0.95 {
                        err(format!("{p}.curve[{i}]"), format!("a height warp may rise at most 0.95 blocks per block (this segment rises {slope:.2})"));
                    }
                }
            }
            if n.kind == NodeKind::Rise && n.param("full") < n.param("start") + 4.0 {
                err(format!("{p}.p.full"), "Full must be at least 4 above Start".into());
            }
        }
        if out.iter().all(|(_, m)| !m.contains("exactly one output")) {
            if let Err(m) = self.eval_order() {
                out.push(("nodes".into(), m));
            }
        }
        out
    }

    /// Everything the generator reads of the graph, in an order and spelling that do not depend on the node ids or the order of the node list
    /// (nodes the output does not reach are left out; a parameter left at its default reads the same as one written out; a noise without a
    /// seed variant reads as the variant its id gives it). Two graphs with the same key generate the same ground / caves, bit for bit. A scatter
    /// node keeps its id in the key (the id seeds its lattice). `None` for a graph that has no valid evaluation order.
    pub fn semantic_key(&self) -> Option<String> {
        use std::fmt::Write;
        let order = self.eval_order().ok()?;
        let pos: BTreeMap<u16, usize> = order.iter().enumerate().map(|(k, &i)| (self.nodes[i].id, k)).collect();
        let mut s = String::new();
        for &i in &order {
            let n = &self.nodes[i];
            let spec = n.kind.spec();
            let _ = write!(s, "{:?}(", n.kind);
            for ps in spec.params {
                let v = match n.p.get(ps.key) {
                    Some(v) => Some(*v),
                    None if ps.key == "seed" && matches!(n.kind, NodeKind::Noise | NodeKind::Cells) => Some(1000.0 + n.id as f64),
                    None if ps.key == "seed" && n.kind == NodeKind::Noise3 => Some(100.0 + n.id as f64),
                    None if ps.optional => None,
                    None => Some(ps.default),
                };
                let _ = write!(s, "{}={:?},", ps.key, v);
            }
            for sock in spec.inputs {
                let _ = write!(s, "{}<{:?},", sock.name, n.inputs.get(sock.name).and_then(|id| pos.get(id)));
            }
            if !n.curve.is_empty() {
                let _ = write!(s, "curve={:?},", n.curve);
            }
            if n.kind == NodeKind::Scatter {
                let _ = write!(s, "id={},stamps={:?},", n.id, n.stamps);
            }
            s.push_str(");");
        }
        Some(s)
    }

    /// Positions for nodes without one: left to right by depth, top to bottom by order.
    pub fn auto_layout(&mut self) {
        let index: BTreeMap<u16, usize> = self.nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        let mut level = vec![0i32; self.nodes.len()];
        for _ in 0..self.nodes.len() {
            let mut changed = false;
            for (i, n) in self.nodes.iter().enumerate() {
                let want = n.inputs.values().filter_map(|s| index.get(s)).map(|&j| level[j] + 1).max().unwrap_or(0);
                if want > level[i] && want <= self.nodes.len() as i32 {
                    level[i] = want;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut used: BTreeMap<i32, i32> = BTreeMap::new();
        for (i, n) in self.nodes.iter().enumerate() {
            let row = used.entry(level[i]).or_insert(0);
            self.ui.entry(n.id.to_string()).or_insert([level[i] * 190 + 20, *row * 110 + 20]);
            *row += 1;
        }
    }

    /// The node positions the editor draws (`ui` plus an automatic place for a node without one).
    pub fn position(&self, id: u16) -> [i32; 2] {
        self.ui.get(&id.to_string()).copied().unwrap_or([20, 20])
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// conversion

struct Builder {
    g: Graph,
}

impl Builder {
    fn new() -> Self {
        Self { g: Graph::new(Vec::new()) }
    }

    fn add(&mut self, kind: NodeKind, p: &[(&str, f64)], inputs: &[(&str, u16)]) -> u16 {
        let id = self.g.next_id();
        self.g.nodes.push(Node::new(id, kind).with(p, inputs));
        id
    }

    fn add_curve(&mut self, kind: NodeKind, p: &[(&str, f64)], inputs: &[(&str, u16)], curve: Vec<CurvePoint>) -> u16 {
        let id = self.add(kind, p, inputs);
        self.g.nodes.last_mut().expect("just pushed").curve = curve;
        id
    }

    fn finish(mut self) -> Graph {
        self.g.auto_layout();
        self.g
    }
}

/// Classic seed variants of the shaping noises (the `term` of `salt(id, term)` in the generator).
pub const SEED_RIDGED: f64 = 1.0;
pub const SEED_BILLOW: f64 = 2.0;
pub const SEED_CURVE: f64 = 3.0;
pub const SEED_CLIFF: f64 = 4.0;
pub const SEED_SUMMIT: f64 = 5.0;

fn easing_index(e: Easing) -> f64 {
    Easing::ALL.iter().position(|x| *x == e).unwrap_or(1) as f64
}

impl Graph {
    /// The graph that shapes the ground exactly as the classic `shaping` terms do (without `blend_radius`, which stays a biome field). The
    /// terms keep the generator's order: interior rise, ridged, billow, noise height curve, cliffs, peak height, terraces.
    pub fn from_shaping(sh: &BiomeShaping) -> Graph {
        let mut b = Builder::new();
        let mut sum: Option<u16> = None;
        let chain = |b: &mut Builder, sum: &mut Option<u16>, term: u16| {
            *sum = Some(match *sum {
                None => term,
                Some(prev) => b.add(NodeKind::Add, &[], &[("a", prev), ("b", term)]),
            });
        };
        if let Some(r) = &sh.interior_rise {
            let cap = r.full.clamp(4.0, crate::shaping::MAX_INTERIOR) as f64;
            let dist = b.add(NodeKind::InteriorDistance, &[("cap", cap)], &[]);
            let mut inputs = vec![("dist", dist)];
            let mut p = vec![
                ("start", r.start as f64),
                ("full", r.full as f64),
                ("height", r.height as f64),
                ("easing", easing_index(r.easing)),
                ("sharpness", r.sharpness.filter(|s| *s > 0.0).unwrap_or(0.0) as f64),
            ];
            if let Some(t) = &r.summit {
                let n = b.add(NodeKind::Noise, &[("shape", 0.0), ("scale", t.scale as f64), ("octaves", t.octaves as f64), ("amplitude", 1.0), ("seed", SEED_SUMMIT)], &[]);
                inputs.push(("crags", n));
                p.push(("crag_amp", t.amplitude as f64));
                p.push(("crag_ridged", f64::from(t.ridged)));
            }
            let curve = if r.easing == Easing::Custom { r.curve.clone() } else { Vec::new() };
            let id = b.add_curve(NodeKind::Rise, &p, &inputs, curve);
            chain(&mut b, &mut sum, id);
        }
        for (t, shape, seed) in [(&sh.ridged, 1.0, SEED_RIDGED), (&sh.billow, 2.0, SEED_BILLOW)] {
            if let Some(t) = t {
                let id = b.add(NodeKind::Noise, &[("shape", shape), ("scale", t.scale as f64), ("octaves", t.octaves as f64), ("amplitude", t.amplitude as f64), ("seed", seed)], &[]);
                chain(&mut b, &mut sum, id);
            }
        }
        let mut y_warp = Vec::new();
        let mut warp_smooth = false;
        if let Some(hc) = &sh.height_curve {
            match hc.input {
                CurveInput::Noise => {
                    let n = b.add(NodeKind::Noise, &[("shape", 0.0), ("scale", hc.scale as f64), ("octaves", hc.octaves as f64), ("amplitude", 1.0), ("seed", SEED_CURVE)], &[]);
                    let id = b.add_curve(NodeKind::Curve, &[("smooth", f64::from(hc.smooth))], &[("in", n)], hc.points.clone());
                    chain(&mut b, &mut sum, id);
                }
                CurveInput::Y => {
                    y_warp = hc.points.clone();
                    warp_smooth = hc.smooth;
                }
            }
        }
        if let Some(k) = &sh.cliffs {
            let n = b.add(NodeKind::Noise, &[("shape", 0.0), ("scale", k.scale as f64), ("octaves", 2.0), ("amplitude", 1.0), ("seed", SEED_CLIFF)], &[]);
            let id = b.add(NodeKind::Cliff, &[("threshold", k.threshold as f64), ("height", k.height as f64), ("sharpness", k.sharpness as f64)], &[("in", n)]);
            chain(&mut b, &mut sum, id);
        }
        let mut height = match sum {
            Some(s) => s,
            None => b.add(NodeKind::Constant, &[("value", 0.0)], &[]),
        };
        let mut gap = None;
        if let Some(peak) = sh.peak_height {
            let lift = b.add(NodeKind::Peak, &[("y", peak as f64), ("out", 0.0)], &[("in", height)]);
            gap = Some(b.add(NodeKind::Peak, &[("y", peak as f64), ("out", 1.0)], &[("in", height)]));
            height = lift;
        }
        let mut damp = None;
        if let Some(t) = &sh.terraces {
            height = b.add(NodeKind::Terrace, &[("step", t.step as f64), ("smoothness", t.smoothness as f64), ("world", 1.0)], &[("in", height)]);
            damp = Some(b.add(NodeKind::Constant, &[("value", 1.0 - t.smoothness as f64)], &[]));
        }
        let mut over = None;
        if let Some(o) = sh.overhang {
            over = Some(b.add(NodeKind::Constant, &[("value", o as f64)], &[]));
        }
        let mut inputs = vec![("height", height)];
        for (name, v) in [("gap", gap), ("damp", damp), ("overhang", over)] {
            if let Some(v) = v {
                inputs.push((name, v));
            }
        }
        let mut out_p = vec![("mode", 0.0)];
        if warp_smooth {
            out_p.push(("warp_smooth", 1.0));
        }
        b.add_curve(NodeKind::OutGround, &out_p, &inputs, y_warp);
        b.finish()
    }

    /// The graph whose field is the combined field of the recipe `layers`, per block and bit for bit.
    pub fn from_layers(layers: &[NoiseLayer]) -> Graph {
        let mut b = Builder::new();
        let mut acc: Option<u16> = None;
        for (li, l) in layers.iter().enumerate() {
            let mut n = b.add(
                NodeKind::Noise3,
                &[("scale_x", l.scale[0]), ("scale_y", l.scale[1]), ("scale_z", l.scale[2]), ("octaves", l.octaves as f64), ("warp", l.warp), ("seed", li as f64)],
                &[],
            );
            if l.ridge {
                n = b.add(NodeKind::Ridge, &[], &[("in", n)]);
            }
            if l.fade_in.is_some() || l.fade_out.is_some() {
                let mut p = Vec::new();
                if let Some(f) = l.fade_in {
                    p.push(("in_from", f.from as f64));
                    p.push(("in_to", f.to as f64));
                }
                if let Some(f) = l.fade_out {
                    p.push(("out_from", f.from as f64));
                    p.push(("out_to", f.to as f64));
                }
                let f = b.add(NodeKind::FadeY, &p, &[]);
                n = b.add(NodeKind::Multiply, &[], &[("a", n), ("b", f)]);
            }
            let thr = b.add(NodeKind::Constant, &[("value", -((l.threshold as f32) as f64))], &[]);
            let t = b.add(NodeKind::Add, &[], &[("a", n), ("b", thr)]);
            let gain = b.add(NodeKind::Constant, &[("value", (l.gain as f32) as f64)], &[]);
            let f = b.add(NodeKind::Multiply, &[], &[("a", t), ("b", gain)]);
            acc = Some(match acc {
                None => f,
                Some(prev) => {
                    let kind = match l.op {
                        Combine::Add => NodeKind::Add,
                        Combine::Min => NodeKind::Min,
                        Combine::Max => NodeKind::Max,
                        Combine::Subtract => NodeKind::Subtract,
                    };
                    b.add(kind, &[], &[("a", prev), ("b", f)])
                }
            });
        }
        let field = acc.unwrap_or_else(|| b.add(NodeKind::Constant, &[("value", -1.0)], &[]));
        b.add(NodeKind::OutAir, &[], &[("field", field)]);
        b.finish()
    }
}

/// Starter graphs for the add menu: a few nodes each.
pub fn starter_terrain(name: &str) -> Option<Graph> {
    let mut b = Builder::new();
    let (height, extra): (u16, Vec<(&str, u16)>) = match name {
        "mountains" => {
            let n = b.add(NodeKind::Noise, &[("shape", 1.0), ("scale", 256.0), ("octaves", 4.0), ("amplitude", 60.0)], &[]);
            (n, vec![])
        }
        "mesa" => {
            let n = b.add(NodeKind::Noise, &[("shape", 2.0), ("scale", 200.0), ("octaves", 3.0), ("amplitude", 40.0)], &[]);
            let t = b.add(NodeKind::Terrace, &[("step", 10.0), ("smoothness", 0.2), ("world", 0.0)], &[("in", n)]);
            (t, vec![])
        }
        "islands" => {
            let n = b.add(NodeKind::Noise, &[("shape", 0.0), ("scale", 300.0), ("octaves", 3.0), ("amplitude", 1.0)], &[]);
            let m = b.add(NodeKind::NoiseMask, &[("threshold", 0.1), ("softness", 0.5)], &[("in", n)]);
            let up = b.add(NodeKind::Constant, &[("value", 45.0)], &[]);
            let down = b.add(NodeKind::Constant, &[("value", -30.0)], &[]);
            let mix = b.add(NodeKind::Mix, &[], &[("a", down), ("b", up), ("mask", m)]);
            (mix, vec![])
        }
        _ => return None,
    };
    let mut inputs = vec![("height", height)];
    inputs.extend(extra);
    b.add(NodeKind::OutGround, &[("mode", 0.0)], &inputs);
    Some(b.finish())
}

/// The starter cave graph "Caverns + noodles": big blobs plus winding tunnels.
pub fn starter_caves() -> Graph {
    let mut l1 = NoiseLayer::blobs(24.0, 0.62);
    l1.warp = 6.0;
    let mut l2 = NoiseLayer::blobs(18.0, 0.94);
    l2.octaves = 1;
    l2.ridge = true;
    l2.op = Combine::Max;
    Graph::from_layers(&[l1, l2])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shaping::{InteriorRise, NoiseTerm, Terraces};

    #[test]
    fn a_converted_graph_is_valid_and_roundtrips_through_json() {
        let sh = BiomeShaping {
            ridged: Some(NoiseTerm::new(128.0, 30.0, 3)),
            terraces: Some(Terraces { step: 8.0, smoothness: 0.25 }),
            peak_height: Some(150),
            overhang: Some(0.5),
            interior_rise: Some(InteriorRise::new(10.0, 80.0, 50.0)),
            ..Default::default()
        };
        let g = Graph::from_shaping(&sh);
        assert_eq!(g.problems(Domain::Terrain), vec![]);
        let back: Graph = serde_json::from_str(&serde_json::to_string(&g).unwrap()).unwrap();
        assert_eq!(back, g);
        assert_eq!(g.interior_cap(), Some(80.0));
        let l = Graph::from_layers(&[NoiseLayer::blobs(20.0, 0.6), NoiseLayer { op: Combine::Subtract, ridge: true, ..NoiseLayer::blobs(12.0, 0.7) }]);
        assert_eq!(l.problems(Domain::Cave), vec![]);
    }

    #[test]
    fn starters_are_valid() {
        for n in ["mountains", "mesa", "islands"] {
            assert_eq!(starter_terrain(n).unwrap().problems(Domain::Terrain), vec![], "{n}");
        }
        assert_eq!(starter_caves().problems(Domain::Cave), vec![]);
    }

    #[test]
    fn the_validator_names_cycles_missing_inputs_and_wrong_domains() {
        let mut g = starter_terrain("mountains").unwrap();
        let out = g.output().unwrap().id;
        // a cycle: the noise reads the add that reads it
        let a = g.next_id();
        g.nodes.push(Node::new(a, NodeKind::Add).with(&[], &[("a", 1), ("b", 1)]));
        g.nodes.iter_mut().find(|n| n.id == out).unwrap().inputs.insert("height".into(), a);
        g.nodes[0].inputs.insert("in".into(), a);
        assert!(g.problems(Domain::Terrain).iter().any(|(_, m)| m.contains("not have") || m.contains("no socket")), "{:?}", g.problems(Domain::Terrain));
        // a missing required input
        let mut h = Graph::new(vec![Node::new(1, NodeKind::OutGround)]);
        assert!(h.problems(Domain::Terrain).iter().any(|(_, m)| m.contains("needs a connection")));
        // a cave node in a terrain graph
        h.nodes.push(Node::new(2, NodeKind::Noise3));
        assert!(h.problems(Domain::Terrain).iter().any(|(_, m)| m.contains("belongs in")));
        // a cycle of two adds
        let mut c = Graph::new(vec![
            Node::new(1, NodeKind::Add).with(&[], &[("a", 2), ("b", 2)]),
            Node::new(2, NodeKind::Add).with(&[], &[("a", 1), ("b", 1)]),
            Node::new(3, NodeKind::OutGround).with(&[], &[("height", 1)]),
        ]);
        assert!(c.problems(Domain::Terrain).iter().any(|(_, m)| m.contains("cycle")));
        c.nodes[1].inputs.clear();
        assert!(c.eval_order().is_ok());
    }

    #[test]
    fn limits_and_ranges_are_checked() {
        let mut g = starter_terrain("mountains").unwrap();
        g.nodes[0].p.insert("octaves".into(), 9.0);
        assert!(g.problems(Domain::Terrain).iter().any(|(p, _)| p.ends_with("p.octaves")));
        let mut big = starter_terrain("mountains").unwrap();
        for _ in 0..MAX_GRAPH_NODES {
            let id = big.next_id();
            big.nodes.push(Node::new(id, NodeKind::Constant));
        }
        assert!(big.problems(Domain::Terrain).iter().any(|(_, m)| m.contains("at most 48")));
    }
}
