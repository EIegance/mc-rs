//! The superflat world type (`WorldGeneratorType.FLAT`): `FlatWorldGeneratorSettings` (the generator-settings grammar
//! `version;layers;biome;structures`), `FlatWorldLayer` and the data of `FlatChunkGenerator`, bug-for-bug.
//!
//! The population (`FlatChunkGenerator.populateChunk`) is [`crate::populate::populate_flat`]; the chunk is built by
//! [`crate::chunk::Chunk::from_flat_layers`]; the biome source is a `FixedBiomeSource` ([`crate::biome_source::BiomeSource::fixed`]).

use std::collections::BTreeMap;

/// `FlatWorldLayer`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatLayer {
    pub size: i32,
    pub block: i32,
    pub metadata: i32,
    pub y: i32,
}

impl FlatLayer {
    /// `FlatWorldLayer.toString()`.
    pub fn to_java_string(&self) -> String {
        let mut s = self.block.to_string();
        if self.size > 1 {
            s = format!("{}x{}", self.size, s);
        }
        if self.metadata > 0 {
            s = format!("{s}:{}", self.metadata);
        }
        s
    }
}

/// `FlatWorldGeneratorSettings`: the layers, the biome and the structure options (`features`: name to its `key=value` options).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatSettings {
    pub layers: Vec<FlatLayer>,
    /// The `HashMap` of the original: only looked up by key by the generator. `toString()` (the Customize screen's and the presets'
    /// string) iterates it in the original's `HashMap` order, which follows from the order the keys were put in:
    /// [`FlatSettings::feature_order`] / [`FlatSettings::option_order`].
    pub features: BTreeMap<String, BTreeMap<String, String>>,
    pub biome: i32,
    /// The keys of `features` in the order they were first put (see [`FlatSettings::to_java_string`]).
    pub feature_order: Vec<String>,
    /// The same for the option map of each feature.
    pub option_order: BTreeMap<String, Vec<String>>,
}

/// `String.split(literal, limit)` for a one-character separator that is no regex metacharacter (or an escaped one):
/// `limit > 0` at most that many pieces, `limit < 0` every piece, `0` every piece without the trailing empty ones (a string
/// without the separator is the one piece, even when empty).
pub fn java_split(s: &str, sep: char, limit: i32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut rest = s;
    let mut matched = false;
    while let Some(i) = rest.find(sep) {
        if limit > 0 && out.len() as i32 == limit - 1 {
            break;
        }
        matched = true;
        out.push(rest[..i].to_string());
        rest = &rest[i + sep.len_utf8()..];
    }
    if !matched {
        return vec![s.to_string()];
    }
    out.push(rest.to_string());
    if limit == 0 {
        while out.last().is_some_and(|x| x.is_empty()) {
            out.pop();
        }
    }
    out
}

/// `Integer.parseInt(s)` (decimal, an optional sign; the digits of other scripts that Java also takes are not ported).
pub fn java_parse_int(s: &str) -> Option<i32> {
    assert!(
        !s.chars().any(|c| !c.is_ascii() && c.is_numeric()),
        "Integer.parseInt of a string with non-ASCII digits is not ported"
    );
    s.parse::<i32>().ok()
}

/// `MathHelper.parseInt(s, default)`.
pub fn parse_int_or(s: &str, default: i32) -> i32 {
    java_parse_int(s).unwrap_or(default)
}

/// `MathHelper.parseInt(s, default, min)`.
pub fn parse_int_min(s: &str, default: i32, min: i32) -> i32 {
    parse_int_or(s, default).max(min)
}

