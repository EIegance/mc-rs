//! The parameters of the free-form tree base `TreeBase::Shape` ("Custom shape", World Studio): a trunk, optional branches, a canopy and roots.
//!
//! The generator is `mc-core/src/tree_shape.rs`. Every field has a default that makes a round oak-like tree, so `{"base": "shape"}` alone is a
//! valid tree and an older config (no `shape` key) loads unchanged. The trunk height, the log and leaf blocks and the soil are the ordinary
//! parameters of a [`crate::CustomTree`].

use serde::{Deserialize, Serialize};

/// The tallest trunk and the farthest any block may lie from the trunk's foot (the size cap). A population places a tree's foot 8 to 23
/// blocks into the 2 x 2 chunks it has loaded, so a tree within 7 blocks of its foot (and a decoration beside it, at 8) never leaves them:
/// it neither loads a neighbouring chunk nor depends on which way the world was explored.
pub const MAX_SHAPE_HEIGHT: i32 = 32;
pub const MAX_SHAPE_REACH: i32 = 7;
/// The canopy radius and the branch length a config may ask for (anything beyond the reach is cut off flat at it).
pub const MAX_CANOPY_RADIUS: i32 = 8;
pub const MAX_BRANCH_LENGTH: i32 = 10;
pub const MAX_BRANCHES: i32 = 12;
pub const MAX_CANOPY_HEIGHT: i32 = 16;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrunkStyle {
    /// Straight up.
    #[default]
    Straight,
    /// Straight to the bend height, then leaning over at the lean angle.
    Bent,
    /// Straight to the fork height, then 2 or 3 tops leaning outward at the lean angle.
    Forked,
}

impl TrunkStyle {
    pub const ALL: [TrunkStyle; 3] = [TrunkStyle::Straight, TrunkStyle::Bent, TrunkStyle::Forked];

    pub fn id(self) -> &'static str {
        match self {
            TrunkStyle::Straight => "straight",
            TrunkStyle::Bent => "bent",
            TrunkStyle::Forked => "forked",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            TrunkStyle::Straight => "Straight",
            TrunkStyle::Bent => "Bent",
            TrunkStyle::Forked => "Forked",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CanopyShape {
    Sphere,
    /// A sphere with a ragged edge.
    #[default]
    Blob,
    Cone,
    /// A flat disc, acacia-like.
    Umbrella,
    /// A blob with strands of leaves hanging 1 to 4 blocks from its edge (willow).
    Droopy,
    /// Rings that widen downward in steps, spruce-like.
    Layered,
}

impl CanopyShape {
    pub const ALL: [CanopyShape; 6] = [CanopyShape::Sphere, CanopyShape::Blob, CanopyShape::Cone, CanopyShape::Umbrella, CanopyShape::Droopy, CanopyShape::Layered];

    pub fn id(self) -> &'static str {
        match self {
            CanopyShape::Sphere => "sphere",
            CanopyShape::Blob => "blob",
            CanopyShape::Cone => "cone",
            CanopyShape::Umbrella => "umbrella",
            CanopyShape::Droopy => "droopy",
            CanopyShape::Layered => "layered",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CanopyShape::Sphere => "Sphere",
            CanopyShape::Blob => "Blob (ragged sphere)",
            CanopyShape::Cone => "Cone",
            CanopyShape::Umbrella => "Flat umbrella",
            CanopyShape::Droopy => "Droopy (willow)",
            CanopyShape::Layered => "Layered rings (spruce)",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RootStyle {
    #[default]
    None,
    /// Logs around the foot of the trunk, 1 to 2 high.
    Flare,
    /// A few root logs running out over the ground and down into the soil.
    Exposed,
}

impl RootStyle {
    pub const ALL: [RootStyle; 3] = [RootStyle::None, RootStyle::Flare, RootStyle::Exposed];

    pub fn id(self) -> &'static str {
        match self {
            RootStyle::None => "none",
            RootStyle::Flare => "flare",
            RootStyle::Exposed => "exposed",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            RootStyle::None => "None",
            RootStyle::Flare => "Flare at the base",
            RootStyle::Exposed => "Exposed roots",
        }
    }
}

fn thickness_default() -> i32 {
    1
}
fn lean_default() -> i32 {
    30
}
fn half() -> f64 {
    0.5
}
fn tops_default() -> i32 {
    2
}
fn count_default() -> [i32; 2] {
    [0, 0]
}
fn length_default() -> [i32; 2] {
    [3, 5]
}
fn angle_default() -> i32 {
    35
}
fn start_default() -> f64 {
    0.45
}
fn radius_default() -> [i32; 2] {
    [2, 3]
}
fn canopy_height_default() -> i32 {
    4
}
fn one_f() -> f64 {
    1.0
}

/// The trunk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Trunk {
    /// 1 (1 x 1) or 2 (2 x 2).
    pub thickness: i32,
    pub style: TrunkStyle,
    /// Bent: the lean above the bend; forked: the lean of each top; degrees from vertical, 0 to 60.
    pub lean_angle: i32,
    /// Bent: where it bends; forked: where it forks; a fraction of the trunk height, 0.1 to 0.9.
    pub bend_height: f64,
    /// Forked: how many tops, 2 or 3.
    pub tops: i32,
    /// The whole trunk leans a random 0 to this many degrees toward a random side (0 = never).
    pub random_lean: i32,
}

impl Default for Trunk {
    fn default() -> Self {
        Self { thickness: thickness_default(), style: TrunkStyle::Straight, lean_angle: lean_default(), bend_height: half(), tops: tops_default(), random_lean: 0 }
    }
}

/// The branches: logs lying along a line that rises from the trunk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Branches {
    /// `[min, max]` branches per tree (0 = none).
    pub count: [i32; 2],
    /// `[min, max]` blocks along a branch.
    pub length: [i32; 2],
    /// Degrees up from horizontal, 0 to 80.
    pub angle: i32,
    /// Where the lowest branch may start, a fraction of the trunk height (0 to 0.9); the rest spread up to the top.
    pub start: f64,
}

impl Default for Branches {
    fn default() -> Self {
        Self { count: count_default(), length: length_default(), angle: angle_default(), start: start_default() }
    }
}

/// The leaves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Canopy {
    pub shape: CanopyShape,
    /// `[min, max]` blocks from the trunk to the edge of the widest layer.
    pub radius: [i32; 2],
    /// The leaves' height in blocks (umbrella: 1 to 3 layers, the rest of the shapes as tall as this).
    pub height: i32,
    /// The share of leaf cells that grow (0 to 1); the core around the trunk top always does.
    pub density: f64,
    /// A smaller canopy of the same shape on the end of every branch as well.
    pub at_branch_ends: bool,
}

