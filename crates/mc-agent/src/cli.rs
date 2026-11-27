//! The command line (plan section 5): `install`, `pair`, `unpair`, `status`, `uninstall`, `run`.
//!
//! Only `install` / `uninstall` need root (`pair` / `unpair` / `status` under sudo drop to the service user first: the state folder is the
//! service user's, and root must not walk it by path). `install` also puts a root-owned copy of the program on the PATH (`/usr/local/bin/mc-agent`). `--root DIR` (default `/var/lib/mc-agent`) moves the whole layout; `install --no-systemd` is the dry
//! path the tests use: no user, no `systemctl`, no `ufw`, the unit text is written to `<root>/mc-agent.service`.

use crate::daemon::{self, DaemonOptions};
use crate::state::{self, AgentConfig, Paths, Privileges, ServerConfig, DEFAULT_ROOT, SERVICE_USER};
use mc_remote::{fingerprint, Keypair};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const USAGE: &str = "mc-agent: the Linux agent of the remote server manager

  mc-agent install [--port N] [--server-port N] [--name NAME]   (root) set up the service, print the pair code
                   [--allow-internet | --lan-only]              who may manage this host: any address, or only the local network (default)
  mc-agent pair                                                 print a new pair code (valid 30 minutes)
  mc-agent unpair NAME | --all                                  remove a paired PC
  mc-agent status                                               service, version, fingerprint, servers, paired PCs
  mc-agent uninstall [--purge]                                  (root) remove the service; --purge also deletes all data
  mc-agent run                                                  what the service runs (never as root)

Options: --root DIR (default /var/lib/mc-agent)   --no-systemd (install / uninstall: files only)   --from FILE (install: the file that
carries the server bundle, default this program)";

#[derive(Default, Debug)]
pub struct Opts {
    pub root: Option<PathBuf>,
    pub port: Option<u16>,
    pub server_port: Option<u16>,
    pub name: Option<String>,
    pub no_systemd: bool,
    pub purge: bool,
    pub all: bool,
    /// `--allow-internet` (Some(true)) / `--lan-only` (Some(false)): `remote_access` of the config; `None` keeps what the config has.
    pub internet: Option<bool>,
    pub from: Option<PathBuf>,
    pub rest: Vec<String>,
}

fn parse(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts::default();
    let mut it = args.iter();
    let value = |it: &mut std::slice::Iter<String>, flag: &str| it.next().cloned().ok_or_else(|| format!("{flag} needs a value"));
    while let Some(a) = it.next() {
        match a.as_str() {
            "--root" => o.root = Some(PathBuf::from(value(&mut it, a)?)),
            "--port" => o.port = Some(value(&mut it, a)?.parse().map_err(|_| "--port needs a number 1-65535".to_string())?),
            "--server-port" => o.server_port = Some(value(&mut it, a)?.parse().map_err(|_| "--server-port needs a number 1-65535".to_string())?),
            "--name" => o.name = Some(value(&mut it, a)?),
            "--from" => o.from = Some(PathBuf::from(value(&mut it, a)?)),
            "--no-systemd" => o.no_systemd = true,
            "--purge" => o.purge = true,
            "--all" => o.all = true,
            "--allow-internet" => o.internet = Some(true),
            "--lan-only" => o.internet = Some(false),
            s if s.starts_with("--") => return Err(format!("unknown option {s}")),
            _ => o.rest.push(a.clone()),
        }
    }
    if o.port == Some(0) || o.server_port == Some(0) {
        return Err("a port must be 1-65535".into());
    }
    Ok(o)
}

/// The program's `main`: `args` without the program name. Returns the exit code.
pub fn main(args: Vec<String>) -> i32 {
    let stdin = std::io::stdin();
    run_cli(&args, &mut std::io::stdout(), &mut stdin.lock())
}

/// [`main`] with the streams given (the tests).
pub fn run_cli(args: &[String], out: &mut dyn Write, input: &mut dyn BufRead) -> i32 {
    run_cli_with(args, out, input, &state::RealPrivileges)
}

