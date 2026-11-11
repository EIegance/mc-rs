//! Windows Firewall for `mc_serve.exe` (user 2026-10-30: the manager did not prompt for the firewall after an update).
//!
//! Windows asks "allow access?" itself only when a program with a window session first listens on a non-loopback address, and
//! remembers the answer per program path. The manager starts `mc_serve` hidden (CREATE_NO_WINDOW, piped stdio) and an update
//! replaces the exe at the same path, so that prompt is unreliable (or a stale Windows-made "block" rule silently applies).
//! So the manager does what well-behaved Windows servers do: it checks for an inbound allow rule for the exe, and when there is
//! none (or a block rule, or the exe changed since the user said "Not now") it asks with its own dialog; "Allow" runs
//! `netsh advfirewall firewall add rule` ELEVATED (the UAC prompt). Never silently.
//!
//! The pure parts (rule name, command lines, parsing, the decision) are tested everywhere; the Windows calls (PowerShell to read
//! the rules, `Start-Process -Verb RunAs` to change them) exist only under `cfg(windows)`.

// (the Windows calls are the only users of the command builders; the Linux test VM compiles them for their tests)
#![cfg_attr(not(windows), allow(dead_code))]

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};

/// File in the app folder: what the user answered for which exe.
pub const STATE_FILE: &str = "firewall.json";

/// What the rules of the firewall say about the exe (inbound rules whose program is the exe).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    /// An enabled allow rule covers the private or public profile and nothing blocks.
    Allowed,
    /// No usable rule.
    Missing,
    /// An enabled block rule exists (it beats every allow rule).
    Blocked,
}

/// One inbound rule of the exe, as read from the firewall.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RuleInfo {
    pub name: String,
    pub enabled: bool,
    pub allow: bool,
    /// The firewall profiles the rule applies to (`Any`, `Private`, `Public`, `Domain`; lower case).
    pub profiles: Vec<String>,
}

/// What the user answered last (`firewall.json`).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct Stored {
    /// Full path of the exe the answer was for.
    pub exe: String,
    /// [`fingerprint`] of that exe.
    pub fingerprint: String,
    /// `allowed` or `declined`.
    pub answer: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reason {
    /// No allow rule (first start, or the rule was removed).
    NoRule,
    /// A block rule applies (an old Windows prompt answered "Cancel").
    Blocked,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Need {
    No,
    Ask(Reason),
}

/// The dialog's decision. `listens_beyond_loopback` is false for `--host 127.0.0.1` (no rule needed). A "Not now" is remembered for
/// the exe it was said for: the dialog comes back when the exe (path or content) changed, i.e. after an update.
pub fn needs_rule(listens_beyond_loopback: bool, verdict: Verdict, stored: Option<&Stored>, exe: &str, fingerprint: &str) -> Need {
    if !listens_beyond_loopback || verdict == Verdict::Allowed {
        return Need::No;
    }
    let declined_for_this_exe = stored.is_some_and(|s| s.answer == "declined" && s.exe == exe && s.fingerprint == fingerprint);
    if declined_for_this_exe {
        return Need::No;
    }
    Need::Ask(if verdict == Verdict::Blocked { Reason::Blocked } else { Reason::NoRule })
}

/// False for the loopback addresses and an empty `--host` (mc_serve then listens on 127.0.0.1): no rule needed.
pub fn listens_beyond_loopback(host: &str) -> bool {
    let h = host.trim();
    !(h.is_empty() || h == "localhost" || h == "::1" || h.starts_with("127."))
}

/// Allowed / Blocked / Missing from the inbound rules of the exe.
pub fn verdict(rules: &[RuleInfo]) -> Verdict {
    let covers = |r: &RuleInfo| r.profiles.is_empty() || r.profiles.iter().any(|p| matches!(p.as_str(), "any" | "all" | "private" | "public"));
    if rules.iter().any(|r| r.enabled && !r.allow && covers(r)) {
        Verdict::Blocked
    } else if rules.iter().any(|r| r.enabled && r.allow && covers(r)) {
        Verdict::Allowed
    } else {
        Verdict::Missing
    }
}

/// Parses the JSON that [`query_script`] prints: nothing, one object, or an array of `{Name, Enabled, Action, Profile}`.
pub fn parse_rules(json: &str) -> Result<Vec<RuleInfo>, String> {
    let json = json.trim().trim_start_matches('\u{feff}');
    if json.is_empty() {
        return Ok(Vec::new());
    }
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("firewall rules: {e}"))?;
    let items = match v {
        serde_json::Value::Array(a) => a,
        o @ serde_json::Value::Object(_) => vec![o],
        serde_json::Value::Null => Vec::new(),
        _ => return Err("firewall rules: unexpected output".into()),
    };
    // (the enum values are English names whatever the Windows language: "True", "Allow", "Private, Public")
    let text = |v: &serde_json::Value, k: &str| v.get(k).map(|x| x.as_str().map(str::to_owned).unwrap_or_else(|| x.to_string())).unwrap_or_default();
    Ok(items
        .iter()
        .map(|i| RuleInfo {
            name: text(i, "DisplayName"),
            enabled: text(i, "Enabled").eq_ignore_ascii_case("true") || text(i, "Enabled") == "1",
            allow: text(i, "Action").eq_ignore_ascii_case("allow") || text(i, "Action") == "2",
            profiles: text(i, "Profile").split(',').map(|p| p.trim().to_ascii_lowercase()).filter(|p| !p.is_empty()).collect(),
        })
        .collect())
}

