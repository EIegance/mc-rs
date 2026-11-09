//! ART-MANAGE M2: `<world>/custom_art/fallbacks.json`, what the world's paintings and discs show when their file is removed, missing or slow (the fallback modes of
//! `docs/extensions/custom-art/MANAGE-PLAN.md` section 3). The `ca-fallback-painting` / `ca-fallback-disc` settings are the defaults (a mode that needs no file); this file,
//! written by `art fallback` (and, later, the Server Manager), overrides them and may also name an owner's stored picture or sound. Written to a temporary file and
//! renamed; a file that does not parse is an error and is never overwritten.
//!
//! ```json
//! { "version": 1, "painting": { "mode": "image", "hash": "<64 hex>" }, "disc": { "mode": "record", "record": "cat" } }
//! ```
//! A missing `painting` / `disc` object means the setting's default. Painting modes: `canvas`, `placeholder`, `vanilla`, `image` (+ `hash`). Disc modes: `silent`,
//! `record` (+ `record`, a vanilla name of [`mc_net::art_channel::RECORDS`]), `sound` (+ `hash`).

use mc_net::art_channel::{DiscFallback, Hash, PaintingFallback, RECORDS};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// The overrides of one world.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fallbacks {
    pub painting: Option<PaintingFallback>,
    pub disc: Option<DiscFallback>,
}

pub fn painting_name(f: PaintingFallback) -> &'static str {
    match f {
        PaintingFallback::Canvas => "canvas",
        PaintingFallback::Placeholder => "placeholder",
        PaintingFallback::Vanilla => "vanilla",
        PaintingFallback::Image(_) => "image",
    }
}

pub fn disc_name(f: DiscFallback) -> &'static str {
    match f {
        DiscFallback::Silent => "silent",
        DiscFallback::Record(_) => "record",
        DiscFallback::Sound(_) => "sound",
    }
}

/// The record index of a vanilla record name (`cat`, `13`...).
pub fn record_index(name: &str) -> Option<u8> {
    RECORDS.iter().position(|r| r.eq_ignore_ascii_case(name.trim())).map(|i| i as u8)
}

/// A mode that needs no file, as `server.properties` writes it.
pub fn parse_painting_setting(s: &str) -> Option<PaintingFallback> {
    match s.trim().to_ascii_lowercase().as_str() {
        "canvas" => Some(PaintingFallback::Canvas),
        "placeholder" => Some(PaintingFallback::Placeholder),
        "vanilla" => Some(PaintingFallback::Vanilla),
        _ => None,
    }
}

/// `silent` or the name of a vanilla record.
pub fn parse_disc_setting(s: &str) -> Option<DiscFallback> {
    let s = s.trim().to_ascii_lowercase();
    if s == "silent" {
        return Some(DiscFallback::Silent);
    }
    record_index(&s).map(DiscFallback::Record)
}

fn hash_of(v: &Value) -> Option<Hash> {
    mc_net::art_channel::unhex(v.get("hash")?.as_str()?)
}

fn painting_from(v: &Value) -> Option<PaintingFallback> {
    match v.get("mode")?.as_str()? {
        "image" => hash_of(v).map(PaintingFallback::Image),
        other => parse_painting_setting(other),
    }
}

fn disc_from(v: &Value) -> Option<DiscFallback> {
    match v.get("mode")?.as_str()? {
        "silent" => Some(DiscFallback::Silent),
        "record" => record_index(v.get("record")?.as_str()?).map(DiscFallback::Record),
        "sound" => hash_of(v).map(DiscFallback::Sound),
        _ => None,
    }
}

fn painting_json(f: PaintingFallback) -> Value {
    match f {
        PaintingFallback::Image(h) => json!({ "mode": "image", "hash": mc_net::art_channel::hex(&h) }),
        other => json!({ "mode": painting_name(other) }),
    }
}

fn disc_json(f: DiscFallback) -> Value {
    match f {
        DiscFallback::Silent => json!({ "mode": "silent" }),
        DiscFallback::Record(i) => json!({ "mode": "record", "record": RECORDS[(i as usize).min(RECORDS.len() - 1)] }),
        DiscFallback::Sound(h) => json!({ "mode": "sound", "hash": mc_net::art_channel::hex(&h) }),
    }
}

impl Fallbacks {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("fallbacks.json")
    }

    /// Reads the file (a missing file: no overrides). A file that does not parse, or names an unknown mode, is an error.
    pub fn load(dir: &Path) -> std::io::Result<Fallbacks> {
        let bad = |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, format!("custom_art/fallbacks.json: {what}"));
        let bytes = match std::fs::read(Self::path(dir)) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Fallbacks::default()),
            Err(e) => return Err(e),
        };
        let v: Value = serde_json::from_slice(&bytes).map_err(|e| bad(&e.to_string()))?;
        let painting = match v.get("painting") {
            None | Some(Value::Null) => None,
            Some(p) => Some(painting_from(p).ok_or_else(|| bad("the painting fallback is malformed"))?),
        };
        let disc = match v.get("disc") {
            None | Some(Value::Null) => None,
            Some(d) => Some(disc_from(d).ok_or_else(|| bad("the disc fallback is malformed"))?),
        };
        Ok(Fallbacks { painting, disc })
    }

    /// Saves the file (an empty set removes it).
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let path = Self::path(dir);
        if self.painting.is_none() && self.disc.is_none() {
            return match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let mut v = json!({ "version": 1 });
        if let Some(p) = self.painting {
            v["painting"] = painting_json(p);
        }
        if let Some(d) = self.disc {
            v["disc"] = disc_json(d);
        }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&v).expect("the fallbacks serialise"))?;
        std::fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_round_trips_through_the_file_and_a_bad_file_is_an_error() {
        let dir = std::env::temp_dir().join(format!("mc_art_fallback_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(Fallbacks::load(&dir).unwrap(), Fallbacks::default(), "no file: no overrides");
        for f in [
            Fallbacks { painting: Some(PaintingFallback::Image([7; 32])), disc: Some(DiscFallback::Sound([8; 32])) },
            Fallbacks { painting: Some(PaintingFallback::Vanilla), disc: Some(DiscFallback::Record(11)) },
            Fallbacks { painting: Some(PaintingFallback::Placeholder), disc: None },
            Fallbacks { painting: None, disc: Some(DiscFallback::Silent) },
        ] {
            f.save(&dir).unwrap();
            assert_eq!(Fallbacks::load(&dir).unwrap(), f);
        }
        Fallbacks::default().save(&dir).unwrap();
        assert!(!Fallbacks::path(&dir).exists(), "an empty set deletes the file");
        for bad in ["not json", r#"{"painting":{"mode":"image"}}"#, r#"{"disc":{"mode":"record","record":"nope"}}"#, r#"{"disc":{"mode":"loud"}}"#] {
            std::fs::write(Fallbacks::path(&dir), bad).unwrap();
            assert!(Fallbacks::load(&dir).is_err(), "{bad}");
        }
        assert_eq!(parse_disc_setting("Cat"), Some(DiscFallback::Record(1)));
        assert_eq!(parse_disc_setting("silent"), Some(DiscFallback::Silent));
        assert_eq!(parse_disc_setting("nope"), None);
        assert_eq!(parse_painting_setting("placeholder"), Some(PaintingFallback::Placeholder));
        assert_eq!(parse_painting_setting("image"), None, "an image needs a file: the fallbacks file, not a setting");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
