//! The Extensions tab's Switches page, grouped by theme (M3): the registry rows of the server (`props::extension_rows`) in nine drop-down
//! groups. A row's group comes from its registry page (`prop_tree::page_of`), with a few named keys moved to the theme they belong to, so a new
//! registry row lands in a group by its page without a line here (a page this file does not know goes to Admin & Diagnostics). Plain data, no
//! window: the drawing is in `ui_props.rs`. Which keys are written and their defaults do not depend on any of this.

use crate::prop_tree;
use crate::props::{self, ExtensionRow, KeyDef, PropsFile};
use mc_settings::PageId;

/// One group (a drop-down section).
#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub id: &'static str,
    pub title: &'static str,
    pub blurb: &'static str,
}

/// The groups, in the order they are shown.
pub const GROUPS: &[Group] = &[
    Group { id: "gameplay", title: "Gameplay", blurb: "Rules of play: enchanting, stats, achievements, trapdoors, sorting, spectators." },
    Group { id: "world", title: "World & Generation", blurb: "World generation, content packs, the Deep and the Nether / End." },
    Group { id: "mobs", title: "Mobs", blurb: "Mob rules, spawn caps, the Deep's hunt and the dormant mobs." },
    Group { id: "villagers", title: "Villagers", blurb: "The Balanced Villager Overhaul and its parts." },
    Group { id: "performance", title: "Performance", blurb: "View and simulation distance, the LOD groundwork, relight and network threads." },
    Group { id: "network", title: "Network & Hardening", blurb: "Join limits, login timeouts, hardening and the client update service." },
    Group { id: "media", title: "Media (voice, art, discs)", blurb: "Proximity voice chat and the Custom Art service." },
    Group { id: "backports", title: "Backports", blurb: "Modern features in 1.6.4 (fixes, building, gameplay, new blocks)." },
    Group { id: "admin", title: "Admin & Diagnostics", blurb: "Logging and everything else." },
];

/// The group a named key belongs to when its page would put it elsewhere. Keys with `_` and `-` match alike.
const OVERRIDES: &[(&str, &str)] = &[
    ("simulation-distance", "performance"),
    ("tick-limit-to-view", "performance"),
    ("drop-unloaded-ticks", "performance"),
    ("entity-net-smooth", "performance"),
    ("server-relight", "performance"),
    ("network-io-threads", "performance"),
    ("max-lod-render-distance", "performance"),
    ("far-upload-limit", "performance"),
    ("lod-server-cache", "performance"),
    ("server-hardening", "network"),
    ("share-skins", "network"),
    ("server-log-times", "admin"),
    ("ca-enabled", "media"),
    ("mob-difficulty", "mobs"),
    ("snow-golem-damage", "mobs"),
    ("dry-nether-end", "world"),
    ("worldgen", "world"),
    ("content-packs", "world"),
];

fn norm(key: &str) -> String {
    key.replace('_', "-")
}

/// The id of the one group a key belongs to.
pub fn group_of(key: &str) -> &'static str {
    let k = norm(key);
    if let Some((_, g)) = OVERRIDES.iter().find(|(o, _)| *o == k) {
        return g;
    }
    match prop_tree::page_of(key) {
        Some(PageId::Gameplay | PageId::WorldRules | PageId::InventorySorting | PageId::QualityOfLife | PageId::Fixes | PageId::Controls) => "gameplay",
        Some(PageId::Multiplayer) => "network",
        Some(PageId::Simulation) => "performance",
        Some(PageId::WorldGen | PageId::Structures) => "world",
        Some(PageId::MobRules | PageId::MobCaps | PageId::Ragdolls) => "mobs",
        Some(PageId::Villagers) => "villagers",
        Some(PageId::Server | PageId::ClientUpdates) => "network",
        Some(PageId::VoiceServer | PageId::VoiceLan | PageId::CustomArtServer | PageId::CustomArtFallbacks) => "media",
        Some(PageId::Backports | PageId::BackportFixes | PageId::BackportBuilding | PageId::BackportGameplay | PageId::NewBlocks) => "backports",
        _ => "admin",
    }
}

/// Does the row match the search (case-insensitive; the label, the key or the one-line description)? Empty matches everything.
pub fn matches(row: &ExtensionRow, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty() || row.label.to_lowercase().contains(&q) || row.def.key.to_lowercase().contains(&q) || row.def.help.to_lowercase().contains(&q)
}