/// [`run_cli`] with the process's privileges given (the tests stand in for root).
pub fn run_cli_with(args: &[String], out: &mut dyn Write, input: &mut dyn BufRead, privs: &dyn Privileges) -> i32 {
    let Some((cmd, rest)) = args.split_first() else {
        let _ = writeln!(out, "{USAGE}");
        return 2;
    };
    if matches!(cmd.as_str(), "-h" | "--help" | "help") {
        let _ = writeln!(out, "{USAGE}");
        return 0;
    }
    let o = match parse(rest) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("mc-agent: {e}");
            return 2;
        }
    };
    let root = o.root.clone().unwrap_or_else(|| PathBuf::from(DEFAULT_ROOT));
    let paths = Paths::new(&root);
    let r = match cmd.as_str() {
        "install" => install(&o, &paths, out),
        "pair" => state::drop_to_service_user(privs).and_then(|_| pair(&paths, out)),
        "unpair" => state::drop_to_service_user(privs).and_then(|_| unpair(&o, &paths, out)),
        "status" => state::drop_to_service_user(privs).and_then(|_| status(&o, &paths, out)),
        "uninstall" => uninstall(&o, &paths, out, input),
        "run" => {
            let mut d = DaemonOptions::new(&root);
            d.port = o.port;
            return daemon::run(d);
        }
        "-V" | "--version" | "version" => {
            let _ = writeln!(out, "mc-agent {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        other => Err(format!("unknown command '{other}' (try `mc-agent help`)")),
    };
    match r {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("mc-agent: {e}");
            if e.contains("Permission denied") {
                eprintln!("mc-agent: the agent's files belong to the '{SERVICE_USER}' user: run this with sudo.");
            }
            1
        }
    }
}

// ---- shell helpers ----

fn sh(prog: &str, args: &[&str]) -> Result<String, String> {
    let o = Command::new(prog).args(args).output().map_err(|e| format!("{prog}: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    if o.status.success() {
        Ok(text)
    } else {
        Err(format!("`{prog} {}` failed: {}", args.join(" "), text.trim()))
    }
}

fn say(out: &mut dyn Write, s: &str) {
    let _ = writeln!(out, "{s}");
}

pub const UNIT_NAME: &str = "mc-agent.service";
const UNIT_DIR: &str = "/etc/systemd/system";

/// One systemd word: as is when it is plain, else in double quotes (`\` `"` escaped, `%` doubled; `$` doubled in ExecStart).
fn unit_word(w: &str, exec: bool) -> String {
    if !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || "/._-+@:,=".contains(c)) {
        return w.to_string();
    }
    let mut q = String::from("\"");
    for c in w.chars() {
        match c {
            '\\' => q.push_str("\\\\"),
            '"' => q.push_str("\\\""),
            '%' => q.push_str("%%"),
            '$' if exec => q.push_str("$$"),
            c => q.push(c),
        }
    }
    q.push('"');
    q
}

pub const ROLLBACK_UNIT_NAME: &str = "mc-agent-rollback.service";

/// The sandboxing lines both units share (the game server shares the agent's unit, so everything here is what the agent and `mc_serve` still work with).
const HARDENING: &str = "NoNewPrivileges=yes\nProtectSystem=strict\nProtectHome=yes\nPrivateTmp=yes\nPrivateDevices=yes\n\
     ProtectKernelTunables=yes\nProtectKernelModules=yes\nProtectKernelLogs=yes\nProtectControlGroups=yes\nProtectClock=yes\nProtectHostname=yes\n\
     RestrictSUIDSGID=yes\nRestrictNamespaces=yes\nRestrictRealtime=yes\nLockPersonality=yes\n\
     CapabilityBoundingSet=\nAmbientCapabilities=\nRestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX\nSystemCallArchitectures=native\n";

