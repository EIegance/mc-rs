//! GUI-AUDIT: `--menu FILE`, the Rust side of the visual oracle's menu scenes (tools/screens/MenuShot.java + GuiPin.java for the original).
//!
//! The scene file is the same key=value file both clients read: `menu=<screen>`, `mouse=<x>:<y>` (GUI units; the cursor stays there),
//! `do=<steps>` (`click:x:y[:button]`, `type:text`, `key:code[:char]`, `tick:n`, separated by `;`), `seed=<n>` (the title screen's splash
//! `Random`), `name=` (a world folder, a server name), `ip=`, `text=a|b|c` (the strings of fatal / disconnected / confirm screens). The
//! screen is held still afterwards: its own ticks do not run (the steps' `tick:n` are the only ones) and the partial tick is 0.

use crate::screen::{Action, Screen};
use crate::Ctx;
use std::collections::HashMap;

/// One step of the `do=` script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Click(i32, i32, i32),
    Type(String),
    Key(i32, char),
    Tick(u32),
}

/// A menu scene.
#[derive(Clone, Debug)]
pub struct MenuSpec {
    pub menu: String,
    pub mouse: (i32, i32),
    pub steps: Vec<Step>,
    pub seed: i64,
    pub keys: HashMap<String, String>,
}

impl MenuSpec {
    /// The `text=a|b|c` strings (empty ones are "not given").
    pub fn text(&self, i: usize) -> Option<String> {
        self.keys.get("text").and_then(|t| t.split('|').nth(i)).filter(|s| !s.is_empty()).map(String::from)
    }
}

/// `Properties`-style: `key=value` lines, `#` comments.
pub fn parse(text: &str) -> Result<MenuSpec, String> {
    let mut keys = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            keys.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    from_keys(keys, "menu")
}

/// The spec of a scene's keys: the screen is named by `name_key` (`menu` for a world-less scene, `ingui` for a world scene).
pub fn from_keys(keys: HashMap<String, String>, name_key: &str) -> Result<MenuSpec, String> {
    let menu = keys.get(name_key).cloned().ok_or_else(|| format!("the scene has no {name_key}="))?;
    let num = |s: &str| s.trim().parse::<i32>().map_err(|_| format!("bad number {s}"));
    let mouse = match keys.get("mouse") {
        Some(m) => {
            let (a, b) = m.split_once(':').ok_or("mouse=<x>:<y>")?;
            (num(a)?, num(b)?)
        }
        None => (-1, -1),
    };
    let mut steps = Vec::new();
    for op in keys.get("do").map(String::as_str).unwrap_or("").split(';') {
        let op = op.trim();
        if op.is_empty() {
            continue;
        }
        let (name, arg) = op.split_once(':').unwrap_or((op, ""));
        match name {
            "click" => {
                let a: Vec<&str> = arg.split(':').collect();
                if a.len() < 2 {
                    return Err(format!("click:x:y[:button], got {op}"));
                }
                steps.push(Step::Click(num(a[0])?, num(a[1])?, if a.len() > 2 { num(a[2])? } else { 0 }));
            }
            "type" => steps.push(Step::Type(arg.to_string())),
            "key" => {
                let a: Vec<&str> = arg.split(':').collect();
                let ch = if a.len() > 1 { char::from_u32(num(a[1])? as u32).unwrap_or('\0') } else { '\0' };
                steps.push(Step::Key(num(a[0])?, ch));
            }
            "tick" => steps.push(Step::Tick(num(arg)?.max(0) as u32)),
            _ => return Err(format!("unknown step {op}")),
        }
    }
    let seed = keys.get("seed").and_then(|s| s.trim().parse().ok()).unwrap_or(1);
    Ok(MenuSpec { menu, mouse, steps, seed, keys })
}

/// The folder of the `import_packs` scene's three demo packs (the first and the third checked by a `do=` click).
fn make_demo_packs(game_dir: &std::path::Path) -> String {
    let dir = game_dir.join("demo-packs");
    let _ = std::fs::create_dir_all(&dir);
    for (name, description) in [("Cave Dwellers", "Pale zombies and bigger spiders for the Deep."), ("Deep Loot", ""), ("Tall Peaks Pack", "A world gen config with sharp mountains.")] {
        let meta = mc_content::Meta { name: name.into(), author: "demo".into(), description: description.into(), version: "1".into(), ..Default::default() };
        let mut extra = std::collections::BTreeMap::new();
        extra.insert("entities/thing.json".to_string(), b"{\"base\":\"zombie\",\"scale\":1.1}".to_vec());
        if let Ok(p) = mc_content::ContentPack::build(&meta, "menu scene", None, extra) {
            if let Ok(bytes) = p.to_bytes() {
                let _ = std::fs::write(dir.join(format!("{}.mcsp", name.to_lowercase().replace(' ', "_"))), bytes);
            }
        }
    }
    dir.display().to_string()
}

