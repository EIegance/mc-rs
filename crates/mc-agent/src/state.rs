//! The agent's files (plan section 5, "Layout on the machine"): paths, `config.json`, `servers/<name>.json`, `paired.json`, `pair-code.json`,
//! and the [`FilePolicy`] that lets the acceptor of `mc-remote` read them (pair code valid / burnt, key paired).

use mc_remote::{AgentPolicy, PairCode, CODE_TTL};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::net::IpAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

pub const DEFAULT_ROOT: &str = "/var/lib/mc-agent";
pub const DEFAULT_PORT: u16 = 25590;
pub const SERVICE_USER: &str = "mc-agent";

pub fn now_unix() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Every path the agent uses, under one root (`/var/lib/mc-agent`; a temp folder in the tests).
#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Paths { root: root.into() }
    }
    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }
    pub fn agent_exe(&self) -> PathBuf {
        self.bin().join("mc-agent")
    }
    pub fn builds(&self) -> PathBuf {
        self.root.join("builds")
    }
    /// `builds/current`: a symlink to the build in use.
    pub fn current(&self) -> PathBuf {
        self.builds().join("current")
    }
    pub fn servers(&self) -> PathBuf {
        self.root.join("servers")
    }
    pub fn server_dir(&self, name: &str) -> PathBuf {
        self.servers().join(name)
    }
    pub fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }
    pub fn state(&self) -> PathBuf {
        self.root.join("state")
    }
    pub fn key(&self) -> PathBuf {
        self.state().join("agent.key")
    }
    pub fn paired(&self) -> PathBuf {
        self.state().join("paired.json")
    }
    pub fn pair_code(&self) -> PathBuf {
        self.state().join("pair-code.json")
    }
    pub fn config(&self) -> PathBuf {
        self.state().join("config.json")
    }
    pub fn server_cfg_dir(&self) -> PathBuf {
        self.state().join("servers")
    }
    pub fn server_cfg(&self, name: &str) -> PathBuf {
        self.server_cfg_dir().join(format!("{name}.json"))
    }
    pub fn incoming(&self) -> PathBuf {
        self.state().join("incoming")
    }
    /// The user's own `client.jar` (English console text), uploaded by `agent.put_lang_jar`.
    pub fn lang_jar(&self) -> PathBuf {
        self.state().join("lang").join("client.jar")
    }
    /// Creates the folders of the layout.
    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        for d in [self.root.clone(), self.bin(), self.builds(), self.servers(), self.backups()] {
            std::fs::create_dir_all(d)?;
        }
        // The state folder holds the key and the pairing files: new ones are 0700 whatever the umask.
        for d in [self.state(), self.server_cfg_dir(), self.incoming(), self.lang_jar().parent().map(Path::to_path_buf).unwrap_or_default()] {
            mc_remote::create_private_dir(&d)?;
        }
        Ok(())
    }
}

fn load_json<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    std::fs::read_to_string(path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_json<T: Serialize>(path: &Path, v: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    mc_remote::write_private_file(path, text.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))
}

// ---- config.json ----

/// `state/config.json`: `{port: 25590, bind: "0.0.0.0", name, remote_access: "lan"}`.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(default)]
pub struct AgentConfig {
    pub port: u16,
    pub bind: String,
    pub name: String,
    /// Who may manage this host: `"lan"` (default: private source addresses only) or `"any"` (the internet too). Anything else reads as `"lan"`.
    pub remote_access: String,
}

impl Default for AgentConfig {
    fn default() -> Self {
        AgentConfig { port: DEFAULT_PORT, bind: "0.0.0.0".into(), name: host_name(), remote_access: ACCESS_LAN.into() }
    }
}

pub const ACCESS_LAN: &str = "lan";
pub const ACCESS_ANY: &str = "any";

/// What a Manager outside the private ranges is told (the user's wording, 2026-11-27).
pub const LAN_ONLY_REFUSAL: &str = "This agent only accepts managers on its local network; on the Linux PC run `sudo mc-agent install --allow-internet` or switch it on the Host tab";