impl Default for Canopy {
    fn default() -> Self {
        Self { shape: CanopyShape::Blob, radius: radius_default(), height: canopy_height_default(), density: one_f(), at_branch_ends: false }
    }
}

/// The whole shape of a `TreeBase::Shape` tree.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TreeShape {
    pub trunk: Trunk,
    pub branches: Branches,
    pub canopy: Canopy,
    pub roots: RootStyle,
}

fn range_problem(out: &mut Vec<(String, String)>, f: &str, r: [i32; 2], lo: i32, hi: i32) {
    if r[0] > r[1] {
        out.push((f.to_string(), format!("[min, max] needs min <= max (got [{}, {}])", r[0], r[1])));
    } else if r[0] < lo || r[1] > hi {
        out.push((f.to_string(), format!("must lie between {lo} and {hi} (got [{}, {}])", r[0], r[1])));
    }
}

fn int_problem(out: &mut Vec<(String, String)>, f: &str, v: i32, lo: i32, hi: i32) {
    if !(lo..=hi).contains(&v) {
        out.push((f.to_string(), format!("must be between {lo} and {hi} (got {v})")));
    }
}

fn frac_problem(out: &mut Vec<(String, String)>, f: &str, v: f64, lo: f64, hi: f64) {
    if !v.is_finite() || v < lo || v > hi {
        out.push((f.to_string(), format!("must be between {lo} and {hi} (got {v})")));
    }
}

impl TreeShape {
    /// The table a `Shape` tree without a `shape` key is read with. It is FROZEN (version 1): a literal, never `Default::default()`, so a later
    /// change to the defaults new trees start from cannot change a tree that is already in a config. (The validator also asks for the key, and
    /// the Studio writes the full shape when it creates the tree.)
    pub fn frozen_v1() -> Self {
        Self {
            trunk: Trunk { thickness: 1, style: TrunkStyle::Straight, lean_angle: 30, bend_height: 0.5, tops: 2, random_lean: 0 },
            branches: Branches { count: [0, 0], length: [3, 5], angle: 35, start: 0.45 },
            canopy: Canopy { shape: CanopyShape::Blob, radius: [2, 3], height: 4, density: 1.0, at_branch_ends: false },
            roots: RootStyle::None,
        }
    }

