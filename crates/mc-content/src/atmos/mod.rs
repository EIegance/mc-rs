//! Biome atmosphere (ATM-1, `docs/extensions/studio/BIOME-ATMOSPHERE-PLAN.md`): custom particles and fog volumes per biome, carried in content packs.
//!
//! * [`def`]: the data of the three pack sections - `particles/<name>.json` ([`EmitterDef`]), `atmosphere/<name>.json` ([`ProfileDef`]: biomes +
//!   emitters + fog) and `textures/particle/<name>.png` (a horizontal strip of square frames) - with validation that says what is wrong.
//! * [`AtmosSet`]: the profiles and emitters of a world's active packs, with the biome names resolved to ids through the world's registry.
//! * [`sim`]: the particle simulation (spawn areas, rates, lifetimes, drift / gravity / wind / noise, colour over life, conditions, a hard budget),
//!   run by the game client and by the World Studio preview over the small [`sim::AtmosWorld`] trait. Deterministic for a seed, and it never draws
//!   from vanilla's random streams.
//! * [`blend`]: the weights of the profiles around the camera (a 5 x 5 grid of 4-block cells, eased over a second, at most 2 profiles).
//! * [`fog`]: the blended fog parameters the two fog tiers (ATM-3 / ATM-4) read.
//! * [`presets`]: the six presets as data (copied into a pack on use, never applied to a biome by default).
//!
//! Nothing here draws. A world without an atmosphere pack has an empty [`AtmosSet`] and everything stays as it is. The sections ride in the `.mcsp`
//! over `MCRS|Content` (older readers keep them as unknown files), so the sync needs no change.

use std::collections::BTreeMap;

pub mod blend;
pub mod def;
pub mod fog;
pub mod presets;
pub mod rng;
pub mod sim;

pub use def::{EmitterDef, FogDef, ProfileDef};

use crate::entities::png_size;
use crate::pack::{valid_item_name, ContentPack};

/// The most emitters in a set (the simulation keeps an emitter index in a `u16`).
pub const MAX_EMITTERS: usize = u16::MAX as usize;
/// The most bytes of particle textures in one pack.
pub const MAX_TEXTURE_BYTES: u64 = 1 << 20;
/// One particle strip's most bytes.
pub const MAX_STRIP_BYTES: u64 = 64 << 10;

pub fn emitter_path(name: &str) -> String {
    format!("particles/{name}.json")
}

pub fn profile_path(name: &str) -> String {
    format!("atmosphere/{name}.json")
}

pub fn texture_path(stem: &str) -> String {
    format!("textures/particle/{stem}.png")
}

/// Whether `png` is a strip of `frames` square frames of 8 to 32 px.
pub fn check_strip(png: &[u8], frames: u32) -> Result<(), String> {
    let Some((w, h)) = png_size(png) else { return Err("not a PNG file".into()) };
    if !def::FRAME_PX.contains(&h) {
        return Err(format!("the picture is {w}x{h}; a strip's frames are squares of 8 to 32 px, so its height must be 8 to 32"));
    }
    if w != h * frames {
        return Err(format!("the picture is {w}x{h}; {frames} frame{} of {h}x{h} need a width of {}", if frames == 1 { "" } else { "s" }, h * frames));
    }
    Ok(())
}

/// The header check of a `textures/particle/` entry in a pack (the frame count is only known with the emitter; see [`check_strip`]).
pub fn check_texture_entry(png: &[u8]) -> Result<(), String> {
    let Some((w, h)) = png_size(png) else { return Err("not a PNG file".into()) };
    if !def::FRAME_PX.contains(&h) || w == 0 || w > h * def::MAX_FRAMES || w % h != 0 {
        return Err(format!("the picture is {w}x{h}; a strip is 1 to {} square frames of 8 to 32 px", def::MAX_FRAMES));
    }
    Ok(())
}

/// What one pack says, checked.
#[derive(Clone, Debug, Default)]
pub struct PackAtmos {
    /// Name, definition and the strip PNG (for a sprite of the pack).
    pub emitters: Vec<(String, EmitterDef, Option<Vec<u8>>)>,
    pub profiles: Vec<(String, ProfileDef)>,
    /// What was wrong with the entries that were left out or changed.
    pub problems: Vec<String>,
}

/// The emitters and profiles of a pack. An entry that is wrong is reported and left out (the pack still loads).
pub fn read_pack(pack: &ContentPack) -> PackAtmos {
    read_entries(&pack.entries)
}