/// The private IPv4 ranges the LAN-only mode accepts (`a.b.c.d`, prefix length): 10/8, 172.16/12, 192.168/16, link-local 169.254/16, loopback
/// 127/8 and 100.64/10 (Tailscale / CGNAT). The firewall rules are generated from the same table.
pub const PRIVATE_V4: [([u8; 4], u8); 6] = [([10, 0, 0, 0], 8), ([172, 16, 0, 0], 12), ([192, 168, 0, 0], 16), ([169, 254, 0, 0], 16), ([127, 0, 0, 0], 8), ([100, 64, 0, 0], 10)];
/// The IPv6 ranges: unique-local fc00::/7 and link-local fe80::/10 (loopback `::1` is always accepted by the classifier).
pub const PRIVATE_V6: [&str; 2] = ["fc00::/7", "fe80::/10"];

/// Is `ip` a private / local source address? v4-mapped IPv6 (`::ffff:192.168.1.5`) counts as its IPv4 form.
pub fn is_private_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let o = u32::from(v4);
            PRIVATE_V4.iter().any(|(net, bits)| {
                let mask = u32::MAX << (32 - u32::from(*bits));
                o & mask == u32::from_be_bytes(*net) & mask
            })
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
        }
    }
}

impl AgentConfig {
    /// The internet may manage this host (`remote_access = "any"`).
    pub fn remote_any(&self) -> bool {
        self.remote_access.trim().eq_ignore_ascii_case(ACCESS_ANY)
    }

    pub fn load(paths: &Paths) -> Self {
        load_json(&paths.config())
    }
    pub fn save(&self, paths: &Paths) -> Result<(), String> {
        save_json(&paths.config(), self)
    }
}

/// The machine's host name (`/proc/sys/kernel/hostname`, `HOSTNAME`), else `mc-agent`.
pub fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "mc-agent".into())
}

// ---- servers/<name>.json ----

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(default)]
pub struct BackupCfg {
    pub every_hours: u32,
    /// `HH:MM`, machine local time.
    pub at: String,
    pub keep: u32,
    pub only_if_played: bool,
}

impl Default for BackupCfg {
    fn default() -> Self {
        BackupCfg { every_hours: 24, at: "04:00".into(), keep: 7, only_if_played: true }
    }
}

/// `state/servers/<name>.json`: the supervision settings of one server.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[serde(default)]
pub struct ServerConfig {
    /// Set by start, cleared by stop: the daemon starts the server at boot when this and `start_at_boot` are set.
    pub desired_running: bool,
    pub auto_restart: bool,
    pub start_at_boot: bool,
    /// L5: a server in `crashed` after the crash-loop stop is started again once an hour (default on).
    pub retry_crashed_hourly: bool,
    pub backup: BackupCfg,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig { desired_running: false, auto_restart: true, start_at_boot: true, retry_crashed_hourly: true, backup: BackupCfg::default() }
    }
}

impl ServerConfig {
    pub fn load(paths: &Paths, name: &str) -> Self {
        load_json(&paths.server_cfg(name))
    }
    pub fn save(&self, paths: &Paths, name: &str) -> Result<(), String> {
        save_json(&paths.server_cfg(name), self)
    }
}

/// `HH:MM` with a valid hour and minute.
pub fn valid_clock(s: &str) -> bool {
    let Some((h, m)) = s.split_once(':') else { return false };
    s.len() == 5 && h.len() == 2 && m.len() == 2 && h.parse::<u32>().is_ok_and(|h| h < 24) && m.parse::<u32>().is_ok_and(|m| m < 60)
}

// ---- paired.json ----

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct PairedPc {
    pub name: String,
    /// The PC's x25519 public key, lowercase hex.
    pub pubkey: String,
    pub paired_unix: u64,
}

