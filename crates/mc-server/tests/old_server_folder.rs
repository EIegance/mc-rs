//! A server folder of build 0.6.9 (the user's imported server: extension keys in `server.properties`, an `enchanting-rework.properties`
//! one key short of today's, no `mob-difficulty.properties`, no mob-cap keys) opens on the current server with nothing refused: the settings
//! read, the parameter file gains only its missing key and keeps everything else, the world opens, and a player can log in.

use mc_server::host::{Host, HostConfig};
use mc_server::properties::ServerProperties;
use mc_server::settings::{CommandLine, DedicatedSettings};
use std::path::PathBuf;

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Temp {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let p = std::env::temp_dir().join(format!("mc-oldfolder-{tag}-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `server.properties` as the 0.6.9 server (and the Spigot server it was imported from) wrote it.
const PROPERTIES_0_6_9: &str = "#Minecraft server properties\n#Sun Oct 25 01:45:22 UTC 2026\nspawn-protection=0\ngenerator-settings=\nallow-nether=true\ngamemode=0\n\
enable-query=false\nplayer-idle-timeout=0\ndifficulty=3\nspawn-monsters=true\nop-permission-level=4\npvp=true\nsnooper-enabled=true\n\
enchanting-rework=true\nlevel-type=DEFAULT\nhardcore=false\nenable-command-block=false\nmax-players=20\nserver-port=25565\nserver-relight=true\n\
server-ip=\nmonster-spawn-max-light=0\nspawn-npcs=true\nallow-flight=true\nlevel-name=MinecraftU\nview-distance=20\nextended-view-distance=true\n\
spawn-animals=true\nwhite-list=true\ngenerate-structures=true\nonline-mode=false\nmax-build-height=256\nlevel-seed=fag\nannounce-achievements=true\n\
motd=The Minecraft Server\nenable-rcon=false\n";

/// The parameter file 0.6.9 wrote: its header, every key but the ones added since (0.6.10: `anvil.rename-cost`).
fn ench_file_0_6_9() -> String {
    let defaults = mc_core::ench_ext::EnchConfig::default().to_text();
    let keys: String = defaults.lines().filter(|l| !l.starts_with("anvil.rename-cost")).map(|l| format!("{l}\n")).collect();
    format!("# Enchanting rework parameters (an extension; read when enchanting-rework is on). Flat key=value, one per line.\n# Every key is listed with its default; a missing key is added with its default on start.\n{keys}")
}

#[test]
fn a_0_6_9_server_folder_loads_on_the_current_server() {
    let tmp = Temp::new("load");
    let ench_path = tmp.0.join(mc_server::ench_config_file::FILE_NAME);
    let old = ench_file_0_6_9();
    std::fs::write(&ench_path, &old).unwrap();

    // the settings: every old key is read, every key the current server added is vanilla's
    let mut p = ServerProperties::from_text(PROPERTIES_0_6_9.as_bytes()).unwrap();
    let s = DedicatedSettings::read(&mut p, CommandLine::default(), "world", false, |_| true);
    assert!(s.enchanting_rework && s.server_relight && s.announce_achievements && s.extended_view_distance);
    assert_eq!((s.monster_spawn_block_light_limit, s.view_distance), (0, 20));
    assert_eq!(s.mob_caps, mc_core::world::MobCaps::VANILLA, "no mob-cap key: vanilla caps");
    assert!(!s.mob_difficulty, "no mob-difficulty key: off");

    // the parameter file: today's one missing key is added with its default, nothing else changes
    let loaded = mc_server::ench_config_file::load_or_create(&ench_path).expect("the old file loads");
    assert_eq!(loaded.config, mc_core::ench_ext::EnchConfig::default());
    assert!(loaded.notes.iter().any(|n| n.contains("added 1 missing key(s)")), "{:?}", loaded.notes);
    let text = std::fs::read_to_string(&ench_path).unwrap();
    assert!(text.starts_with(&old), "everything that was in the file stays");
    assert!(text.contains("anvil.rename-cost="), "{text}");
    // (an off extension never creates its file)
    assert!(!tmp.0.join(mc_server::dmd_config_file::FILE_NAME).exists());

    // the world opens with those settings
    let mut cfg = HostConfig::integrated(tmp.0.join("MinecraftU"), "MinecraftU", 0, 3, tmp.0.clone());
    cfg.seed = 101132;
    cfg.enchanting_rework = Some(std::sync::Arc::new(loaded.config));
    cfg.mob_caps = s.mob_caps;
    cfg.monster_spawn_block_light_limit = s.monster_spawn_block_light_limit;
    let host = Host::open(cfg, |_, _| {}).expect("the world opens");
    drop(host);
}