/// ATM-6: what the atmosphere of these packs is, as a hash: the pack ids and their `particles/`, `atmosphere/` and `textures/particle/` entries in
/// order, nothing else. `None` when no pack brings an atmosphere entry. A live re-offer of packs whose key did not change leaves the running
/// atmosphere alone (an entity or loot change of the same pack is not an atmosphere change).
pub fn atmos_key<'a>(packs: impl IntoIterator<Item = &'a ContentPack>) -> Option<String> {
    let mut all = Vec::new();
    for p in packs {
        let mut any = false;
        for (name, data) in &p.entries {
            if !(name.starts_with("particles/") || name.starts_with("atmosphere/") || name.starts_with("textures/particle/")) {
                continue;
            }
            if !any {
                any = true;
                all.extend_from_slice(b"pack\0");
                all.extend_from_slice(p.manifest.id.as_bytes());
                all.push(0);
            }
            all.extend_from_slice(name.as_bytes());
            all.push(0);
            all.extend_from_slice(data.len().to_string().as_bytes());
            all.push(0);
            all.extend_from_slice(data);
        }
    }
    (!all.is_empty()).then(|| mc_worldgen_config::canonical::sha256_hex(&all))
}

/// As [`read_pack`], over the entries of a pack by name.
pub fn read_entries(entries: &BTreeMap<String, Vec<u8>>) -> PackAtmos {
    let mut out = PackAtmos::default();
    for (path, json) in entries {
        let Some(name) = path.strip_prefix("particles/").and_then(|r| r.strip_suffix(".json")) else { continue };
        let def = match EmitterDef::parse(json) {
            Ok(d) => d,
            Err(e) => {
                out.problems.push(format!("{path}: {e}"));
                continue;
            }
        };
        let texture = match def.sprite_ref() {
            Ok(def::SpriteRef::Pack(stem)) => match entries.get(&texture_path(&stem)) {
                None => {
                    out.problems.push(format!("{path}: there is no {}", texture_path(&stem)));
                    continue;
                }
                Some(png) => {
                    if let Err(e) = check_strip(png, def.frames) {
                        out.problems.push(format!("{path}: {}: {e}", texture_path(&stem)));
                        continue;
                    }
                    Some(png.clone())
                }
            },
            _ => None,
        };
        out.emitters.push((name.to_string(), def, texture));
    }
    for (path, json) in entries {
        let Some(name) = path.strip_prefix("atmosphere/").and_then(|r| r.strip_suffix(".json")) else { continue };
        let mut def = match ProfileDef::parse(json) {
            Ok(d) => d,
            Err(e) => {
                out.problems.push(format!("{path}: {e}"));
                continue;
            }
        };
        let have: Vec<&str> = out.emitters.iter().map(|e| e.0.as_str()).collect();
        let missing: Vec<String> = def.emitters.iter().filter(|e| !have.contains(&e.as_str())).cloned().collect();
        if !missing.is_empty() {
            for m in &missing {
                out.problems.push(format!("{path}: the emitter \"{m}\" is not in the pack (or is wrong); left out"));
            }
            def.emitters.retain(|e| !missing.contains(e));
            if let Err(e) = def.validate() {
                out.problems.push(format!("{path}: left out: {e}"));
                continue;
            }
        }
        out.profiles.push((name.to_string(), def));
    }
    out
}

/// The pack entries of one profile with its emitters and strips (to hand to `ContentPack::build` as extra entries). Everything is validated first.
pub fn pack_entries(name: &str, profile: &ProfileDef, emitters: &[(&str, &EmitterDef)], textures: &[(&str, &[u8])]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    if !valid_item_name(name) {
        return Err(format!("\"{name}\" is not a usable name (1 to 64 characters of a-z 0-9 _ -)"));
    }
    profile.validate()?;
    let mut m = BTreeMap::new();
    for want in &profile.emitters {
        let Some((_, e)) = emitters.iter().find(|(n, _)| n == want) else { return Err(format!("the profile lists the emitter \"{want}\", which was not given")) };
        e.validate().map_err(|err| format!("emitter \"{want}\": {err}"))?;
        if let def::SpriteRef::Pack(stem) = e.sprite_ref()? {
            let Some((_, png)) = textures.iter().find(|(n, _)| *n == stem) else { return Err(format!("emitter \"{want}\" uses the texture \"{stem}\", which was not given")) };
            check_strip(png, e.frames).map_err(|err| format!("texture \"{stem}\": {err}"))?;
            if png.len() as u64 > MAX_STRIP_BYTES {
                return Err(format!("texture \"{stem}\" is {} bytes (at most {MAX_STRIP_BYTES})", png.len()));
            }
            m.insert(texture_path(&stem), png.to_vec());
        }
        m.insert(emitter_path(want), e.to_json().into_bytes());
    }
    m.insert(profile_path(name), profile.to_json().into_bytes());
    Ok(m)
}