impl PairedPc {
    pub fn key(&self) -> Option<[u8; 32]> {
        unhex32(&self.pubkey)
    }
}

pub fn unhex32(s: &str) -> Option<[u8; 32]> {
    mc_update::sha::unhex32(s)
}

pub fn hex(b: &[u8]) -> String {
    mc_remote::keys::hex(b)
}

/// The paired PCs, reloaded when the file's mtime or length changes (the CLI edits it too).
pub struct PairedStore {
    path: PathBuf,
    cache: Mutex<PairedCache>,
}

/// The file's (mtime, length) when last read, and what it held.
type PairedCache = (Option<(SystemTime, u64)>, Vec<PairedPc>);

impl PairedStore {
    pub fn new(paths: &Paths) -> Self {
        PairedStore { path: paths.paired(), cache: Mutex::new((None, Vec::new())) }
    }

    fn stamp(&self) -> Option<(SystemTime, u64)> {
        std::fs::metadata(&self.path).ok().map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()))
    }

    pub fn list(&self) -> Vec<PairedPc> {
        let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let now = self.stamp();
        if g.0 != now || now.is_none() {
            g.1 = load_json(&self.path);
            g.0 = now;
        }
        g.1.clone()
    }

    pub fn is_paired(&self, key: &[u8; 32]) -> bool {
        self.list().iter().any(|p| p.key().as_ref() == Some(key))
    }

    fn write(&self, list: &[PairedPc]) -> Result<(), String> {
        save_json(&self.path, &list)?;
        let mut g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        g.0 = None; // reload on the next read
        Ok(())
    }

    /// Adds (or renames) a PC; a name already used by another key becomes `name (2)`. Returns the stored name.
    pub fn add(&self, name: &str, key: &[u8; 32]) -> Result<String, String> {
        let mut list = self.list();
        let hexkey = hex(key);
        let base = {
            let t: String = name.chars().filter(|c| !c.is_control()).take(48).collect();
            let t = t.trim().to_string();
            if t.is_empty() { "PC".to_string() } else { t }
        };
        list.retain(|p| p.pubkey != hexkey);
        let mut stored = base.clone();
        let mut n = 2;
        while list.iter().any(|p| p.name == stored) {
            stored = format!("{base} ({n})");
            n += 1;
        }
        list.push(PairedPc { name: stored.clone(), pubkey: hexkey, paired_unix: now_unix() });
        self.write(&list)?;
        Ok(stored)
    }

    /// Removes the PCs with this name (or this key); returns how many went.
    pub fn remove_name(&self, name: &str) -> Result<usize, String> {
        let mut list = self.list();
        let before = list.len();
        list.retain(|p| p.name != name);
        let n = before - list.len();
        if n > 0 {
            self.write(&list)?;
        }
        Ok(n)
    }

    pub fn remove_key(&self, key: &[u8; 32]) -> Result<usize, String> {
        let hexkey = hex(key);
        let mut list = self.list();
        let before = list.len();
        list.retain(|p| p.pubkey != hexkey);
        let n = before - list.len();
        if n > 0 {
            self.write(&list)?;
        }
        Ok(n)
    }

    pub fn remove_all(&self) -> Result<usize, String> {
        let n = self.list().len();
        self.write(&[])?;
        Ok(n)
    }
}

// ---- pair-code.json ----

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct CodeFile {
    /// The normalised code (8 Crockford base32 symbols).
    pub code: String,
    pub expires_unix: u64,
}

/// Makes a new pair code valid for [`CODE_TTL`], writes `state/pair-code.json` (0600) and returns the code as shown (`K7QF-2MXD`).
pub fn write_new_code(paths: &Paths) -> Result<String, String> {
    let (_, shown) = PairCode::generate(CODE_TTL).map_err(|e| e.to_string())?;
    let code = mc_remote::normalise_code(&shown).ok_or("internal: a generated code does not normalise")?;
    save_json(&paths.pair_code(), &CodeFile { code, expires_unix: now_unix() + CODE_TTL.as_secs() })?;
    Ok(shown)
}

