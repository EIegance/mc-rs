//! The server process and its console: stdout and stderr collected line by line (with a level for the colours), commands written
//! to the server's stdin, a clean stop (`stop`, then wait), and the list of players online read from the log.

use mc_settings::logtime::{parse_prefix, LogLevel, LogStamp};
use std::collections::{BTreeSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How many lines the console keeps.
pub const MAX_LINES: usize = 20_000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    Info,
    Warn,
    Error,
    /// A command typed in the manager.
    Echo,
    /// A message of the manager itself.
    System,
}

/// When a line was logged (LOG-TIMES): the server's own stamp, or, for a line without one, the time the manager received it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LineTime {
    pub stamp: LogStamp,
    /// The line had no stamp (an older server, a stack trace): `stamp` is the receive time.
    pub approx: bool,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub text: String,
    pub level: Level,
    pub time: LineTime,
}

/// Colour class of a server line: `mc_serve` prints plain text to stderr, a vanilla log line has `[WARNING]` / `[SEVERE]`.
pub fn classify(text: &str) -> Level {
    let l = text.to_lowercase();
    if l.contains("[severe]") || l.contains("[fatal]") || l.contains("panicked") || l.contains("exception") || l.contains("crash") || l.starts_with("failed ") || l.contains("could not") || l.contains("error") {
        Level::Error
    } else if l.contains("[warning]") || l.contains("[warn]") || l.starts_with("(note)") || l.starts_with("****") || l.contains("can't keep up") || l.contains("lost connection") || l.starts_with("disconnecting ") {
        Level::Warn
    } else {
        Level::Info
    }
}

/// Removes ANSI escape sequences and Minecraft colour codes (`§c`).
pub fn strip_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\x1b' => {
                if it.peek() == Some(&'[') {
                    it.next();
                    for d in it.by_ref() {
                        if d.is_ascii_alphabetic() {
                            break;
                        }
                    }
                }
            }
            '\u{a7}' => {
                it.next();
            }
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// The players online, kept up to date from the server's log lines (`NAME [addr] logged in`, `NAME left the game`,
/// `NAME lost connection`, `Disconnecting NAME: reason`) and from the answer to `list`.
#[derive(Default, Debug, Clone)]
pub struct Roster {
    pub players: BTreeSet<String>,
    /// After "There are N/M players online:" the next line holds the names.
    expect_names: bool,
    pub max: Option<u32>,
}

impl Roster {
    pub fn feed(&mut self, line: &str) {
        let line = line.trim();
        if self.expect_names {
            self.expect_names = false;
            if !line.is_empty() && !line.contains("logged in") && !line.contains("players online") {
                self.players = line.split(',').map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).collect();
                return;
            } else if line.is_empty() {
                self.players.clear();
                return;
            }
        }
        // `list`: "There are 2/20 players online:" (or the message key when the server has no language file)
        if let Some(pos) = line.find("players online").or_else(|| line.find("commands.players.list")) {
            let head = &line[..pos];
            if let Some(word) = head.split_whitespace().last() {
                if let Some((n, m)) = word.split_once('/') {
                    if n.parse::<u32>().is_ok() {
                        self.max = m.parse().ok();
                    }
                }
            }
            self.expect_names = true;
            return;
        }
        // strip a "[INFO] " style prefix
        let body = line.strip_prefix('[').and_then(|r| r.split_once(']')).map(|(_, r)| r.trim()).unwrap_or(line);
        if let Some((name, rest)) = body.split_once(" [") {
            if rest.ends_with("logged in") || rest.contains("] logged in") {
                self.players.insert(name.trim().to_string());
                return;
            }
        }
        if let Some(name) = body.strip_suffix(" left the game") {
            self.players.remove(name.trim());
        } else if let Some((name, _)) = body.split_once(" lost connection") {
            self.players.remove(name.trim());
        } else if let Some(rest) = body.strip_prefix("Disconnecting ") {
            if let Some((name, _)) = rest.split_once(':') {
                self.players.remove(name.trim());
            }
        }
    }
}

