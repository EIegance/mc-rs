//! The command line (plan section 5): `install`, `pair`, `unpair`, `status`, `uninstall`, `run`.
//!
//! Only `install` / `uninstall` need root. `--root DIR` (default `/var/lib/mc-agent`) moves the whole layout; `install --no-systemd` is the dry
//! path the tests use: no user, no `systemctl`, no `ufw`, the unit text is written to `<root>/mc-agent.service`.

use crate::daemon::{self, DaemonOptions};
use crate::state::{self, AgentConfig, Paths, ServerConfig, DEFAULT_ROOT, SERVICE_USER};
use mc_remote::{fingerprint, Keypair};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

pub const USAGE: &str = "mc-agent: the Linux agent of the remote server manager

  mc-agent install [--port N] [--server-port N] [--name NAME]   (root) set up the service, print the pair code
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
        "pair" => pair(&paths, out),
        "unpair" => unpair(&o, &paths, out),
        "status" => status(&o, &paths, out),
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

/// The systemd unit (plan section 5, "Unit" + section 2 hardening).
pub fn unit_text(root: &Path) -> String {
    let r = root.display();
    let exec = if root == Path::new(DEFAULT_ROOT) { format!("{r}/bin/mc-agent run") } else { format!("{r}/bin/mc-agent run --root {r}") };
    format!(
        "[Unit]\nDescription=Minecraft RS remote host agent\nAfter=network-online.target\nWants=network-online.target\n\n\
         [Service]\nType=simple\nUser={SERVICE_USER}\nGroup={SERVICE_USER}\nWorkingDirectory={r}\nExecStart={exec}\nRestart=always\nRestartSec=3\n\
         KillMode=mixed\nTimeoutStopSec=300\nLimitNOFILE=65536\n\
         NoNewPrivileges=yes\nProtectSystem=strict\nProtectHome=yes\nPrivateTmp=yes\nReadWritePaths={r}\n\n\
         [Install]\nWantedBy=multi-user.target\n"
    )
}

fn unit_path(o: &Opts, paths: &Paths) -> PathBuf {
    if o.no_systemd { paths.root.join(UNIT_NAME) } else { Path::new(UNIT_DIR).join(UNIT_NAME) }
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
    std::fs::rename(&tmp, paths.current())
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

fn addresses() -> Vec<String> {
    sh("hostname", &["-I"]).map(|s| s.split_whitespace().map(String::from).collect()).unwrap_or_default()
}

// ---- install ----

/// Where `install` links the program so that `sudo mc-agent ...` finds it (sudo's secure_path has /usr/local/bin on Debian, Ubuntu, Fedora, ...).
pub const PATH_LINK: &str = "/usr/local/bin/mc-agent";

#[cfg(unix)]
fn link_on_path(target: &Path) -> std::io::Result<()> {
    let link = Path::new(PATH_LINK);
    match std::fs::symlink_metadata(link) {
        // (an older link of ours is replaced; a real file that someone else put there is left alone)
        Ok(m) if m.file_type().is_symlink() => std::fs::remove_file(link)?,
        Ok(_) => return Err(std::io::Error::other("a file of that name exists")),
        Err(_) => {}
    }
    std::os::unix::fs::symlink(target, link)
}

#[cfg(not(unix))]
fn link_on_path(_target: &Path) -> std::io::Result<()> {
    Ok(())
}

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

    // `sudo mc-agent pair` / `status` / `unpair` are what the messages and the guide tell the user to type: put the program on root's PATH
    if systemd {
        match link_on_path(&dest) {
            Ok(()) => say(out, &format!("linked {PATH_LINK} (so `sudo mc-agent status` works)")),
            Err(e) => say(out, &format!("note: could not link {PATH_LINK} ({e}); run the program as {}", dest.display())),
        }
    }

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
    if let Ok(rd) = std::fs::read_dir(paths.servers()) {
        for e in rd.flatten().filter(|e| e.path().is_dir()) {
            game_ports.push(crate::supervisor::server_port(&e.path()).unwrap_or(25565));
        }
    }
    game_ports.sort_unstable();
    game_ports.dedup();

    // the unit
    let unit = unit_path(o, paths);
    std::fs::write(&unit, unit_text(&paths.root)).map_err(|e| format!("{}: {e}", unit.display()))?;
    say(out, &format!("wrote {}", unit.display()));

    let code = state::write_new_code(paths)?;

    if systemd {
        if let Some((uid, gid)) = state::lookup_user(SERVICE_USER) {
            state::chown_tree(&paths.root, uid, gid);
        }
        sh("systemctl", &["daemon-reload"])?;
        sh("systemctl", &["enable", UNIT_NAME])?;
        sh("systemctl", &["restart", UNIT_NAME])?;
        say(out, "the service is enabled (starts at boot) and running");
        if sh("ufw", &["status"]).is_ok_and(|s| s.contains("Status: active")) {
            for port in std::iter::once(cfg.port).chain(game_ports.iter().copied()) {
                match sh("ufw", &["allow", &format!("{port}/tcp")]) {
                    Ok(_) => say(out, &format!("ufw: opened {port}/tcp")),
                    Err(e) => say(out, &format!("ufw: could not open {port}/tcp: {e}")),
                }
            }
        } else if sh("firewall-cmd", &["--state"]).is_ok_and(|s| s.trim() == "running") {
            // Fedora / Rocky / Alma / openSUSE: firewalld blocks everything but ssh until told
            let mut opened = false;
            for port in std::iter::once(cfg.port).chain(game_ports.iter().copied()) {
                match sh("firewall-cmd", &["--permanent", &format!("--add-port={port}/tcp")]) {
                    Ok(_) => {
                        opened = true;
                        say(out, &format!("firewalld: opened {port}/tcp"));
                    }
                    Err(e) => say(out, &format!("firewalld: could not open {port}/tcp: {e}")),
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
    say(out, &format!("  Fingerprint: {}", fingerprint(key.public())));
    say(out, &format!("  Servers:     {}", game_ports.iter().map(|p| format!("game port {p}")).collect::<Vec<_>>().join(", ")));
    say(out, &format!("  Ports:       TCP {} (the Manager) and the game ports must be reachable: also in your provider's firewall / security group (this program only opens the machine's own ufw / firewalld).", cfg.port));
    Ok(())
}

// ---- pair / unpair / status ----

fn pair(paths: &Paths, out: &mut dyn Write) -> Result<(), String> {
    if !paths.key().is_file() {
        return Err(format!("{} not found: run `mc-agent install` first", paths.key().display()));
    }
    let code = state::write_new_code(paths)?;
    state::hand_state_to_service_user(paths);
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
    state::hand_state_to_service_user(paths);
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
    if systemd {
        let _ = sh("systemctl", &["daemon-reload"]);
    }
    let _ = std::fs::remove_dir_all(paths.bin());
    if systemd && std::fs::read_link(PATH_LINK).is_ok_and(|t| t == paths.agent_exe()) {
        let _ = std::fs::remove_file(PATH_LINK);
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