pub fn read_code(paths: &Paths) -> Option<CodeFile> {
    let f: CodeFile = std::fs::read_to_string(paths.pair_code()).ok().and_then(|t| serde_json::from_str(&t).ok())?;
    (mc_remote::normalise_code(&f.code).as_deref() == Some(f.code.as_str()) && f.expires_unix > now_unix()).then_some(f)
}

pub fn clear_code(paths: &Paths) {
    let _ = std::fs::remove_file(paths.pair_code());
}

// ---- the policy ----

struct CodeState {
    current: Option<(String, PairCode)>,
    last_read: Option<Instant>,
}

/// `mc_remote::AgentPolicy` over the state files: the pair code is read from `pair-code.json` (re-read at most every `poll`, 2 s in the
/// daemon) and the file is deleted when the code is used, expired or burnt; paired keys come from `paired.json`.
pub struct FilePolicy {
    paths: Paths,
    pub paired: PairedStore,
    code: Mutex<CodeState>,
    poll: Duration,
    /// Only private source addresses may connect (the default; switched live by `agent.access.set`).
    lan_only: AtomicBool,
    /// Rate limit of the refusal log line, and the refusals since the last line.
    refused_log: Mutex<(Option<Instant>, u32)>,
}

impl FilePolicy {
    pub fn new(paths: &Paths, poll: Duration) -> Self {
        FilePolicy { paths: paths.clone(), paired: PairedStore::new(paths), code: Mutex::new(CodeState { current: None, last_read: None }), poll, lan_only: AtomicBool::new(true), refused_log: Mutex::new((None, 0)) }
    }

    /// `remote_access = "any"` (true) or `"lan"` (false), live.
    pub fn set_remote_any(&self, any: bool) {
        self.lan_only.store(!any, Ordering::Relaxed);
    }

