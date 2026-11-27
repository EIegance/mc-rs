//! The category tree of the Properties tab: which `server.properties` row sits in which category, the tree itself (it mirrors the pages of
//! the `mc-settings` registry: Server, Mobs, Gameplay, World Gen, Backports and its four sub-pages, Client Updates, Advanced, plus "World"
//! for the vanilla world keys and "Content Packs"), and the search. Plain data, no window: the drawing is in `ui_props.rs`. Which keys are
//! written and their values do not depend on any of this.

use crate::props::{self, KeyDef, KEYS};
use mc_settings::PageId;

/// One category of the tree.
#[derive(Clone, Debug)]
pub struct Node {
    /// Stable id (what the manager remembers as the selected / collapsed category).
    pub id: &'static str,
    pub title: &'static str,
    /// The registry page it mirrors (`None`: a group of this manager only: World, Content Packs).
    #[cfg_attr(not(test), allow(dead_code))]
    pub page: Option<PageId>,
    pub children: Vec<Node>,
}

/// One row of a category: a vanilla key (its label is the key) or an extension row (the registry's label).
#[derive(Clone, Copy, Debug)]
pub struct PropRow {
    pub def: KeyDef,
    pub label: &'static str,
    pub vanilla: bool,
}

/// The category shown when nothing (or something unknown) was remembered.
pub const DEFAULT_CATEGORY: &str = "server";

fn node(id: &'static str, page: PageId) -> Node {
    Node { id, title: mc_settings::page(page).title, page: Some(page), children: Vec::new() }
}

/// The tree, in the order it is shown: the vanilla server.properties groups first, then this port's.
pub fn tree() -> Vec<Node> {
    let mut backports = node("backports", PageId::Backports);
    backports.children = vec![
        node("backport-fixes", PageId::BackportFixes),
        node("backport-building", PageId::BackportBuilding),
        node("backport-gameplay", PageId::BackportGameplay),
        node("new-blocks", PageId::NewBlocks),
    ];
    let mut custom_art = node("custom-art", PageId::CustomArtServer);
    custom_art.children = vec![node("art-fallbacks", PageId::CustomArtFallbacks)];
    let mut world_gen = node("world-gen", PageId::WorldGen);
    world_gen.title = "World Generation";
    vec![
        node("server", PageId::Server),
        Node { id: "world", title: "World", page: None, children: Vec::new() },
        node("mobs", PageId::MobRules),
        node("gameplay", PageId::Gameplay),
        world_gen,
        Node { id: "content-packs", title: "Content Packs", page: None, children: Vec::new() },
        backports,
        node("client-updates", PageId::ClientUpdates),
        node("voice-chat", PageId::VoiceServer),
        custom_art,
        node("advanced", PageId::Advanced),
    ]
}

/// Every node, parents before their children.
pub fn flat() -> Vec<Node> {
    fn walk(n: &Node, out: &mut Vec<Node>) {
        out.push(n.clone());
        for c in &n.children {
            walk(c, out);
        }
    }
    let mut out = Vec::new();
    for n in &tree() {
        walk(n, &mut out);
    }
    out
}

pub fn find_node(id: &str) -> Option<Node> {
    flat().into_iter().find(|n| n.id == id)
}

/// `Backports > Backport Fixes`
pub fn path_of(id: &str) -> String {
    for n in tree() {
        if n.id == id {
            return n.title.to_string();
        }
        if let Some(c) = n.children.iter().find(|c| c.id == id) {
            return format!("{} > {}", n.title, c.title);
        }
    }
    id.to_string()
}

/// The category a vanilla key or a named extension key sits in; `None`: the registry page decides.
fn explicit(key: &str) -> Option<&'static str> {
    Some(match key {
        // Server: the basics of a server
        "motd" | "server-port" | "server-ip" | "max-players" | "white-list" | "online-mode" | "gamemode" | "force-gamemode" | "difficulty" | "pvp"
        | "view-distance" | "player-idle-timeout" | "op-permission-level" | "texture-pack" | "simulation-distance" | "tick-limit-to-view" | "drop-unloaded-ticks" | "server-relight" | "network-io-threads" => "server",
        // World: the vanilla world keys
        "level-name" | "level-seed" | "level-type" | "generator-settings" | "generate-structures" | "hardcore" | "allow-nether" | "max-build-height"
        | "spawn-protection" => "world",
        // Mobs
        "spawn-animals" | "spawn-monsters" | "spawn-npcs" | "monster-spawn-max-light" | "mob-difficulty" | "snow-golem-damage" | "enderman-griefing" => "mobs",
        k if k.starts_with("mob-cap-") => "mobs",
        "allow-flight" | "enable-command-block" => "gameplay",
        "worldgen" | "worldgen-preset" | "worldgen-height" => "world-gen",
        "content-packs" => "content-packs",
        // Advanced: remote access, the snooper, the LOD groundwork
        "snooper-enabled" | "enable-rcon" | "rcon.port" | "rcon.password" | "enable-query" | "query.port" | "max-lod-render-distance" => "advanced",
        _ => return None,
    })
}

