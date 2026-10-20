//! `mc_serve` start-up with `server.properties` (S4): `online-mode=true` is refused (offline accounts only, hard rule 4), the keys that used
//! to be refused (`spawn-npcs=false`, `texture-pack`, `force-gamemode`, `player-idle-timeout`, `allow-nether=false`, `max-build-height`,
//! `hardcore=true`, `gamemode=-1`) start the server, the query listener and the remote console are accepted with a note, and the two things
//! that is still not ported (`level-type=FLAT`) stops the start with the line to change.

use std::io::{BufRead, Write};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

struct Run {
    child: Child,
    lines: Arc<Mutex<Vec<String>>>,
}

impl Run {
    fn start(tmp: &std::path::Path, props: &str) -> Run {
        let _ = std::fs::remove_dir_all(tmp);
        std::fs::create_dir_all(tmp).unwrap();
        std::fs::write(tmp.join("server.properties"), props).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_mc_serve"))
            .args(["--world", tmp.join("world").to_str().unwrap(), "--files", tmp.to_str().unwrap(), "--port", &free_port().to_string(), "--seed", "3", "--view", "3"])
            .current_dir(tmp)
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .expect("mc_serve starts");
        let stderr = child.stderr.take().unwrap();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = lines.clone();
        std::thread::spawn(move || {
            for l in std::io::BufReader::new(stderr).lines().map_while(Result::ok) {
                sink.lock().unwrap().push(l);
            }
        });
        Run { child, lines }
    }

    fn text(&self) -> String {
        self.lines.lock().unwrap().join("\n")
    }

    fn wait_for(&self, what: &str, secs: u64) -> bool {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            if self.text().contains(what) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// The exit status once the process has ended (waits up to `secs`).
    fn exit(&mut self, secs: u64) -> Option<i32> {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            if let Ok(Some(s)) = self.child.try_wait() {
                std::thread::sleep(Duration::from_millis(100));
                return s.code();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }

    fn stop(mut self) {
        if let Some(mut i) = self.child.stdin.take() {
            let _ = i.write_all(b"stop\n");
        }
        if self.exit(30).is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn dir(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("mc_s4_{name}_{}", std::process::id()))
}

#[test]
fn online_mode_true_is_refused_with_a_message() {
    let tmp = dir("online");
    let mut run = Run::start(&tmp, "online-mode=true\n");
    assert_eq!(run.exit(60), Some(1), "{}", run.text());
    assert!(run.text().contains("online-mode=true is not supported"), "{}", run.text());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_flat_world_starts_with_its_generator_settings() {
    let tmp = dir("flat");
    // (grass at y 63: the spawn search ends at once)
    let run = Run::start(&tmp, "online-mode=false\nlevel-type=FLAT\ngenerator-settings=2;7,62x1,2;1;\nenable-command-block=true\n");
    assert!(run.wait_for("Listening on", 240), "the server did not start:\n{}", run.text());
    assert!(!run.text().contains("level-type=FLAT"), "{}", run.text());
    run.stop();
    let level = std::fs::read(tmp.join("world").join("level.dat")).expect("level.dat");
    let root = mc_core::nbt::read_compressed(&level).expect("level.dat reads");
    let data = root.compound.get_compound("Data").expect("Data");
    let text = |k: &str| match data.get(k) {
        Some(mc_core::nbt::Nbt::String(s)) => s.to_string_lossy(),
        other => panic!("{k}: {other:?}"),
    };
    assert_eq!(text("generatorName"), "flat");
    assert_eq!(text("generatorOptions"), "2;7,62x1,2;1;");
    assert_eq!(data.get_int("SpawnY"), Some(4));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn the_keys_that_were_refused_start_the_server() {
    let tmp = dir("keys");
    let props = "online-mode=false\nspawn-npcs=false\ntexture-pack=http://127.0.0.1/pack.zip\nforce-gamemode=true\nplayer-idle-timeout=5\n\
                 allow-nether=false\nmax-build-height=100\nhardcore=true\ngamemode=-1\nenable-query=true\nenable-rcon=true\nallow-flight=true\n";
    let run = Run::start(&tmp, props);
    assert!(run.wait_for("Listening on", 240), "the server did not start:\n{}", run.text());
    let t = run.text();
    // (the query listener starts; the remote console has no rcon.password, so it stays off, as vanilla says)
    assert!(t.contains("Starting GS4 status listener") && t.contains("No rcon password set"), "the query listener and the remote console:\n{t}");
    run.stop();
    // the file the server left lists what it read; max-build-height went through (100 + 8) / 16 * 16
    let file = std::fs::read_to_string(tmp.join("server.properties")).unwrap();
    assert!(file.contains("max-build-height=96"), "{file}");
    assert!(file.contains("player-idle-timeout=5") && file.contains("gamemode=-1") && file.contains("hardcore=true"), "{file}");
    // the world was made hardcore and in no game mode
    let level = std::fs::read(tmp.join("world").join("level.dat")).expect("level.dat");
    let root = mc_core::nbt::read_compressed(&level).expect("level.dat reads");
    let data = root.compound.get_compound("Data").expect("Data");
    assert_eq!(data.get_int("GameType"), Some(-1));
    assert!(matches!(data.get("hardcore"), Some(mc_core::nbt::Nbt::Byte(1))), "hardcore");
    let _ = std::fs::remove_dir_all(&tmp);
}