/// The systemd unit (plan section 5, "Unit" + section 2 hardening; RM-FIX-C adds the sandboxing lines and the rollback fallback). Every failed run of the
/// agent starts [`ROLLBACK_UNIT_NAME`] (`OnFailure=` fires on each failure, also while `Restart=always` brings the agent back): a new agent program that
/// dies before it can run its own trial logic is replaced by the old one, using nothing of the new program. No `StartLimit*` lines: the default limit
/// (5 in 10 s) never trips with `RestartSec=3`, and a tighter one would leave the host down after a transient boot problem.
pub fn unit_text(root: &Path) -> String {
    let r = unit_word(&root.display().to_string(), false);
    let exe = unit_word(&format!("{}/bin/mc-agent", root.display()), true);
    let exec = if root == Path::new(DEFAULT_ROOT) { format!("{exe} run") } else { format!("{exe} run --root {}", unit_word(&root.display().to_string(), true)) };
    format!(
        "[Unit]\nDescription=Minecraft RS remote host agent\nAfter=network-online.target\nWants=network-online.target\n\
         StartLimitIntervalSec=120\nStartLimitBurst=5\nOnFailure={ROLLBACK_UNIT_NAME}\n\n\
         [Service]\nType=simple\nUser={SERVICE_USER}\nGroup={SERVICE_USER}\nWorkingDirectory={r}\nExecStart={exec}\nRestart=always\nRestartSec=3\n\
         KillMode=mixed\nTimeoutStopSec=300\nLimitNOFILE=65536\nUMask=0027\n{HARDENING}\
         ReadWritePaths={r}\n\n\
         [Install]\nWantedBy=multi-user.target\n"
    )
}

/// The one-shot behind `OnFailure=`: when an update is on trial (`state/update-trial.json`, not marked unarmed) and the old program is still there
/// (`bin/mc-agent.prev`), puts the old program back with plain `mv`, clears the trial, and restarts the agent. It runs as the service user, in the
/// same sandbox (root never walks a tree the game server controls); only the two fixed `systemctl` calls, marked `+`, have privileges. A second
/// failure with nothing to roll back exits 1 and restarts nothing (no loop).
pub fn rollback_unit_text(root: &Path) -> String {
    let r = unit_word(&root.display().to_string(), false);
    let arg = unit_word(&root.display().to_string(), true);
    let script = "cd \"$$1\" || exit 1; if [ -f state/update-trial.json ] && [ -f bin/mc-agent.prev ] && ! grep -q false state/update-trial.json; then mv -f bin/mc-agent.prev bin/mc-agent && rm -f state/update-trial.json && echo rolled back to the previous mc-agent; else echo nothing to roll back; exit 1; fi";
    format!(
        "[Unit]\nDescription=Roll the Minecraft RS agent back to its previous program after a failed update\n\n\
         [Service]\nType=oneshot\nUser={SERVICE_USER}\nGroup={SERVICE_USER}\nExecStart=/bin/sh -c '{script}' sh {arg}\n\
         ExecStartPost=+/usr/bin/systemctl reset-failed {UNIT_NAME}\nExecStartPost=+/usr/bin/systemctl --no-block restart {UNIT_NAME}\n\
         UMask=0027\n{HARDENING}ReadWritePaths={r}\n"
    )
}

fn unit_path(o: &Opts, paths: &Paths) -> PathBuf {
    if o.no_systemd { paths.root.join(UNIT_NAME) } else { Path::new(UNIT_DIR).join(UNIT_NAME) }
}

fn rollback_unit_path(o: &Opts, paths: &Paths) -> PathBuf {
    if o.no_systemd { paths.root.join(ROLLBACK_UNIT_NAME) } else { Path::new(UNIT_DIR).join(ROLLBACK_UNIT_NAME) }
}

