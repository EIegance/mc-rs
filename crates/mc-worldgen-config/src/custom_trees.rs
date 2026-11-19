//! Custom trees of a custom biome (world gen project, WG-TREES): the vanilla tree generators with bounded parameters.
//!
//! A [`CustomTree`] names one of the generators of `mc-core/src/tree.rs` ([`TreeBase`]) and changes some of its numbers: the height range, the
//! blocks, the leaf radius, the vines. A parameter that is absent keeps the generator's own number, so a tree with no parameters equals the
//! vanilla tree block for block and draws the same random numbers (tests in `mc-core/tests/wg_trees.rs`). Three shapes are new and stay close
//! to the vanilla ones: the mega spruce (a 2 x 2 spruce on the giant tree's frame), the fallen log and the dead tree.
//!
//! Leaves keep the biome's colours (the client tints leaves by metadata and biome as it always did).

use serde::{Deserialize, Serialize};

use crate::decoration::TreeKind;
use crate::tree_decor::TreeDecor;
use crate::tree_shape::TreeShape;

/// The most custom trees one biome may define.
pub const MAX_CUSTOM_TREES: usize = 12;

/// The generator a custom tree is built on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeBase {
    Oak,
    BigOak,
    Birch,
    /// The bushy taiga spruce.
    Spruce,
    /// The tall taiga pine.
    Pine,
    Swamp,
    /// The jungle's small tree (vines, cocoa).
    Jungle,
    /// The jungle bush; with oak or spruce logs it is a shrub.
    JungleBush,
    GiantJungle,
    HugeMushroom,
    /// New: a 2 x 2 trunk with stacked spruce cones.
    MegaSpruce,
    /// New: 4 to 6 logs lying on the ground, moss or a mushroom on top now and then.
    FallenLog,
    /// New: a bare oak trunk with a few log branches.
    DeadTree,
    /// New (World Studio): a free-form tree built from a trunk, branches, a canopy and roots (`shape`).
    Shape,
}

/// The parameters a base takes (`CustomTree::takes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeParam {
    Height,
    Log,
    Leaves,
    LeafRadius,
    Vines,
    Bare,
    Crown,
    Radius,
    LeafDensity,
    BranchSlope,
    Variant,
    Soil,
    Shape,
    LeafKeep,
    Decor,
}

impl TreeBase {
    pub const ALL: [TreeBase; 14] = [
        TreeBase::Oak,
        TreeBase::BigOak,
        TreeBase::Birch,
        TreeBase::Spruce,
        TreeBase::Pine,
        TreeBase::Swamp,
        TreeBase::Jungle,
        TreeBase::JungleBush,
        TreeBase::GiantJungle,
        TreeBase::HugeMushroom,
        TreeBase::MegaSpruce,
        TreeBase::FallenLog,
        TreeBase::DeadTree,
        TreeBase::Shape,
    ];