/// The name of our rule: one per exe path (two copies of the manager do not replace each other's rule).
pub fn rule_name(exe: &str) -> String {
    format!("MC-RS server ({:08x})", (fnv1a(exe.to_ascii_lowercase().as_bytes()) & 0xffff_ffff) as u32)
}

/// FNV-1a, 64 bit.
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Size and FNV-1a of the file: changes whenever an update replaces the exe.
pub fn fingerprint(path: &Path) -> std::io::Result<String> {
    use std::io::Read;
    let mut f = std::fs::File::open(path)?;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut len = 0u64;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        len += n as u64;
        for &b in &buf[..n] {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    Ok(format!("{len}-{h:016x}"))
}

/// `'text'` as a PowerShell single-quoted string.
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// The PowerShell that lists the inbound rules of the exe as JSON (read only, no admin needed).
pub fn query_script(exe: &str) -> String {
    format!(
        "$ErrorActionPreference='SilentlyContinue'; $p={}; \
         $r=@(Get-NetFirewallApplicationFilter | Where-Object {{ $_.Program -ieq $p }} | Get-NetFirewallRule | Where-Object {{ $_.Direction -eq 'Inbound' }} | \
         ForEach-Object {{ [pscustomobject]@{{ DisplayName=[string]$_.DisplayName; Enabled=[string]$_.Enabled; Action=[string]$_.Action; Profile=[string]$_.Profile }} }}); \
         if ($r.Count -eq 0) {{ '[]' }} else {{ ConvertTo-Json -InputObject $r -Compress }}",
        ps_quote(exe)
    )
}

/// The two `netsh` commands, run in one elevated `cmd /c`: drop the stale rules of this program (ours and Windows' own prompt
/// rules, inbound only), then add one allow rule for the private and public profiles. A program rule covers every port and protocol
/// the server opens (game, query, rcon), so no extra port rule is needed.
pub fn netsh_command_line(exe: &str) -> String {
    let name = rule_name(exe);
    format!(
        "netsh advfirewall firewall delete rule name=all dir=in program=\"{exe}\" & \
         netsh advfirewall firewall add rule name=\"{name}\" dir=in action=allow program=\"{exe}\" enable=yes profile=private,public"
    )
}

/// The PowerShell that runs [`netsh_command_line`] elevated (UAC) and exits with its exit code; 1223-style cancel gives a failure.
pub fn elevate_script(exe: &str) -> String {
    format!(
        "try {{ $p = Start-Process -FilePath {} -ArgumentList {} -Verb RunAs -WindowStyle Hidden -Wait -PassThru; exit $p.ExitCode }} catch {{ exit 1223 }}",
        // (absolute path: a planted cmd.exe in the current folder must not run elevated; update audit 2026-11-11)
        ps_quote(&mc_update::sysutil::system_tool("cmd.exe").to_string_lossy()),
        ps_quote(&format!("/c {}", netsh_command_line(exe)))
    )
}

/// `-EncodedCommand` payload: base64 of the UTF-16LE script (no quoting problems at all).
pub fn encode_command(script: &str) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(windows)]
fn powershell(script: &str) -> Result<(i32, String), String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new(mc_update::sysutil::powershell_exe())
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand", &encode_command(script)])
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| format!("powershell: {e}"))?;
    Ok((out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned()))
}

/// Reads the rules of the exe from the firewall (Windows only).
fn read_verdict(exe: &str) -> Result<Verdict, String> {
    #[cfg(windows)]
    {
        let (code, out) = powershell(&query_script(exe))?;
        if code != 0 {
            return Err(format!("could not read the firewall rules (powershell exit {code})"));
        }
        Ok(verdict(&parse_rules(&out)?))
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        Err("only on Windows".into())
    }
}