    /// Everything wrong with the numbers: `(field, message)`, the field relative to the shape (`trunk.thickness`).
    pub fn problems(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let t = &self.trunk;
        int_problem(&mut out, "trunk.thickness", t.thickness, 1, 2);
        int_problem(&mut out, "trunk.lean_angle", t.lean_angle, 0, 60);
        frac_problem(&mut out, "trunk.bend_height", t.bend_height, 0.1, 0.9);
        int_problem(&mut out, "trunk.tops", t.tops, 2, 3);
        int_problem(&mut out, "trunk.random_lean", t.random_lean, 0, 30);
        let b = &self.branches;
        range_problem(&mut out, "branches.count", b.count, 0, MAX_BRANCHES);
        range_problem(&mut out, "branches.length", b.length, 1, MAX_BRANCH_LENGTH);
        int_problem(&mut out, "branches.angle", b.angle, 0, 80);
        frac_problem(&mut out, "branches.start", b.start, 0.0, 0.9);
        let c = &self.canopy;
        range_problem(&mut out, "canopy.radius", c.radius, 1, MAX_CANOPY_RADIUS);
        int_problem(&mut out, "canopy.height", c.height, 1, MAX_CANOPY_HEIGHT);
        frac_problem(&mut out, "canopy.density", c.density, 0.0, 1.0);
        out
    }
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    #[test]
    fn the_default_shape_is_valid_and_round_trips() {
        let s = TreeShape::default();
        assert!(s.problems().is_empty());
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(serde_json::from_value::<TreeShape>(v).unwrap(), s);
        // an empty object is the default; a partial one keeps the rest
        assert_eq!(serde_json::from_str::<TreeShape>("{}").unwrap(), s);
        let p: TreeShape = serde_json::from_str(r#"{"canopy": {"shape": "cone"}}"#).unwrap();
        assert_eq!(p.canopy.shape, CanopyShape::Cone);
        assert_eq!(p.canopy.radius, [2, 3]);
        assert!(serde_json::from_str::<TreeShape>(r#"{"trunk": {"width": 3}}"#).is_err());
    }

    #[test]
    fn bad_numbers_are_named() {
        let mut s = TreeShape::default();
        s.trunk.thickness = 3;
        s.branches.length = [5, 2];
        s.canopy.density = 1.5;
        s.canopy.radius = [1, 20];
        let f: Vec<String> = s.problems().into_iter().map(|p| p.0).collect();
        assert_eq!(f, ["trunk.thickness", "branches.length", "canopy.radius", "canopy.density"]);
    }

    #[test]
    fn a_shape_tree_loads_without_a_shape_and_old_trees_have_none() {
        use crate::custom_trees::{CustomTree, TreeBase};
        let t: CustomTree = serde_json::from_str(r#"{"name": "x", "base": "shape"}"#).unwrap();
        assert_eq!(t.base, TreeBase::Shape);
        // no implicit defaults: a Shape tree without its shape is refused (the Studio writes the defaults in when it creates the tree)
        assert!(t.shape.is_none());
        assert_eq!(t.problems().into_iter().map(|p| p.0).collect::<Vec<_>>(), ["shape"]);
        let mut filled = t.clone();
        filled.shape = Some(TreeShape::default());
        assert!(filled.problems().is_empty());
        assert_eq!(t.height(), [5, 8]);
        // a tree of an older config has no shape and writes none
        let old = CustomTree::new("o", TreeBase::Oak);
        assert!(!serde_json::to_string(&old).unwrap().contains("shape"));
        // another base does not take one; a bad number is named under the shape
        let mut o = CustomTree::new("o", TreeBase::Oak);
        o.shape = Some(TreeShape::default());
        assert_eq!(o.problems().into_iter().map(|p| p.0).collect::<Vec<_>>(), ["shape"]);
        let mut s = CustomTree::new("s", TreeBase::Shape);
        let mut sh = TreeShape::default();
        sh.canopy.density = 2.0;
        s.shape = Some(sh);
        assert_eq!(s.problems().into_iter().map(|p| p.0).collect::<Vec<_>>(), ["shape.canopy.density"]);
        let back: CustomTree = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
    }

    #[test]
    fn the_frozen_v1_table_never_changes() {
        // the literal below is the contract: if `TreeShape::default()` is ever tuned, this must stay as it is
        let want = r#"{"trunk":{"thickness":1,"style":"straight","lean_angle":30,"bend_height":0.5,"tops":2,"random_lean":0},"branches":{"count":[0,0],"length":[3,5],"angle":35,"start":0.45},"canopy":{"shape":"blob","radius":[2,3],"height":4,"density":1.0,"at_branch_ends":false},"roots":"none"}"#;
        let got = serde_json::to_string(&TreeShape::frozen_v1()).unwrap();
        assert_eq!(got, want);
        assert!(TreeShape::frozen_v1().problems().is_empty());
    }
}
