//! Singleplayer: the save list (`AnvilWorldStorageSource`), `SelectWorldScreen`, `CreateWorldScreen` (with "More
//! World Options"), `EditWorldScreen` (rename) and the delete confirmation.

use crate::gui::{self, Button};
use crate::screen::{render_background, Action, Base, ConfirmScreen, Screen};
use crate::widgets::{ListWidget, TextField};
use crate::Ctx;
use mc_core::level::LevelData;
use mc_core::nbt::{self, Nbt};
use std::path::{Path, PathBuf};

/// `WorldSaveInfo`.
#[derive(Clone, Debug)]
pub struct SaveInfo {
    pub folder: String,
    pub name: String,
    pub last_played: i64,
    pub game_type: i32,
    pub requires_conversion: bool,
    pub hardcore: bool,
    pub cheats: bool,
}

pub fn saves_dir(ctx: &Ctx) -> PathBuf {
    ctx.game_dir.join("saves")
}

/// `getData(saveName)`: level.dat, else level.dat_old; None when neither reads.
pub fn read_level(saves: &Path, folder: &str) -> Option<LevelData> {
    read_level_dir(&saves.join(folder))
}

/// `getData` of the save in `dir`.
pub fn read_level_dir(dir: &Path) -> Option<LevelData> {
    for file in ["level.dat", "level.dat_old"] {
        let path = dir.join(file);
        if !path.exists() {
            continue;
        }
        match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| nbt::read_compressed(&b).map_err(|e| e.java_name())) {
            Ok(root) => {
                let data = root.compound.get_compound("Data").cloned().unwrap_or_default();
                match LevelData::from_nbt(&data) {
                    Ok(d) => return Some(d),
                    Err(e) => eprintln!("[client] {}: {e:?}", path.display()),
                }
            }
            Err(e) => eprintln!("[client] {}: {e}", path.display()),
        }
    }
    None
}

/// `getAll()` then `Collections.sort` (most recently played first, then by folder name).
pub fn list_saves(saves: &Path) -> Vec<SaveInfo> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(saves) else { return out };
    for e in entries.flatten() {
        if !e.path().is_dir() {
            continue;
        }
        let folder = e.file_name().to_string_lossy().into_owned();
        let Some(d) = read_level(saves, &folder) else { continue };
        if d.version != 19132 && d.version != 19133 {
            continue;
        }
        let mut name = d.level_name.to_string_lossy();
        if name.is_empty() {
            name = folder.clone();
        }
        out.push(SaveInfo {
            folder,
            name,
            last_played: d.last_played,
            game_type: d.game_type,
            requires_conversion: d.version != 19133,
            hardcore: d.hardcore,
            cheats: d.allow_commands,
        });
    }
    // String.compareTo: UTF-16 code unit order
    out.sort_by(|a, b| {
        b.last_played
            .cmp(&a.last_played)
            .then_with(|| a.folder.encode_utf16().cmp(b.folder.encode_utf16()))
    });
    out
}

/// `rename(saveName, newName)`: LevelName in level.dat.
fn rename(saves: &Path, folder: &str, new_name: &str) {
    let path = saves.join(folder).join("level.dat");
    let Ok(bytes) = std::fs::read(&path) else { return };
    let Ok(mut root) = nbt::read_compressed(&bytes) else { return };
    let mut data = root.compound.get_compound("Data").cloned().unwrap_or_default();
    data.put("LevelName", Nbt::String(new_name.into()));
    root.compound.put("Data", Nbt::Compound(data));
    if let Ok(raw) = nbt::write(&root) {
        let _ = mc_core::atomic_io::write_atomic(&path, &mc_core::compression::gzip_compress(&raw));
    }
}

/// `CreateWorldScreen.getWorldSaveName`: '.', '/' and '"' replaced, reserved Windows names wrapped in '_', then '-'
/// appended while a world of that name exists.
fn world_save_name(saves: &Path, name: &str) -> String {
    const ILLEGAL: [&str; 24] = [
        "CON", "COM", "PRN", "AUX", "CLOCK$", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let mut s: String = name.chars().map(|c| if matches!(c, '.' | '/' | '"') { '_' } else { c }).collect();
    for i in ILLEGAL {
        if s.eq_ignore_ascii_case(i) {
            s = format!("_{s}_");
        }
    }
    while read_level(saves, &s).is_some() {
        s.push('-');
    }
    s
}

/// `String.hashCode()`.
fn java_hash(s: &str) -> i32 {
    s.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32))
}

/// Java's `String.trim()`: strips chars <= ' ' at both ends.
fn java_trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// The settings `CreateWorldScreen` starts a new world with (`WorldSettings`).
#[derive(Clone, Debug)]
pub struct CreateSettings {
    pub folder: String,
    pub name: String,
    pub seed: i64,
    /// 0 survival, 1 creative (hardcore is survival + the flag).
    pub game_type: i32,
    pub hardcore: bool,
    pub structures: bool,
    pub allow_commands: bool,
    pub bonus_chest: bool,
    /// `WorldGeneratorType` id: 0 default, 1 flat, 2 largeBiomes, 8 default_1_1.
    pub generator: i32,
    pub generator_options: String,
    /// The extension `worldgen` (WG-A4): the preset id of the world's own generator config (`mc_core::worldgen_ext::PRESETS`), or `None`
    /// (the extension is off, or the world is superflat): vanilla, no `worldgen/` folder.
    pub worldgen_preset: Option<String>,
    /// The extension `content-packs` (ST-3): library packs picked on Create World, copied into the new world's `content/packs/` before its first
    /// chunk. Empty: none (the usual case).
    pub content_packs: Vec<std::path::PathBuf>,
    /// NEWWORLD-DEEP-TALL: the world is made deep and tall (y -128 to 512): its `worldgen/` folder gets the tall bounds and the first chunks
    /// are generated over them. `false` (the usual case): the vanilla range, nothing changes.
    pub deep_tall: bool,
}

/// What `minecraft.startGame(folder, name, settings)` was asked to do.
#[derive(Clone, Debug)]
pub enum WorldStart {
    Create(CreateSettings),
    Load { folder: String, name: String },
    /// A screenshot-oracle scene (D155): the save, exactly these chunks, the camera (eye x, y, z, yaw, pitch).
    /// (boxed: the scene is far larger than the other starts, and this goes through every screen's `Action`)
    Scene(Box<SceneSpec>),
}