/// Adds the allow rule with a UAC prompt (Windows only). Err text for a cancelled prompt or a failure.
fn run_allow(exe: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        match powershell(&elevate_script(exe))? {
            (0, _) => Ok(()),
            (1223, _) => Err("The administrator prompt was cancelled: nothing was changed.".into()),
            (code, _) => Err(format!("netsh failed (exit {code}): the rule was not added.")),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = exe;
        Err("only on Windows".into())
    }
}

/// What the Console tab shows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Status {
    /// Not Windows, or no `mc_serve.exe` found: nothing to show.
    Unsupported,
    Checking,
    Known(Verdict),
    /// The rules could not be read.
    Failed(String),
}

enum Event {
    Checked { fingerprint: String, result: Result<Verdict, String> },
    Allowed(Result<(), String>),
}

/// The manager's firewall state: the status of the exe, the dialog, and the background calls.
pub struct Firewall {
    exe: Option<PathBuf>,
    state_file: PathBuf,
    pub status: Status,
    fingerprint: String,
    stored: Option<Stored>,
    /// The dialog is open.
    pub dialog: bool,
    /// A server was started before the check finished: ask as soon as it has.
    ask_when_ready: bool,
    /// Why the dialog is (or was last) shown.
    pub reason: Option<Reason>,
    pub busy: bool,
    pub message: Option<(bool, String)>,
    rx: Option<Receiver<Event>>,
}

impl Firewall {
    pub fn new(exe: Option<PathBuf>, app_dir: &Path) -> Self {
        Self::with_state_file(exe, app_dir.join(STATE_FILE))
    }

    /// The same for another program with its own answer file (INST-2: the Builds host is the manager's own exe).
    pub fn with_state_file(exe: Option<PathBuf>, state_file: PathBuf) -> Self {
        let stored = std::fs::read_to_string(&state_file).ok().and_then(|t| serde_json::from_str(&t).ok());
        let status = if cfg!(windows) && exe.is_some() { Status::Checking } else { Status::Unsupported };
        Self { exe, state_file, status, fingerprint: String::new(), stored, dialog: false, ask_when_ready: false, reason: None, busy: false, message: None, rx: None }
    }

    pub fn exe_text(&self) -> Option<String> {
        self.exe.as_ref().map(|e| e.display().to_string())
    }

