//! Update / manager audit 2026-11-15: a second `mc_serve` on a busy port must not touch the world of the first (vanilla binds the port before
//! `loadAllWorlds`; the new server used to take `session.lock` and then panic, and the running server stopped saving), and a `--managed` server
//! stops (and saves) when its stdin closes (the Server Manager crashed or was ended) instead of running on invisibly.

use std::io::BufRead;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Run {
    child: Child,
    lines: Arc<Mutex<Vec<String>>>,
}

impl Run {
    fn start(tmp: &std::path::Path, port: u16, extra: &[&str]) -> Run {
        let _ = std::fs::remove_dir_all(tmp);
        std::fs::create_dir_all(tmp).unwrap();
        std::fs::write(tmp.join("server.properties"), "online-mode=false\n").unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_mc_serve"))
            .args(["--world", tmp.join("world").to_str().unwrap(), "--files", tmp.to_str().unwrap(), "--host", "127.0.0.1", "--port", &port.to_string(), "--seed", "3", "--view", "3"])
            .args(extra)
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

    fn exit(&mut self, secs: u64) -> Option<i32> {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(secs) {
            if let Ok(Some(s)) = self.child.try_wait() {
                return s.code();
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        None
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_busy_port_stops_the_start_before_the_world_is_opened() {
    let tmp = std::env::temp_dir().join(format!("mcrs-portbusy-{}", std::process::id()));
    let holder = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = holder.local_addr().unwrap().port();
    let mut run = Run::start(&tmp, port, &[]);
    assert_eq!(run.exit(60), Some(1), "the start is refused: {}", run.text());
    assert!(run.text().contains("FAILED TO BIND TO PORT"), "{}", run.text());
    assert!(!tmp.join("world").join("session.lock").exists(), "the world of a running server keeps its session lock");
    assert!(!tmp.join("world").join("level.dat").exists(), "nothing of the world is written");
    drop(holder);
    drop(run);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn a_managed_server_stops_and_saves_when_its_stdin_closes() {
    let tmp = std::env::temp_dir().join(format!("mcrs-managed-{}", std::process::id()));
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut run = Run::start(&tmp, port, &["--managed"]);
    assert!(run.wait_for("Done. Listening", 120), "{}", run.text());
    // the manager is gone: its pipe closes
    drop(run.child.stdin.take());
    assert_eq!(run.exit(60), Some(0), "the server stops by itself: {}", run.text());
    assert!(tmp.join("world").join("level.dat").exists(), "and saves the world");
    drop(run);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn an_unmanaged_server_keeps_running_when_its_stdin_closes() {
    let tmp = std::env::temp_dir().join(format!("mcrs-unmanaged-{}", std::process::id()));
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut run = Run::start(&tmp, port, &[]);
    assert!(run.wait_for("Done. Listening", 120), "{}", run.text());
    drop(run.child.stdin.take());
    assert_eq!(run.exit(3), None, "vanilla's console reader ending does not stop the server");
    drop(run);
    let _ = std::fs::remove_dir_all(&tmp);
}