/// An emitter of a loaded set.
#[derive(Clone, Debug)]
pub struct EmitterEntry {
    /// `pack_id:name`.
    pub key: String,
    pub def: EmitterDef,
    /// The strip PNG of a sprite of the pack (none for a vanilla frame).
    pub texture: Option<Vec<u8>>,
}

/// A profile of a loaded set.
#[derive(Clone, Debug)]
pub struct Profile {
    /// `pack_id:name`.
    pub key: String,
    pub def: ProfileDef,
    /// Indices into [`AtmosSet::emitters`].
    pub emitters: Vec<usize>,
    /// The biome ids the names resolved to, sorted (see [`AtmosSet::resolve_biomes`]).
    pub biome_ids: Vec<u32>,
}

impl Profile {
    pub fn has_biome(&self, id: u32) -> bool {
        self.biome_ids.binary_search(&id).is_ok()
    }
}

/// The atmosphere of a world: every active pack's profiles and emitters, in pack order. Empty without a pack (and then the game draws what it
/// always did).
#[derive(Clone, Debug, Default)]
pub struct AtmosSet {
    pub emitters: Vec<EmitterEntry>,
    pub profiles: Vec<Profile>,
    pub problems: Vec<String>,
    by_biome: BTreeMap<u32, usize>,
}

impl AtmosSet {
    /// The set of these packs (in order; they are the active ones). Biome ids are not resolved yet.
    pub fn from_packs<'a>(packs: impl IntoIterator<Item = &'a ContentPack>) -> AtmosSet {
        AtmosSet::from_reads(packs.into_iter().map(|p| (p.manifest.id.clone(), read_pack(p))))
    }

    fn from_reads(reads: impl IntoIterator<Item = (String, PackAtmos)>) -> AtmosSet {
        let mut set = AtmosSet::default();
        for (id, read) in reads {
            set.problems.extend(read.problems.into_iter().map(|p| format!("{id}: {p}")));
            let base = set.emitters.len();
            let names: Vec<String> = read.emitters.iter().take(MAX_EMITTERS.saturating_sub(base)).map(|e| e.0.clone()).collect();
            for (name, def, texture) in read.emitters {
                // the simulation stores an emitter index as u16
                if set.emitters.len() >= MAX_EMITTERS {
                    set.problems.push(format!("{id}: more than {MAX_EMITTERS} emitters in all, \"{name}\" and the rest are left out"));
                    break;
                }
                set.emitters.push(EmitterEntry { key: format!("{id}:{name}"), def, texture });
            }
            for (name, def) in read.profiles {
                let emitters = def.emitters.iter().filter_map(|e| names.iter().position(|n| n == e).map(|i| base + i)).collect();
                set.profiles.push(Profile { key: format!("{id}:{name}"), def, emitters, biome_ids: Vec::new() });
            }
        }
        set
    }

    /// The set of one pack's entries by path (the Studio's preview builds it from the page's own export, so it reads what the game would).
    pub fn from_entries(pack_id: &str, entries: &BTreeMap<String, Vec<u8>>) -> AtmosSet {
        AtmosSet::from_reads([(pack_id.to_string(), read_entries(entries))])
    }

    /// The set of a world's active packs.
    pub fn from_content(c: &crate::world::WorldContent) -> AtmosSet {
        AtmosSet::from_packs(c.active().map(|lp| &lp.pack))
    }

    pub fn is_empty(&self) -> bool {
        self.profiles.is_empty()
    }

    /// Turn the biome names into ids with the world's registry (`lookup` gets the name as the profile wrote it; see [`def::normalize_biome_name`]).
    /// A name the registry does not know is a warning, not an error. When two profiles list a biome the later one wins (a later pack over an earlier).
    pub fn resolve_biomes(&mut self, mut lookup: impl FnMut(&str) -> Option<u32>) {
        self.by_biome.clear();
        let mut owner: BTreeMap<u32, usize> = BTreeMap::new();
        for pi in 0..self.profiles.len() {
            let mut ids = Vec::new();
            for name in self.profiles[pi].def.biomes.clone() {
                match lookup(&name) {
                    Some(id) => ids.push(id),
                    None => self.problems.push(format!("{}: the biome \"{name}\" is not in this world (ignored)", self.profiles[pi].key)),
                }
            }
            ids.sort_unstable();
            ids.dedup();
            for id in &ids {
                if let Some(&old) = owner.get(id) {
                    if old != pi {
                        self.problems.push(format!("biome {id} is in {} and {}: {} is used there", self.profiles[old].key, self.profiles[pi].key, self.profiles[pi].key));
                    }
                }
                owner.insert(*id, pi);
            }
            self.profiles[pi].biome_ids = ids;
        }
        self.by_biome = owner;
    }

    /// The profile that applies in a biome (the last that lists it).
    pub fn profile_for_biome(&self, id: u32) -> Option<usize> {
        self.by_biome.get(&id).copied()
    }

    /// Whether a profile of the biome switches the vanilla void dust off there (the Deep, decision 6).
    pub fn replaces_void_dust(&self, id: u32) -> bool {
        self.profile_for_biome(id).is_some_and(|p| self.profiles[p].def.replaces_void_dust)
    }
}

