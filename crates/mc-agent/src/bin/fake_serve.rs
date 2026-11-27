//! Test stand-in for `mc_serve` (RM-2): started like the real one (`--managed`, `--host ..`, ... are ignored; the two test flags below come
//! from the server's `manager.json` `extra_args`), it prints the banner
//! `Done. Listening on`, answers the console commands the agent uses and exits like the server does:
//!
//! * `save-all` -> `[save-all] the world is written` (the line the backups wait for); `save-off` / `save-on` -> an acknowledgement line;
//! * `list` -> `There are N/20 players online:`; any other line is echoed as `unknown command`;
//! * `stop` -> `Stopping the server` and exit 0 (`--stop-delay-ms N`: printing `Saving chunks` every 100 ms for N ms first; `--hang-on-stop`:
//!   print once, then stay silent forever, so the agent's silence rule has to kill it);
//! * `crash` -> exit 1; `join NAME` -> `NAME joined the game` (the line the backups count as "somebody played");
//! * a file `crash-on-start` in the working directory: exit 1 right after the banner;
//! * a closed stdin (`--managed`: the manager is gone) -> exit 0.

use std::io::{BufRead, Write};

fn say(s: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{s}");
    let _ = o.flush();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let delay: u64 = args.iter().position(|a| a == "--stop-delay-ms").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(0);
    let hang = args.iter().any(|a| a == "--hang-on-stop");
    say("Starting minecraft server version 1.6.4 (fake_serve)");
    say("Done. Listening on 0.0.0.0:25565");
    if std::path::Path::new("crash-on-start").exists() {
        std::process::exit(1);
    }
    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        match line.trim() {
            "save-all" => say("[save-all] the world is written"),
            "save-off" => say("Turned off world auto-saving"),
            "save-on" => say("Turned on world auto-saving"),
            "list" => say("There are 0/20 players online:"),
            "crash" => std::process::exit(1),
            l if l.starts_with("join ") => say(&format!("{} joined the game", &l[5..])),
            "stop" => {
                say("Stopping the server");
                if hang {
                    loop {
                        std::thread::sleep(std::time::Duration::from_secs(3600));
                    }
                }
                let end = std::time::Instant::now() + std::time::Duration::from_millis(delay);
                while std::time::Instant::now() < end {
                    say("Saving chunks");
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                std::process::exit(0);
            }
            "" => {}
            other => say(&format!("Unknown command: {other}")),
        }
    }
}