/// `Double.parseDouble(s)`: Java trims the string (characters up to U+0020), takes `NaN` and `Infinity` (signed), a trailing
/// `f` / `F` / `d` / `D`, decimal and exponent forms; hexadecimal floating-point literals are not ported.
pub fn java_parse_double(s: &str) -> Option<f64> {
    let t = s.trim_matches(|c: char| c <= ' ');
    if t.is_empty() {
        return None;
    }
    let (neg, body) = match t.as_bytes()[0] {
        b'-' => (true, &t[1..]),
        b'+' => (false, &t[1..]),
        _ => (false, t),
    };
    if body == "NaN" {
        return Some(f64::NAN);
    }
    if body == "Infinity" {
        return Some(if neg { f64::NEG_INFINITY } else { f64::INFINITY });
    }
    assert!(!(body.starts_with("0x") || body.starts_with("0X")), "Double.parseDouble of a hexadecimal literal is not ported");
    let body = match body.chars().last() {
        Some('f' | 'F' | 'd' | 'D') => &body[..body.len() - 1],
        _ => body,
    };
    // digits [. digits] [e|E [sign] digits], at least one digit in the mantissa
    let b = body.as_bytes();
    let mut i = 0;
    let mut digits = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
        digits += 1;
    }
    if i < b.len() && b[i] == b'.' {
        i += 1;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return None;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return None;
        }
    }
    if i != b.len() {
        return None;
    }
    let v: f64 = body.parse().ok()?;
    Some(if neg { -v } else { v })
}

/// `MathHelper.parseDouble(s, default)`.
pub fn parse_double_or(s: &str, default: f64) -> f64 {
    java_parse_double(s).unwrap_or(default)
}

/// `MathHelper.parseDouble(s, default, min)`.
pub fn parse_double_min(s: &str, default: f64, min: f64) -> f64 {
    let v = parse_double_or(s, default);
    if v < min {
        min
    } else {
        v
    }
}

/// `FlatWorldGeneratorSettings.parseLayer(preset, y)`: None where the original returns null (any exception).
fn parse_layer(preset: &str, y: i32) -> Option<FlatLayer> {
    let mut parts = java_split(preset, 'x', 2);
    let mut size = 1;
    let mut meta = 0;
    if parts.len() == 2 {
        size = java_parse_int(&parts[0])?;
        if y.wrapping_add(size) >= 256 {
            size = 256 - y;
        }
        if size < 0 {
            size = 0;
        }
    }
    let last = parts.pop().expect("a piece");
    let id_meta = java_split(&last, ':', 2);
    let mut block = java_parse_int(&id_meta[0])?;
    if id_meta.len() > 1 {
        meta = java_parse_int(&id_meta[1])?;
    }
    // Block.BY_ID[block]: an index outside the array throws (null result), a null entry (air included) makes it air
    if !(0..4096).contains(&block) {
        return None;
    }
    if crate::block::registered(block).is_none() {
        block = 0;
        meta = 0;
    }
    if !(0..=15).contains(&meta) {
        meta = 0;
    }
    Some(FlatLayer { size, block, metadata: meta, y })
}

/// `FlatWorldGeneratorSettings.getLayers(preset)`: None for null.
fn parse_layers(preset: &str) -> Option<Vec<FlatLayer>> {
    if preset.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    let mut y = 0;
    for part in java_split(preset, ',', 0) {
        let l = parse_layer(&part, y)?;
        y += l.size;
        out.push(l);
    }
    Some(out)
}

impl FlatSettings {
    /// `ofDefault()`: plains, bedrock, 2 dirt, grass, a village.
    pub fn of_default() -> Self {
        let mut s = Self::empty();
        s.biome = crate::biome_layer::biome::PLAINS;
        s.layers.push(FlatLayer { size: 1, block: 7, metadata: 0, y: 0 });
        s.layers.push(FlatLayer { size: 2, block: 3, metadata: 0, y: 0 });
        s.layers.push(FlatLayer { size: 1, block: 2, metadata: 0, y: 0 });
        s.process_layers();
        s.put_feature("village", &[]);
        s
    }

    /// `new FlatWorldGeneratorSettings()`: no layers, biome 0, no features.
    pub fn empty() -> Self {
        FlatSettings { layers: Vec::new(), features: BTreeMap::new(), biome: 0, feature_order: Vec::new(), option_order: BTreeMap::new() }
    }