/// `mc-client --scene`: the world copy of an oracle capture and what to render of it.
#[derive(Clone, Debug)]
pub struct SceneSpec {
    pub dir: std::path::PathBuf,
    pub chunks: Vec<(i32, i32)>,
    /// `clientlight.nbt` of the capture (GFXFIX-3): the light the original client's chunks held when the frame was drawn. The saved world
    /// holds the server's, which is brighter wherever the server relit after sending the chunk (trees, leaf decay); the original drew the
    /// client's stale values, so the scene loads those over the saved ones. Absent in captures that predate it.
    pub client_light: Option<std::path::PathBuf>,
    pub camera: (f64, f64, f64, f32, f32),
    /// Where the camera was at the last tick (`lastx` ... `lastpitch`; the camera itself when absent): the frame is drawn between the two.
    pub last_camera: (f64, f64, f64, f32, f32),
    /// The pinned animation counter (`WorldRenderer.ticks`, `GameRenderer.ticks`).
    pub anim: i32,
    /// `table=<ticks>:<seed>` (D202): the enchanting tables' book state after that many ticks, the shared `Random` seeded.
    pub table: Option<(i32, i64)>,
    /// `chestlid=<ticks>:<viewers>` (Q3): every chest and ender chest has that many viewers and its lid after that many ticks from rest.
    pub chest_lid: Option<(i32, i32)>,
    /// The pinned partial tick of the frame (`Timer.partialTick`; 0 unless the scene says).
    pub partial: f32,
    /// `nametags=1`: the GUI counts as displayed for the entities' name tags (the HUD stays off).
    pub name_tags: bool,
    /// `debug=1`: the HUD is drawn with the F3 lines (`options.debugEnabled`, `options.hideGui` off).
    pub debug: bool,
    /// `outline=x:y:z` (D209): the block outline is drawn.
    pub outline: bool,
    /// The scene keys of D209 that carry data (boxed: `Action` holds a `WorldStart` by value).
    pub extra: Box<SceneExtra>,
    /// The scene's `e<N>` entity lines (D170).
    pub entities: Vec<String>,
    /// The scene's `p<N>` particles (D178) with the seeds of the capture's `particles.txt`.
    pub particles: Option<Box<crate::particles::scene::SceneParticles>>,
    /// `hand=<id>[:<damage>]` (D176): the item in the first person hand (id 0: the empty hand) and `swing=<progress>`, the arm's swing
    /// progress. Without it the scene draws no hand.
    pub hand: Option<SceneHand>,
}

/// One `mb<N>` line of a scene.
#[derive(Clone, Copy, Debug)]
pub struct SceneMoving {
    pub pos: (i32, i32, i32),
    pub moved_block: i32,
    pub moved_metadata: i32,
    pub facing: i32,
    pub extending: bool,
    pub source: bool,
    pub world_metadata: i32,
    pub progress: f32,
    pub last_progress: f32,
}

/// `hotbar=<id>:<count>:<damage>:<pop>,...` with `hotbarsel=<slot>`: the HUD is drawn with those stacks; `nightvision=<ticks left>`: the
/// camera's player has the night vision effect with that duration; the capture's `outline.txt` when the scene has `outlinedump=`
/// (checked, then the process exits).
#[derive(Clone, Debug, Default)]
pub struct SceneExtra {
    /// `screen=achievements` | `screen=stats:<general|blocks|items>` (A2b): the GameMenu's statistics screen open over the world.
    pub screen: Option<SceneScreen>,
    /// `stats=<id>:<amount>,...` (A2b): `Minecraft.stats.increment` before the screen opens (the statistics it shows).
    pub stats: Vec<(i32, i32)>,
    /// `toast=<index>:<age>[:hint]` (A2b): the achievement toast of that index, `age` ms old, on the pinned clock.
    pub toast: Option<(usize, i64, bool)>,
    /// `vignette=<any>` (A2b): the vignette's brightness is 0 at the start of every frame (`GameGui.vignetteBrightness` eases per frame).
    pub vignette_pin: bool,
    /// `hudstate=` (GUI-AUDIT, `hud_scene.rs`): the survival player's status bars, experience, item name and overlay message.
    pub hudstate: Option<String>,
    /// `scoreboard=` (GUI-AUDIT): objectives, scores and teams of the viewed world's scoreboard (see `hud_scene::build_scoreboard`).
    pub scoreboard: Option<String>,
    /// `plist=<max>;<name>:<ping>;...` (GUI-AUDIT): the player list with its key held.
    pub plist: Option<String>,
    pub hotbar: Option<Vec<(i32, i32, i32, i32)>>,
    pub hotbar_selected: usize,
    pub night_vision: Option<i32>,
    /// `blindness=<ticks left>` (E1): the player has Blindness with that duration (the fog closes in to 5 blocks, black).
    pub blindness: Option<i32>,
    /// `portal=<f>` (Q8): the player's `portalTime` and `lastPortalTime` (the swirl of the camera and the purple overlay).
    pub portal: Option<f32>,
    pub outline_dump: Option<String>,
    /// `crack=x:y:z:stage`: `WorldRenderer.updateBlockMiningProgress` for that block (the crack overlay of a block being broken).
    pub crack: Option<((i32, i32, i32), i32)>,
    /// `mb<N>=x y z movedBlock movedMetadata facing extending source worldMetadata progress lastProgress` (D214): a block a piston is
    /// moving, put into the loaded chunks (the oracle makes it on its client world and pins the progress).
    pub moving: Vec<SceneMoving>,
    /// `rideme=<N>` (Q9): the camera's player rides scene entity N (`startRiding`); `horsejump=<size>`: the charge of the jump bar of a
    /// player on a horse (`InputClientPlayerEntity.horseJumpSize`).
    pub ride_me: Option<u64>,
    pub horse_jump: Option<f32>,
    /// `view=<N>` (D214): `options.perspective`, 1 behind the camera's player, 2 in front of it (the player is drawn).
    pub view: i32,
    /// `inventory=<mouseX>:<mouseY>` (D214): the survival inventory is open, the mouse pinned there (GUI units).
    pub inventory: Option<(i32, i32)>,
    /// `invitems=<slot>:<id>:<count>:<damage>,...` (D22x): stacks in the player's inventory slots (0-8 the hotbar, 9-35 the main part).
    pub inv_items: Vec<(usize, i32, i32, i32)>,
    /// `invbook=<slot>:<title>[:<author>],...` (Q27 leftover): a written book's `title` (and `author`) tags on the stack in that slot.
    pub inv_books: Vec<(usize, String, Option<String>)>,
    /// `invdye=<slot>:<rgb>,...`, `invfw=<slot>:<flight>:<type>:<c1>+<c2>:<f1>+<f2>:<trail>:<flicker>,...`, `invstored=<slot>:<id>-<lvl>+<id>-<lvl>,...`
    /// (PARITY-CLIENT): the tags of a dyed leather piece, of a firework star / rocket and of an enchanted book with several stored enchantments.
    pub inv_dye: Vec<(usize, i32)>,
    pub inv_fw: Vec<(usize, String)>,
    pub inv_stored: Vec<(usize, String)>,
    /// `inveffects=<id>:<amplifier>,...` (E1, with `inventory=`): permanent status effects of the player (the list shows `**:**`).
    pub inv_effects: Vec<(i32, i32)>,
    /// `creative=<tab>` (D22x, with `inventory=`): the creative screen at that tab instead of the survival inventory.
    pub creative_tab: Option<i32>,
    /// `sim=<base>` (P18b): the camera's player is a live walking body (see [`SceneSim`]).
    pub sim: Option<SceneSim>,
    /// `enchgui=<mouseX>:<mouseY>`, `enchcosts=a:b:c`, `enchseed=<n>`, `enchitem=<id>`, `enchlevel=<n>`, `enchbook=<pageAngle>:<nextPageAngle>:<turningSpeed>:<nextTurningSpeed>`
    /// (EN): the enchanting table's screen open with these costs, seed and item in its slot, the player's level and the book's animation
    /// fields (the oracle pins them on its screen after every tick: the screen's own `Random` is unseeded).
    pub ench: Option<SceneEnch>,
    /// `anvilgui=<mouseX>:<mouseY>`, `anvilleft=<id>:<damage>[:<ench>-<level>,...]`, `anvilright=<id>:<count>[:<damage>[:<ench>-<level>,...]]`,
    /// `anvilname=<text>`, `anvillevel=<n>`, `anvilrework=1` (ENCH-6, Rust-only scenes: the original has no rework): the anvil's screen open with
    /// those inputs, the player at that level, the mouse pinned; with `anvilrework=1` the extension's quote panel and tooltips (the default
    /// Config), without it the vanilla anvil.
    pub anvil: Option<SceneAnvil>,
    /// `chestgui=<mouseX>:<mouseY>`, `chestrows=<3|6>`, `chestitems=<slot>:<id>:<count>:<damage>,...` (EXT-SORT-7, Rust-only scenes): a chest's screen open
    /// over the world with those stacks in its cells and the `invitems` in the inventory, the mouse pinned.
    pub chest: Option<SceneChest>,
    /// `signgui=<x>:<y>:<z>:<row>:<ticks>:<mouseX>:<mouseY>` (Q6): the sign editor open on the sign block entity at that place, with its
    /// `row` and `ticks` and the mouse pinned (the oracle pins the screen's fields after every tick).
    pub sign: Option<SceneSign>,
    /// `cmdgui=<ticks>:<mouseX>:<mouseY>:<command>` (S6): the command block editor open over the world with that command in its text
    /// field, the field's blink counter and the mouse pinned (the oracle makes a command block entity of its own and sets the field's counter
    /// after every tick).
    pub cmd: Option<SceneCmd>,
    /// `respacks=<mouseX>:<mouseY>` (RP1): the Resource Packs screen open over the world, the mouse pinned there.
    pub respacks: Option<(i32, i32)>,
    /// `respackselect=<N>` (RP1, not in the oracle's scenes: the original starts with the pack its options name): the running game clicks
    /// entry N of the Resource Packs screen (0 is Default) before the frame is taken.
    pub respack_select: Option<usize>,
    /// `optgui=options|controls|video|ext[:<page>]:<mouseX>:<mouseY>`: Options, Controls, Video Settings or an Extensions screen open over the world, the
    /// mouse pinned there (the oracle's SceneShot opens vanilla's three the same way; the `ext` pages are Rust-only scenes).
    pub optgui: Option<Box<(String, i32, i32)>>,
    /// `ingui=gamemenu|death|chat|sleep|lan|book` (GUI-AUDIT) with `mouse=`, `do=`, `text=`, `chatlines=`, `score=`, `hardcore=`, `book=`, `pages=`,
    /// `title=`: a screen of the game open over the world, held still (SceneShot's `InGui.java` opens the original's).
    pub ingui: Option<Box<crate::menu_scene::MenuSpec>>,
    /// `zoomheld=1` (Rust-only scenes): the zoom key counts as held in the frame (EXT-ZOOM).
    pub zoom_held: bool,
    /// `flatgui=customize|presets:<mouseX>:<mouseY>:<selected or -1>:<generator options>` (F1-FLAT2) and `flatscroll=<amount>`: the superflat
    /// Customize screen (or the Presets screen on top of it) open over the world, the mouse, the selected entry and the scroll pinned.
    pub flatgui: Option<Box<SceneFlat>>,
}