    pub fn id(self) -> &'static str {
        match self {
            TreeBase::Oak => "oak",
            TreeBase::BigOak => "big_oak",
            TreeBase::Birch => "birch",
            TreeBase::Spruce => "spruce",
            TreeBase::Pine => "pine",
            TreeBase::Swamp => "swamp",
            TreeBase::Jungle => "jungle",
            TreeBase::JungleBush => "jungle_bush",
            TreeBase::GiantJungle => "giant_jungle",
            TreeBase::HugeMushroom => "huge_mushroom",
            TreeBase::MegaSpruce => "mega_spruce",
            TreeBase::FallenLog => "fallen_log",
            TreeBase::DeadTree => "dead_tree",
            TreeBase::Shape => "shape",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TreeBase::Oak => "Oak",
            TreeBase::BigOak => "Big oak",
            TreeBase::Birch => "Birch",
            TreeBase::Spruce => "Spruce (bushy)",
            TreeBase::Pine => "Pine (tall)",
            TreeBase::Swamp => "Swamp tree",
            TreeBase::Jungle => "Jungle tree",
            TreeBase::JungleBush => "Jungle bush / shrub",
            TreeBase::GiantJungle => "Giant jungle tree",
            TreeBase::HugeMushroom => "Huge mushroom",
            TreeBase::MegaSpruce => "Mega spruce (2 x 2)",
            TreeBase::FallenLog => "Fallen log",
            TreeBase::DeadTree => "Dead tree",
            TreeBase::Shape => "Custom shape",
        }
    }

    /// The vanilla tree kind this base equals with no parameters (the new shapes have none).
    pub fn vanilla(self) -> Option<TreeKind> {
        Some(match self {
            TreeBase::Oak => TreeKind::Oak,
            TreeBase::BigOak => TreeKind::BigOak,
            TreeBase::Birch => TreeKind::Birch,
            TreeBase::Spruce => TreeKind::Spruce,
            TreeBase::Pine => TreeKind::Pine,
            TreeBase::Swamp => TreeKind::Swamp,
            TreeBase::Jungle => TreeKind::Jungle,
            TreeBase::JungleBush => TreeKind::JungleBush,
            TreeBase::GiantJungle => TreeKind::GiantJungle,
            _ => return None,
        })
    }

    pub fn takes(self, p: TreeParam) -> bool {
        use TreeBase as B;
        use TreeParam as P;
        match p {
            P::Height => true,
            P::Log => self != B::HugeMushroom,
            P::Leaves => !matches!(self, B::HugeMushroom | B::FallenLog | B::DeadTree),
            P::LeafRadius => matches!(self, B::Oak | B::Birch | B::Swamp | B::Jungle | B::JungleBush | B::BigOak | B::GiantJungle | B::Pine),
            P::Vines => matches!(self, B::Oak | B::Jungle | B::GiantJungle),
            P::Bare => self == B::Spruce,
            P::Crown => self == B::Pine,
            P::Radius => matches!(self, B::Spruce | B::MegaSpruce),
            P::LeafDensity | P::BranchSlope => self == B::BigOak,
            P::Variant => self == B::HugeMushroom,
            P::Soil => !matches!(self, B::BigOak | B::JungleBush | B::FallenLog),
            P::Shape => self == B::Shape,
            P::LeafKeep => !matches!(self, B::HugeMushroom | B::FallenLog | B::DeadTree | B::Shape),
            P::Decor => true,
        }
    }

    /// The generator's own height range `[min, max]` (inclusive; the total height of the trunk).
    pub fn default_height(self) -> [i32; 2] {
        match self {
            TreeBase::Oak => [4, 6],
            TreeBase::BigOak => [5, 16],
            TreeBase::Birch => [5, 7],
            TreeBase::Spruce => [6, 9],
            TreeBase::Pine => [7, 11],
            TreeBase::Swamp => [5, 8],
            // (a pick of 4..=10 and the generator's 0..=2)
            TreeBase::Jungle => [4, 12],
            TreeBase::JungleBush => [1, 1],
            // (a pick of 10..=29 and the generator's 0..=2)
            TreeBase::GiantJungle => [10, 31],
            TreeBase::HugeMushroom => [4, 6],
            TreeBase::MegaSpruce => [14, 22],
            TreeBase::FallenLog => [4, 6],
            TreeBase::DeadTree => [4, 7],
            TreeBase::Shape => [5, 8],
        }
    }

    /// The widest layer of the leaves (blocks from the trunk) the generator has.
    pub fn default_leaf_radius(self) -> i32 {
        match self {
            TreeBase::Swamp | TreeBase::BigOak => 3,
            _ => 2,
        }
    }

    /// The leaf radius a config may ask for: `(min, max)`.
    pub fn leaf_radius_range(self) -> (i32, i32) {
        match self {
            TreeBase::JungleBush => (1, 3),
            TreeBase::BigOak => (2, 4),
            TreeBase::Pine => (1, 6),
            // (the top ring of a giant jungle tree reaches radius + 4 from a foot that may stand 23 blocks into a chunk: 5 would cross the window)
            TreeBase::GiantJungle => (1, 4),
            _ => (1, 4),
        }
    }

    /// The log `[id, meta]` and the leaves `[id, meta]` the generator places.
    pub fn default_log(self) -> BlockState {
        let meta = match self {
            TreeBase::Birch => 2,
            TreeBase::Spruce | TreeBase::Pine | TreeBase::MegaSpruce => 1,
            TreeBase::Jungle | TreeBase::JungleBush | TreeBase::GiantJungle => 3,
            _ => 0,
        };
        BlockState { id: 17, meta }
    }

    pub fn default_leaves(self) -> BlockState {
        let meta = match self {
            TreeBase::Birch => 2,
            TreeBase::Spruce | TreeBase::Pine | TreeBase::MegaSpruce => 1,
            TreeBase::Jungle | TreeBase::GiantJungle => 3,
            _ => 0,
        };
        BlockState { id: 18, meta }
    }

    pub fn default_vines(self) -> bool {
        matches!(self, TreeBase::Jungle | TreeBase::GiantJungle)
    }

    pub fn default_bare(self) -> [i32; 2] {
        [1, 2]
    }

    pub fn default_crown(self) -> [i32; 2] {
        [3, 4]
    }

    pub fn default_radius(self) -> [i32; 2] {
        match self {
            TreeBase::MegaSpruce => [3, 5],
            _ => [2, 3],
        }
    }
}