    pub fn remote_any(&self) -> bool {
        !self.lan_only.load(Ordering::Relaxed)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CodeState> {
        self.code.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Re-reads the code file when `poll` has passed; deletes the file of a code that can no longer be used.
    pub fn refresh(&self) {
        let mut g = self.lock();
        if g.last_read.is_some_and(|t| t.elapsed() < self.poll) {
            return;
        }
        g.last_read = Some(Instant::now());
        match read_code(&self.paths) {
            Some(f) => {
                if g.current.as_ref().map(|(c, _)| c.as_str()) != Some(f.code.as_str()) {
                    let ttl = Duration::from_secs(f.expires_unix.saturating_sub(now_unix()));
                    g.current = PairCode::from_text(&f.code, ttl).map(|p| (f.code.clone(), p));
                }
            }
            None => {
                if g.current.is_some() || self.paths.pair_code().exists() {
                    clear_code(&self.paths);
                }
                g.current = None;
            }
        }
        if g.current.as_ref().is_some_and(|(_, p)| p.secret().is_none()) {
            clear_code(&self.paths);
            g.current = None;
        }
    }

    /// `pair.finish` succeeded: stores the PC and burns the code. Returns the stored name.
    pub fn finish_pairing(&self, name: &str, key: &[u8; 32]) -> Result<String, String> {
        let stored = self.paired.add(name, key)?;
        let mut g = self.lock();
        if let Some((_, p)) = &g.current {
            p.mark_used();
        }
        g.current = None;
        clear_code(&self.paths);
        Ok(stored)
    }

    /// The pair code is active right now (for `status`).
    pub fn code_active(&self) -> bool {
        self.pair_code().is_some()
    }
}

impl AgentPolicy for FilePolicy {
    fn pair_code(&self) -> Option<String> {
        self.refresh();
        self.lock().current.as_ref().and_then(|(_, p)| p.secret())
    }

    fn pair_failed(&self) {
        let mut g = self.lock();
        if let Some((_, p)) = &g.current {
            p.record_failure();
            if p.is_burnt() {
                clear_code(&self.paths);
                g.current = None;
            }
        }
    }

    fn is_paired(&self, key: &[u8; 32]) -> bool {
        self.paired.is_paired(key)
    }

    fn check_peer(&self, ip: IpAddr) -> Result<(), String> {
        if !self.lan_only.load(Ordering::Relaxed) || is_private_ip(ip) {
            return Ok(());
        }
        // one log line a minute, counting what it stands for
        let mut g = self.refused_log.lock().unwrap_or_else(|e| e.into_inner());
        g.1 += 1;
        if g.0.is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
            eprintln!("mc-agent: refused a manager connection from {ip} ({} since the last line): this agent only accepts private (local network) addresses; `sudo mc-agent install --allow-internet` or the Host tab switch \"Manage from the internet\" allows others", g.1);
            *g = (Some(Instant::now()), 0);
        }
        Err(LAN_ONLY_REFUSAL.to_string())
    }
}

// ---- unix helpers (owner of the files, root check) ----

#[cfg(unix)]
pub fn getuid() -> u32 {
    // SAFETY: getuid has no preconditions.
    unsafe { libc::getuid() }
}

#[cfg(not(unix))]
pub fn getuid() -> u32 {
    1
}

/// `(uid, gid)` of a system user.
#[cfg(unix)]
pub fn lookup_user(name: &str) -> Option<(u32, u32)> {
    let c = std::ffi::CString::new(name).ok()?;
    // SAFETY: getpwnam takes a NUL-terminated string and returns null or a pointer to static data that is read at once.
    unsafe {
        let p = libc::getpwnam(c.as_ptr());
        if p.is_null() {
            None
        } else {
            Some(((*p).pw_uid, (*p).pw_gid))
        }
    }
}

#[cfg(not(unix))]
pub fn lookup_user(_name: &str) -> Option<(u32, u32)> {
    None
}

// ---- privileges (`sudo mc-agent pair / unpair / status`) ----

/// What the CLI needs from the process's privileges: a seam so the tests can stand in for root.
pub trait Privileges {
    fn uid(&self) -> u32;
    fn service_user(&self) -> Option<(u32, u32)>;
    /// `setgroups(0)`, `setgid`, `setuid`; fails when the process could still get root back.
    fn drop_to(&self, uid: u32, gid: u32) -> Result<(), String>;
}

/// The real process.
pub struct RealPrivileges;

impl Privileges for RealPrivileges {
    fn uid(&self) -> u32 {
        getuid()
    }
    fn service_user(&self) -> Option<(u32, u32)> {
        lookup_user(SERVICE_USER)
    }
    #[cfg(unix)]
    fn drop_to(&self, uid: u32, gid: u32) -> Result<(), String> {
        // SAFETY: plain syscalls on this process; the CLI has no other thread running yet.
        unsafe {
            if libc::setgroups(0, std::ptr::null()) != 0 {
                return Err(format!("setgroups: {}", std::io::Error::last_os_error()));
            }
            if libc::setgid(gid as libc::gid_t) != 0 {
                return Err(format!("setgid: {}", std::io::Error::last_os_error()));
            }
            if libc::setuid(uid as libc::uid_t) != 0 {
                return Err(format!("setuid: {}", std::io::Error::last_os_error()));
            }
            if uid != 0 && libc::setuid(0) == 0 {
                return Err("could not drop root".into());
            }
        }
        Ok(())
    }
    #[cfg(not(unix))]
    fn drop_to(&self, _uid: u32, _gid: u32) -> Result<(), String> {
        Ok(())
    }
}

/// `sudo mc-agent pair / unpair / status`: the state folder belongs to the service user, which a compromised game server controls, so root must
/// never walk or write it by path. A root process becomes the service user first (then no chown is needed either). `Ok(true)`: dropped;
/// `Ok(false)`: not root, or no service user exists (the `--no-systemd` dry path).
pub fn drop_to_service_user(p: &dyn Privileges) -> Result<bool, String> {
    if p.uid() != 0 {
        return Ok(false);
    }
    let Some((uid, gid)) = p.service_user() else { return Ok(false) };
    if uid == 0 {
        return Ok(false);
    }
    p.drop_to(uid, gid).map_err(|e| format!("cannot switch to the '{SERVICE_USER}' user: {e}"))?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_address_table() {
        let t = |s: &str| is_private_ip(s.parse().unwrap());
        for ok in ["10.0.0.1", "10.255.255.255", "172.16.0.1", "172.31.255.255", "192.168.1.20", "169.254.3.4", "127.0.0.1", "127.9.9.9", "100.64.0.1", "100.127.255.255", "fc00::1", "fd12:3456::1", "fe80::1", "febf::1", "::1", "::ffff:192.168.1.5", "::ffff:10.1.2.3", "::ffff:127.0.0.1", "::ffff:100.100.1.1"] {
            assert!(t(ok), "{ok} is private");
        }
        for no in ["8.8.8.8", "172.15.255.255", "172.32.0.1", "192.167.1.1", "192.169.0.1", "100.63.255.255", "100.128.0.1", "11.0.0.1", "169.253.1.1", "0.0.0.0", "255.255.255.255", "2001:db8::1", "2a00:1450::1", "fe00::1", "fec0::1", "fbff::1", "::", "::ffff:8.8.8.8", "::ffff:172.32.0.1"] {
            assert!(!t(no), "{no} is not private");
        }
    }

    #[test]
    fn the_policy_refuses_public_sources_in_lan_mode_and_the_switch_is_live() {
        let t = tempfile::tempdir().unwrap();
        let pol = FilePolicy::new(&Paths::new(t.path()), Duration::ZERO);
        let (lan, net): (IpAddr, IpAddr) = ("192.168.1.9".parse().unwrap(), "203.0.113.7".parse().unwrap());
        assert!(!pol.remote_any(), "the default is lan");
        assert_eq!(pol.check_peer(lan), Ok(()));
        assert_eq!(pol.check_peer(net), Err(LAN_ONLY_REFUSAL.to_string()));
        pol.set_remote_any(true);
        assert_eq!(pol.check_peer(net), Ok(()));
        pol.set_remote_any(false);
        assert!(pol.check_peer(net).is_err());
        assert!(LAN_ONLY_REFUSAL.contains("--allow-internet") && LAN_ONLY_REFUSAL.len() < 255);
    }

    #[test]
    fn config_remote_access_reads_fail_closed() {
        let c = |v: &str| serde_json::from_str::<AgentConfig>(&format!(r#"{{"remote_access":"{v}"}}"#)).unwrap();
        assert!(AgentConfig::default().remote_access == "lan" && !AgentConfig::default().remote_any());
        assert!(c("any").remote_any() && c("ANY").remote_any());
        assert!(!c("lan").remote_any() && !c("everywhere").remote_any() && !c("").remote_any());
        assert!(!serde_json::from_str::<AgentConfig>(r#"{"port":1}"#).unwrap().remote_any(), "an old config file reads as lan");
    }

    struct Fake {
        uid: u32,
        user: Option<(u32, u32)>,
        dropped: Mutex<Vec<(u32, u32)>>,
    }
    impl Privileges for Fake {
        fn uid(&self) -> u32 {
            self.uid
        }
        fn service_user(&self) -> Option<(u32, u32)> {
            self.user
        }
        fn drop_to(&self, uid: u32, gid: u32) -> Result<(), String> {
            self.dropped.lock().unwrap().push((uid, gid));
            Ok(())
        }
    }

    #[test]
    fn root_drops_to_the_service_user_and_nobody_else_does() {
        let f = |uid, user| Fake { uid, user, dropped: Mutex::new(Vec::new()) };
        let root = f(0, Some((998, 997)));
        assert_eq!(drop_to_service_user(&root), Ok(true));
        assert_eq!(*root.dropped.lock().unwrap(), vec![(998, 997)]);
        let me = f(1000, Some((998, 997)));
        assert_eq!(drop_to_service_user(&me), Ok(false));
        assert!(me.dropped.lock().unwrap().is_empty());
        let dry = f(0, None);
        assert_eq!(drop_to_service_user(&dry), Ok(false), "no service user (--no-systemd): nothing to drop to");
        assert!(dry.dropped.lock().unwrap().is_empty());
    }

    #[test]
    fn clock_and_defaults() {
        assert!(valid_clock("04:00") && valid_clock("23:59"));
        assert!(!valid_clock("24:00") && !valid_clock("4:00") && !valid_clock("04:60") && !valid_clock("0400"));
        let c = ServerConfig::default();
        assert!(c.auto_restart && c.start_at_boot && c.retry_crashed_hourly && !c.desired_running);
        assert_eq!((c.backup.every_hours, c.backup.at.as_str(), c.backup.keep, c.backup.only_if_played), (24, "04:00", 7, true));
        let partial: ServerConfig = serde_json::from_str(r#"{"auto_restart": false}"#).unwrap();
        assert!(!partial.auto_restart && partial.start_at_boot);
    }

    #[test]
    fn paired_store_adds_renames_and_removes() {
        let t = tempfile::tempdir().unwrap();
        let paths = Paths::new(t.path());
        paths.ensure_dirs().unwrap();
        let s = PairedStore::new(&paths);
        assert!(s.list().is_empty());
        let (a, b) = ([1u8; 32], [2u8; 32]);
        assert_eq!(s.add("Desk", &a).unwrap(), "Desk");
        assert_eq!(s.add("Desk", &b).unwrap(), "Desk (2)");
        assert!(s.is_paired(&a) && s.is_paired(&b) && !s.is_paired(&[3u8; 32]));
        assert_eq!(s.add("Renamed", &a).unwrap(), "Renamed", "the same key is renamed, not added twice");
        assert_eq!(s.list().len(), 2);
        assert_eq!(s.remove_name("Desk (2)").unwrap(), 1);
        assert!(!s.is_paired(&b));
        assert_eq!(s.remove_all().unwrap(), 1);
        assert!(!s.is_paired(&a));
        // another process (the CLI) edits the file: the next read sees it
        let other = PairedStore::new(&paths);
        other.add("Laptop", &b).unwrap();
        assert!(s.is_paired(&b));
    }

    #[test]
    fn the_code_file_is_the_policy_and_dies_when_used_or_burnt() {
        let t = tempfile::tempdir().unwrap();
        let paths = Paths::new(t.path());
        paths.ensure_dirs().unwrap();
        let pol = FilePolicy::new(&paths, Duration::ZERO);
        assert_eq!(pol.pair_code(), None, "no file: no pairing");
        let shown = write_new_code(&paths).unwrap();
        let code = mc_remote::normalise_code(&shown).unwrap();
        assert_eq!(pol.pair_code().as_deref(), Some(code.as_str()));
        for _ in 0..mc_remote::MAX_FAILURES {
            pol.pair_failed();
        }
        assert_eq!(pol.pair_code(), None, "burnt after 10 failures");
        assert!(!paths.pair_code().exists(), "and the file is gone");
        // a new code works again; a used one is deleted
        let shown = write_new_code(&paths).unwrap();
        assert!(pol.pair_code().is_some());
        pol.finish_pairing("PC", &[9u8; 32]).unwrap();
        assert_eq!(pol.pair_code(), None);
        assert!(!paths.pair_code().exists() && pol.is_paired(&[9u8; 32]));
        let _ = shown;
        // an expired file is not a code
        std::fs::write(paths.pair_code(), r#"{"code":"AAAAAAAA","expires_unix":1}"#).unwrap();
        assert_eq!(pol.pair_code(), None);
        assert!(!paths.pair_code().exists());
    }
}