/// What the readers and the UI share.
#[derive(Default)]
pub struct Console {
    pub lines: VecDeque<Line>,
    pub roster: Roster,
    /// "Done. Listening on" was seen: the server accepts players.
    pub ready: bool,
    /// Lines ever added (the UI repaints when it grows).
    pub total: u64,
    /// Lines of [`SAVE_DONE`] seen: how many `save-all` the server has finished writing (a backup waits for it).
    pub saves_done: u64,
    /// The server printed [`PAUSED_MARK`] and no [`RESUMED_MARK`] since (`pause-when-empty-seconds`: it does not tick while nobody is on).
    pub paused: bool,
}

/// What `mc_serve` prints when it stops ticking because nobody is on (`pause-when-empty-seconds`), and when it ticks again.
pub const PAUSED_MARK: &str = "[pause] paused";
pub const RESUMED_MARK: &str = "[pause] resumed";

/// What `mc_serve` prints when a `save-all` has written the world (the console's `Saved the game` comes before the save, not after).
pub const SAVE_DONE: &str = "[save-all] the world is written";

impl Console {
    pub fn push(&mut self, text: &str, level: Option<Level>) {
        self.push_at(text, level, LogStamp::now());
    }

    /// [`Self::push`] with the receive time given (the tests). A line that starts with the server's stamp (`mc_settings::logtime`) keeps that
    /// time (exact) and shows without the prefix; any other line gets `now`, marked approximate. The manager's own lines are exact.
    pub fn push_at(&mut self, text: &str, level: Option<Level>, now: LogStamp) {
        let text = strip_codes(text);
        let own = matches!(level, Some(Level::Echo | Level::System));
        let (text, time, server_level) = match parse_prefix(&text) {
            Some((stamp, lvl, rest)) if !own => (rest.to_string(), LineTime { stamp, approx: false }, Some(lvl)),
            _ => (text, LineTime { stamp: now, approx: !own }, None),
        };
        let level = level.unwrap_or_else(|| {
            let l = classify(&text);
            match (l, server_level) {
                (Level::Info, Some(LogLevel::Severe)) => Level::Error,
                (Level::Info, Some(LogLevel::Warning)) => Level::Warn,
                (l, _) => l,
            }
        });
        if level != Level::Echo && level != Level::System {
            self.roster.feed(&text);
            if text.contains("Done. Listening on") {
                self.ready = true;
            }
            if text.contains(SAVE_DONE) {
                self.saves_done += 1;
            }
            if text.contains(PAUSED_MARK) {
                self.paused = true;
            } else if text.contains(RESUMED_MARK) {
                self.paused = false;
            }
        }
        self.lines.push_back(Line { text, level, time });
        self.total += 1;
        while self.lines.len() > MAX_LINES {
            self.lines.pop_front();
        }
    }
}

/// Waits until the server has printed [`SAVE_DONE`] more often than `before` (`Console::saves_done` when the `save-all` was sent) or `timeout` has
/// passed; true when the save finished.
pub fn wait_saved(console: &Mutex<Console>, before: u64, timeout: Duration) -> bool {
    let end = Instant::now() + timeout;
    loop {
        if console.lock().unwrap().saves_done > before {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// How the save before a backup ended.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum SaveState {
    /// The server printed that the world is written: the files are consistent.
    Confirmed,
    /// No such line within the time (a huge world, a slow disk, a stuck tick): the copy may be inconsistent.
    Unconfirmed,
    /// The server is gone (it writes nothing): the files are as it left them.
    ServerGone,
}

/// A running server writes its world: `save-off`, `save-all` and wait for the line that says it is written (a big world takes longer than any
/// fixed pause). The caller copies, then sends `save-on`.
pub fn save_for_backup(sender: &CommandSender, timeout: Duration) -> SaveState {
    let before = sender.console.lock().unwrap().saves_done;
    if !sender.send("save-off") || !sender.send("save-all") {
        return SaveState::ServerGone;
    }
    if wait_saved(&sender.console, before, timeout) {
        SaveState::Confirmed
    } else {
        SaveState::Unconfirmed
    }
}

/// SAVE-LOAD-FIX M3: sends `save-on` when dropped, so a backup that fails or panics between `save-off` and its normal end cannot leave a
/// running server with saving switched off (no autosave, nothing saved at its end).
struct SaveOnGuard<'a>(&'a CommandSender);

impl Drop for SaveOnGuard<'_> {
    fn drop(&mut self) {
        self.0.send("save-on");
    }
}