/// A block and its metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockState {
    pub id: i32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub meta: i32,
}

fn is_zero(v: &i32) -> bool {
    *v == 0
}

fn is_one(v: &u32) -> bool {
    *v == 1
}

fn one() -> u32 {
    1
}

/// The cap colour of a huge mushroom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MushroomVariant {
    Brown,
    Red,
}

/// One custom tree. Every parameter is optional; absent = the generator's own number (see [`TreeBase`] for the ones each base takes).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomTree {
    /// The name rules and the mix refer to (unique in the biome, 1 to 32 letters, digits, `_` or `-`).
    pub name: String,
    pub base: TreeBase,
    /// The share in the biome's tree mix (like a mix entry's weight); 0 = only rules that name it place it.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub weight: u32,
    /// Trunk height `[min, max]` (inclusive). Jungle and giant trees draw their size first (`min ..= max - 2`) and then 0 to 2 more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<[i32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<BlockState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaves: Option<BlockState>,
    /// The widest layer of the leaves, in blocks from the trunk (oak, birch, jungle 2; swamp 3; bush 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaf_radius: Option<i32>,
    /// Vines (and, on the jungle tree, cocoa pods).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vines: Option<bool>,
    /// Spruce: the bare trunk below the leaves, `[min, max]` (vanilla 1 to 2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare: Option<[i32; 2]>,
    /// Pine: the length of the leafy crown, `[min, max]` (vanilla 3 to 4).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crown: Option<[i32; 2]>,
    /// Spruce and mega spruce: the widest cone, `[min, max]` (vanilla spruce 2 to 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<[i32; 2]>,
    /// Big oak: how thick the foliage is (vanilla 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaf_density: Option<f64>,
    /// Big oak: how steeply the branches rise (vanilla 0.381).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch_slope: Option<f64>,
    /// Huge mushroom: the cap colour; absent = brown or red by chance as in vanilla.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<MushroomVariant>,
    /// Ground blocks it grows on. Absent / empty = grass and dirt, which the tree turns into dirt under its trunk as vanilla does; a list keeps
    /// the ground block as it is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub soil: Vec<i32>,
    /// Custom shape: the trunk, branches, canopy and roots; absent = the defaults (a round oak-like tree).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape: Option<TreeShape>,
    /// The share of leaves that grow (0 to 1; absent = all of them, vanilla). A leaf is dropped by a random of its own, so the rest of the tree is
    /// the same tree. (The free-form shape has its own `canopy.density`.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaf_keep: Option<f64>,
    /// Vines, cocoa pods, mushrooms, a snow cap, fallen leaves and logs, a block at the foot (see [`TreeDecor`]); absent = none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decor: Option<TreeDecor>,
}