/// A scene's open superflat screen (see [`SceneExtra::flatgui`]).
#[derive(Clone, Debug, Default)]
pub struct SceneFlat {
    pub presets: bool,
    pub mouse: (i32, i32),
    pub selected: i32,
    pub options: String,
    pub scroll: f32,
}

/// A scene's open command block editor (see [`SceneExtra::cmd`]).
#[derive(Clone, Debug, Default)]
pub struct SceneCmd {
    pub ticks: i32,
    pub mouse: (i32, i32),
    pub command: String,
}

/// A scene's open sign editor (see [`SceneExtra::sign`]).
#[derive(Clone, Debug, Default)]
pub struct SceneSign {
    pub pos: (i32, i32, i32),
    pub row: i32,
    pub ticks: i32,
    pub mouse: (i32, i32),
}

/// A scene's statistics screen (see [`SceneExtra::screen`]): the achievements map, or the statistics list with that tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SceneScreen {
    Achievements,
    Stats(String),
}

/// The right input of a scene's anvil: (id, count, damage, enchantments).
pub type SceneAnvilRight = (i32, i32, i32, Vec<(i32, i32)>);

/// A scene's open anvil screen (see [`SceneExtra::anvil`]).
#[derive(Clone, Debug, Default)]
pub struct SceneAnvil {
    pub mouse: (i32, i32),
    /// (id, damage, enchantments): the right one's enchantments are the stored ones of an enchanted book.
    pub left: (i32, i32, Vec<(i32, i32)>),
    pub right: Option<SceneAnvilRight>,
    pub name: Option<String>,
    pub level: i32,
    pub rework: bool,
    pub creative: bool,
}

/// A scene's open chest screen (see [`SceneExtra::chest`]).
#[derive(Clone, Debug, Default)]
pub struct SceneChest {
    pub mouse: (i32, i32),
    /// Rows of nine (3: a chest, 6: a large chest).
    pub rows: usize,
    /// (slot, id, count, damage) of the chest's cells.
    pub items: Vec<(usize, i32, i32, i32)>,
}

/// A scene's open enchanting screen (see [`SceneExtra::ench`]).
#[derive(Clone, Debug, Default)]
pub struct SceneEnch {
    /// `enchrework=<lapis>` (ENCH-6, Rust-only scenes): the table of the extension (the default Config, an ext-capable client) with that many
    /// lapis lazuli in its lapis slot; `None` is the vanilla table.
    pub rework: Option<i32>,
    pub mouse: (i32, i32),
    pub costs: [i32; 3],
    pub seed: i64,
    pub item: i32,
    pub level: i32,
    pub book: [f32; 4],
}

/// `sim=<base>`, `simkeys=<tick>:<keys>;...` and `simfreeze=<n>` (P18b): the oracle's player is pinned (flying, at the scene's x y z) until
/// client tick `base`, then walks for real with the keys of the script (`f b l r j s`, from live tick N until the next entry) and stops
/// ticking after live tick `freeze`. The port runs the same ticks of its own on the saved chunks: `Game::run_scene_sim`.
#[derive(Clone, Debug, Default)]
pub struct SceneSim {
    pub keys: Vec<(i32, String)>,
    pub freeze: i32,
}

/// What a scene pins of the camera's player besides its position (D176): `hand=<id>[:<damage>]` (the first person hand is drawn; id 0:
/// the empty hand), `swing=<progress>`, `use=<timer>`, `hurt=<damagedTimer>:<damagedTime>:<damagedSwingDir>`, `fire=1`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SceneHand {
    /// The held item and its damage; None: no hand is drawn.
    pub item: Option<(i32, i32)>,
    /// The arm's swing progress of the frame.
    pub swing: f32,
    /// `getItemUseTimer()`: above 0 the item is in use (eating, drinking, a bow drawn, a sword raised).
    pub use_timer: i32,
    /// `damagedTimer`, `damagedTime` and `damagedSwingDir`: the tilt of the view after a hit.
    pub hurt: Option<(i32, i32, f32)>,
    /// The player burns.
    pub fire: bool,
    /// `sleep=<x>:<y>:<z>`: the player lies in the bed whose head block is there.
    pub sleep: Option<(i32, i32, i32)>,
    /// A scene entity is a fishing bobber thrown by the camera's player (`thrower=me`): `fishingBobber` is set (the cast rod sprite).
    pub cast: bool,
}