/// The rows of one group that match `query`, in registry order.
pub fn rows_of(group: &str, query: &str) -> Vec<ExtensionRow> {
    props::extension_rows().into_iter().filter(|r| group_of(r.def.key) == group && matches(r, query)).collect()
}

/// The rows a group lists on their own, in registry order: the sub-options of a switch are left out (they fold out under it, VOX one switch), and a
/// switch is kept when it or one of its sub-options matches `query`.
pub fn top_rows_of(group: &str, query: &str) -> Vec<ExtensionRow> {
    let all = props::extension_rows();
    all.iter()
        .filter(|r| r.parent.is_none() && group_of(r.def.key) == group)
        .filter(|r| matches(r, query) || all.iter().any(|c| c.parent == Some(r.def.key) && matches(c, query)))
        .copied()
        .collect()
}

/// The sub-options of the switch with the server key `parent`, in registry order.
pub fn sub_rows_of(parent: &str) -> Vec<ExtensionRow> {
    props::extension_rows().into_iter().filter(|r| r.parent == Some(parent)).collect()
}

/// Is the row's value in the file different from its default? (A key that is not in the file is at its default.)
pub fn changed(def: &KeyDef, file: &PropsFile) -> bool {
    file.get(def.key).is_some_and(|v| !v.trim().eq_ignore_ascii_case(def.default))
}

/// How many of the group's rows (all of them, not only the matching ones) are changed.
pub fn changed_count(group: &str, file: &PropsFile) -> usize {
    rows_of(group, "").iter().filter(|r| changed(&r.def, file)).count()
}

/// "Reset group to defaults": every changed row of the group back to its default. Returns how many were reset.
pub fn reset_group(group: &str, file: &mut PropsFile) -> usize {
    let mut n = 0;
    for r in rows_of(group, "") {
        if changed(&r.def, file) {
            file.set(r.def.key, r.def.default);
            n += 1;
        }
    }
    n
}

/// The groups that are open at first (nothing remembered yet).
const DEFAULT_OPEN: &[&str] = &["gameplay"];

/// Is the group open? `remembered` is the list of open groups from the profile's settings (`None`: never changed, the defaults).
pub fn is_open(remembered: &Option<Vec<String>>, id: &str) -> bool {
    match remembered {
        Some(list) => list.iter().any(|g| g == id),
        None => DEFAULT_OPEN.contains(&id),
    }
}