/// The registry page an extension key lives on.
pub fn page_of(key: &str) -> Option<PageId> {
    mc_settings::SETTINGS.iter().find_map(|s| {
        let k = match s.side {
            mc_settings::Side::Dedicated => s.key,
            mc_settings::Side::Integrated { server_key } => server_key,
            mc_settings::Side::Client => return None,
        };
        (k == key).then_some(s.page)
    })
}

/// The id of the one category a key belongs to.
pub fn category_of(key: &str) -> &'static str {
    if let Some(c) = explicit(key) {
        return c;
    }
    match page_of(key) {
        Some(PageId::Server) => "server",
        Some(PageId::Gameplay) | Some(PageId::WorldRules) | Some(PageId::Structures) | Some(PageId::Villagers) | Some(PageId::Controls) => "gameplay",
        Some(PageId::Multiplayer) | Some(PageId::Simulation) => "server",
        Some(PageId::MobRules) | Some(PageId::MobCaps) | Some(PageId::Ragdolls) => "mobs",
        Some(PageId::WorldGen) => "world-gen",
        Some(PageId::ClientUpdates) => "client-updates",
        Some(PageId::VoiceServer) | Some(PageId::VoiceLan) => "voice-chat",
        Some(PageId::CustomArtServer) => "custom-art",
        Some(PageId::CustomArtFallbacks) => "art-fallbacks",
        Some(PageId::Backports) => "backports",
        Some(PageId::BackportFixes) => "backport-fixes",
        Some(PageId::BackportBuilding) => "backport-building",
        Some(PageId::BackportGameplay) => "backport-gameplay",
        Some(PageId::NewBlocks) => "new-blocks",
        _ => "advanced",
    }
}

/// Every row the editor knows, vanilla first, then the extensions in registry order.
pub fn all_rows() -> Vec<PropRow> {
    KEYS.iter()
        .map(|d| PropRow { def: *d, label: d.key, vanilla: true })
        .chain(props::extension_rows().into_iter().map(|r| PropRow { def: r.def, label: r.label, vanilla: false }))
        .collect()
}

/// The rows of one category, in the order they are shown (vanilla keys, then the registry's order).
pub fn rows_of(id: &str) -> Vec<PropRow> {
    all_rows().into_iter().filter(|r| category_of(r.def.key) == id).collect()
}

/// Does the row match the search text (case-insensitive; by label or by key)? An empty text matches everything.
pub fn matches(row: &PropRow, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty() || row.label.to_lowercase().contains(&q) || row.def.key.to_lowercase().contains(&q)
}