/// `SelectWorldScreen.createDeleteWorldConfirmationScreen(parent, worldName, index)`.
pub fn delete_confirm_screen(ctx: &Ctx, world_name: &str, index: i32) -> ConfirmScreen {
    let t = |k: &str| ctx.lang.translate(k);
    ConfirmScreen::new(
        t("selectWorld.deleteQuestion"),
        format!("'{world_name}' {}", t("selectWorld.deleteWarning")),
        t("selectWorld.deleteButton"),
        t("gui.cancel"),
        index,
    )
}

pub struct SelectWorldScreen {
    base: Base,
    title: String,
    saves: Vec<SaveInfo>,
    selected: i32,
    list: ListWidget,
    deleting: bool,
    /// WORLD-STAMP: the confirm screen on top asks whether to open a world a newer build saved.
    asking_newer: bool,
    /// SAVE-FIX F4: the confirm screen on top asks whether to open a world another program seems to have open.
    asking_in_use: bool,
}

/// WORLD-STAMP: the question before opening a world that a newer build saved (the extension `world-newer-warning`): the title names that build, the
/// second line is the risk and the way out. Open starts the world as before, Back returns to the list. No backup is made.
pub fn newer_world_screen(version: &str, index: i32) -> ConfirmScreen {
    let (head, tail) = newer_world_text(version);
    ConfirmScreen::new(head, tail, "Open".into(), "Back".into(), index)
}

/// SAVE-FIX F4: the question before opening a world that another program seems to have open (a second game, a server, Studio): the one that opens
/// last is the only one that saves, the other one stops saving without telling its player until it is closed. Open starts the world, Back returns.
pub fn in_use_world_screen(reason: &str, index: i32) -> ConfirmScreen {
    let (head, tail) = in_use_world_text(reason);
    ConfirmScreen::new(head, tail, "Open anyway".into(), "Back".into(), index)
}

/// The two lines of [`in_use_world_screen`].
pub fn in_use_world_text(reason: &str) -> (String, String) {
    (
        "This world seems to be open in another program.".into(),
        format!("({reason}.) If you open it here, the other one stops saving its changes. Close it there first."),
    )
}

/// The two lines of [`newer_world_screen`].
fn newer_world_text(version: &str) -> (String, String) {
    let text = mc_update::build_stamp::warning_text(version);
    let (head, tail) = text.split_once(". ").map(|(a, b)| (format!("{a}."), b.to_string())).unwrap_or((text.clone(), String::new()));
    (head, format!("{tail} Back it up first."))
}

/// The version of the build that saved the world in `dir` when it is newer than this one and the question is on (the setting `world-newer-warning`).
fn newer_world_version(dir: &Path, enabled: bool) -> Option<String> {
    match mc_server::world_stamp::newer_world_check(dir, enabled) {
        mc_update::build_stamp::WorldCheck::Newer { version, .. } => Some(version),
        mc_update::build_stamp::WorldCheck::Fine => None,
    }
}

impl SelectWorldScreen {
    pub fn new() -> Self {
        Self {
            base: Base::default(),
            title: "Select world".into(),
            saves: Vec::new(),
            selected: -1,
            list: ListWidget::new(0, 0, 0, 0, 36),
            deleting: false,
            asking_newer: false,
            asking_in_use: false,
        }
    }

    fn world_name(&self, ctx: &Ctx, i: usize) -> String {
        let n = &self.saves[i].name;
        if n.is_empty() {
            format!("{} {}", ctx.lang.translate("selectWorld.world"), i + 1)
        } else {
            n.clone()
        }
    }

    fn start(&self, i: usize) -> Action {
        let s = &self.saves[i];
        Action::StartWorld(WorldStart::Load { folder: s.folder.clone(), name: s.name.clone() })
    }

    /// Opens the world, or asks first when another program seems to have it open (SAVE-FIX F4: data safety, no setting) or a newer build saved it
    /// (WORLD-STAMP; the setting off never asks).
    fn select(&mut self, ctx: &Ctx, i: usize) -> Action {
        let dir = saves_dir(ctx).join(&self.saves[i].folder);
        if let Some(reason) = mc_core::worldgen_upgrade::world_in_use(&dir, std::time::SystemTime::now()) {
            self.asking_in_use = true;
            return Action::Open(Box::new(in_use_world_screen(&reason, i as i32)));
        }
        self.select_checked(ctx, i)
    }

    /// [`SelectWorldScreen::select`] after the in-use question.
    fn select_checked(&mut self, ctx: &Ctx, i: usize) -> Action {
        let dir = saves_dir(ctx).join(&self.saves[i].folder);
        match newer_world_version(&dir, crate::ext_options::current().world_newer_warning) {
            Some(version) => {
                self.asking_newer = true;
                Action::Open(Box::new(newer_world_screen(&version, i as i32)))
            }
            None => self.start(i),
        }
    }

    fn set_selected(&mut self, i: i32) {
        self.selected = i;
        let valid = i >= 0 && (i as usize) < self.saves.len();
        for id in [1, 2, 6, 7] {
            self.base.button(id).active = valid;
        }
    }
}