/// A set of one profile for the tests of this module tree: the emitters by name, the profile attached to these biome ids.
#[cfg(test)]
pub(crate) fn test_set(profile: ProfileDef, emitters: Vec<(&str, EmitterDef)>, biome_ids: &[u32]) -> AtmosSet {
    let names: Vec<String> = emitters.iter().map(|e| e.0.to_string()).collect();
    let idx = profile.emitters.iter().filter_map(|e| names.iter().position(|n| n == e)).collect();
    let mut ids = biome_ids.to_vec();
    ids.sort_unstable();
    let mut set = AtmosSet {
        emitters: emitters.into_iter().map(|(n, def)| EmitterEntry { key: format!("t:{n}"), def, texture: None }).collect(),
        profiles: vec![Profile { key: "t:p".into(), def: profile, emitters: idx, biome_ids: ids }],
        ..AtmosSet::default()
    };
    set.resolve_ids_for_test();
    set
}

#[cfg(test)]
impl AtmosSet {
    /// Rebuild the biome map from the profiles' `biome_ids` (a later profile wins).
    pub(crate) fn resolve_ids_for_test(&mut self) {
        self.by_biome.clear();
        for (i, p) in self.profiles.iter().enumerate() {
            for id in &p.biome_ids {
                self.by_biome.insert(*id, i);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_strip(w: u32, h: u32) -> Vec<u8> {
        // a PNG header is all the checks read
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0, 0]);
        v.resize(40, 0);
        v
    }

    #[test]
    fn emitter_count_is_capped() {
        let reads = (0..2).map(|k| {
            let emitters = (0..MAX_EMITTERS / 2 + 3).map(|i| (format!("e{i}"), EmitterDef::default(), None)).collect();
            (format!("p{k}"), PackAtmos { emitters, ..PackAtmos::default() })
        });
        let set = AtmosSet::from_reads(reads);
        assert_eq!(set.emitters.len(), MAX_EMITTERS);
        assert!(set.problems.iter().any(|p| p.contains("left out")));
    }

    #[test]
    fn strips() {
        check_strip(&png_strip(64, 16), 4).unwrap();
        assert!(check_strip(&png_strip(64, 16), 3).unwrap_err().contains("need a width of 48"));
        assert!(check_strip(&png_strip(64, 64), 1).unwrap_err().contains("8 to 32"));
        assert!(check_strip(b"nope", 1).is_err());
        check_texture_entry(&png_strip(512, 32)).unwrap();
        assert!(check_texture_entry(&png_strip(544, 32)).is_err());
        assert!(check_texture_entry(&png_strip(20, 16)).is_err());
    }

    #[test]
    fn pack_entries_check_references() {
        let e = EmitterDef { sprite: "glow".into(), frames: 4, ..EmitterDef::default() };
        let p = ProfileDef { biomes: vec!["swamp".into()], emitters: vec!["motes".into()], ..ProfileDef::default() };
        let strip = png_strip(32, 8);
        let ok = pack_entries("mist", &p, &[("motes", &e)], &[("glow", &strip)]).unwrap();
        assert_eq!(ok.keys().map(String::as_str).collect::<Vec<_>>(), ["atmosphere/mist.json", "particles/motes.json", "textures/particle/glow.png"]);
        assert!(pack_entries("mist", &p, &[], &[]).unwrap_err().contains("not given"));
        assert!(pack_entries("mist", &p, &[("motes", &e)], &[]).unwrap_err().contains("texture"));
        let wide = png_strip(40, 8);
        assert!(pack_entries("mist", &p, &[("motes", &e)], &[("glow", &wide)]).unwrap_err().contains("width"));
        assert!(pack_entries("Bad Name", &p, &[("motes", &e)], &[("glow", &strip)]).is_err());
    }
}