/// The search over all categories: `(category id, matching rows)` in tree order, categories without a match left out.
pub fn search(query: &str) -> Vec<(&'static str, Vec<PropRow>)> {
    flat()
        .into_iter()
        .filter_map(|n| {
            let rows: Vec<PropRow> = rows_of(n.id).into_iter().filter(|r| matches(r, query)).collect();
            (!rows.is_empty()).then_some((n.id, rows))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_server_row_is_in_exactly_one_category() {
        let all = all_rows();
        assert_eq!(all.len(), KEYS.len() + props::extension_rows().len());
        let nodes = flat();
        for row in &all {
            let homes: Vec<&str> = nodes.iter().filter(|n| rows_of(n.id).iter().any(|r| r.def.key == row.def.key)).map(|n| n.id).collect();
            assert_eq!(homes.len(), 1, "{} is in {:?}", row.def.key, homes);
        }
        let total: usize = nodes.iter().map(|n| rows_of(n.id).len()).sum();
        assert_eq!(total, all.len());
    }

    #[test]
    fn every_vanilla_key_is_named_not_left_to_the_fallback() {
        for d in KEYS {
            assert!(explicit(d.key).is_some(), "{} has no category", d.key);
        }
        // the vanilla basics are where the user expects them
        for k in ["server-port", "max-players", "motd", "difficulty", "gamemode", "pvp", "white-list"] {
            assert_eq!(category_of(k), "server", "{k}");
        }
    }

    #[test]
    fn the_tree_mirrors_the_registry_pages() {
        let nodes = flat();
        for (i, n) in nodes.iter().enumerate() {
            assert!(!nodes[i + 1..].iter().any(|m| m.id == n.id), "{}", n.id);
        }
        // the Gameplay > World Rules sub-page is shown inside the Gameplay category (no node of its own)
        assert_eq!(category_of("breakable-bedrock"), "gameplay");
        assert_eq!(category_of("modern-trapdoors"), "gameplay");
        // every dedicated-only page of the registry has a node, and so do Gameplay, Backports and Advanced
        for p in mc_settings::PAGES.iter().filter(|p| p.dedicated_only) {
            assert!(nodes.iter().any(|n| n.page == Some(p.id)), "{} has no node", p.title);
        }
        for id in [PageId::Gameplay, PageId::Backports, PageId::Advanced] {
            assert!(nodes.iter().any(|n| n.page == Some(id)), "{id:?}");
        }
        // Backports: the master switch, and exactly the registry's sub-pages
        let backports = tree().into_iter().find(|n| n.page == Some(PageId::Backports)).unwrap();
        let sub: Vec<PageId> = backports.children.iter().map(|c| c.page.unwrap()).collect();
        assert_eq!(sub, mc_settings::children(PageId::Backports).map(|p| p.id).collect::<Vec<_>>());
        assert_eq!(rows_of("backports").iter().map(|r| r.def.key).collect::<Vec<_>>(), ["bp-master"]);
        // the node titles are the registry's page titles (World Generation is the one longer spelling)
        for n in &nodes {
            if let Some(p) = n.page {
                let t = mc_settings::page(p).title;
                assert!(n.title == t || (p == PageId::WorldGen && n.title == "World Generation"), "{} / {}", n.title, t);
            }
        }
        // each registry sub-page's rows land in its node
        for p in mc_settings::children(PageId::Backports) {
            for s in mc_settings::SETTINGS.iter().filter(|s| s.page == p.id && s.side != mc_settings::Side::Client) {
                let key = match s.side {
                    mc_settings::Side::Integrated { server_key } => server_key,
                    _ => s.key,
                };
                let node = nodes.iter().find(|n| n.page == Some(p.id)).unwrap();
                assert_eq!(category_of(key), node.id, "{key}");
            }
        }
        // the user's order: Server first, Advanced last
        assert_eq!(tree().first().unwrap().id, "server");
        assert_eq!(tree().last().unwrap().id, "advanced");
        assert_eq!(path_of("new-blocks"), "Backports > New Blocks");
    }

    #[test]
    fn search_finds_a_row_by_label_and_by_key() {
        let hits = search("enderman GRIEF");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, "mobs");
        assert_eq!(hits[0].1[0].def.key, "enderman-griefing");
        let hits = search("bp-observer");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0, "new-blocks");
        // a vanilla key, across categories
        let keys: Vec<&str> = search("port").iter().flat_map(|(_, r)| r.iter().map(|r| r.def.key)).collect();
        for k in ["server-port", "rcon.port", "query.port"] {
            assert!(keys.contains(&k), "{k}");
        }
        assert!(search("zzzzqq").is_empty());
        assert_eq!(search("  ").iter().map(|(_, r)| r.len()).sum::<usize>(), all_rows().len());
    }

    #[test]
    fn the_selected_and_folded_categories_are_remembered_and_old_files_still_load() {
        let old: crate::profiles::ProfileSettings = serde_json::from_str(r#"{"host":"127.0.0.1","perf_layer":true,"extra_args":""}"#).unwrap();
        assert_eq!(old.props_category, "");
        assert!(old.props_collapsed.is_empty());
        let s = crate::profiles::ProfileSettings { props_category: "new-blocks".into(), props_collapsed: vec!["backports".into()], ..old };
        let back: crate::profiles::ProfileSettings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);
        for n in flat() {
            assert_eq!(find_node(n.id).unwrap().id, n.id);
        }
        assert!(find_node("nope").is_none());
    }
}