#[cfg(unix)]
pub(crate) fn chmod(p: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
pub(crate) fn chmod(_p: &Path, _mode: u32) {}

/// `builds/current` -> `name`, swapped atomically (a new link renamed over the old one).
#[cfg(unix)]
pub(crate) fn point_current(paths: &Paths, name: &str) -> std::io::Result<()> {
    let tmp = paths.builds().join("current.new");
    let _ = std::fs::remove_file(&tmp);
    std::os::unix::fs::symlink(name, &tmp)?;
    std::fs::rename(&tmp, paths.current())?;
    sync_dir(&paths.builds());
    Ok(())
}

/// fsync of a folder (a rename or a new link in it survives a power cut). Best effort.
pub(crate) fn sync_dir(dir: &Path) {
    if let Ok(f) = std::fs::File::open(dir) {
        let _ = f.sync_all();
    }
}

#[cfg(not(unix))]
pub(crate) fn point_current(_paths: &Paths, _name: &str) -> std::io::Result<()> {
    Err(std::io::Error::other("the agent only installs on Linux"))
}

/// Extracts the signed server bundle carried by `from` into `builds/<version>-<commit8>/` and points `current` at it. `Ok(None)`: `from` carries none.
fn install_bundle(paths: &Paths, from: &Path) -> Result<Option<String>, String> {
    let Some(mut zip) = mc_update::bundle::appended_bundle(from).map_err(|e| format!("{}: {e}", from.display()))? else { return Ok(None) };
    let key = mc_update::embedded_pubkey();
    let v = mc_update::bundle::read_verified_for(&mut zip, key.as_ref(), mc_update::bundle::PLATFORM_LINUX).map_err(|e| format!("the server bundle is refused: {e}"))?;
    let commit: String = v.manifest.commit.chars().take(8).collect();
    let name = format!("{}-{commit}", v.manifest.version);
    let dir = paths.builds().join(&name);
    let tmp = paths.builds().join(format!("{name}.part"));
    let _ = std::fs::remove_dir_all(&tmp);
    mc_update::bundle::extract_files(&mut zip, &v.manifest, &tmp, &mut |_, _| {}).map_err(|e| format!("unpacking the server bundle: {e}"))?;
    for f in &v.manifest.files {
        chmod(&tmp.join(&f.name), 0o755);
    }
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::rename(&tmp, &dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    sync_dir(&paths.builds());
    point_current(paths, &name).map_err(|e| format!("builds/current: {e}"))?;
    prune_builds(paths, 3);
    Ok(Some(name))
}

/// Keeps the `keep` newest builds (and whatever `current` points at).
pub fn prune_builds(paths: &Paths, keep: usize) {
    let cur = std::fs::read_link(paths.current()).ok().and_then(|p| p.file_name().map(|n| n.to_os_string()));
    let mut dirs: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(paths.builds())
        .map(|rd| rd.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().ends_with(".part")).map(|e| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), e.path())).collect())
        .unwrap_or_default();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.0));
    for (_, p) in dirs.into_iter().skip(keep) {
        if Some(p.file_name().unwrap_or_default().to_os_string()) != cur {
            let _ = std::fs::remove_dir_all(p);
        }
    }
}

/// Where the root-owned admin copy of the program goes: `/usr/local/bin/mc-agent` (on every `sudo` PATH), or `<root>/usr-local-bin/mc-agent` in the
/// `--no-systemd` layout. It is never a link to `bin/mc-agent`: that file belongs to the service user, and `sudo` would run it as root.
pub const ADMIN_BIN: &str = "/usr/local/bin/mc-agent";

pub fn admin_copy_path(o: &Opts, paths: &Paths) -> PathBuf {
    if o.no_systemd { paths.root.join("usr-local-bin").join("mc-agent") } else { PathBuf::from(ADMIN_BIN) }
}