    /// `getFeatures().put(name, options)` (options in the order they were put into the original's map): an existing name keeps its
    /// place and gets the new map.
    pub fn put_feature(&mut self, name: &str, options: &[(String, String)]) {
        if !self.features.contains_key(name) {
            self.feature_order.push(name.to_string());
        }
        let mut map = BTreeMap::new();
        let mut order = Vec::new();
        for (k, v) in options {
            if map.insert(k.clone(), v.clone()).is_none() {
                order.push(k.clone());
            }
        }
        self.features.insert(name.to_string(), map);
        self.option_order.insert(name.to_string(), order);
    }

    /// `FlatWorldGeneratorSettings.toString()`: `2;layers;biome;features`, the features (and each one's options) in the iteration order
    /// of Java's `HashMap` for the keys put in [`FlatSettings::feature_order`] order.
    pub fn to_java_string(&self) -> String {
        use mc_jvm::{JString, JavaHashMap};
        // (a `HashMap`'s iteration order: the buckets ascending, a bucket's chain in insertion order)
        fn in_java_order(keys: &[String]) -> Vec<String> {
            let mut m: JavaHashMap<(), JString> = JavaHashMap::new();
            for k in keys {
                m.insert(JString::from(k.as_str()), ());
            }
            m.keys().map(|k| k.to_string_lossy()).collect()
        }
        let mut out = String::from("2;");
        for (i, l) in self.layers.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&l.to_java_string());
        }
        out.push(';');
        out.push_str(&self.biome.to_string());
        if self.features.is_empty() {
            out.push(';');
        } else {
            out.push(';');
            for (i, name) in in_java_order(&self.feature_order).iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&name.to_lowercase());
                let options = &self.features[name];
                if !options.is_empty() {
                    out.push('(');
                    for (j, k) in in_java_order(&self.option_order[name]).iter().enumerate() {
                        if j > 0 {
                            out.push(' ');
                        }
                        out.push_str(k);
                        out.push('=');
                        out.push_str(&options[k]);
                    }
                    out.push(')');
                }
            }
        }
        out
    }

    /// `processLayers()`: each layer's y is the sum of the sizes below it.
    pub fn process_layers(&mut self) {
        let mut y = 0;
        for l in self.layers.iter_mut() {
            l.y = y;
            y += l.size;
        }
    }

    /// `FlatWorldGeneratorSettings.of(s)`.
    pub fn of(s: &str) -> Self {
        let parts = java_split(s, ';', -1);
        let version = if parts.len() == 1 { 0 } else { parse_int_or(&parts[0], 0) };
        if !(0..=2).contains(&version) {
            return Self::of_default();
        }
        let mut k = if parts.len() == 1 { 0 } else { 1 };
        let layers = parse_layers(&parts[k]);
        k += 1;
        let Some(layers) = layers.filter(|l| !l.is_empty()) else {
            return Self::of_default();
        };
        let mut out = FlatSettings { layers, ..FlatSettings::empty() };
        out.process_layers();
        let mut biome = crate::biome_layer::biome::PLAINS;
        if version > 0 && parts.len() > k {
            biome = parse_int_or(&parts[k], biome);
            k += 1;
        }
        out.biome = biome;
        if version > 0 && parts.len() > k {
            let lower = parts[k].to_lowercase();
            for entry in java_split(&lower, ',', 0) {
                let head = java_split(&entry, '(', 2);
                let mut options: Vec<(String, String)> = Vec::new();
                if !head[0].is_empty() {
                    if head.len() > 1 && head[1].ends_with(')') && head[1].encode_utf16().count() > 1 {
                        let inner = &head[1][..head[1].len() - 1];
                        for opt in java_split(inner, ' ', 0) {
                            let kv = java_split(&opt, '=', 2);
                            if kv.len() == 2 {
                                options.push((kv[0].clone(), kv[1].clone()));
                            }
                        }
                    }
                    out.put_feature(&head[0], &options);
                }
            }
        } else {
            out.put_feature("village", &[]);
        }
        out
    }
}

