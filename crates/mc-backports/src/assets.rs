//! The asset manifest `assets.tsv` (committed): every Mojang file the backports need, where it comes from, its sha1 and the vanilla fallback.
//! `tools/scripts/backport_assets.py` reads the same file, fetches the sources from Mojang and copies exactly these files into
//! `vendor-private/backports/<dest>` (never committed; only personal packages ship them). The game loads that folder as a resource root and
//! uses the [`Fallback`] of a file that is absent. See `docs/extensions/backports/ASSETS.md`.

use serde::Deserialize;
use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

/// The manifest text, as committed.
pub const MANIFEST_TEXT: &str = include_str!("../assets.tsv");
/// Where the files are, below the project / package root.
pub const DIR: &str = "vendor-private/backports";
/// The file the tool writes beside the assets: the files that are there and right.
pub const EXTRACTED_FILE: &str = "extracted.json";

/// Where a file comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A path inside the client jar of a Mojang version.
    Jar,
    /// A sound object of the version's asset index (`minecraft/sounds/...`).
    Index,
    /// A file of Mojang's bedrock-samples repository at the tag in `version`.
    Bedrock,
    /// One of the user's own textures, a file under `vendor-private/textures/` (never committed; `version` is `user`, no sha1 pin: the user edits the files).
    User,
}

/// Where the user's own textures are, below the project root ([`Source::User`]).
pub const USER_DIR: &str = "vendor-private/textures";

/// What the game uses when the file is absent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fallback {
    /// A vanilla sprite tinted with a colour (`tint:red:glass`).
    Tint { colour: String, sprite: String },
    /// A vanilla sprite (`sprite:sponge`).
    Sprite(String),
    /// A 1.6.4 sound key (`sound:random.chestopen`).
    Sound(String),
    /// Nothing: the feature does without (a witch stays silent) or needs the file.
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The path under `vendor-private/backports/`.
    pub dest: String,
    pub source: Source,
    /// A Mojang version id, or for [`Source::Bedrock`] the bedrock-samples tag.
    pub version: String,
    pub path: String,
    /// The sha1 of the source file; `None` until it is pinned.
    pub sha1: Option<String>,
    pub fallback: Fallback,
    /// The registry key that needs the file.
    pub setting: String,
}

fn safe_rel(p: &str) -> bool {
    !p.is_empty() && !p.starts_with('/') && !p.contains(['\\', ':']) && p.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// Parses a manifest: seven tab-separated columns (`dest source version path sha1 fallback setting`); `#` and blank lines are skipped.
pub fn parse(text: &str) -> Result<Vec<Entry>, String> {
    let mut out: Vec<Entry> = Vec::new();
    let mut seen = HashSet::new();
    for (n, raw) in text.lines().enumerate() {
        let n = n + 1;
        if raw.trim().is_empty() || raw.trim_start().starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = raw.split('\t').collect();
        let [dest, source, version, path, sha1, fallback, setting] = cols[..] else {
            return Err(format!("assets.tsv line {n}: {} columns, want 7", cols.len()));
        };
        if !safe_rel(dest) || !safe_rel(path) {
            return Err(format!("assets.tsv line {n}: unsafe path"));
        }
        if !seen.insert(dest) {
            return Err(format!("assets.tsv line {n}: {dest} twice"));
        }
        let source = match source {
            "jar" => Source::Jar,
            "index" => Source::Index,
            "bedrock" => Source::Bedrock,
            "user" => Source::User,
            other => return Err(format!("assets.tsv line {n}: source {other:?}")),
        };
        if version.is_empty() || !safe_rel(&version.replace('-', "_")) {
            return Err(format!("assets.tsv line {n}: version {version:?}"));
        }
        let sha1 = match sha1 {
            "-" => None,
            h if h.len() == 40 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) => Some(h.to_string()),
            other => return Err(format!("assets.tsv line {n}: sha1 {other:?}")),
        };
        let fallback = match fallback.split(':').collect::<Vec<_>>()[..] {
            ["none"] => Fallback::None,
            ["sprite", s] if !s.is_empty() => Fallback::Sprite(s.to_string()),
            ["sound", s] if !s.is_empty() => Fallback::Sound(s.to_string()),
            ["tint", c, s] if !c.is_empty() && !s.is_empty() => Fallback::Tint { colour: c.to_string(), sprite: s.to_string() },
            _ => return Err(format!("assets.tsv line {n}: fallback {fallback:?}")),
        };
        if setting.is_empty() {
            return Err(format!("assets.tsv line {n}: no setting"));
        }
        out.push(Entry { dest: dest.to_string(), source, version: version.to_string(), path: path.to_string(), sha1, fallback, setting: setting.to_string() });
    }
    Ok(out)
}

