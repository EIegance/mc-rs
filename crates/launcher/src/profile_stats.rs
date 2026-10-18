//! The profile's combined statistics (A2, an extension): everything a profile did in the Rust client across all worlds and servers, with
//! creative mode left out (play time included). The client keeps, next to each record, a `...noncreative.dat` of the same statistics
//! counting only what was done outside creative mode; this sums them.
//!
//! Where they are: `run/profiles/<profile>/stats/*.noncreative.dat` (one per world / server with the per-world option on) and
//! `run/client-rust/stats/stats_<profile>_noncreative.dat` (the record of the option off, vanilla's folder).

use crate::game::{Build, Layout, Side};
use mc_core::stats::{self, UuidMap};
use std::collections::HashMap;
use std::path::PathBuf;

/// One printed line.
pub struct Row {
    pub label: String,
    pub value: String,
}

#[derive(Default)]
pub struct View {
    /// The 23 general statistics, play time and the distances among them.
    pub general: Vec<Row>,
    /// The achievements taken in the profile's survival play: (name, taken).
    pub achievements: Vec<(String, bool)>,
    /// The blocks mined and the items crafted, used and broken, most first (name, count).
    pub blocks: Vec<Row>,
    pub items: Vec<Row>,
    /// How many files were summed.
    pub files: usize,
}

/// `key=value` lines of a `.lang` file.
fn parse_lang(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
        .collect()
}

fn read_jar(layout: &Layout, name: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = std::fs::File::open(layout.client_jar()).map_err(|e| format!("client.jar: {e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("client.jar: {e}"))?;
    let mut f = zip.by_name(name).map_err(|e| format!("client.jar {name}: {e}"))?;
    let mut bytes = Vec::new();
    f.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

/// The folders the client keeps a profile's non-creative files in.
pub fn folders(layout: &Layout, profile: &str) -> Vec<PathBuf> {
    vec![crate::profiles::profile_dir(&layout.run_dir(), profile).join("stats"), layout.game_dir(Build::Rust, Side::Client).join("stats")]
}

/// The aggregate of the profile as the client stores it: the statistic id -> sum, and the number of files.
pub fn sums(layout: &Layout, profile: &str, uuids: &UuidMap) -> (HashMap<i32, i32>, usize) {
    let dirs = folders(layout, profile);
    let mut files = 0;
    for d in &dirs {
        if let Ok(rd) = std::fs::read_dir(d) {
            files += rd.flatten().filter(|e| e.file_name().to_string_lossy().ends_with("noncreative.dat")).count();
        }
    }
    (mc_core::stats_store::sum_aggregates(&dirs, &profile.to_lowercase(), uuids), files)
}

/// Builds the view of a profile from its files (names from the jar's English language file).
pub fn load(layout: &Layout, profile: &str) -> Result<View, String> {
    let uuids = UuidMap::parse(&String::from_utf8_lossy(&read_jar(layout, "achievement/map.txt")?));
    let lang = parse_lang(&String::from_utf8_lossy(&read_jar(layout, "assets/minecraft/lang/en_US.lang")?));
    let (sum, files) = sums(layout, profile, &uuids);
    Ok(view_of(&sum, files, &lang))
}

/// The view of a sum (separate from the files so it can be tested).
pub fn view_of(sum: &HashMap<i32, i32>, files: usize, lang: &HashMap<String, String>) -> View {
    let name = |key: &str| lang.get(key).cloned().unwrap_or_else(|| key.to_string());
    let get = |id: i32| sum.get(&id).copied().unwrap_or(0);
    let general = stats::GENERAL.iter().map(|g| Row { label: name(g.key), value: g.formatter.format(get(g.id)) }).collect();
    let achievements = stats::ACHIEVEMENTS.iter().map(|a| (name(&a.key()), sum.contains_key(&a.id()))).collect();
    let item_name = |id: i32| mc_core::item_display_names::display_name(id, 0);
    let mut blocks: Vec<(i32, i32)> = stats::mined_list().iter().map(|&b| (b, get(stats::BLOCKS_MINED_BASE + b))).filter(|(_, n)| *n > 0).collect();
    blocks.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut items: Vec<(i32, i32)> = stats::used_list().iter().map(|&i| (i, get(stats::ITEMS_USED_BASE + i))).filter(|(_, n)| *n > 0).collect();
    items.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let fmt = |n: i32| stats::number_format(n);
    View {
        general,
        achievements,
        blocks: blocks.into_iter().map(|(b, n)| Row { label: item_name(b), value: fmt(n) }).collect(),
        items: items.into_iter().map(|(i, n)| Row { label: item_name(i), value: fmt(n) }).collect(),
        files,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::stats::*;

    #[test]
    fn the_view_formats_the_sums_like_the_statistics_screen() {
        let mut sum = HashMap::new();
        sum.insert(MINUTES_PLAYED, 72000);
        sum.insert(CM_WALKED, 150);
        sum.insert(DEATHS, 3);
        sum.insert(ACHIEVEMENT_BASE + 1, 1);
        sum.insert(BLOCKS_MINED_BASE + 1, 12);
        sum.insert(ITEMS_USED_BASE + 276, 5);
        let mut lang = HashMap::new();
        lang.insert("stat.playOneMinute".to_string(), "Time Played".to_string());
        let v = view_of(&sum, 2, &lang);
        assert_eq!(v.general.iter().find(|r| r.label == "Time Played").map(|r| r.value.as_str()), Some("1.00 h"));
        assert_eq!(v.general.iter().find(|r| r.label == "stat.walkOneCm").map(|r| r.value.as_str()), Some("1.50 m"));
        assert_eq!(v.general.len(), 23);
        assert_eq!(v.achievements.iter().filter(|a| a.1).count(), 1);
        assert_eq!(v.blocks.len(), 1);
        assert_eq!(v.blocks[0].value, "12");
        assert_eq!(v.items[0].value, "5");
        assert_eq!(v.files, 2);
    }

    #[test]
    fn the_lang_file_is_read_as_key_value_lines() {
        let m = parse_lang("# a comment\nstat.jump=Jumps\nachievement.get=Achievement get!\n");
        assert_eq!(m.get("stat.jump").map(|s| s.as_str()), Some("Jumps"));
        assert_eq!(m.len(), 2);
    }
}