impl Screen for SelectWorldScreen {
    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        self.title = ctx.lang.translate("selectWorld.title");
        let saves = saves_dir(ctx);
        let _ = std::fs::create_dir_all(&saves);
        // (`getAll()` throws when the saves folder is no readable directory: `openScreen(new FatalErrorScreen("Unable to load words", message))`)
        if std::fs::read_dir(&saves).is_err() {
            ctx.pending = Some(Action::Replace(Box::new(crate::screen::FatalErrorScreen::new(
                "Unable to load words",
                "Unable to read or access folder where game worlds are saved!",
            ))));
        }
        self.saves = list_saves(&saves);
        self.selected = -1;
        self.list = ListWidget::new(width, height, 32, height - 64, 36);
        let t = |k: &str| ctx.lang.translate(k);
        let (w2, h) = (width / 2, height);
        self.base.buttons.push(Button::sized(1, w2 - 154, h - 52, 150, 20, &t("selectWorld.select")));
        self.base.buttons.push(Button::sized(3, w2 + 4, h - 52, 150, 20, &t("selectWorld.create")));
        self.base.buttons.push(Button::sized(6, w2 - 154, h - 28, 72, 20, &t("selectWorld.rename")));
        self.base.buttons.push(Button::sized(2, w2 - 76, h - 28, 72, 20, &t("selectWorld.delete")));
        self.base.buttons.push(Button::sized(7, w2 + 4, h - 28, 72, 20, &t("selectWorld.recreate")));
        self.base.buttons.push(Button::sized(0, w2 + 82, h - 28, 72, 20, &t("gui.cancel")));
        for id in [1, 2, 6, 7] {
            self.base.button(id).active = false;
        }
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let n = self.saves.len();
        render_background(ctx, self.base.width, self.base.height);
        if let Some((i, double)) = self.list.input(ctx, mouse_x, mouse_y, n, n as i32 * 36) {
            self.set_selected(i as i32);
            if double {
                ctx.pending = Some(self.select(ctx, i));
            }
        }
        let t = |k: &str| ctx.lang.translate(k);
        let world_text = t("selectWorld.world");
        let conversion = t("selectWorld.conversion");
        let modes = [t("gameMode.survival"), t("gameMode.creative"), t("gameMode.adventure")];
        let hardcore = t("gameMode.hardcore");
        let cheats = t("selectWorld.cheats");
        let saves = self.saves.clone();
        let selected = if self.selected >= 0 { Some(self.selected as usize) } else { None };
        self.list.draw(ctx, n, n as i32 * 36, selected, &mut |ctx, i, x, y, _h| {
            let s = &saves[i];
            let name = if s.name.is_empty() { format!("{world_text} {}", i + 1) } else { s.name.clone() };
            let info = format!("{} ({})", s.folder, crate::time::format_date(s.last_played));
            let mode = if s.requires_conversion {
                format!("{conversion} ")
            } else {
                // GameMode.byId: unknown ids are survival
                let mut m = modes[if (0..3).contains(&s.game_type) { s.game_type as usize } else { 0 }].clone();
                if s.hardcore {
                    m = format!("\u{a7}4{hardcore}\u{a7}r");
                }
                if s.cheats {
                    m = format!("{m}, {cheats}");
                }
                m
            };
            gui::draw_string(ctx, &name, x + 2, y + 1, 16777215);
            gui::draw_string(ctx, &info, x + 2, y + 12, 8421504);
            gui::draw_string(ctx, &mode, x + 2, y + 12 + 10, 8421504);
        });
        gui::draw_centered_string(ctx, &self.title.clone(), self.base.width / 2, 20, 16777215);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            let sel = self.selected;
            match id {
                2 => {
                    let name = self.world_name(ctx, sel as usize);
                    self.deleting = true;
                    return Action::Open(Box::new(delete_confirm_screen(ctx, &name, sel)));
                }
                1 => return self.select(ctx, sel as usize),
                3 => return Action::Open(Box::new(CreateWorldScreen::new(ctx))),
                6 => return Action::Open(Box::new(EditWorldScreen::new(self.saves[sel as usize].folder.clone()))),
                0 => return Action::Back,
                7 => {
                    let mut screen = CreateWorldScreen::new(ctx);
                    if let Some(d) = read_level(&saves_dir(ctx), &self.saves[sel as usize].folder) {
                        screen.copy_world(ctx, &d);
                    }
                    return Action::Open(Box::new(screen));
                }
                _ => {}
            }
        }
        Action::None
    }

    fn confirm_result(&mut self, ctx: &mut Ctx, result: bool, id: i32) -> Action {
        if self.asking_in_use {
            self.asking_in_use = false;
            return if result && id >= 0 && (id as usize) < self.saves.len() { self.select_checked(ctx, id as usize) } else { Action::None };
        }
        if self.asking_newer {
            self.asking_newer = false;
            return if result && id >= 0 && (id as usize) < self.saves.len() { self.start(id as usize) } else { Action::None };
        }
        if self.deleting {
            self.deleting = false;
            if result {
                let dir = saves_dir(ctx).join(&self.saves[id as usize].folder);
                if let Err(e) = std::fs::remove_dir_all(&dir) {
                    eprintln!("[client] could not delete {}: {e}", dir.display());
                }
            }
        }
        Action::None
    }
}

pub struct CreateWorldScreen {
    base: Base,
    name_field: TextField,
    seed_field: TextField,
    save_name: String,
    game_mode: &'static str,
    structures: bool,
    allow_commands: bool,
    cheats_enabled: bool,
    bonus_chest: bool,
    hardcore: bool,
    creating: bool,
    more_options: bool,
    mode_line1: String,
    mode_line2: String,
    seed: String,
    world_name: String,
    generator: usize,
    /// The extension `worldgen`: the index of the chosen preset in `mc_core::worldgen_ext::PRESETS` (the button is there only with the extension on).
    worldgen_preset: usize,
    /// WG-F5: the `.mcwg` packs in the game folder's `worldgen-packs/`, offered after the built-in presets (index `PRESETS.len() + n`).
    worldgen_packs: Vec<mc_core::worldgen_ext::PackPreset>,
    /// NEWWORLD-DEEP-TALL: "Deep and Tall: ON" (More World Options, with the extension `world_gen` on; off unless chosen).
    deep_tall: bool,
    /// ST-3: the library packs picked on the Content Packs screen.
    content_packs: crate::content_screen::SharedPacks,
    /// `generatorOptions` (the superflat preset; kept by Re-Create, reset when the type changes), shared with the Customize screen.
    generator_options: crate::flat_screens::SharedOptions,
}

/// `WorldGeneratorType.BY_ID` names (index = id) and visibility.
const GENERATORS: [Option<(&str, bool)>; 16] = [
    Some(("default", true)),
    Some(("flat", true)),
    Some(("largeBiomes", true)),
    None,
    None,
    None,
    None,
    None,
    Some(("default_1_1", false)),
    None,
    None,
    None,
    None,
    None,
    None,
    None,
];

impl CreateWorldScreen {
    pub fn new(ctx: &Ctx) -> Self {
        Self {
            base: Base::default(),
            name_field: TextField::new(0, 0, 0, 0),
            seed_field: TextField::new(0, 0, 0, 0),
            save_name: String::new(),
            game_mode: "survival",
            structures: true,
            allow_commands: false,
            cheats_enabled: false,
            bonus_chest: false,
            hardcore: false,
            creating: false,
            more_options: false,
            mode_line1: String::new(),
            mode_line2: String::new(),
            seed: String::new(),
            world_name: ctx.lang.translate("selectWorld.newWorld"),
            generator: 0,
            worldgen_preset: 0,
            // (only looked up with the extension on: with it off the folder is not even read)
            worldgen_packs: if crate::ext_options::current().world_gen { mc_core::worldgen_ext::pack_presets(&ctx.game_dir) } else { Vec::new() },
            deep_tall: false,
            content_packs: Default::default(),
            generator_options: Default::default(),
        }
    }

    /// The id and the button title of the chosen world gen preset: a built-in one, then the packs.
    fn worldgen_choice(&self) -> (String, String) {
        let presets = &mc_core::worldgen_ext::PRESETS;
        match self.worldgen_preset.checked_sub(presets.len()).and_then(|n| self.worldgen_packs.get(n)) {
            Some(pack) => {
                let title: String = pack.title.chars().take(16).collect();
                (pack.id.clone(), if pack.title.chars().count() > 16 { format!("{title}...") } else { title })
            }
            None => {
                let p = &presets[self.worldgen_preset.min(presets.len() - 1)];
                (p.id.to_string(), p.title.to_string())
            }
        }
    }

    /// Whether the world gen preset button is offered: the extension is on and the type has a layered generator.
    fn worldgen_offered(&self) -> bool {
        crate::ext_options::current().world_gen && self.generator != 1
    }