/// One entry of `FlatWorldPresetsScreen.PRESETS`: the icon item, the (untranslated) name and the generator string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatPreset {
    pub icon: i32,
    pub name: &'static str,
    pub layers: String,
}

/// `FlatWorldPresetsScreen.addPreset(name, icon, biome, features, layers...)`: the layers are given top first and stored bottom
/// first; the string is the settings' `toString()`.
fn add_preset(presets: &mut Vec<FlatPreset>, name: &'static str, icon: i32, biome: i32, features: &[&str], layers: &[(i32, i32)]) {
    let mut s = FlatSettings::empty();
    for &(size, block) in layers.iter().rev() {
        s.layers.push(FlatLayer { size, block, metadata: 0, y: 0 });
    }
    s.biome = biome;
    s.process_layers();
    for f in features {
        s.put_feature(f, &[]);
    }
    presets.push(FlatPreset { icon, name, layers: s.to_java_string() });
}

/// `FlatWorldPresetsScreen.PRESETS`, in the order of the static initializer (blocks: grass 2, dirt 3, bedrock 7, stone 1, flowing
/// water 8, water 9, sand 12, sandstone 24, tall grass 31, cobblestone 4, snow layer 78; items: feather 288, redstone 331; biomes:
/// plains 1, desert 2, extreme hills 3, ice plains 12).
pub fn flat_presets() -> Vec<FlatPreset> {
    let mut p = Vec::new();
    add_preset(&mut p, "Classic Flat", 2, 1, &["village"], &[(1, 2), (2, 3), (1, 7)]);
    add_preset(&mut p, "Tunnelers' Dream", 1, 3, &["biome_1", "dungeon", "decoration", "stronghold", "mineshaft"], &[(1, 2), (5, 3), (230, 1), (1, 7)]);
    add_preset(&mut p, "Water World", 8, 1, &["village", "biome_1"], &[(90, 9), (5, 12), (5, 3), (5, 1), (1, 7)]);
    add_preset(
        &mut p,
        "Overworld",
        31,
        1,
        &["village", "biome_1", "decoration", "stronghold", "mineshaft", "dungeon", "lake", "lava_lake"],
        &[(1, 2), (3, 3), (59, 1), (1, 7)],
    );
    add_preset(&mut p, "Snowy Kingdom", 78, 12, &["village", "biome_1"], &[(1, 78), (1, 2), (3, 3), (59, 1), (1, 7)]);
    add_preset(&mut p, "Bottomless Pit", 288, 1, &["village", "biome_1"], &[(1, 2), (3, 3), (2, 4)]);
    add_preset(
        &mut p,
        "Desert",
        12,
        2,
        &["village", "biome_1", "decoration", "stronghold", "mineshaft", "dungeon"],
        &[(8, 12), (52, 24), (3, 1), (1, 7)],
    );
    // addRedstonePreset: no features
    add_preset(&mut p, "Redstone Ready", 331, 2, &[], &[(52, 24), (3, 1), (1, 7)]);
    p
}

/// `FlatChunkGenerator`'s per-world data: the block and metadata of each of the 256 layers and the feature switches.
#[derive(Clone, Debug)]
pub struct FlatGenerator {
    pub settings: FlatSettings,
    pub blocks: [u8; 256],
    pub metadata: [u8; 256],
    pub has_decoration: bool,
    pub has_dungeons: bool,
    pub water_lake: bool,
    pub lava_lake: bool,
}