/// Opens or closes a group and remembers it.
pub fn set_open(remembered: &mut Option<Vec<String>>, id: &str, open: bool) {
    let mut list = remembered.take().unwrap_or_else(|| DEFAULT_OPEN.iter().map(|s| s.to_string()).collect());
    list.retain(|g| g != id);
    if open {
        list.push(id.to_string());
    }
    *remembered = Some(list);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_extension_row_is_in_exactly_one_group() {
        let all = props::extension_rows();
        assert!(!all.is_empty());
        for r in &all {
            let homes: Vec<&str> = GROUPS.iter().filter(|g| rows_of(g.id, "").iter().any(|x| x.def.key == r.def.key)).map(|g| g.id).collect();
            assert_eq!(homes.len(), 1, "{} is in {:?}", r.def.key, homes);
        }
        let total: usize = GROUPS.iter().map(|g| rows_of(g.id, "").len()).sum();
        assert_eq!(total, all.len());
        for g in GROUPS {
            assert!(!rows_of(g.id, "").is_empty(), "group {} is empty", g.id);
        }
        let mut ids: Vec<&str> = GROUPS.iter().map(|g| g.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), GROUPS.len());
    }

    #[test]
    fn no_blurb_names_a_removed_feature() {
        for g in GROUPS {
            let b = g.blurb.to_lowercase();
            assert!(!b.contains("ruins") && !b.contains("recorder"), "{}: {}", g.id, g.blurb);
        }
    }

    #[test]
    fn the_named_moves_point_at_real_rows_and_groups() {
        let keys: Vec<String> = props::extension_rows().iter().map(|r| norm(r.def.key)).collect();
        for (k, g) in OVERRIDES {
            assert!(keys.iter().any(|x| x == k), "override {k} is no extension row");
            assert!(GROUPS.iter().any(|x| x.id == *g), "{g}");
        }
    }

    #[test]
    fn groups_follow_the_registry_pages() {
        assert_eq!(group_of("villager-overhaul"), "villagers");
        assert_eq!(group_of("bp-observer"), "backports");
        assert_eq!(group_of("voice-port"), "media");
        assert_eq!(group_of("ca-max-px"), "media");
        assert_eq!(group_of("max-connections-per-ip"), "network");
        assert_eq!(group_of("mob-cap-animals"), "mobs");
        assert_eq!(group_of("worldgen-preset"), "world");
        assert_eq!(group_of("max-lod-render-distance"), "performance");
        assert_eq!(group_of("not-a-key"), "admin");
    }

    #[test]
    fn search_matches_label_key_and_description() {
        let all = props::extension_rows();
        let row = all.iter().find(|r| r.def.key == "enderman-griefing").unwrap();
        assert!(matches(row, "ENDERMAN"));
        assert!(matches(row, "griefing"));
        assert!(matches(row, "  "));
        assert!(!matches(row, "zzzzqq"));
        // by a word of the hint only
        let word = row.def.help.split_whitespace().find(|w| w.len() > 5).unwrap().to_lowercase();
        assert!(matches(row, &word));
        // a search keeps the rows in their group and drops the rows without a hit
        assert!(rows_of("media", "voice-port").iter().any(|r| r.def.key == "voice-port"));
        assert!(rows_of("backports", "voice-port").is_empty());
        assert_eq!(GROUPS.iter().map(|g| rows_of(g.id, "zzzzqq").len()).sum::<usize>(), 0);
    }

    #[test]
    fn changed_rows_are_marked_and_the_group_resets() {
        let first = rows_of("villagers", "")[0].def;
        let mut file = PropsFile::parse(b"");
        assert_eq!(changed_count("villagers", &file), 0);
        assert_eq!(reset_group("villagers", &mut file), 0);
        let other = if first.default == "true" { "false" } else { "true" };
        file.set(first.key, other);
        assert!(changed(&first, &file));
        assert_eq!(changed_count("villagers", &file), 1);
        // a value equal to the default (any case) is not a change
        file.set(first.key, &first.default.to_uppercase());
        assert!(!changed(&first, &file));
        file.set(first.key, other);
        assert_eq!(reset_group("villagers", &mut file), 1);
        assert_eq!(file.get(first.key), Some(first.default));
        assert_eq!(changed_count("villagers", &file), 0);
        // another group is untouched
        let b = rows_of("backports", "")[0].def;
        file.set(b.key, if b.default == "true" { "false" } else { "true" });
        assert_eq!(reset_group("villagers", &mut file), 0);
        assert_eq!(changed_count("backports", &file), 1);
    }

    #[test]
    fn the_villagers_group_lists_one_switch_with_ten_sub_options() {
        let top = top_rows_of("villagers", "");
        assert_eq!(top.iter().map(|r| r.def.key).collect::<Vec<_>>(), ["villager-overhaul"]);
        let subs = sub_rows_of("villager-overhaul");
        assert_eq!(subs.len(), 10);
        assert!(subs.iter().all(|r| group_of(r.def.key) == "villagers" && r.def.default == "true"));
        // the group still has all eleven rows for Reset and the changed count
        assert_eq!(rows_of("villagers", "").len(), 11);
        // a search for a part keeps its switch, and finds nothing in another group
        assert_eq!(top_rows_of("villagers", "patrol").len(), 1);
        assert!(top_rows_of("backports", "patrol").is_empty());
        // every sub-option names a real row as its parent
        for r in props::extension_rows().iter().filter(|r| r.parent.is_some()) {
            assert!(props::extension_rows().iter().any(|p| Some(p.def.key) == r.parent), "{}", r.def.key);
        }
    }

    #[test]
    fn open_state_is_remembered_per_group() {
        let mut r: Option<Vec<String>> = None;
        assert!(is_open(&r, "gameplay"));
        assert!(!is_open(&r, "mobs"));
        set_open(&mut r, "mobs", true);
        assert!(is_open(&r, "mobs") && is_open(&r, "gameplay"));
        set_open(&mut r, "gameplay", false);
        assert!(!is_open(&r, "gameplay") && is_open(&r, "mobs"));
        set_open(&mut r, "mobs", true);
        assert_eq!(r.as_ref().unwrap().iter().filter(|g| *g == "mobs").count(), 1);
        // an old profile file has no list: the defaults
        let old: crate::profiles::ProfileSettings = serde_json::from_str(r#"{"host":"127.0.0.1","perf_layer":true,"extra_args":""}"#).unwrap();
        assert_eq!(old.ext_open, None);
        let s = crate::profiles::ProfileSettings { ext_open: r.clone(), ..old };
        let back: crate::profiles::ProfileSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.ext_open, r);
    }
}