    /// `copyWorld(data)` (Re-Create).
    pub fn copy_world(&mut self, ctx: &Ctx, d: &LevelData) {
        let name = d.level_name.to_string_lossy();
        self.world_name = ctx.lang.translate_format("selectWorld.newWorld.copyOf", &[&name]);
        self.seed = d.seed.to_string();
        // WorldData: without a generatorName tag the type stays DEFAULT; with one, WorldGeneratorType.byKey
        // (case-insensitive; unknown keys are DEFAULT), then getTypeForVersion
        let mut id = 0;
        if let Some(gen) = d.generator_name.as_ref().map(|g| g.to_string_lossy()) {
            id = GENERATORS.iter().position(|g| g.is_some_and(|(n, _)| n.eq_ignore_ascii_case(&gen))).unwrap_or(0);
            if id == 0 && d.generator_version == 0 {
                id = 8;
            }
        }
        self.generator = id;
        *self.generator_options.borrow_mut() = d.generator_options.as_ref().map(|g| g.to_string_lossy()).unwrap_or_default();
        self.structures = d.map_features;
        self.allow_commands = d.allow_commands;
        if d.hardcore {
            self.game_mode = "hardcore";
        } else if d.game_type == 1 {
            self.game_mode = "creative";
        } else if d.game_type == 0 || !(0..3).contains(&d.game_type) {
            self.game_mode = "survival";
        }
    }

    fn update_save_name(&mut self, ctx: &Ctx) {
        let mut s = java_trim(&self.name_field.text()).to_string();
        for c in ['/', '\n', '\r', '\t', '\0', '\u{c}', '`', '?', '*', '\\', '<', '>', '|', '"', ':'] {
            s = s.replace(c, "_");
        }
        if s.is_empty() {
            s = "World".into();
        }
        self.save_name = world_save_name(&saves_dir(ctx), &s);
    }

    fn update_labels(&mut self, ctx: &Ctx) {
        let t = |k: &str| ctx.lang.translate(k);
        let on_off = |b: bool| t(if b { "options.on" } else { "options.off" });
        let m = self.game_mode;
        self.base.button(2).message = format!("{} {}", t("selectWorld.gameMode"), t(&format!("selectWorld.gameMode.{m}")));
        self.mode_line1 = t(&format!("selectWorld.gameMode.{m}.line1"));
        self.mode_line2 = t(&format!("selectWorld.gameMode.{m}.line2"));
        self.base.button(4).message = format!("{} {}", t("selectWorld.mapFeatures"), on_off(self.structures));
        self.base.button(7).message = format!("{} {}", t("selectWorld.bonusItems"), on_off(self.bonus_chest && !self.hardcore));
        let gen = GENERATORS[self.generator].map_or("default", |g| g.0);
        self.base.button(5).message = format!("{} {}", t("selectWorld.mapType"), t(&format!("generator.{gen}")));
        self.base.button(6).message =
            format!("{} {}", t("selectWorld.allowCommands"), on_off(self.allow_commands && !self.hardcore));
        self.base.button(9).message = format!("World Gen: {}", self.worldgen_choice().1);
        self.base.button(11).message = format!("Deep and Tall: {}", on_off(self.deep_tall));
        let n = self.content_packs.borrow().len();
        self.base.button(10).message = if n == 0 { "Content Packs...".to_string() } else { format!("Content Packs: {n}") };
    }

    fn set_more_options(&mut self, ctx: &Ctx, open: bool) {
        self.more_options = open;
        self.base.button(2).visible = !open;
        for id in [4, 7, 5, 6] {
            self.base.button(id).visible = open;
        }
        self.base.button(8).visible = open && self.generator == 1;
        self.base.button(9).visible = open && self.worldgen_offered();
        // (NEWWORLD-DEEP-TALL: with the World Gen row on screen, that row and the one under it sit 2 px lower so Deep and Tall fits beside
        // World Gen; the information line under the lower row follows)
        let offered = self.worldgen_offered();
        self.base.button(11).visible = open && offered;
        let lower = if offered { 2 } else { 0 };
        self.base.button(9).y = 120 + if offered { 12 } else { 0 };
        for id in [6, 7] {
            self.base.button(id).y = 151 + lower;
        }
        self.base.button(10).visible = !open && crate::ext_options::current().content_packs;
        self.base.button(3).message = ctx.lang.translate(if open { "gui.done" } else { "selectWorld.moreWorldOptions" });
    }

    fn button_clicked(&mut self, ctx: &mut Ctx, id: i32) -> Action {
        if !self.base.button(id).active {
            return Action::None;
        }
        match id {
            1 => return Action::Back,
            0 => {
                if self.creating {
                    return Action::None;
                }
                self.creating = true;
                let mut seed = mc_jvm::JavaRandom::new(crate::clock_seed()).next_long();
                let text = self.seed_field.text();
                if !text.is_empty() {
                    match text.parse::<i64>() {
                        Ok(v) if v != 0 => seed = v,
                        Ok(_) => {}
                        Err(_) => seed = java_hash(&text) as i64,
                    }
                }
                return Action::StartWorld(WorldStart::Create(CreateSettings {
                    folder: self.save_name.clone(),
                    name: java_trim(&self.name_field.text()).to_string(),
                    seed,
                    game_type: if self.game_mode == "creative" { 1 } else { 0 },
                    hardcore: self.hardcore,
                    structures: self.structures,
                    allow_commands: self.allow_commands && !self.hardcore,
                    bonus_chest: self.bonus_chest && !self.hardcore,
                    generator: self.generator as i32,
                    generator_options: self.generator_options.borrow().clone(),
                    worldgen_preset: self.worldgen_offered().then(|| self.worldgen_choice().0),
                    content_packs: if crate::ext_options::current().content_packs && self.generator != 1 { self.content_packs.borrow().clone() } else { Vec::new() },
                    deep_tall: self.deep_tall && self.worldgen_offered(),
                }));
            }
            3 => {
                let open = !self.more_options;
                self.set_more_options(ctx, open);
            }
            2 => {
                if self.game_mode == "survival" {
                    if !self.cheats_enabled {
                        self.allow_commands = false;
                    }
                    self.game_mode = "hardcore";
                    self.hardcore = true;
                    self.base.button(6).active = false;
                    self.base.button(7).active = false;
                } else if self.game_mode == "hardcore" {
                    if !self.cheats_enabled {
                        self.allow_commands = true;
                    }
                    self.game_mode = "creative";
                    self.hardcore = false;
                    self.base.button(6).active = true;
                    self.base.button(7).active = true;
                } else {
                    if !self.cheats_enabled {
                        self.allow_commands = false;
                    }
                    self.game_mode = "survival";
                    self.base.button(6).active = true;
                    self.base.button(7).active = true;
                    self.hardcore = false;
                }
                self.update_labels(ctx);
            }
            4 => {
                self.structures = !self.structures;
                self.update_labels(ctx);
            }
            7 => {
                self.bonus_chest = !self.bonus_chest;
                self.update_labels(ctx);
            }
            11 => {
                self.deep_tall = !self.deep_tall;
                self.update_labels(ctx);
            }
            5 => {
                loop {
                    self.generator += 1;
                    if self.generator >= GENERATORS.len() {
                        self.generator = 0;
                    }
                    if GENERATORS[self.generator].is_some_and(|g| g.1) {
                        break;
                    }
                }
                self.generator_options.borrow_mut().clear();
                self.update_labels(ctx);
                let open = self.more_options;
                self.set_more_options(ctx, open);
            }
            6 => {
                self.cheats_enabled = true;
                self.allow_commands = !self.allow_commands;
                self.update_labels(ctx);
            }
            9 => {
                self.worldgen_preset = (self.worldgen_preset + 1) % (mc_core::worldgen_ext::PRESETS.len() + self.worldgen_packs.len());
                self.update_labels(ctx);
            }
            10 => {
                return Action::Open(Box::new(crate::content_screen::ContentPacksScreen::new(ctx, crate::content_screen::Target::Pending(self.content_packs.clone()))));
            }
            8 => {
                return Action::Open(Box::new(crate::flat_screens::CustomizeFlatWorldScreen::new(self.generator_options.clone())));
            }
            _ => {}
        }
        Action::None
    }
}