impl CustomTree {
    /// A tree of `base` with no parameters: the vanilla generator.
    pub fn new(name: &str, base: TreeBase) -> Self {
        Self {
            name: name.to_string(),
            base,
            weight: 1,
            height: None,
            log: None,
            leaves: None,
            leaf_radius: None,
            vines: None,
            bare: None,
            crown: None,
            radius: None,
            leaf_density: None,
            branch_slope: None,
            variant: None,
            soil: Vec::new(),
            shape: None,
            leaf_keep: None,
            decor: None,
        }
    }

    pub fn height(&self) -> [i32; 2] {
        self.height.unwrap_or_else(|| self.base.default_height())
    }

    pub fn log(&self) -> BlockState {
        self.log.unwrap_or_else(|| self.base.default_log())
    }

    pub fn leaves(&self) -> BlockState {
        self.leaves.unwrap_or_else(|| self.base.default_leaves())
    }

    pub fn leaf_radius(&self) -> i32 {
        self.leaf_radius.unwrap_or_else(|| self.base.default_leaf_radius())
    }

    pub fn vines(&self) -> bool {
        self.vines.unwrap_or_else(|| self.base.default_vines())
    }

    pub fn bare(&self) -> [i32; 2] {
        self.bare.unwrap_or_else(|| self.base.default_bare())
    }

    pub fn crown(&self) -> [i32; 2] {
        self.crown.unwrap_or_else(|| self.base.default_crown())
    }

    pub fn radius(&self) -> [i32; 2] {
        self.radius.unwrap_or_else(|| self.base.default_radius())
    }

    pub fn leaf_density(&self) -> f64 {
        self.leaf_density.unwrap_or(1.0)
    }

    pub fn branch_slope(&self) -> f64 {
        self.branch_slope.unwrap_or(0.381)
    }

    /// Which parameters are set although the base does not take them.
    pub fn set_params(&self) -> Vec<(&'static str, TreeParam)> {
        let all = [
            ("height", TreeParam::Height, self.height.is_some()),
            ("log", TreeParam::Log, self.log.is_some()),
            ("leaves", TreeParam::Leaves, self.leaves.is_some()),
            ("leaf_radius", TreeParam::LeafRadius, self.leaf_radius.is_some()),
            ("vines", TreeParam::Vines, self.vines.is_some()),
            ("bare", TreeParam::Bare, self.bare.is_some()),
            ("crown", TreeParam::Crown, self.crown.is_some()),
            ("radius", TreeParam::Radius, self.radius.is_some()),
            ("leaf_density", TreeParam::LeafDensity, self.leaf_density.is_some()),
            ("branch_slope", TreeParam::BranchSlope, self.branch_slope.is_some()),
            ("variant", TreeParam::Variant, self.variant.is_some()),
            ("soil", TreeParam::Soil, !self.soil.is_empty()),
            ("shape", TreeParam::Shape, self.shape.is_some()),
            ("leaf_keep", TreeParam::LeafKeep, self.leaf_keep.is_some()),
            ("decor", TreeParam::Decor, self.decor.is_some()),
        ];
        all.into_iter().filter(|(_, _, set)| *set).map(|(n, p, _)| (n, p)).collect()
    }