/// The screen named by the scene (`MenuShot.make`). The title screen is the caller's (it is the boot screen with a seeded splash).
pub fn build(ctx: &mut Ctx, spec: &MenuSpec) -> Box<dyn Screen> {
    use crate::{connect, multiplayer, options_screens as o, worlds};
    let name = spec.keys.get("name").cloned();
    match spec.menu.as_str() {
        "select_world" => Box::new(worlds::SelectWorldScreen::new()),
        "create_world" => Box::new(worlds::CreateWorldScreen::new(ctx)),
        // NEWWORLD-DEEP-TALL: the screen that imports packs from a folder (`folder=<path>` is listed at once), for a new world
        // (`demo=1`: three small packs are made in `<game dir>/demo-packs` and listed, so a scene needs no files)
        "import_packs" => {
            let folder = if spec.keys.get("demo").is_some_and(|v| v == "1") { Some(make_demo_packs(&ctx.game_dir)) } else { spec.keys.get("folder").cloned() };
            Box::new(crate::content_import::ImportPacksScreen::with_folder(ctx, crate::content_screen::Target::Pending(Default::default()), folder))
        }
        // (and the Content Packs screen of a new world)
        "content_packs" => Box::new(crate::content_screen::ContentPacksScreen::new(ctx, crate::content_screen::Target::Pending(Default::default()))),
        "edit_world" => Box::new(worlds::EditWorldScreen::new(name.unwrap_or_else(|| "World1".into()))),
        "upgrade_world" => Box::new(crate::upgrade_world_screen::UpgradeWorldScreen::new(worlds::saves_dir(ctx).join(name.unwrap_or_else(|| "World1".into())))),
        "delete_confirm" => Box::new(worlds::delete_confirm_screen(ctx, &name.unwrap_or_else(|| "New World".into()), 0)),
        "multiplayer" => Box::new(multiplayer::MultiplayerScreen::new()),
        "add_server" => {
            let e = multiplayer::ServerEntry {
                name: name.unwrap_or_else(|| "Minecraft Server".into()),
                ip: spec.keys.get("ip").cloned().unwrap_or_default(),
                ..Default::default()
            };
            Box::new(multiplayer::AddServerScreen::new(std::rc::Rc::new(std::cell::RefCell::new(e))))
        }
        "direct_connect" => {
            let e = multiplayer::ServerEntry { name: "Minecraft Server".into(), ..Default::default() };
            Box::new(multiplayer::DirectConnectScreen::new(std::rc::Rc::new(std::cell::RefCell::new(e))))
        }
        "disconnected" => {
            let title = spec.text(0).unwrap_or_else(|| "disconnect.lost".into());
            let reason = spec.text(1).unwrap_or_else(|| "disconnect.genericReason".into());
            let arg = spec.text(2).unwrap_or_else(|| "Connection reset".into());
            Box::new(connect::DisconnectedScreen::new(&title, reason, Some(vec![arg])))
        }
        "options" => Box::new(o::OptionsScreen::new()),
        "video" => Box::new(o::VideoOptionsScreen::new()),
        "controls" => Box::new(o::ControlsScreen::new()),
        "language" => Box::new(o::LanguageScreen::new()),
        "chat_options" => Box::new(o::ChatOptionsScreen::new()),
        "snooper" => Box::new(o::SnooperScreen::new()),
        "gpu_bench" => Box::new(crate::gpu_bench_screen::GpuBenchScreen::new()),
        "hdr_calibrate" => Box::new(crate::hdr_screen::HdrCalibrationScreen::new()),
        "respacks" => Box::new(crate::resource_pack_screen::ResourcePacksScreen::new()),
        "credits" => Box::new(crate::credits::CreditsScreen::new()),
        "confirm" => Box::new(crate::screen::ConfirmScreen::new(
            spec.text(0).unwrap_or_else(|| "Title".into()),
            spec.text(1).unwrap_or_else(|| "Description".into()),
            ctx.lang.translate("gui.yes"),
            ctx.lang.translate("gui.no"),
            0,
        )),
        "fatal" => Box::new(crate::screen::FatalErrorScreen::new(
            &spec.text(0).unwrap_or_else(|| "Unable to load words".into()),
            &spec.text(1).unwrap_or_else(|| "boom".into()),
        )),
        "oom" => Box::new(crate::screen::OutOfMemoryScreen::new()),
        "confirm_link" => {
            let s = crate::screen::ConfirmChatLinkScreen::new(ctx, &spec.text(0).unwrap_or_else(|| "http://example.com/a".into()), 0, spec.keys.contains_key("trusted"));
            Box::new(s)
        }
        // CUSTOM-ART (LATHE-UI): the Disc Lathe, `sound=<file>` chosen and `range=<start>:<end>` selected, a Blank Disc in its input
        "disc_lathe" => {
            let range = spec.keys.get("range").and_then(|r| r.split_once(':')).and_then(|(a, b)| Some((a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?)));
            let sound = spec.keys.get("sound").map_or("", |s| s.as_str());
            if !crate::custom_disc::scene_open(std::path::Path::new(sound), range) {
                crate::fatal(&format!("--menu: disc_lathe: cannot read sound={sound}"));
            }
            let player: crate::player::SharedPlayer = std::rc::Rc::new(std::cell::RefCell::new(crate::player::SandboxPlayer::new()));
            let mut open = crate::player::OpenContainer::new(mc_core::menu::MenuKind::DiscLathe(0, 0, 0), "Disc Lathe");
            open.menu.client = true;
            open.menu.grid[0] = Some(mc_core::item::ItemStack::new(mc_core::custom_art::BLANK_DISC, 1, 0));
            {
                // (the hotbar and the inventory's first row hold one written disc of each pattern, to see the item drawn)
                let mut p = player.borrow_mut();
                // (`discs=<A>:<B>` gives every disc the same two dyes; `records=1` adds the twelve vanilla records in the inventory's lower rows to compare)
                let dyes = spec.keys.get("discs").and_then(|r| r.split_once(':')).and_then(|(a, b)| Some((a.trim().parse::<i32>().ok()?, b.trim().parse::<i32>().ok()?)));
                for i in 0..mc_core::custom_art::tag::DISC_PATTERNS {
                    let (a, b) = dyes.unwrap_or(((1 + 3 * i as i32) % 16, (15 - 2 * i as i32).rem_euclid(16)));
                    let look = mc_core::custom_art::tag::DiscLook::new(i as i32, a, b);
                    if spec.keys.get("records").is_some_and(|v| v == "1") {
                        p.inv.items[18 + i as usize] = Some(mc_core::item::ItemStack::new(2256 + i as i32, 1, 0));
                    }
                    let tag = mc_core::custom_art::tag::DiscTag { hash: "0".repeat(64), title: format!("Disc {i}"), author: "Oracle".into(), seconds: 60, signal: 1, look };
                    p.inv.items[i as usize] = Some(tag.to_stack());
                }
                p.open = Some(open);
            }
            Box::new(crate::container_screens::ContainerScreen::new(player))
        }
        // CUSTOM-ART (EASEL-SHAPES): the Easel with `picture=<file>` chosen, `size=3x3`, `canvas=white|black|clear`, `zoom=<f>` and `pan=<x>:<y>` (0..1) of the crop
        "easel" => {
            let picture = spec.keys.get("picture").map_or("", |s| s.as_str());
            let size = spec.keys.get("size").and_then(|v| v.split_once('x')).and_then(|(a, b)| Some((a.trim().parse::<i32>().ok()?, b.trim().parse::<i32>().ok()?))).unwrap_or((2, 1));
            let background = match spec.keys.get("canvas").map_or("white", |s| s.as_str()) {
                "black" => mc_art_image::Background::Black,
                "clear" => mc_art_image::Background::Clear,
                _ => mc_art_image::Background::White,
            };
            let zoom = spec.keys.get("zoom").and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(1.0);
            let (pan_x, pan_y) = spec.keys.get("pan").and_then(|r| r.split_once(':')).and_then(|(a, b)| Some((a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?))).unwrap_or((0.5, 0.5));
            let view = mc_art_image::View { zoom, pan_x, pan_y };
            if !crate::custom_painting::scene_open(std::path::Path::new(picture), size, background, view) {
                crate::fatal(&format!("--menu: easel: cannot read picture={picture}"));
            }
            let player: crate::player::SharedPlayer = std::rc::Rc::new(std::cell::RefCell::new(crate::player::SandboxPlayer::new()));
            let mut open = crate::player::OpenContainer::new(mc_core::menu::MenuKind::Easel(0, 0, 0), "Easel");
            open.menu.client = true;
            open.menu.grid[0] = Some(mc_core::item::ItemStack::new(mc_core::custom_art::PAINTING_ITEM, 3, 0));
            open.menu.grid[1] = Some(mc_core::item::ItemStack::new(mc_core::custom_art::DYE_ITEM, 5, 4));
            player.borrow_mut().open = Some(open);
            Box::new(crate::container_screens::ContainerScreen::new(player))
        }
        // ART-MANAGE M3: the "My Art" screen with made-up files (`picture=<file>` is every painting's thumbnail, `select=<n>` the chosen row, `near=1` a nearly full server)
        "my_art" => {
            use mc_net::art_channel::{ArtUsage, Hello, KindUsage, Meta, MyRow};
            let picture = spec.keys.get("picture").map_or("", |s| s.as_str());
            let thumb = |size: (i32, i32)| {
                crate::custom_painting::scene_picture(std::path::Path::new(picture), size, false)
                    .and_then(|h| mc_net::art_channel::unhex(&h))
                    .unwrap_or_else(|| crate::fatal(&format!("--menu: my_art: cannot read picture={picture}")))
            };
            let row = |hash, title: &str, meta, bytes, days: u16, shared| MyRow { hash, meta, bytes, created: 1_794_000_000, shared, trashed: days > 0, days_left: days, uses: mc_net::art_channel::USES_UNKNOWN, title: title.into() };
            let rows = vec![
                row(thumb((2, 1)), "Sunset over the Bay", Meta::Painting { w: 2, h: 1, px: 16 }, 12_300, 0, false),
                row(thumb((3, 2)), "Castle", Meta::Painting { w: 3, h: 2, px: 16 }, 48_000, 0, true),
                row(thumb((1, 2)), "Portrait", Meta::Painting { w: 1, h: 2, px: 16 }, 9_100, 0, false),
                row([0x41; 32], "Night Drive", Meta::Disc { seconds: 192, signal: 4 }, 3_300_000, 0, false),
                row([0x42; 32], "Boss Theme", Meta::Disc { seconds: 75, signal: 9 }, 1_200_000, 0, true),
                row([0x43; 32], "Old Mural", Meta::Painting { w: 4, h: 3, px: 16 }, 70_000, 12, false),
            ];
            let near = spec.keys.get("near").is_some_and(|v| v == "1");
            let usage = ArtUsage {
                paintings: KindUsage { count: 12, count_limit: 100, bytes: 3_250_000, bytes_limit: 32 << 20 },
                discs: KindUsage { count: 2, count_limit: 20, bytes: 10_300_000, bytes_limit: 128 << 20 },
                store_bytes: if near { 1_800 << 20 } else { 300 << 20 },
                store_cap: 2048 << 20,
                trash_days: 30,
            };
            crate::my_art::scene_set(Hello { enabled: true, may_upload: true, usage, ..Hello::disabled() }, rows);
            let select = spec.keys.get("select").and_then(|v| v.trim().parse::<usize>().ok());
            Box::new(crate::my_art_screen::MyArtScreen::scene(select))
        }
        // VOX-UI: the 1.14 style trade screen with made-up offers (`tab=`, `prof=`, `level=`, `select=`; `vox_scene.rs`)
        "vox_trade" => crate::vox_scene::trade(ctx, spec),
        // VOX-UI: the workstation screen of a made-up composter (`prof=`, `worker=`, `unknown=`)
        "vox_station" => crate::vox_scene::station(ctx, spec),
        other => crate::fatal(&format!("--menu: the screen {other} is not known to the Rust client's menu scenes")),
    }
}