impl Screen for CreateWorldScreen {
    fn repeat_events(&self) -> bool {
        true
    }

    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let t = |k: &str| ctx.lang.translate(k);
        let w2 = width / 2;
        self.base.buttons.push(Button::sized(0, w2 - 155, height - 28, 150, 20, &t("selectWorld.create")));
        self.base.buttons.push(Button::sized(1, w2 + 5, height - 28, 150, 20, &t("gui.cancel")));
        self.base.buttons.push(Button::sized(2, w2 - 75, 115, 150, 20, &t("selectWorld.gameMode")));
        self.base.buttons.push(Button::sized(3, w2 - 75, 187, 150, 20, &t("selectWorld.moreWorldOptions")));
        let hidden = |id, x, y, key: &str| {
            let mut b = Button::sized(id, x, y, 150, 20, &t(key));
            b.visible = false;
            b
        };
        let b4 = hidden(4, w2 - 155, 100, "selectWorld.mapFeatures");
        let b7 = hidden(7, w2 + 5, 151, "selectWorld.bonusItems");
        let b5 = hidden(5, w2 + 5, 100, "selectWorld.mapType");
        let b6 = hidden(6, w2 - 155, 151, "selectWorld.allowCommands");
        let b8 = hidden(8, w2 + 5, 120, "selectWorld.customizeType");
        // (the extension `worldgen`: the preset of the world's own generator config; shown in More World Options with the extension on)
        let mut b9 = Button::sized(9, w2 + 5, 120, 150, 20, "World Gen");
        b9.visible = false;
        // (the extension `content-packs`: the packs of the new world; on the first page, between the game mode and More World Options)
        let mut b10 = Button::sized(10, w2 - 75, 163, 150, 20, "Content Packs...");
        b10.visible = false;
        // (NEWWORLD-DEEP-TALL: left of World Gen, in More World Options with the extension `world_gen` on)
        let mut b11 = Button::sized(11, w2 - 155, 132, 150, 20, "Deep and Tall");
        b11.visible = false;
        self.base.buttons.extend([b4, b7, b5, b6, b8, b9, b10, b11]);
        self.name_field = TextField::new(w2 - 100, 60, 200, 20);
        self.name_field.set_focused(true);
        self.name_field.set_text(&ctx.font, &self.world_name.clone());
        self.seed_field = TextField::new(w2 - 100, 60, 200, 20);
        self.seed_field.set_text(&ctx.font, &self.seed.clone());
        let open = self.more_options;
        self.set_more_options(ctx, open);
        self.update_save_name(ctx);
        self.update_labels(ctx);
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.name_field.tick();
        self.seed_field.tick();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let (w, h) = (self.base.width, self.base.height);
        render_background(ctx, w, h);
        let t = |k: &str| ctx.lang.translate(k);
        let (title, seed, seed_info, features, commands, name, folder) = (
            t("selectWorld.create"),
            t("selectWorld.enterSeed"),
            t("selectWorld.seedInfo"),
            t("selectWorld.mapFeatures.info"),
            t("selectWorld.allowCommands.info"),
            t("selectWorld.enterName"),
            t("selectWorld.resultFolder"),
        );
        gui::draw_centered_string(ctx, &title, w / 2, 20, 16777215);
        if self.more_options {
            gui::draw_string(ctx, &seed, w / 2 - 100, 47, 10526880);
            gui::draw_string(ctx, &seed_info, w / 2 - 100, 85, 10526880);
            gui::draw_string(ctx, &features, w / 2 - 150, 122, 10526880);
            gui::draw_string(ctx, &commands, w / 2 - 150, if self.worldgen_offered() { 174 } else { 172 }, 10526880);
            self.seed_field.render(ctx);
        } else {
            gui::draw_string(ctx, &name, w / 2 - 100, 47, 10526880);
            gui::draw_string(ctx, &format!("{folder} {}", self.save_name), w / 2 - 100, 85, 10526880);
            self.name_field.render(ctx);
            gui::draw_string(ctx, &self.mode_line1.clone(), w / 2 - 100, 137, 10526880);
            gui::draw_string(ctx, &self.mode_line2.clone(), w / 2 - 100, 149, 10526880);
        }
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        let mut action = Action::None;
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            action = self.button_clicked(ctx, id);
            if !matches!(action, Action::None) {
                return action;
            }
        }
        if self.more_options {
            self.seed_field.mouse_clicked(ctx, mouse_x, mouse_y, button);
        } else {
            self.name_field.mouse_clicked(ctx, mouse_x, mouse_y, button);
        }
        action
    }

    /// No Escape: the override never calls `super.keyPressed`.
    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        if self.name_field.is_focused() && !self.more_options {
            self.name_field.key_pressed(ctx, chr, key);
            self.world_name = self.name_field.text();
        } else if self.seed_field.is_focused() && self.more_options {
            self.seed_field.key_pressed(ctx, chr, key);
            self.seed = self.seed_field.text();
        }
        let mut action = Action::None;
        if key == crate::keys::RETURN || key == crate::keys::NUMPADENTER {
            action = self.button_clicked(ctx, 0);
        }
        self.base.button(0).active = !self.name_field.text().is_empty();
        self.update_save_name(ctx);
        action
    }
}

pub struct EditWorldScreen {
    base: Base,
    folder: String,
    field: TextField,
}

impl EditWorldScreen {
    pub fn new(folder: String) -> Self {
        Self { base: Base::default(), folder, field: TextField::new(0, 0, 0, 0) }
    }

    fn button_clicked(&mut self, ctx: &mut Ctx, id: i32) -> Action {
        if !self.base.button(id).active {
            return Action::None;
        }
        match id {
            1 => Action::Back,
            0 => {
                rename(&saves_dir(ctx), &self.folder, java_trim(&self.field.text()));
                Action::Back
            }
            // (WG-UPG: the one-way upgrade of an old world to the deep & tall range)
            2 => Action::Open(Box::new(crate::upgrade_world_screen::UpgradeWorldScreen::new(saves_dir(ctx).join(&self.folder)))),
            // (WG-QUICK: custom world gen at the world's own height, backup first)
            3 => Action::Open(Box::new(crate::upgrade_world_screen::UpgradeWorldScreen::with_mode(saves_dir(ctx).join(&self.folder), crate::upgrade_world_screen::Mode::Enable))),
            // (ST-3: the world's content packs, changed at once with a backup)
            4 => Action::Open(Box::new(crate::content_screen::ContentPacksScreen::new(ctx, crate::content_screen::Target::World(saves_dir(ctx).join(&self.folder))))),
            _ => Action::None,
        }
    }
}