/// Copies `me` to the admin path (0755, replaced atomically). Skipped when `me` already is that file.
fn install_admin_copy(o: &Opts, paths: &Paths, me: &Path) -> Result<PathBuf, String> {
    let dest = admin_copy_path(o, paths);
    // (an older install linked this path to `bin/mc-agent`, which the service user can replace: such a link is replaced by the copy)
    let is_link = std::fs::symlink_metadata(&dest).is_ok_and(|m| m.file_type().is_symlink());
    if !is_link && std::fs::canonicalize(me).ok() == std::fs::canonicalize(&dest).ok() {
        return Ok(dest);
    }
    let dir = dest.parent().ok_or("bad admin path")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let tmp = dir.join("mc-agent.new");
    let _ = std::fs::remove_file(&tmp);
    std::fs::copy(me, &tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
    chmod(&tmp, 0o755);
    std::fs::rename(&tmp, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    Ok(dest)
}

/// One firewall command: its `ufw` / `firewall-cmd` arguments, and whether a failure is expected (deleting a rule that is not there).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FwCmd {
    pub args: Vec<String>,
    pub best_effort: bool,
}

/// The `ufw` commands for the agent port and the game ports. The game ports (TCP, and UDP for the voice chat that runs on the game port or on
/// `voice-port`) are open to everyone in both modes. The agent port is open to the private ranges only in LAN mode (any source in `any` mode);
/// the other mode's rules are deleted first, so switching leaves no stale rule (an older install opened the agent port to everybody).
pub fn ufw_commands(agent_port: u16, any: bool, game_tcp: &[u16], game_udp: &[u16]) -> Vec<FwCmd> {
    let mut nets: Vec<String> = state::PRIVATE_V4.iter().map(|(n, bits)| format!("{}.{}.{}.{}/{bits}", n[0], n[1], n[2], n[3])).collect();
    nets.extend(state::PRIVATE_V6.iter().map(|s| s.to_string()));
    let lan_rule = |verb: &str, net: &str| vec![verb.to_string(), "allow".into(), "from".into(), net.to_string(), "to".into(), "any".into(), "port".into(), agent_port.to_string(), "proto".into(), "tcp".into()];
    let any_rule = |verb: &str| vec![verb.to_string(), "allow".into(), format!("{agent_port}/tcp")];
    let mut v = Vec::new();
    let mut cmd = |args: Vec<String>, best_effort: bool| v.push(FwCmd { args: if args[0] == "add" { args[1..].to_vec() } else { args }, best_effort });
    if any {
        for n in &nets {
            cmd(lan_rule("delete", n), true);
        }
        cmd(any_rule("add"), false);
    } else {
        cmd(any_rule("delete"), true);
        for n in &nets {
            cmd(lan_rule("add", n), false);
        }
    }
    for p in game_tcp {
        cmd(vec!["add".into(), "allow".into(), format!("{p}/tcp")], false);
    }
    for p in game_udp {
        cmd(vec!["add".into(), "allow".into(), format!("{p}/udp")], false);
    }
    v
}

/// The `firewall-cmd` arguments (all `--permanent`; the caller reloads) for the same policy as [`ufw_commands`]: the agent port through rich rules for the
/// private source ranges (a plain `--add-port` in `any` mode), the game ports TCP and UDP for everyone.
pub fn firewalld_commands(agent_port: u16, any: bool, game_tcp: &[u16], game_udp: &[u16]) -> Vec<FwCmd> {
    let mut rules: Vec<String> = state::PRIVATE_V4.iter().map(|(n, bits)| format!("rule family=\"ipv4\" source address=\"{}.{}.{}.{}/{bits}\" port port=\"{agent_port}\" protocol=\"tcp\" accept", n[0], n[1], n[2], n[3])).collect();
    rules.extend(state::PRIVATE_V6.iter().map(|net| format!("rule family=\"ipv6\" source address=\"{net}\" port port=\"{agent_port}\" protocol=\"tcp\" accept")));
    let mut v = Vec::new();
    let mut cmd = |flag: String, best_effort: bool| v.push(FwCmd { args: vec!["--permanent".to_string(), flag], best_effort });
    if any {
        for r in &rules {
            cmd(format!("--remove-rich-rule={r}"), true);
        }
        cmd(format!("--add-port={agent_port}/tcp"), false);
    } else {
        cmd(format!("--remove-port={agent_port}/tcp"), true);
        for r in &rules {
            cmd(format!("--add-rich-rule={r}"), false);
        }
    }
    for p in game_tcp {
        cmd(format!("--add-port={p}/tcp"), false);
    }
    for p in game_udp {
        cmd(format!("--add-port={p}/udp"), false);
    }
    v
}

/// The UDP ports of a server: the game port (voice chat, `voice-enabled`, shares it) and a separate `voice-port` when the profile sets one.
fn game_udp_ports(dir: &Path) -> Vec<u16> {
    let mut v = vec![crate::supervisor::server_port(dir).unwrap_or(25565)];
    if let Some(p) = mc_host::props::PropsFile::load(&dir.join("server.properties")).ok().and_then(|f| f.get("voice-port").and_then(|t| t.trim().parse::<u16>().ok())) {
        if p != 0 {
            v.push(p);
        }
    }
    v
}

fn addresses() -> Vec<String> {
    sh("hostname", &["-I"]).map(|s| s.split_whitespace().map(String::from).collect()).unwrap_or_default()
}

// ---- install ----

fn install(o: &Opts, paths: &Paths, out: &mut dyn Write) -> Result<(), String> {
    let systemd = !o.no_systemd;
    if systemd {
        if !cfg!(target_os = "linux") || !cfg!(target_arch = "x86_64") {
            return Err("the agent installs on x86-64 Linux only".into());
        }
        if state::getuid() != 0 {
            return Err("install must be run as root: sudo ./mc-agent install".into());
        }
        if !Path::new("/run/systemd/system").is_dir() {
            return Err("systemd was not found: the agent runs as a systemd service (use `mc-agent run` under your own supervisor)".into());
        }
        if state::lookup_user(SERVICE_USER).is_none() {
            let home = paths.root.display().to_string();
            sh("useradd", &["--system", "--home-dir", &home, "--no-create-home", "--shell", "/usr/sbin/nologin", "--user-group", SERVICE_USER])?;
            say(out, &format!("created the system user '{SERVICE_USER}'"));
        }
    }
    // An upgrade: the running service (and the game server it supervises) owns the tree and could swap a folder for a link while root writes
    // into it. Stop it first; `restart` below brings it back.
    if systemd && unit_path(o, paths).exists() {
        let _ = sh("systemctl", &["stop", UNIT_NAME]);
    }
    paths.ensure_dirs().map_err(|e| format!("{}: {e}", paths.root.display()))?;
    chmod(&paths.root, 0o750);

    // the program itself into bin/ (replaced atomically; a running daemon keeps its old inode)
    let me = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    let dest = paths.agent_exe();
    if std::fs::canonicalize(&me).ok() != std::fs::canonicalize(&dest).ok() {
        let tmp = paths.bin().join("mc-agent.new");
        std::fs::copy(&me, &tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        chmod(&tmp, 0o755);
        std::fs::rename(&tmp, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    }

    // the admin copy on the PATH: `sudo mc-agent pair / status / unpair` as the guide says
    let admin = install_admin_copy(o, paths, &me)?;
    say(out, &format!("installed the admin command {}", admin.display()));

    // the server build the file carries
    let from = o.from.clone().unwrap_or(me);
    let mut build = std::fs::read_link(paths.current()).ok().map(|p| p.display().to_string());
    match install_bundle(paths, &from)? {
        Some(name) => {
            say(out, &format!("installed the server build {name}"));
            build = Some(name);
        }
        None if build.is_none() => say(out, "note: this file carries no server build; push one from the Server Manager (Host tab) before starting a server"),
        None => {}
    }

    let key = Keypair::load_or_create(&paths.key()).map_err(|e| format!("{}: {e}", paths.key().display()))?;
    let mut cfg = AgentConfig::load(paths);
    if let Some(p) = o.port {
        cfg.port = p;
    }
    if let Some(n) = &o.name {
        cfg.name = n.clone();
    }
    if let Some(any) = o.internet {
        cfg.remote_access = (if any { state::ACCESS_ANY } else { state::ACCESS_LAN }).into();
    }
    cfg.save(paths)?;

    // a first server named `default`, when there is none
    let have_server = std::fs::read_dir(paths.servers()).map(|rd| rd.flatten().any(|e| e.path().is_dir())).unwrap_or(false);
    if !have_server {
        let sup = crate::supervisor::Supervisor::new(paths.clone(), Default::default(), None);
        sup.create("default").map_err(|e| e.msg)?;
        if let Some(p) = o.server_port {
            let f = paths.server_dir("default").join("server.properties");
            if let Ok(mut props) = mc_host::props::PropsFile::load(&f) {
                props.set("server-port", &p.to_string());
                props.save(&f).map_err(|e| format!("{}: {e}", f.display()))?;
            }
        }
        say(out, "created the server 'default'");
    } else if o.server_port.is_some() {
        say(out, "note: --server-port only applies to a new server; edit server.properties of an existing one in the Manager");
    }
    let mut game_ports: Vec<u16> = Vec::new();
    let mut udp_ports: Vec<u16> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(paths.servers()) {
        for e in rd.flatten().filter(|e| e.path().is_dir()) {
            game_ports.push(crate::supervisor::server_port(&e.path()).unwrap_or(25565));
            udp_ports.extend(game_udp_ports(&e.path()));
        }
    }
    game_ports.sort_unstable();
    game_ports.dedup();
    udp_ports.sort_unstable();
    udp_ports.dedup();

    // the unit
    let unit = unit_path(o, paths);
    std::fs::write(&unit, unit_text(&paths.root)).map_err(|e| format!("{}: {e}", unit.display()))?;
    say(out, &format!("wrote {}", unit.display()));
    let rb = rollback_unit_path(o, paths);
    std::fs::write(&rb, rollback_unit_text(&paths.root)).map_err(|e| format!("{}: {e}", rb.display()))?;

    let code = state::write_new_code(paths)?;

    if systemd {
        // coreutils' `chown -R` walks with fts and never follows a link (no path-based walk of our own that a swapped folder could redirect)
        let owner = format!("{SERVICE_USER}:{SERVICE_USER}");
        sh("chown", &["-R", "-h", "-P", &owner, "--", &paths.root.display().to_string()])?;
        sh("systemctl", &["daemon-reload"])?;
        sh("systemctl", &["enable", UNIT_NAME])?;
        sh("systemctl", &["restart", UNIT_NAME])?;
        say(out, "the service is enabled (starts at boot) and running");
        if sh("ufw", &["status"]).is_ok_and(|s| s.contains("Status: active")) {
            for c in ufw_commands(cfg.port, cfg.remote_any(), &game_ports, &udp_ports) {
                let args: Vec<&str> = c.args.iter().map(String::as_str).collect();
                match sh("ufw", &args) {
                    Ok(_) if !c.best_effort => say(out, &format!("ufw {}", c.args.join(" "))),
                    Err(e) if !c.best_effort => say(out, &format!("ufw: `{}` failed: {e}", c.args.join(" "))),
                    _ => {}
                }
            }
        } else if sh("firewall-cmd", &["--state"]).is_ok_and(|s| s.trim() == "running") {
            // Fedora / Rocky / Alma / openSUSE: firewalld blocks everything but ssh until told
            let mut opened = false;
            for c in firewalld_commands(cfg.port, cfg.remote_any(), &game_ports, &udp_ports) {
                let args: Vec<&str> = c.args.iter().map(String::as_str).collect();
                match sh("firewall-cmd", &args) {
                    Ok(_) if !c.best_effort => {
                        opened = true;
                        say(out, &format!("firewalld: {}", c.args[1..].join(" ")));
                    }
                    Err(e) if !c.best_effort => say(out, &format!("firewalld: `{}` failed: {e}", c.args.join(" "))),
                    _ => {}
                }
            }
            if opened {
                let _ = sh("firewall-cmd", &["--reload"]);
            }
        }
    }

    say(out, "");
    say(out, &format!("mc-agent {} is installed ({}).", env!("CARGO_PKG_VERSION"), build.unwrap_or_else(|| "no server build".into())));
    say(out, &format!("  Pair code:   {code}   (valid 30 minutes, one use; `sudo mc-agent pair` makes a new one)"));
    let addrs = addresses();
    say(out, &format!("  Address:     {}  port {}", if addrs.is_empty() { "(this machine's address)".to_string() } else { addrs.join(", ") }, cfg.port));
    say(out, &format!("  Managers:    {}", if cfg.remote_any() { "from any address (the internet too)" } else { "from the local network only (`sudo mc-agent install --allow-internet` changes this)" }));
    say(out, &format!("  Fingerprint: {}", fingerprint(key.public())));
    say(out, &format!("  Servers:     {}", game_ports.iter().map(|p| format!("game port {p}")).collect::<Vec<_>>().join(", ")));
    say(out, &format!("  Ports:       TCP {} (the Manager{}) and the game ports (TCP, and UDP for the voice chat) must be reachable: also in your provider's firewall / security group (this program only opens the machine's own ufw / firewalld).", cfg.port, if cfg.remote_any() { "" } else { ", from the local network only" }));
    Ok(())
}

// ---- pair / unpair / status ----

fn pair(paths: &Paths, out: &mut dyn Write) -> Result<(), String> {
    if !paths.key().is_file() {
        return Err(format!("{} not found: run `mc-agent install` first", paths.key().display()));
    }
    let code = state::write_new_code(paths)?;
    say(out, &format!("Pair code: {code}   (valid 30 minutes, one use, burnt after 10 wrong tries)"));
    Ok(())
}

fn unpair(o: &Opts, paths: &Paths, out: &mut dyn Write) -> Result<(), String> {
    let store = state::PairedStore::new(paths);
    let n = if o.all {
        store.remove_all()?
    } else {
        let name = o.rest.first().ok_or("unpair needs a PC name or --all")?;
        let n = store.remove_name(name)?;
        if n == 0 {
            return Err(format!("no paired PC named '{name}' (see `mc-agent status`)"));
        }
        n
    };
    say(out, &format!("removed {n} paired PC(s); their open sessions close within 2 seconds"));
    Ok(())
}

fn status(o: &Opts, paths: &Paths, out: &mut dyn Write) -> Result<(), String> {
    let key_bytes = std::fs::read(paths.key()).map_err(|e| format!("{}: {e}", paths.key().display()))?;
    let key = Keypair::from_bytes(&key_bytes).map_err(|e| e.to_string())?;
    let cfg = AgentConfig::load(paths);
    let service = if o.no_systemd { "not managed (--no-systemd)".to_string() } else { sh("systemctl", &["is-active", UNIT_NAME]).map(|s| s.trim().to_string()).unwrap_or_else(|e| e.rsplit(": ").next().unwrap_or("unknown").trim().to_string()) };
    let build = std::fs::read_link(paths.current()).ok().map(|p| p.display().to_string()).unwrap_or_else(|| "none".into());
    say(out, &format!("mc-agent {} on '{}'", env!("CARGO_PKG_VERSION"), cfg.name));
    say(out, &format!("  service:      {service}"));
    say(out, &format!("  port:         {} ({})", cfg.port, cfg.bind));
    say(out, &format!("  managers:     {}", if cfg.remote_any() { "any address" } else { "local network only" }));
    say(out, &format!("  server build: {build}"));
    say(out, &format!("  fingerprint:  {}", fingerprint(key.public())));
    let names: Vec<String> = crate::supervisor::Supervisor::new(paths.clone(), Default::default(), None).names();
    say(out, &format!("  servers:      {}", if names.is_empty() { "none".into() } else { names.iter().map(|n| { let c = ServerConfig::load(paths, n); format!("{n} ({})", if c.desired_running { "should run" } else { "stopped" }) }).collect::<Vec<_>>().join(", ") }));
    let pcs = state::PairedStore::new(paths).list();
    if pcs.is_empty() {
        say(out, "  paired PCs:   none");
    } else {
        for p in &pcs {
            say(out, &format!("  paired PC:    {} (fingerprint {})", p.name, p.key().map(|k| fingerprint(&k)).unwrap_or_default()));
        }
    }
    match state::read_code(paths) {
        Some(c) => say(out, &format!("  pair code:    {} (valid {} more minutes)", mc_remote::display_code(&c.code), c.expires_unix.saturating_sub(state::now_unix()).div_ceil(60))),
        None => say(out, "  pair code:    none active (`sudo mc-agent pair`)"),
    }
    Ok(())
}

// ---- uninstall ----

fn uninstall(o: &Opts, paths: &Paths, out: &mut dyn Write, input: &mut dyn BufRead) -> Result<(), String> {
    let systemd = !o.no_systemd;
    if systemd && state::getuid() != 0 {
        return Err("uninstall must be run as root: sudo mc-agent uninstall".into());
    }
    if o.purge {
        // the safeguard comes first: nothing is touched when it fails
        if !paths.state().is_dir() && !paths.bin().is_dir() {
            return Err(format!("{} does not look like an agent folder; nothing deleted", paths.root.display()));
        }
        let host = state::host_name();
        let _ = write!(out, "This deletes ALL data in {} (servers, worlds, backups, keys). Type the host name ({host}) to go on: ", paths.root.display());
        let _ = out.flush();
        let mut line = String::new();
        input.read_line(&mut line).map_err(|e| e.to_string())?;
        if line.trim() != host {
            return Err("the host name did not match: nothing was removed".into());
        }
    }
    if systemd {
        let _ = sh("systemctl", &["stop", UNIT_NAME]);
        let _ = sh("systemctl", &["disable", UNIT_NAME]);
    }
    let _ = std::fs::remove_file(unit_path(o, paths));
    let _ = std::fs::remove_file(rollback_unit_path(o, paths));
    if systemd {
        let _ = sh("systemctl", &["daemon-reload"]);
    }
    let _ = std::fs::remove_dir_all(paths.bin());
    let admin = admin_copy_path(o, paths);
    let _ = std::fs::remove_file(&admin);
    if o.no_systemd {
        let _ = std::fs::remove_dir(admin.parent().unwrap_or(&paths.root));
    }
    say(out, "removed the service and the program");
    if o.purge {
        std::fs::remove_dir_all(&paths.root).map_err(|e| format!("{}: {e}", paths.root.display()))?;
        if systemd {
            let _ = sh("userdel", &[SERVICE_USER]);
        }
        say(out, &format!("deleted {}", paths.root.display()));
    } else {
        say(out, &format!("kept {} (servers, worlds, backups, keys); `--purge` deletes it", paths.root.display()));
    }
    Ok(())
}