/// The committed manifest. (A test parses it, so a bad row never reaches a build.)
pub fn manifest() -> &'static [Entry] {
    static M: OnceLock<Vec<Entry>> = OnceLock::new();
    M.get_or_init(|| parse(MANIFEST_TEXT).expect("assets.tsv is valid"))
}

/// The entries one setting needs.
pub fn entries_for(setting: &str) -> impl Iterator<Item = &'static Entry> + '_ {
    manifest().iter().filter(move |e| e.setting == setting)
}

/// The 1.6.4 sound name of a manifest sound file: `sound/bp/enderchest/open.ogg` is `bp.enderchest.open`, `sound/mob/witch/idle1.ogg` is
/// `mob.witch.idle` (the sound engine's naming: the folder path with dots, the trailing digits of the variant dropped).
pub fn sound_name(dest: &str) -> Option<String> {
    let rest = dest.strip_prefix("sound/")?.strip_suffix(".ogg")?;
    Some(rest.trim_end_matches(|c: char| c.is_ascii_digit()).replace('/', "."))
}

/// The 1.6.4 sound to play instead when the backport sound `name` has no file (`bp.enderchest.open` plays `random.chestopen` on a PC without the
/// assets); `None` for a name that has no fallback (a witch stays silent, as in 1.6.4).
pub fn sound_fallback(name: &str) -> Option<&'static str> {
    static MAP: OnceLock<std::collections::HashMap<String, String>> = OnceLock::new();
    let map = MAP.get_or_init(|| {
        manifest()
            .iter()
            .filter_map(|e| match (&e.fallback, sound_name(&e.dest)) {
                (Fallback::Sound(key), Some(n)) => Some((n, key.clone())),
                _ => None,
            })
            .collect()
    });
    map.get(name).map(String::as_str)
}

/// The sound names of the manifest's files for one setting (`bp_witch_sounds`: `mob.witch.idle`, `.hurt`, `.death`), without repeats.
pub fn sound_names_for(setting: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in entries_for(setting).filter_map(|e| sound_name(&e.dest)) {
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

/// What is in `vendor-private/backports/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub total: usize,
    pub found: usize,
    pub missing: Vec<String>,
    /// The versions (or bedrock tags) the missing files come from, in manifest order.
    pub missing_versions: Vec<String>,
}

impl Status {
    /// The status line of the launcher's Backports page.
    pub fn line(&self) -> String {
        if self.found == self.total {
            return format!("Backport assets: {} of {} found.", self.found, self.total);
        }
        format!(
            "Backport assets: {} of {} found; missing from {}. Run python -I tools/scripts/backport_assets.py in the project folder.",
            self.found,
            self.total,
            self.missing_versions.join(", ")
        )
    }
}

/// Counts the manifest's files below `root` (the `vendor-private/backports` folder).
pub fn status(root: &Path) -> Status {
    status_of(manifest(), root)
}

pub fn status_of(entries: &[Entry], root: &Path) -> Status {
    let mut missing = Vec::new();
    let mut versions: Vec<String> = Vec::new();
    for e in entries {
        if !root.join(&e.dest).is_file() {
            missing.push(e.dest.clone());
            let v = match e.source {
                Source::Bedrock => format!("bedrock-samples {}", e.version),
                Source::User => format!("your textures in {USER_DIR}"),
                _ => e.version.clone(),
            };
            if !versions.contains(&v) {
                versions.push(v);
            }
        }
    }
    Status { total: entries.len(), found: entries.len() - missing.len(), missing, missing_versions: versions }
}

/// One file of `extracted.json`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Extracted {
    pub dest: String,
    pub sha1: String,
    pub version: String,
}