/// Runs the scene's steps on the top screen: `tick:n` its ticks, `click` / `type` / `key` its events. Returns the actions the events asked
/// for (the caller handles them; the scenes only toggle things).
pub fn run_steps(ctx: &mut Ctx, screen: &mut dyn Screen, steps: &[Step]) -> Vec<Action> {
    let mut actions = Vec::new();
    for step in steps {
        match step {
            Step::Tick(n) => {
                for _ in 0..*n {
                    screen.tick(ctx);
                }
            }
            Step::Click(x, y, b) => actions.push(screen.mouse_clicked(ctx, *x, *y, *b)),
            Step::Type(text) => {
                for c in text.chars() {
                    actions.push(screen.key_pressed(ctx, c, 0));
                }
            }
            Step::Key(k, c) => actions.push(screen.key_pressed(ctx, *c, *k)),
        }
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_and_the_mouse_are_read_as_the_oracle_reads_them() {
        let s = parse("menu=create_world\nmouse=12:34\ndo=click:100:50;type:abc;key:200;key:28:10;tick:3\nseed=7\n# x\n").unwrap();
        assert_eq!(s.menu, "create_world");
        assert_eq!(s.mouse, (12, 34));
        assert_eq!(s.seed, 7);
        assert_eq!(
            s.steps,
            vec![Step::Click(100, 50, 0), Step::Type("abc".into()), Step::Key(200, '\0'), Step::Key(28, '\n'), Step::Tick(3)]
        );
        assert_eq!(parse("menu=title\n").unwrap().mouse, (-1, -1));
        assert!(parse("width=1\n").is_err());
        assert!(parse("menu=a\ndo=jump:1\n").is_err());
    }

    #[test]
    fn the_text_strings_are_split_by_a_bar() {
        let s = parse("menu=disconnected\ntext=|b|c\n").unwrap();
        assert_eq!(s.text(0), None);
        assert_eq!(s.text(1).as_deref(), Some("b"));
        assert_eq!(s.text(2).as_deref(), Some("c"));
    }
}