/// A backup's copy step: on a running server (`sender`) it saves first ([`save_for_backup`]), runs `copy` with the save's state and
/// switches saving on again in every exit path (a return, an error, a panic). Without a sender it only runs `copy`.
pub fn with_save_off<T>(sender: Option<&CommandSender>, timeout: Duration, copy: impl FnOnce(Option<SaveState>) -> T) -> T {
    let Some(sender) = sender else { return copy(None) };
    // (the guard is made first: a `save-off` that went out and then failed to confirm is undone as well)
    let _guard = SaveOnGuard(sender);
    let saved = save_for_backup(sender, timeout);
    copy(Some(saved))
}

/// Writes commands to a server's stdin; cloned out to worker threads (a backup that saves first).
#[derive(Clone)]
pub struct CommandSender {
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    console: Arc<Mutex<Console>>,
}

impl CommandSender {
    /// Sends one command line (the server runs it like a console command). False when the server is gone.
    pub fn send(&self, command: &str) -> bool {
        let command = command.trim();
        if command.is_empty() {
            return false;
        }
        let mut guard = self.stdin.lock().unwrap();
        let ok = match guard.as_mut() {
            Some(stdin) => writeln!(stdin, "{command}").and_then(|_| stdin.flush()).is_ok(),
            None => false,
        };
        drop(guard);
        let mut c = self.console.lock().unwrap();
        if ok {
            c.push(&format!("> {command}"), Some(Level::Echo));
        } else {
            c.push(&format!("Could not send '{command}': the server is not running."), Some(Level::System));
        }
        ok
    }
}

pub struct ServerProcess {
    child: Child,
    sender: CommandSender,
    pub console: Arc<Mutex<Console>>,
    /// When a stop was asked for (the UI asks whether to kill the process if it goes silent for too long).
    pub stopping_since: Option<Instant>,
    /// Last sign of life during a stop: the console line count seen and when it changed (a slow save keeps printing).
    stop_activity: (u64, Instant),
}

/// How long a requested stop may stay silent (no new console line: saving a big world on a slow disk) before the manager asks whether to kill
/// the process (it never kills by itself: a kill during the save tears region files).
pub const STOP_TIMEOUT: Duration = Duration::from_secs(90);

/// `wchar + write_bytes` of a `/proc/<pid>/io` text (bytes the process wrote, bytes its writes sent to the disk): grows while it saves.
pub fn parse_proc_io_writes(text: &str) -> Option<u64> {
    let field = |name: &str| text.lines().find_map(|l| l.strip_prefix(name)?.trim().parse::<u64>().ok());
    Some(field("wchar:")?.wrapping_add(field("write_bytes:").unwrap_or(0)))
}

/// A counter that grows while the process writes files (Linux: `/proc/<pid>/io` of our own child); None where it is not known (the
/// stop timer then looks at the console only, as before).
pub fn process_write_activity(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        parse_proc_io_writes(&std::fs::read_to_string(format!("/proc/{pid}/io")).ok()?)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        None
    }
}