/// The files the tool says are there and right (`extracted.json`); empty when the file is absent or unreadable.
pub fn extracted(root: &Path) -> Vec<Extracted> {
    #[derive(Deserialize)]
    struct File {
        #[serde(default)]
        files: Vec<Extracted>,
    }
    std::fs::read(root.join(EXTRACTED_FILE)).ok().and_then(|b| serde_json::from_slice::<File>(&b).ok()).map_or_else(Vec::new, |f| f.files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backport_sound_has_a_name_and_a_vanilla_fallback() {
        assert_eq!(sound_name("sound/bp/enderchest/open.ogg").as_deref(), Some("bp.enderchest.open"));
        assert_eq!(sound_name("sound/mob/witch/idle1.ogg").as_deref(), Some("mob.witch.idle"));
        assert_eq!(sound_name("textures/blocks/x.png"), None);
        assert_eq!(sound_fallback("bp.enderchest.open"), Some("random.chestopen"));
        assert_eq!(sound_fallback("bp.enderchest.close"), Some("random.chestclosed"));
        assert_eq!(sound_fallback("mob.witch.idle"), None, "a witch without its files stays silent");
        assert_eq!(sound_names_for("bp_witch_sounds"), ["mob.witch.idle", "mob.witch.hurt", "mob.witch.death"]);
    }

    #[test]
    fn the_committed_manifest_parses_and_every_row_is_sane() {
        let m = parse(MANIFEST_TEXT).unwrap();
        assert!(m.len() >= 70, "{} rows", m.len());
        assert_eq!(manifest().len(), m.len());
        let versions: HashSet<&str> = m.iter().map(|e| e.version.as_str()).collect();
        assert!(versions.contains("1.21.7") && versions.contains("1.12.2"), "{versions:?}");
        for e in &m {
            assert!(!e.dest.starts_with('/') && !e.dest.contains(".."), "{}", e.dest);
            let ext = e.dest.rsplit('.').next().unwrap();
            assert!(matches!(ext, "png" | "ogg"), "{}", e.dest);
            assert!(e.dest.starts_with("textures/") || e.dest.starts_with("sound/"), "{}", e.dest);
            match e.source {
                Source::Jar => assert!(e.path.starts_with("assets/minecraft/"), "{}", e.path),
                Source::Index => assert!(e.path.starts_with("minecraft/sounds/") && e.dest.starts_with("sound/"), "{}", e.path),
                Source::Bedrock => assert!(e.path.starts_with("resource_pack/") && e.version.starts_with('v'), "{}", e.path),
                Source::User => assert!(e.version == "user" && (e.path.ends_with(".png") || e.path.ends_with(".ogg")) && e.sha1.is_none(), "{}", e.path),
            }
            // (a sound is an `index` file, or one of the user's own: the barrel's chest sounds)
            assert!(e.dest.starts_with("sound/") == (e.source == Source::Index || (e.source == Source::User && e.path.ends_with(".ogg"))));
            // the committed manifest is pinned: a file that comes out different is refused
            // (the user's own files are not pinned: they edit them)
            assert!(e.sha1.is_some() != (e.source == Source::User), "{} is not pinned (python -I tools/scripts/backport_assets.py --pin)", e.dest);
        }
    }

    #[test]
    fn every_setting_of_the_manifest_is_a_backport_row_and_the_plan_is_covered() {
        let keys: HashSet<&str> = manifest().iter().map(|e| e.setting.as_str()).collect();
        for k in &keys {
            let s = mc_settings::setting(k).unwrap_or_else(|| panic!("{k} is not a setting"));
            assert!(k.starts_with("bp_") && s.shown == mc_settings::Shown::Launcher, "{k}");
        }
        // every backport with a texture or a sound of its own has rows
        for k in ["bp_stained_glass", "bp_sponge", "bp_observer", "bp_inverted_detector", "bp_wither_rose", "bp_stonecutter", "bp_packed_ice", "bp_coarse_dirt", "bp_ender_chest_sound", "bp_witch_sounds", "bp_fishing", "bp_leads", "bp_vox_blocks"] {
            assert!(keys.contains(k), "{k} has no asset rows");
        }
        assert_eq!(entries_for("bp_stained_glass").count(), 32, "16 colours of glass and of pane tops");
        assert!(entries_for("bp_stained_glass").chain(entries_for("bp_sponge")).filter(|e| e.dest.ends_with(".png")).all(|e| e.source == Source::User), "the glass and the sponge are the user's own textures");
        // VOX WP-B: the workstation blocks' textures (35 faces; the user's own, cut from their 32x32 maps) and the barrel's two chest sounds
        // (VOX-TRADE-UI: the trading screen's 9 modern GUI files share the row's setting; they are the 1.21.7 jar's, not the user's)
        assert!(entries_for("bp_vox_blocks").filter(|e| e.dest.starts_with("textures/gui/bp_villager")).all(|e| e.source == Source::Jar && e.version == "1.21.7"));
        assert_eq!(entries_for("bp_vox_blocks").filter(|e| e.dest.starts_with("textures/gui/")).count(), 9);
        let vox: Vec<&Entry> = entries_for("bp_vox_blocks").filter(|e| !e.dest.starts_with("textures/gui/")).collect();
        let (pngs, oggs): (Vec<&&Entry>, Vec<&&Entry>) = vox.iter().partition(|e| e.dest.ends_with(".png"));
        assert_eq!((pngs.len(), oggs.len()), (38, 3));
        // (A3-1: the bell's three block textures and its ring are Mojang's, from the 1.21.7 jar and sound index, pinned; the rest are the user's)
        let (bell, user): (Vec<&&Entry>, Vec<&&Entry>) = vox.iter().partition(|e| e.dest.contains("bell"));
        assert_eq!(bell.len(), 4);
        assert!(bell.iter().all(|e| e.version == "1.21.7" && e.sha1.is_some() && matches!(e.source, Source::Jar | Source::Index)));
        assert!(user.iter().all(|e| e.source == Source::User && e.version == "user" && e.sha1.is_none()));
        assert!(pngs.iter().all(|e| e.dest.starts_with("textures/blocks/vox_") && matches!(&e.fallback, Fallback::Sprite(_))));
        // a face of a map is `x.tl.png` (top left, top right, bottom left, bottom right) of the user's `x.png`
        for e in pngs.iter().filter(|e| !e.dest.contains("bell")) {
            let stem = e.path.strip_suffix(".png").unwrap();
            if let Some((_, q)) = stem.rsplit_once('.') {
                assert!(["tl", "tr", "bl", "br"].contains(&q), "{}", e.path);
            }
        }
        assert_eq!(pngs.iter().filter(|e| e.path.contains(".tl.") || e.path.contains(".tr.") || e.path.contains(".bl.") || e.path.contains(".br.")).count(), 4 + 3 + 3 + 4 + 4);
        assert_eq!(oggs.iter().map(|e| sound_name(&e.dest).unwrap()).collect::<Vec<_>>(), ["bp.barrel.open", "bp.barrel.close", "bp.bell.ring"]);
        assert_eq!(sound_fallback("bp.bell.ring"), Some("note.pling"));
        assert_eq!(sound_fallback("bp.barrel.open"), Some("random.chestopen"));
        assert_eq!(sound_fallback("bp.barrel.close"), Some("random.chestclosed"));
        assert_eq!(entries_for("bp_witch_sounds").count(), 11);
        assert_eq!(entries_for("bp_ender_chest_sound").count(), 2);
        // the fallbacks the plan names
        let glass = entries_for("bp_stained_glass").next().unwrap();
        assert_eq!(glass.fallback, Fallback::Tint { colour: "white".into(), sprite: "glass".into() });
        assert!(entries_for("bp_ender_chest_sound").all(|e| matches!(&e.fallback, Fallback::Sound(k) if k.starts_with("random.chest"))));
        assert!(entries_for("bp_sponge").any(|e| e.fallback == Fallback::Sprite("sponge".into())));
    }

    #[test]
    fn bad_rows_are_refused() {
        let ok = "a/b.png\tjar\t1.12.2\tassets/minecraft/x.png\t-\tnone\tbp_x";
        assert_eq!(parse(ok).unwrap().len(), 1);
        assert_eq!(parse(&format!("# c\n\n{ok}\n")).unwrap()[0].sha1, None);
        for bad in [
            "a/b.png\tjar\t1.12.2\tx.png\t-\tnone",
            "../b.png\tjar\t1.12.2\tx.png\t-\tnone\tbp_x",
            "/b.png\tjar\t1.12.2\tx.png\t-\tnone\tbp_x",
            "a\\b.png\tjar\t1.12.2\tx.png\t-\tnone\tbp_x",
            "a/b.png\tzip\t1.12.2\tx.png\t-\tnone\tbp_x",
            "a/b.png\tjar\t1.12.2\t../x.png\t-\tnone\tbp_x",
            "a/b.png\tjar\t1.12.2\tx.png\tABCDEF\tnone\tbp_x",
            "a/b.png\tjar\t1.12.2\tx.png\t-\tsprite:\tbp_x",
            "a/b.png\tjar\t1.12.2\tx.png\t-\tsomething\tbp_x",
            "a/b.png\tjar\t\tx.png\t-\tnone\tbp_x",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(parse(&format!("{ok}\n{ok}")).is_err(), "dest twice");
        let pinned = format!("a/b.png\tjar\t1.12.2\tx.png\t{}\ttint:red:glass\tbp_x", "ab".repeat(20));
        let e = &parse(&pinned).unwrap()[0];
        assert_eq!((e.sha1.as_deref(), &e.fallback), (Some("ab".repeat(20).as_str()), &Fallback::Tint { colour: "red".into(), sprite: "glass".into() }));
    }

    #[test]
    fn the_status_counts_the_files_that_are_there_and_names_the_versions_to_fetch() {
        let d = tempfile::tempdir().unwrap();
        let none = status(d.path());
        assert_eq!((none.found, none.total), (0, manifest().len()));
        assert!(none.missing_versions.contains(&"1.12.2".to_string()) && none.missing_versions.contains(&"1.21.7".to_string()));
        assert!(none.missing_versions.iter().any(|v| v.starts_with("bedrock-samples v")));
        assert!(none.line().contains("0 of") && none.line().contains("backport_assets.py"));
        // everything of 1.12.2 present
        for e in manifest().iter().filter(|e| e.version == "1.12.2") {
            let p = d.path().join(&e.dest);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        let s = status(d.path());
        assert!(s.found > 0 && s.found < s.total && !s.missing_versions.contains(&"1.12.2".to_string()));
        // all of it
        for e in manifest() {
            let p = d.path().join(&e.dest);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        let all = status(d.path());
        assert!(all.missing.is_empty() && all.line() == format!("Backport assets: {0} of {0} found.", all.total));
    }

    #[test]
    fn extracted_json_is_read_and_a_missing_or_broken_one_is_empty() {
        let d = tempfile::tempdir().unwrap();
        assert!(extracted(d.path()).is_empty());
        std::fs::write(d.path().join(EXTRACTED_FILE), "garbage").unwrap();
        assert!(extracted(d.path()).is_empty());
        std::fs::write(d.path().join(EXTRACTED_FILE), r#"{"format":1,"files":[{"dest":"textures/blocks/a.png","sha1":"00","version":"1.12.2"}]}"#).unwrap();
        assert_eq!(extracted(d.path()), [Extracted { dest: "textures/blocks/a.png".into(), sha1: "00".into(), version: "1.12.2".into() }]);
    }
}