impl Screen for EditWorldScreen {
    fn repeat_events(&self) -> bool {
        true
    }

    fn init(&mut self, ctx: &mut Ctx, width: i32, height: i32) {
        self.base.set_size(width, height);
        let t = |k: &str| ctx.lang.translate(k);
        self.base.buttons.push(Button::new(0, width / 2 - 100, height / 4 + 96 + 12, &t("selectWorld.renameButton")));
        self.base.buttons.push(Button::new(1, width / 2 - 100, height / 4 + 120 + 12, &t("gui.cancel")));
        // (ST-3: the extension `content-packs`)
        if crate::ext_options::current().content_packs {
            let dir = saves_dir(ctx).join(&self.folder);
            let mut b = Button::new(4, width / 2 - 100, height / 4 + 24 + 12, "Content packs...");
            b.active = mc_core::worldgen_upgrade::world_in_use(&dir, std::time::SystemTime::now()).is_none();
            self.base.buttons.push(b);
        }
        // (WG-UPG: only with the world gen extension on, and for a world that can be upgraded; inactive while the world is open elsewhere)
        if crate::ext_options::current().world_gen {
            let dir = saves_dir(ctx).join(&self.folder);
            let bounds = mc_core::worldgen_ext::WorldBounds::TALL;
            if mc_core::worldgen_upgrade::check_enable(&dir, true).is_ok() {
                let mut b = Button::new(3, width / 2 - 100, height / 4 + 48 + 12, "Enable custom world gen...");
                b.active = mc_core::worldgen_upgrade::check_enable(&dir, false).is_ok();
                self.base.buttons.push(b);
            }
            if mc_core::worldgen_upgrade::check(&dir, bounds, true).is_ok() {
                let mut b = Button::new(2, width / 2 - 100, height / 4 + 72 + 12, "Upgrade to deep & tall world...");
                b.active = mc_core::worldgen_upgrade::check(&dir, bounds, false).is_ok();
                self.base.buttons.push(b);
            }
        }
        let name = read_level(&saves_dir(ctx), &self.folder).map(|d| d.level_name.to_string_lossy()).unwrap_or_default();
        self.field = TextField::new(width / 2 - 100, 60, 200, 20);
        self.field.set_focused(true);
        self.field.set_text(&ctx.font, &name);
    }

    fn tick(&mut self, _ctx: &mut Ctx) {
        self.field.tick();
    }

    fn render(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, _delta: f32) {
        let w = self.base.width;
        render_background(ctx, w, self.base.height);
        gui::draw_centered_string(ctx, &ctx.lang.translate("selectWorld.renameTitle"), w / 2, 20, 16777215);
        gui::draw_string(ctx, &ctx.lang.translate("selectWorld.enterName"), w / 2 - 100, 47, 10526880);
        self.field.render(ctx);
        self.base.render_buttons(ctx, mouse_x, mouse_y);
    }

    fn mouse_clicked(&mut self, ctx: &mut Ctx, mouse_x: i32, mouse_y: i32, button: i32) -> Action {
        for id in self.base.clicked(ctx, mouse_x, mouse_y, button) {
            let a = self.button_clicked(ctx, id);
            if !matches!(a, Action::None) {
                return a;
            }
        }
        self.field.mouse_clicked(ctx, mouse_x, mouse_y, button);
        Action::None
    }

    fn key_pressed(&mut self, ctx: &mut Ctx, chr: char, key: i32) -> Action {
        self.field.key_pressed(ctx, chr, key);
        self.base.button(0).active = !java_trim(&self.field.text()).is_empty();
        if key == crate::keys::RETURN || key == crate::keys::NUMPADENTER {
            return self.button_clicked(ctx, 0);
        }
        Action::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_names() {
        let dir = std::env::temp_dir().join(format!("mcr-saves-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(world_save_name(&dir, "New World"), "New World");
        assert_eq!(world_save_name(&dir, "a.b/c\"d"), "a_b_c_d");
        assert_eq!(world_save_name(&dir, "con"), "_con_");
        assert_eq!(java_hash("hello"), 99162322);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A world folder whose level.dat carries the stamp `version`.
    fn stamped_world(tag: &str, version: &str) -> PathBuf {
        use mc_core::nbt::{self, Nbt, NamedCompound, NbtCompound};
        let dir = std::env::temp_dir().join(format!("mcr-newer-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut data = NbtCompound::new();
        mc_core::level::put_build_stamp(&mut data, version, "abcd1234");
        let mut root = NbtCompound::new();
        root.put("Data", Nbt::Compound(data));
        let raw = nbt::write(&NamedCompound { name: mc_jvm::JString::new(), compound: root }).unwrap();
        std::fs::write(dir.join("level.dat"), mc_core::compression::gzip_compress(&raw)).unwrap();
        dir
    }

    /// WORLD-STAMP: the world list asks only for a world a newer build saved, and only with the setting on.
    #[test]
    fn a_newer_world_is_asked_about_and_other_worlds_open_silently() {
        let newer = stamped_world("newer", "999.0.0");
        let same = stamped_world("same", mc_update::build_stamp::VERSION);
        let old = stamped_world("old", "0.0.1");
        assert_eq!(newer_world_version(&newer, true).as_deref(), Some("999.0.0"));
        assert_eq!(newer_world_version(&newer, false), None, "the setting off");
        assert_eq!(newer_world_version(&same, true), None);
        assert_eq!(newer_world_version(&old, true), None);
        let missing = std::env::temp_dir().join(format!("mcr-newer-missing-{}", std::process::id()));
        assert_eq!(newer_world_version(&missing, true), None, "a folder without level.dat");
        for d in [newer, same, old] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    /// SAVE-FIX F4: a world whose lock is fresh (another program has it open) is asked about; a released or absent lock is not.
    #[test]
    fn a_world_open_in_another_program_is_asked_about() {
        let dir = std::env::temp_dir().join(format!("mcr-inuse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = std::time::SystemTime::now();
        assert!(mc_core::worldgen_upgrade::world_in_use(&dir, now).is_none(), "no lock: opens silently");
        mc_core::worldgen_upgrade::touch_session_lock(&dir);
        let reason = mc_core::worldgen_upgrade::world_in_use(&dir, now).expect("a fresh lock is in use");
        let (head, tail) = in_use_world_text(&reason);
        assert!(head.contains("open in another program") && tail.contains("stops saving"), "{head} / {tail}");
        mc_core::worldgen_upgrade::release_session_lock(&dir);
        assert!(mc_core::worldgen_upgrade::world_in_use(&dir, now).is_none(), "released at a clean close: opens silently");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_question_names_the_build_the_risk_and_the_backup() {
        let (head, tail) = newer_world_text("0.7.12");
        assert_eq!(head, "This world was last played in a newer version (0.7.12).");
        assert_eq!(tail, "Opening it in this version may damage it. Back it up first.");
    }
}
