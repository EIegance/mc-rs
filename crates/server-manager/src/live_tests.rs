//! A live check with the real `mc_serve` (skipped when none is found next to the manager or in a `target/release` above it):
//! import a server folder, start it from the profile, run commands on its console, stop it, and look at the files it wrote.

use crate::console::{Console, ServerProcess};
use crate::launch;
use crate::layout::Layout;
use crate::profiles::{self, ProfileSettings};
use std::time::{Duration, Instant};

fn wait_for(p: &ServerProcess, what: &str, f: impl Fn(&Console) -> bool) {
    let end = Instant::now() + Duration::from_secs(120);
    while Instant::now() < end {
        if f(&p.console.lock().unwrap()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let c = p.console.lock().unwrap();
    let tail: Vec<String> = c.lines.iter().rev().take(25).map(|l| l.text.clone()).collect();
    panic!("timed out waiting for {what}; the last lines (newest first): {tail:#?}");
}

#[test]
fn import_start_commands_stop_with_the_real_server() {
    let tmp = tempfile::tempdir().unwrap();
    let layout = Layout::at(tmp.path().to_path_buf());
    let Some(exe) = layout.mc_serve.clone() else {
        eprintln!("live check skipped: no mc_serve found");
        return;
    };
    eprintln!("live check with {}", exe.display());
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    // a server folder as the 1.6.4 server leaves it before it has made a world
    let src = tmp.path().join("Old Server");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("server.properties"), format!("#Minecraft server properties\nserver-port={port}\nview-distance=3\nlevel-name=world\nonline-mode=false\nspawn-protection=0\nmy-own-key=kept\n")).unwrap();
    std::fs::write(src.join("ops.txt"), "alice\n").unwrap();
    std::fs::write(src.join("white-list.txt"), "alice\n").unwrap();
    std::fs::write(src.join("banned-players.txt"), "").unwrap();
    std::fs::write(src.join("banned-ips.txt"), "").unwrap();

    let report = profiles::import_server(&layout.servers_dir, &src, None).unwrap();
    assert_eq!(report.profile, "Old Server");
    let dir = layout.profile_dir(&report.profile);
    let settings = ProfileSettings { host: "127.0.0.1".into(), ..ProfileSettings::default() };
    let mut p = ServerProcess::spawn(launch::server_command(&layout, &dir, &settings).unwrap(), || {}).unwrap();
    wait_for(&p, "the server to be ready", |c| c.ready);
    assert!(p.send("op Bob"));
    assert!(p.send("say hello from the manager"));
    assert!(p.send("save-all"));
    assert!(p.send("list"));
    wait_for(&p, "the answer to list", |c| c.lines.iter().any(|l| l.text.contains("players online") || l.text.contains("commands.players.list")));
    p.request_stop();
    let end = Instant::now() + Duration::from_secs(60);
    while p.is_running() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!p.is_running(), "stop took too long");
    assert!(p.exit_text().is_some_and(|t| t.ends_with(": 0")), "{:?}", p.exit_text());
    let ops = std::fs::read_to_string(dir.join("ops.txt")).unwrap();
    assert!(ops.lines().any(|l| l.trim() == "bob") && ops.lines().any(|l| l.trim() == "alice"), "ops.txt: {ops:?}");
    assert!(dir.join("world").join("level.dat").is_file(), "the world was saved in the profile folder");
    let props = std::fs::read_to_string(dir.join("server.properties")).unwrap();
    assert!(props.contains("my-own-key=kept"), "{props}");
    let c = p.console.lock().unwrap();
    eprintln!("console lines: {}; echoed: {}", c.lines.len(), c.lines.iter().filter(|l| l.text.starts_with("> ")).count());
}