impl FlatGenerator {
    /// The constructor's layer fill (`blocks[y] = (byte)(block & 0xFF)`); a layer reaching y 256 throws.
    pub fn new(options: &str) -> Self {
        let settings = FlatSettings::of(options);
        let mut blocks = [0u8; 256];
        let mut metadata = [0u8; 256];
        for l in &settings.layers {
            for y in l.y..l.y + l.size {
                assert!((0..256).contains(&y), "ArrayIndexOutOfBoundsException: {y} (a superflat layer above y 255)");
                blocks[y as usize] = (l.block & 0xFF) as u8;
                metadata[y as usize] = l.metadata as u8;
            }
        }
        let has = |k: &str| settings.features.contains_key(k);
        FlatGenerator {
            has_decoration: has("decoration"),
            has_dungeons: has("dungeon"),
            water_lake: has("lake"),
            lava_lake: has("lava_lake"),
            settings,
            blocks,
            metadata,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_as_java() {
        assert_eq!(java_split("a,b,,", ',', 0), vec!["a", "b"]);
        assert_eq!(java_split(",", ',', 0), Vec::<String>::new());
        assert_eq!(java_split("", ',', 0), vec![""]);
        assert_eq!(java_split("3x", 'x', 2), vec!["3", ""]);
        assert_eq!(java_split("a;b;c", ';', 2), vec!["a", "b;c"]);
        assert_eq!(java_split("a;;", ';', -1), vec!["a", "", ""]);
    }

    #[test]
    fn default_and_classic() {
        let d = FlatSettings::of_default();
        assert_eq!(d.layers.iter().map(|l| (l.size, l.block, l.y)).collect::<Vec<_>>(), vec![(1, 7, 0), (2, 3, 1), (1, 2, 3)]);
        assert_eq!(FlatSettings::of(""), d);
        assert_eq!(FlatSettings::of("garbage;;"), d);
        let c = FlatSettings::of("2;7,2x3,2;1;village");
        assert_eq!(c.layers, d.layers);
        assert_eq!(c.biome, 1);
        assert!(c.features.contains_key("village"));
    }

    #[test]
    fn parses_metadata_and_clamps() {
        let s = FlatSettings::of("2;1x35:14,300x1,0:3;12;mineshaft(chance=0.5),decoration");
        assert_eq!(s.layers[0].metadata, 14);
        assert_eq!(s.layers[1].size, 255);
        assert_eq!(s.layers[2].size, 1);
        assert_eq!((s.layers[2].block, s.layers[2].metadata), (0, 0));
        assert_eq!(s.biome, 12);
        assert_eq!(s.features["mineshaft"]["chance"], "0.5");
        assert!(s.features.contains_key("decoration"));
    }

    /// `FlatWorldGeneratorSettings.of(options).toString()` as the original's Customize screen answers it: the pairs the scene
    /// `flat_presets` (`flatdump=`, SceneShot: settings.txt) recorded. The feature and option order is Java's `HashMap` order.
    #[test]
    fn to_string_matches_the_original() {
        const CASES: [(&str, &str); 12] = [
            ("", "2;7,2x3,2;1;village"),
            ("garbage", "2;7,2x3,2;1;village"),
            ("7,2x3,2", "2;7,2x3,2;1;village"),
            (
                "2;7,3x1,52x24,8x12;2;village(size=2 distance=10),biome_1(distance=9),mineshaft(chance=0.6),stronghold(distance=1.5 count=4 spread=2),dungeon,decoration,lava_lake",
                "2;7,3x1,52x24,8x12;2;village(size=2 distance=10),biome_1(distance=9),mineshaft(chance=0.6),stronghold(distance=1.5 count=4 spread=2),decoration,lava_lake,dungeon",
            ),
            ("2;7,5x35:14,3x20;4;village(size=3),lake,decoration,biome_1", "2;7,5x35:14,3x20;4;village(size=3),biome_1,lake,decoration"),
            (
                "2;7;1;a,b,c,d,e,f,g,h,i,j,k,l,m,n,o,p,q,r(x=1 y=2 z=3 w=4 v=5 u=6 t=7 s=8 r=9 q=10 p=11 o=12 n=13 m=14)",
                "2;7;1;a,b,c,d,e,f,g,h,i,j,k,l,m,n,o,p,q,r(m=14 n=13 o=12 p=11 q=10 r=9 s=8 t=7 u=6 v=5 w=4 x=1 y=2 z=3)",
            ),
            ("2;7;1;village,village(a=1),Village,Lake", "2;7;1;village,lake"),
            ("1;3x2,60x0:5,300x1;21;lake,lava_lake,dungeon,decoration", "2;3x2,60x0,193x1;21;lake,lava_lake,decoration,dungeon"),
            ("2;7,2x3,2;1;", "2;7,2x3,2;1;"),
            ("2;7,2x3,2;1", "2;7,2x3,2;1;village"),
            (
                "2;7,5x35:14,3x20;4;village(size=3 size=4 distance=8),biome_1(a=b=c d)",
                "2;7,5x35:14,3x20;4;village(size=4 distance=8),biome_1(a=b=c)",
            ),
            // (the Overworld preset's own string: the generator the Customize screen shows for it)
            (
                "2;7,59x1,3x3,2;1;village,biome_1,decoration,stronghold,mineshaft,dungeon,lake,lava_lake",
                "2;7,59x1,3x3,2;1;village,biome_1,decoration,stronghold,mineshaft,lake,lava_lake,dungeon",
            ),
        ];
        for (input, want) in CASES {
            assert_eq!(FlatSettings::of(input).to_java_string(), want, "options {input:?}");
        }
    }

    /// `FlatWorldPresetsScreen.PRESETS` as the original builds them (the same scene's `presets.txt`): name, icon item, string.
    #[test]
    fn presets_match_the_original() {
        let want = [
            ("Classic Flat", 2, "2;7,2x3,2;1;village"),
            ("Tunnelers' Dream", 1, "2;7,230x1,5x3,2;3;biome_1,decoration,stronghold,mineshaft,dungeon"),
            ("Water World", 8, "2;7,5x1,5x3,5x12,90x9;1;village,biome_1"),
            ("Overworld", 31, "2;7,59x1,3x3,2;1;village,biome_1,decoration,stronghold,mineshaft,lake,lava_lake,dungeon"),
            ("Snowy Kingdom", 78, "2;7,59x1,3x3,2,78;12;village,biome_1"),
            ("Bottomless Pit", 288, "2;2x4,3x3,2;1;village,biome_1"),
            ("Desert", 12, "2;7,3x1,52x24,8x12;2;village,biome_1,decoration,stronghold,mineshaft,dungeon"),
            ("Redstone Ready", 331, "2;7,3x1,52x24;2;"),
        ];
        let got = flat_presets();
        assert_eq!(got.len(), want.len());
        for (g, w) in got.iter().zip(want) {
            assert_eq!((g.name, g.icon, g.layers.as_str()), w);
        }
        // every preset string parses back to itself
        for g in &got {
            assert_eq!(FlatSettings::of(&g.layers).to_java_string(), g.layers);
        }
    }

    /// The Customize screen's Remove Layer: the layer list shortens, the y of each layer follows (`processLayers`), the string follows.
    #[test]
    fn removing_a_layer_shortens_the_string() {
        let mut s = FlatSettings::of("2;7,230x1,5x3,2;3;biome_1,dungeon,decoration,stronghold,mineshaft");
        // (list entry 1 of 4 = layers[4 - 1 - 1] = the dirt)
        s.layers.remove(2);
        s.process_layers();
        assert_eq!(s.layers.iter().map(|l| l.y).collect::<Vec<_>>(), vec![0, 1, 231]);
        assert_eq!(s.to_java_string(), "2;7,230x1,2;3;biome_1,decoration,stronghold,mineshaft,dungeon");
        s.layers.clear();
        assert_eq!(s.to_java_string(), "2;;3;biome_1,decoration,stronghold,mineshaft,dungeon");
        // (no layers left: the next parse is the default)
        assert_eq!(FlatSettings::of(&s.to_java_string()), FlatSettings::of_default());
    }

    #[test]
    fn doubles_as_java() {
        assert_eq!(java_parse_double(" 0.5 "), Some(0.5));
        assert_eq!(java_parse_double("5."), Some(5.0));
        assert_eq!(java_parse_double(".5f"), Some(0.5));
        assert_eq!(java_parse_double("1e2"), Some(100.0));
        assert_eq!(java_parse_double("inf"), None);
        assert_eq!(java_parse_double("e5"), None);
        assert!(java_parse_double("NaN").unwrap().is_nan());
    }
}
