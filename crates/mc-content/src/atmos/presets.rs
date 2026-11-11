//! The presets of the Studio's Atmosphere page (plan section 4), as data: JSON files next to this module, parsed once. A preset is copied into a pack
//! on use ([`Preset::pack_entries`]) and attached to the biomes the person picks; none is applied to any biome by default (user decision 5), and the
//! game ships no atmosphere of its own for the vanilla biomes. Every preset draws a vanilla `particles.png` frame, so none needs a texture strip.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::Deserialize;

use super::def::{EmitterDef, ProfileDef};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    /// The name the profile gets in the pack (`atmosphere/<id>.json`).
    pub id: String,
    pub title: String,
    pub description: String,
    /// By name; the files are `particles/<name>.json`.
    pub emitters: BTreeMap<String, EmitterDef>,
    /// The profile without biomes (they are chosen on use).
    pub profile: ProfileDef,
}

const SOURCES: [&str; 6] = [
    include_str!("presets/deep_dust.json"),
    include_str!("presets/spore_forest.json"),
    include_str!("presets/ash_wasteland.json"),
    include_str!("presets/snow_flurry.json"),
    include_str!("presets/swamp_mist.json"),
    include_str!("presets/falling_leaves.json"),
];

/// The presets, in the order of the Studio's list.
pub fn all() -> &'static [Preset] {
    static ALL: OnceLock<Vec<Preset>> = OnceLock::new();
    ALL.get_or_init(|| SOURCES.iter().map(|s| serde_json::from_str(s).expect("a preset file parses")).collect())
}

pub fn get(id: &str) -> Option<&'static Preset> {
    all().iter().find(|p| p.id == id)
}

impl Preset {
    /// Check the preset itself (the profile as a template, every emitter).
    pub fn validate(&self) -> Result<(), String> {
        self.profile.validate_template().map_err(|e| format!("{}: {e}", self.id))?;
        for (n, e) in &self.emitters {
            e.validate().map_err(|err| format!("{}: emitter {n}: {err}", self.id))?;
        }
        Ok(())
    }

    /// The pack entries of this preset attached to `biomes` (names as the profile writes them): to hand to `ContentPack::build` as extra entries.
    pub fn pack_entries(&self, biomes: &[String]) -> Result<BTreeMap<String, Vec<u8>>, String> {
        let mut profile = self.profile.clone();
        profile.biomes = biomes.to_vec();
        let emitters: Vec<(&str, &EmitterDef)> = self.emitters.iter().map(|(n, e)| (n.as_str(), e)).collect();
        super::pack_entries(&self.id, &profile, &emitters, &[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_six_presets_load_and_are_valid() {
        let ids: Vec<&str> = all().iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["deep_dust", "spore_forest", "ash_wasteland", "snow_flurry", "swamp_mist", "falling_leaves"]);
        for p in all() {
            p.validate().unwrap();
            assert!(p.profile.biomes.is_empty(), "{}: a preset is attached to nothing", p.id);
            assert!(!p.title.is_empty() && !p.description.is_empty());
            for name in &p.profile.emitters {
                assert!(p.emitters.contains_key(name), "{}: {name}", p.id);
            }
            // every emitter is used and draws a vanilla frame
            assert_eq!(p.emitters.len(), p.profile.emitters.len(), "{}", p.id);
            for e in p.emitters.values() {
                assert!(e.sprite.starts_with("vanilla:"));
                assert!(e.max_half_size() <= 0.5);
            }
        }
        assert!(get("swamp_mist").is_some() && get("nope").is_none());
    }

    #[test]
    fn presets_say_what_the_plan_says() {
        let deep = get("deep_dust").unwrap();
        let e = &deep.emitters["deep_dust_motes"];
        assert_eq!((e.sprite.as_str(), e.lifetime), ("vanilla:0", [20, 100]), "the aura's sprite and 20 / (0.2..1.0) lifetime");
        let mist = get("swamp_mist").unwrap().profile.fog.as_ref().unwrap();
        assert_eq!(mist.falloff, 0.25);
        let spore = get("spore_forest").unwrap();
        assert!(spore.emitters.values().all(|e| e.blend == super::super::def::Blend::Additive));
        assert!(get("ash_wasteland").unwrap().profile.fog.is_some());
        assert_eq!(get("snow_flurry").unwrap().emitters["snow_flakes"].area, super::super::def::Area::Sky);
        assert_eq!(get("falling_leaves").unwrap().emitters["falling_leaves_leaf"].area, super::super::def::Area::Leaves);
    }

    #[test]
    fn attaching_needs_biomes_and_makes_pack_entries() {
        let p = get("spore_forest").unwrap();
        assert!(p.pack_entries(&[]).unwrap_err().contains("no biomes"));
        let m = p.pack_entries(&["swamp".into(), "mypack:glow".into()]).unwrap();
        assert!(m.contains_key("atmosphere/spore_forest.json") && m.contains_key("particles/spore_forest_glow.json"));
        let back = ProfileDef::parse(&m["atmosphere/spore_forest.json"]).unwrap();
        assert_eq!(back.biomes, ["swamp", "mypack:glow"]);
    }
}