    /// Reads the fingerprint and the rules in the background.
    pub fn begin_check(&mut self) {
        let Some(exe) = self.exe.clone() else { return };
        if self.status == Status::Unsupported || self.busy {
            return;
        }
        self.busy = true;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let fingerprint = fingerprint(&exe).unwrap_or_default();
            let result = read_verdict(&exe.display().to_string());
            let _ = tx.send(Event::Checked { fingerprint, result });
        });
    }

    /// Takes the answers of the background calls; true when something changed (repaint).
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        let Ok(ev) = rx.try_recv() else { return false };
        self.rx = None;
        self.busy = false;
        match ev {
            Event::Checked { fingerprint, result } => {
                self.fingerprint = fingerprint;
                match result {
                    Ok(v) => {
                        self.status = Status::Known(v);
                        if v == Verdict::Allowed {
                            self.remember("allowed");
                        }
                        if self.ask_when_ready {
                            self.ask_when_ready = false;
                            self.maybe_ask(true);
                        }
                    }
                    Err(e) => self.status = Status::Failed(e),
                }
            }
            Event::Allowed(Ok(())) => {
                self.message = Some((true, "The firewall rule was added.".into()));
                self.dialog = false;
                self.remember("allowed");
                self.status = Status::Checking;
                self.begin_check();
            }
            Event::Allowed(Err(e)) => self.message = Some((false, e)),
        }
        true
    }

    /// A server is being started: open the dialog when it needs the rule (once per start, not when the user said "Not now" for this exe).
    pub fn on_server_start(&mut self, listens_beyond_loopback: bool) {
        match self.status {
            Status::Checking => self.ask_when_ready = listens_beyond_loopback,
            Status::Known(_) => self.maybe_ask(listens_beyond_loopback),
            _ => {}
        }
    }

    fn maybe_ask(&mut self, listens_beyond_loopback: bool) {
        let (Status::Known(v), Some(exe)) = (&self.status, self.exe_text()) else { return };
        if let Need::Ask(reason) = needs_rule(listens_beyond_loopback, *v, self.stored.as_ref(), &exe, &self.fingerprint) {
            self.reason = Some(reason);
            self.dialog = true;
            self.message = None;
        }
    }

    /// "Allow": the elevated netsh call in the background.
    pub fn allow(&mut self) {
        let Some(exe) = self.exe_text() else { return };
        if self.busy {
            return;
        }
        self.busy = true;
        self.message = None;
        let (tx, rx) = channel();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(Event::Allowed(run_allow(&exe)));
        });
    }

    /// "Not now": remembered for this exe until an update changes it.
    pub fn decline(&mut self) {
        self.dialog = false;
        self.remember("declined");
    }

    fn remember(&mut self, answer: &str) {
        let Some(exe) = self.exe_text() else { return };
        let s = Stored { exe, fingerprint: self.fingerprint.clone(), answer: answer.to_string() };
        if self.stored.as_ref() != Some(&s) {
            if let Ok(t) = serde_json::to_string_pretty(&s) {
                let _ = std::fs::write(&self.state_file, t);
            }
            self.stored = Some(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Games\MC RS\mc_serve.exe";

    fn stored(answer: &str, exe: &str, fp: &str) -> Stored {
        Stored { exe: exe.into(), fingerprint: fp.into(), answer: answer.into() }
    }

    fn rule(allow: bool, enabled: bool, profiles: &[&str]) -> RuleInfo {
        RuleInfo { name: "r".into(), enabled, allow, profiles: profiles.iter().map(|p| p.to_string()).collect() }
    }

    #[test]
    fn rule_name_is_stable_per_path_and_ignores_case() {
        assert_eq!(rule_name(EXE), rule_name(&EXE.to_uppercase()));
        assert_ne!(rule_name(EXE), rule_name(r"D:\other\mc_serve.exe"));
        assert!(rule_name(EXE).starts_with("MC-RS server ("));
    }

    #[test]
    fn netsh_line_replaces_stale_rules_then_adds_the_allow_rule() {
        let line = netsh_command_line(EXE);
        let (del, add) = line.split_once(" & ").unwrap();
        assert_eq!(del, format!("netsh advfirewall firewall delete rule name=all dir=in program=\"{EXE}\""));
        assert!(add.starts_with(&format!("netsh advfirewall firewall add rule name=\"{}\" dir=in action=allow program=\"{EXE}\"", rule_name(EXE))));
        assert!(add.ends_with("enable=yes profile=private,public"));
    }

    #[test]
    fn elevated_script_runs_cmd_as_admin_and_quotes_apostrophes() {
        let s = elevate_script(r"C:\Bob's Games\mc_serve.exe");
        assert!(s.contains("-Verb RunAs") && s.contains("-Wait") && s.contains("-FilePath '") && s.to_ascii_lowercase().contains("cmd.exe' -ArgumentList") && !s.contains("-FilePath cmd.exe"));
        assert!(s.contains("Bob''s Games"), "{s}");
        assert!(s.contains("catch { exit 1223 }"));
        let q = query_script(r"C:\Bob's\mc_serve.exe");
        assert!(q.contains("$p='C:\\Bob''s\\mc_serve.exe'"), "{q}");
    }

    #[test]
    fn encoded_command_is_base64_of_utf16le() {
        // "Man" as UTF-16LE is 4D 00 61 00 6E 00
        assert_eq!(encode_command("Man"), "TQBhAG4A");
        assert_eq!(encode_command("a"), "YQA=");
        assert_eq!(encode_command(""), "");
    }

    #[test]
    fn rules_parse_from_none_one_or_many() {
        assert_eq!(parse_rules("").unwrap(), vec![]);
        assert_eq!(parse_rules("[]").unwrap(), vec![]);
        let one = r#"{"DisplayName":"mc_serve.exe","Enabled":"True","Action":"Allow","Profile":"Private, Public"}"#;
        let r = parse_rules(one).unwrap();
        assert_eq!(r, vec![RuleInfo { name: "mc_serve.exe".into(), enabled: true, allow: true, profiles: vec!["private".into(), "public".into()] }]);
        let two = format!("\u{feff}[{one},{{\"DisplayName\":\"x\",\"Enabled\":\"False\",\"Action\":\"Block\",\"Profile\":\"Any\"}}]");
        let r = parse_rules(&two).unwrap();
        assert_eq!(r.len(), 2);
        assert!(!r[1].enabled && !r[1].allow && r[1].profiles == ["any"]);
        assert!(parse_rules("not json").is_err());
    }

    #[test]
    fn verdict_from_rules() {
        assert_eq!(verdict(&[]), Verdict::Missing);
        assert_eq!(verdict(&[rule(true, true, &["private"])]), Verdict::Allowed);
        assert_eq!(verdict(&[rule(true, true, &["domain"])]), Verdict::Missing, "a domain-only rule does not cover a home network");
        assert_eq!(verdict(&[rule(true, false, &["any"])]), Verdict::Missing, "disabled");
        assert_eq!(verdict(&[rule(true, true, &["any"]), rule(false, true, &["public"])]), Verdict::Blocked, "a block beats an allow");
        assert_eq!(verdict(&[rule(true, true, &["any"]), rule(false, false, &["any"])]), Verdict::Allowed, "a disabled block does not count");
    }

    #[test]
    fn loopback_hosts_need_no_rule() {
        for h in ["", " ", "127.0.0.1", "localhost", "::1"] {
            assert!(!listens_beyond_loopback(h), "{h:?}");
        }
        for h in ["0.0.0.0", "::", "192.168.1.5"] {
            assert!(listens_beyond_loopback(h), "{h:?}");
        }
    }

    #[test]
    fn needs_rule_decision() {
        let fp = "10-aa";
        // first start, no rule
        assert_eq!(needs_rule(true, Verdict::Missing, None, EXE, fp), Need::Ask(Reason::NoRule));
        // a block rule
        assert_eq!(needs_rule(true, Verdict::Blocked, None, EXE, fp), Need::Ask(Reason::Blocked));
        // rule present: nothing to do, even for a changed exe (the rule is keyed by the path)
        assert_eq!(needs_rule(true, Verdict::Allowed, Some(&stored("allowed", EXE, "old")), EXE, fp), Need::No);
        // loopback only: no rule needed
        assert_eq!(needs_rule(false, Verdict::Missing, None, EXE, fp), Need::No);
        // "Not now" is remembered for the same exe ...
        assert_eq!(needs_rule(true, Verdict::Missing, Some(&stored("declined", EXE, fp)), EXE, fp), Need::No);
        // ... and asked again after an update changed the exe, or when it moved
        assert_eq!(needs_rule(true, Verdict::Missing, Some(&stored("declined", EXE, "old")), EXE, fp), Need::Ask(Reason::NoRule));
        assert_eq!(needs_rule(true, Verdict::Missing, Some(&stored("declined", r"D:\x\mc_serve.exe", fp)), EXE, fp), Need::Ask(Reason::NoRule));
        // an earlier "allowed" whose rule is gone asks again
        assert_eq!(needs_rule(true, Verdict::Missing, Some(&stored("allowed", EXE, fp)), EXE, fp), Need::Ask(Reason::NoRule));
    }

    #[test]
    fn fingerprint_changes_with_the_content() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("mc_serve.exe");
        std::fs::write(&p, "version one").unwrap();
        let a = fingerprint(&p).unwrap();
        assert_eq!(a, fingerprint(&p).unwrap());
        std::fs::write(&p, "version two").unwrap();
        assert_ne!(a, fingerprint(&p).unwrap());
        assert!(fingerprint(&dir.path().join("missing")).is_err());
    }

    #[test]
    fn state_without_an_exe_or_off_windows_stays_silent() {
        let dir = tempfile::tempdir().unwrap();
        let mut fw = Firewall::new(None, dir.path());
        assert_eq!(fw.status, Status::Unsupported);
        fw.begin_check();
        fw.on_server_start(true);
        assert!(!fw.dialog && !fw.poll());
        // "Not now" with no exe writes nothing
        fw.decline();
        assert!(!dir.path().join(STATE_FILE).exists());
    }

    #[test]
    fn declining_is_stored_and_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("mc_serve.exe");
        std::fs::write(&exe, "x").unwrap();
        let mut fw = Firewall::new(Some(exe.clone()), dir.path());
        fw.fingerprint = fingerprint(&exe).unwrap();
        fw.status = Status::Known(Verdict::Missing);
        fw.on_server_start(true);
        assert!(fw.dialog && fw.reason == Some(Reason::NoRule));
        fw.decline();
        assert!(!fw.dialog);
        fw.on_server_start(true);
        assert!(!fw.dialog, "said Not now for this exe");
        // a new run of the manager reads the answer
        let mut fw2 = Firewall::new(Some(exe.clone()), dir.path());
        fw2.fingerprint = fingerprint(&exe).unwrap();
        fw2.status = Status::Known(Verdict::Missing);
        fw2.on_server_start(true);
        assert!(!fw2.dialog);
        // an update replaced the exe: asked again
        std::fs::write(&exe, "new build").unwrap();
        let mut fw3 = Firewall::new(Some(exe.clone()), dir.path());
        fw3.fingerprint = fingerprint(&exe).unwrap();
        fw3.status = Status::Known(Verdict::Missing);
        fw3.on_server_start(true);
        assert!(fw3.dialog);
    }
}