impl ServerProcess {
    pub fn spawn(mut cmd: Command, on_output: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("could not start the server: {e}"))?;
        let console = Arc::new(Mutex::new(Console::default()));
        let notify = Arc::new(on_output);
        for stream in [
            child.stdout.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
            child.stderr.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>),
        ]
        .into_iter()
        .flatten()
        {
            let console = Arc::clone(&console);
            let notify = Arc::clone(&notify);
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream);
                let mut buf = Vec::new();
                loop {
                    buf.clear();
                    match reader.read_until(b'\n', &mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let text = String::from_utf8_lossy(&buf);
                            console.lock().unwrap().push(text.trim_end_matches(['\n', '\r']), None);
                            notify();
                        }
                    }
                }
            });
        }
        let stdin = Arc::new(Mutex::new(child.stdin.take()));
        Ok(Self { child, sender: CommandSender { stdin, console: Arc::clone(&console) }, console, stopping_since: None, stop_activity: (0, Instant::now()) })
    }

    pub fn sender(&self) -> CommandSender {
        self.sender.clone()
    }

    pub fn send(&self, command: &str) -> bool {
        self.sender.send(command)
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// The operating system's id of the process (the Linux agent reports it in `server.status`).
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn exit_text(&mut self) -> Option<String> {
        self.child.try_wait().ok().flatten().map(|s| s.to_string())
    }

    /// Asks the server to save and stop (`stop` on its console). The UI polls [`Self::is_running`]; see [`Self::check_stop_timeout`].
    pub fn request_stop(&mut self) {
        if self.stopping_since.is_none() {
            self.stopping_since = Some(Instant::now());
            self.stop_activity = (self.activity_token(), Instant::now());
            // a backup that is running has `save-off` on the world: a server that stops under it writes nothing (vanilla's rule), so saving is
            // switched on first (harmless when it is on already)
            self.sender.send("save-on");
            if !self.sender.send("stop") {
                self.kill();
            }
        }
    }

    /// True when a requested stop has been silent for [`STOP_TIMEOUT`] and the process still runs: the UI asks the user whether to kill it
    /// ([`Self::kill`]) or keep waiting ([`Self::keep_waiting`]). A new console line (the save goes on) restarts the silence.
    pub fn stop_overdue(&mut self) -> bool {
        self.stop_overdue_after(STOP_TIMEOUT)
    }

    pub fn stop_overdue_after(&mut self, limit: Duration) -> bool {
        if self.stopping_since.is_none() {
            return false;
        }
        // (SAVE-FIX-D F6: a save that prints nothing still writes: the process's write counters count as a sign of life, so a slow stop
        // save on a slow disk is not killed after `limit` of console silence while it works)
        let total = self.activity_token();
        if total != self.stop_activity.0 {
            self.stop_activity = (total, Instant::now());
        }
        self.stop_activity.1.elapsed() > limit && self.is_running()
    }

    /// Changes whenever the server prints a line or (Linux) writes bytes.
    fn activity_token(&self) -> u64 {
        self.console.lock().unwrap().total.wrapping_add(process_write_activity(self.child.id()).unwrap_or(0))
    }

    /// "Keep waiting": the silence timer starts again.
    pub fn keep_waiting(&mut self) {
        self.stop_activity = (self.activity_token(), Instant::now());
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
    }

    /// Stops and waits (up to `timeout`), then kills: for the program's exit. True when the server stopped by itself.
    pub fn stop_blocking(&mut self, timeout: Duration) -> bool {
        if !self.is_running() {
            return true;
        }
        self.request_stop();
        let end = Instant::now() + timeout;
        while Instant::now() < end {
            if !self.is_running() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        self.kill();
        let _ = self.child.wait();
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A child process for the tests: this test program itself, running [`stub_server`] (the `STUB_SERVER` variable selects it).
    fn stub_command() -> Command {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["console::tests::stub_server", "--exact", "--nocapture", "--test-threads=1"]).env("STUB_SERVER", "1");
        cmd
    }

    /// Plays a server: prints a banner on stdout and a log line on stderr, answers each stdin line, exits on `stop`.
    #[test]
    fn stub_server() {
        if std::env::var_os("STUB_SERVER").is_none() {
            return;
        }
        println!("stub banner");
        eprintln!("Done. Listening on 0.0.0.0:25565 (type op NAME, then use commands in chat; stop to quit)");
        eprintln!("2026-11-13 16:24:05 [INFO] Alice [/127.0.0.1:50000] logged in");
        let mut line = String::new();
        let stdin = std::io::stdin();
        while stdin.read_line(&mut line).map(|n| n > 0).unwrap_or(false) {
            let cmd = line.trim().to_string();
            line.clear();
            if cmd == "stop" {
                eprintln!("Stopping server");
                println!("Saved the world");
                std::process::exit(0);
            }
            if cmd == "list" {
                println!("There are 1/20 players online:");
                println!("Alice");
            } else {
                println!("got: {cmd}");
            }
        }
        std::process::exit(3);
    }

    fn wait_for(p: &ServerProcess, f: impl Fn(&Console) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while Instant::now() < end {
            if f(&p.console.lock().unwrap()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let c = p.console.lock().unwrap();
        panic!("timed out; console: {:?}", c.lines.iter().map(|l| l.text.clone()).collect::<Vec<_>>());
    }

    fn has(c: &Console, text: &str) -> bool {
        c.lines.iter().any(|l| l.text.contains(text))
    }

    #[test]
    fn a_process_is_driven_through_its_console_and_stops_cleanly() {
        let mut p = ServerProcess::spawn(stub_command(), || {}).unwrap();
        wait_for(&p, |c| has(c, "stub banner") && c.ready && c.roster.players.contains("Alice"));
        assert!(p.send("say hello world"));
        wait_for(&p, |c| has(c, "got: say hello world"));
        {
            let c = p.console.lock().unwrap();
            assert!(c.lines.iter().any(|l| l.text == "> say hello world" && l.level == Level::Echo), "the typed command is echoed");
        }
        assert!(p.is_running());
        assert!(p.stop_blocking(Duration::from_secs(20)), "stopped by itself, not killed");
        wait_for(&p, |c| has(c, "Saved the world"));
        assert!(p.exit_text().is_some_and(|t| t.ends_with(": 0")));
        assert!(!p.send("say late"), "a stopped server takes no commands");
    }

    #[test]
    fn stopping_switches_saving_on_first_so_a_running_backup_cannot_lose_the_world() {
        let mut p = ServerProcess::spawn(stub_command(), || {}).unwrap();
        wait_for(&p, |c| c.ready);
        p.request_stop();
        wait_for(&p, |c| has(c, "Saved the world"));
        let c = p.console.lock().unwrap();
        let save_on = c.lines.iter().position(|l| l.text == "got: save-on").expect("save-on was sent");
        let saved = c.lines.iter().position(|l| l.text.contains("Saved the world")).unwrap();
        assert!(save_on < saved);
    }

    #[test]
    fn a_backup_that_panics_still_switches_saving_on() {
        let mut p = ServerProcess::spawn(stub_command(), || {}).unwrap();
        wait_for(&p, |c| c.ready);
        let sender = p.sender();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            with_save_off(Some(&sender), Duration::from_millis(300), |saved| -> () { assert_eq!(saved, Some(SaveState::Unconfirmed)); panic!("the copy failed") })
        }));
        assert!(r.is_err());
        wait_for(&p, |c| has(c, "got: save-on"));
        let c = p.console.lock().unwrap();
        let off = c.lines.iter().position(|l| l.text == "got: save-off").expect("save-off was sent");
        let on = c.lines.iter().position(|l| l.text == "got: save-on").unwrap();
        assert!(off < on);
        drop(c);
        p.kill();
    }

    #[test]
    fn a_backup_waits_for_the_line_the_server_prints_after_its_save() {
        let c = Mutex::new(Console::default());
        let before = c.lock().unwrap().saves_done;
        c.lock().unwrap().push("Saved the game", None);
        assert!(!wait_saved(&c, before, Duration::from_millis(100)), "the answer of save-all is not the end of the save");
        c.lock().unwrap().push(&format!("2026-11-13 16:24:05 [INFO] {SAVE_DONE}"), None);
        assert!(wait_saved(&c, before, Duration::from_millis(100)));
        assert!(!wait_saved(&c, before + 1, Duration::from_millis(100)), "an older save does not count");
    }

    #[test]
    fn a_process_that_ignores_stop_is_killed() {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        // an idle test (no STUB_SERVER): it ends at once, so use a long-running one instead
        cmd.args(["console::tests::sleeper", "--exact", "--nocapture"]).env("STUB_SLEEPER", "1");
        let mut p = ServerProcess::spawn(cmd, || {}).unwrap();
        wait_for(&p, |c| has(c, "sleeping"));
        assert!(!p.stop_blocking(Duration::from_millis(300)), "it never stops by itself");
        assert!(!p.is_running());
    }

    #[test]
    fn the_save_before_a_backup_says_whether_the_server_confirmed_it() {
        let mut p = ServerProcess::spawn(stub_command(), || {}).unwrap();
        wait_for(&p, |c| c.ready);
        // the stub never prints the save line: unconfirmed
        assert_eq!(save_for_backup(&p.sender(), Duration::from_millis(300)), SaveState::Unconfirmed);
        // a server that prints it (here: another thread plays it) is confirmed
        let console = Arc::clone(&p.console);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            console.lock().unwrap().push(&format!("2026-11-22 10:00:00 [INFO] {SAVE_DONE}"), None);
        });
        assert_eq!(save_for_backup(&p.sender(), Duration::from_secs(10)), SaveState::Confirmed);
        // a stopped server: nothing to wait for
        assert!(p.stop_blocking(Duration::from_secs(20)));
        assert_eq!(save_for_backup(&p.sender(), Duration::from_secs(10)), SaveState::ServerGone);
    }

    #[test]
    fn a_slow_stop_is_reported_after_silence_and_never_killed_by_itself() {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["console::tests::sleeper", "--exact", "--nocapture"]).env("STUB_SLEEPER", "1");
        let mut p = ServerProcess::spawn(cmd, || {}).unwrap();
        wait_for(&p, |c| has(c, "sleeping"));
        assert!(!p.stop_overdue_after(Duration::from_millis(100)), "no stop asked yet");
        p.request_stop();
        assert!(!p.stop_overdue_after(Duration::from_millis(250)), "just asked");
        std::thread::sleep(Duration::from_millis(350));
        assert!(p.stop_overdue_after(Duration::from_millis(250)), "silent for longer than the limit");
        assert!(p.is_running(), "asking does not kill");
        p.keep_waiting();
        assert!(!p.stop_overdue_after(Duration::from_millis(250)), "keep waiting starts the silence again");
        // a new line (the save goes on) is a sign of life
        std::thread::sleep(Duration::from_millis(350));
        p.console.lock().unwrap().push("saving chunks", None);
        assert!(!p.stop_overdue_after(Duration::from_millis(250)));
        p.kill();
        let _ = p.child.wait();
    }

    /// F6: the counter of a process that writes files grows (Linux only: elsewhere it is None and the console alone counts).
    #[cfg(target_os = "linux")]
    #[test]
    fn the_write_counter_of_a_process_grows_while_it_writes() {
        let before = process_write_activity(std::process::id()).expect("/proc/<pid>/io is readable for our own process");
        std::fs::write(std::env::temp_dir().join(format!("mcrs-wcount-{}", std::process::id())), vec![7u8; 100_000]).unwrap();
        let after = process_write_activity(std::process::id()).unwrap();
        let _ = std::fs::remove_file(std::env::temp_dir().join(format!("mcrs-wcount-{}", std::process::id())));
        assert!(after >= before + 100_000, "{before} -> {after}");
    }

    #[test]
    fn proc_io_text_gives_the_write_counters() {
        let t = "rchar: 5\nwchar: 1000\nsyscr: 1\nsyscw: 2\nread_bytes: 0\nwrite_bytes: 4096\ncancelled_write_bytes: 0\n";
        assert_eq!(parse_proc_io_writes(t), Some(5096));
        assert_eq!(parse_proc_io_writes("wchar: 7\n"), Some(7));
        assert_eq!(parse_proc_io_writes(""), None);
        assert_eq!(parse_proc_io_writes("wchar: x\n"), None);
    }

    #[test]
    fn sleeper() {
        if std::env::var_os("STUB_SLEEPER").is_none() {
            return;
        }
        println!("sleeping");
        std::thread::sleep(Duration::from_secs(120));
    }

    #[test]
    fn the_pause_lines_set_and_clear_the_paused_flag() {
        let mut c = Console::default();
        c.push("Done. Listening on 0.0.0.0:25565", None);
        assert!(c.ready && !c.paused);
        c.push("[pause] paused: nobody was on for 300 s (the world is saved)", None);
        assert!(c.paused);
        c.push("[pause] resumed: a player joined", None);
        assert!(!c.paused);
    }

    #[test]
    fn the_roster_follows_the_log_and_the_list_command() {
        let mut r = Roster::default();
        for l in ["Alice [/1.2.3.4:5] logged in", "[INFO] Bob [/1.2.3.4:6] logged in with entity id 7", "Carol [/9.9.9.9:1] logged in"] {
            r.feed(l);
        }
        assert_eq!(r.players.iter().cloned().collect::<Vec<_>>(), ["Alice", "Bob", "Carol"]);
        r.feed("Alice left the game");
        r.feed("Bob lost connection: disconnect.quitting");
        r.feed("Disconnecting Carol: Kicked by an operator");
        assert!(r.players.is_empty(), "{:?}", r.players);
        r.feed("There are 2/20 players online:");
        r.feed("Dave, Erin");
        assert_eq!(r.players.len(), 2);
        assert_eq!(r.max, Some(20));
        r.feed("commands.players.list");
        r.feed("");
        assert!(r.players.is_empty());
    }

    #[test]
    fn levels_and_codes() {
        assert_eq!(classify("[SEVERE] boom"), Level::Error);
        assert_eq!(classify("thread 'main' panicked at x"), Level::Error);
        assert_eq!(classify("(note) view-distance=40 is above"), Level::Warn);
        assert_eq!(classify("Done. Listening on 0.0.0.0:25565"), Level::Info);
        assert_eq!(strip_codes("\u{a7}cRed\u{a7}r text\x1b[0m!\r"), "Red text!");
        let mut c = Console::default();
        for i in 0..MAX_LINES + 5 {
            c.push(&format!("l{i}"), None);
        }
        assert_eq!(c.lines.len(), MAX_LINES);
        assert_eq!(c.lines.front().unwrap().text, "l5");
    }

    const NOW: LogStamp = LogStamp { year: 2026, month: 11, day: 13, hour: 9, minute: 0, second: 1 };

    #[test]
    fn a_stamped_line_keeps_the_servers_time_and_loses_the_prefix() {
        let mut c = Console::default();
        c.push_at("2026-11-13 16:24:05 [INFO] Done. Listening on 0.0.0.0:25565", None, NOW);
        c.push_at("2026-11-13 16:24:06 [INFO] Alice [/1.2.3.4:5] logged in with entity id 7", None, NOW);
        let l0 = &c.lines[0];
        assert_eq!(l0.text, "Done. Listening on 0.0.0.0:25565");
        assert_eq!(l0.time.stamp.full(), "2026-11-13 16:24:05");
        assert!(!l0.time.approx);
        assert!(c.ready, "the ready check reads the message, not the prefix");
        assert!(c.roster.players.contains("Alice"), "{:?}", c.roster.players);
    }

    #[test]
    fn a_line_without_a_stamp_gets_the_receive_time_marked_approximate() {
        let mut c = Console::default();
        c.push_at("Alice [/1.2.3.4:5] logged in", None, NOW);
        c.push_at("thread 'main' panicked at x", None, NOW);
        // a stamp that is not at the start is not a stamp
        c.push_at("said: 2026-11-13 16:24:05 [INFO] hi", None, NOW);
        for l in &c.lines {
            assert_eq!(l.time, LineTime { stamp: NOW, approx: true }, "{}", l.text);
        }
        assert_eq!(c.lines[2].text, "said: 2026-11-13 16:24:05 [INFO] hi");
        assert_eq!(c.lines[1].level, Level::Error);
    }

    #[test]
    fn the_managers_own_lines_are_exact_and_never_parsed() {
        let mut c = Console::default();
        c.push_at("> say 2026-11-13 16:24:05 [INFO] x", Some(Level::Echo), NOW);
        c.push_at("--- server stopped (0) ---", Some(Level::System), NOW);
        assert!(c.lines.iter().all(|l| l.time == LineTime { stamp: NOW, approx: false }));
        assert_eq!(c.lines[0].text, "> say 2026-11-13 16:24:05 [INFO] x");
    }

    #[test]
    fn the_servers_level_colours_a_line_the_text_does_not() {
        let mut c = Console::default();
        c.push_at("2026-11-13 16:24:05 [WARNING] disk is slow", None, NOW);
        c.push_at("2026-11-13 16:24:05 [SEVERE] disk is gone", None, NOW);
        c.push_at("2026-11-13 16:24:05 [INFO] all fine", None, NOW);
        assert_eq!(c.lines.iter().map(|l| l.level).collect::<Vec<_>>(), [Level::Warn, Level::Error, Level::Info]);
    }

    /// Server and manager together: a stub that prints a stamped line, read through the pipe.
    #[test]
    fn a_stamped_stub_line_arrives_with_its_time() {
        let mut p = ServerProcess::spawn(stub_command(), || {}).unwrap();
        wait_for(&p, |c| has(c, "stub banner") && c.ready && c.roster.players.contains("Alice"));
        {
            let c = p.console.lock().unwrap();
            let stamped = c.lines.iter().find(|l| l.text.starts_with("Alice")).unwrap();
            assert_eq!(stamped.time.stamp.full(), "2026-11-13 16:24:05");
            assert!(!stamped.time.approx);
            let plain = c.lines.iter().find(|l| l.text.ends_with("stub banner")).unwrap();
            assert!(plain.time.approx);
        }
        assert!(p.stop_blocking(Duration::from_secs(20)));
    }
}