    /// Everything wrong with the numbers: `(field, message)` pairs, the field relative to the tree. Block ids are checked by the caller.
    pub fn problems(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut bad = |f: &str, m: String| out.push((f.to_string(), m));
        let name_ok = !self.name.is_empty() && self.name.len() <= 32 && self.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
        if !name_ok {
            bad("name", format!("a name is 1 to 32 letters, digits, _ or - (got \"{}\")", self.name));
        }
        if self.weight > 1000 {
            bad("weight", format!("must be between 0 and 1000 (got {})", self.weight));
        }
        for (field, p) in self.set_params() {
            if !self.base.takes(p) {
                bad(field, format!("a {} tree has no {field}", self.base.id()));
            }
        }
        let range = |bad: &mut dyn FnMut(&str, String), f: &str, r: [i32; 2], lo: i32, hi: i32| {
            if r[0] > r[1] {
                bad(f, format!("[min, max] needs min <= max (got [{}, {}])", r[0], r[1]));
            } else if r[0] < lo || r[1] > hi {
                bad(f, format!("must lie between {lo} and {hi} (got [{}, {}])", r[0], r[1]));
            }
        };
        if let Some(h) = self.height {
            // (the big oak's branches must stay inside the chunks a population has loaded: vanilla's height, at most 16)
            let (lo, hi) = match self.base {
                TreeBase::BigOak => (5, 16),
                TreeBase::Jungle | TreeBase::GiantJungle => (3, 48),
                TreeBase::Pine => (5, 48),
                TreeBase::Spruce => (4, 48),
                TreeBase::HugeMushroom => (3, 12),
                TreeBase::JungleBush => (1, 4),
                TreeBase::FallenLog => (2, 12),
                TreeBase::DeadTree => (3, 16),
                TreeBase::MegaSpruce => (10, 48),
                _ => (3, 32),
            };
            range(&mut bad, "height", h, lo, hi);
            if h[0] <= h[1] && matches!(self.base, TreeBase::Jungle | TreeBase::GiantJungle) && h[1] - h[0] < 2 {
                bad("height", format!("a {} tree needs max - min >= 2 (the generator adds 0 to 2) (got [{}, {}])", self.base.id(), h[0], h[1]));
            }
        }
        let h = self.height();
        if let Some(r) = self.leaf_radius {
            let (lo, hi) = self.base.leaf_radius_range();
            if !(lo..=hi).contains(&r) {
                bad("leaf_radius", format!("must be between {lo} and {hi} (got {r})"));
            }
        }
        if let Some(b) = self.bare {
            range(&mut bad, "bare", b, 0, 8);
            if b[1] >= h[0] {
                bad("bare", format!("the bare trunk must be shorter than the shortest tree ({}) (got up to {})", h[0], b[1]));
            }
        }
        if let Some(c) = self.crown {
            range(&mut bad, "crown", c, 2, 8);
            if c[1] >= h[0] {
                bad("crown", format!("the crown must be shorter than the shortest tree ({}) (got up to {})", h[0], c[1]));
            }
        }
        if let Some(r) = self.radius {
            range(&mut bad, "radius", r, 1, 6);
        }
        if let Some(d) = self.leaf_density {
            if !d.is_finite() || !(0.3..=1.6).contains(&d) {
                bad("leaf_density", format!("must be between 0.3 and 1.6 (got {d})"));
            }
        }
        if let Some(k) = self.leaf_keep {
            if !k.is_finite() || !(0.0..=1.0).contains(&k) {
                bad("leaf_keep", format!("must be between 0 and 1 (got {k})"));
            }
        }
        if let Some(d) = &self.decor {
            for (f, m) in d.problems() {
                bad(&format!("decor.{f}"), m);
            }
        }
        if let Some(s) = self.branch_slope {
            if !s.is_finite() || !(0.15..=0.7).contains(&s) {
                bad("branch_slope", format!("must be between 0.15 and 0.7 (got {s})"));
            }
        }
        for (f, b) in [("log", self.log), ("leaves", self.leaves)] {
            if let Some(b) = b {
                if !(0..=15).contains(&b.meta) {
                    bad(f, format!("the metadata must be between 0 and 15 (got {})", b.meta));
                }
            }
        }
        if self.soil.len() > 16 {
            bad("soil", format!("at most 16 ground blocks (got {})", self.soil.len()));
        }
        match &self.shape {
            Some(s) => {
                for (f, m) in s.problems() {
                    bad(&format!("shape.{f}"), m);
                }
            }
            // (no implicit defaults: a later change to them must not change a tree that is already in a world's config)
            None if self.base == TreeBase::Shape => bad("shape", "a custom shape tree must carry its shape settings (the Studio writes them when the tree is created)".into()),
            None => {}
        }
        out
    }
}
