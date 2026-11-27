//! RM-5: remote Linux hosts in the Server Manager (docs/extensions/remote-manager/PLAN.md section 4).
//!
//! * [`store`]: the paired hosts (`<data>/remote/hosts.json`), this PC's key, the mirror's cache folders.
//! * [`link`]: one thread per host: session, reconnect with backoff, console streams, status.
//! * [`mirror`]: the config mirror (`server.properties`, lists, `manager.json`, extension files) over `fs.text_get` / `fs.text_put`.
//! * [`Remote`]: all hosts, and the pairing job of the "Add Linux host" dialog.

pub mod jobs;
pub mod link;
pub mod mirror;
pub mod shared;
pub mod store;
#[cfg(all(test, unix))]
mod tests;
#[cfg(all(test, unix))]
mod tests_rm7;
#[cfg(all(test, unix))]
mod tests_rm8;

use link::{HostLink, Timing};
use mc_remote::{Conn, Error, Keypair, Options};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;
use store::{hex, HostEntry, Store};

/// What the user typed in the dialog.
pub struct PairRequest {
    pub address: String,
    pub port: u16,
    pub code: String,
    pub name: String,
}

/// What [`Remote::poll`] found.
#[derive(Default)]
pub struct Polled {
    /// A pairing finished: the status text, or why it failed.
    pub pair: Option<Result<String, String>>,
    pub notes: Vec<(bool, String)>,
}

/// A finished pairing attempt: the host and the line about the console text that was copied with it (if asked for), or why it failed.
type PairResult = Result<(HostEntry, Option<String>), String>;

pub struct Remote {
    store: Store,
    pub hosts: Vec<Arc<HostLink>>,
    /// The dialog's pairing attempt in flight (the handshake and `pair.finish` run on a thread).
    pairing: Option<Receiver<PairResult>>,
    /// The game jar to copy to a host right after pairing (the English console text); `None` = do not.
    lang_jar: Option<PathBuf>,
    /// "Unpair this PC" runs on a worker each (the host may take seconds to answer): the status text when done.
    unpairing: Vec<Receiver<String>>,
    repaint: Arc<dyn Fn() + Send + Sync>,
    opts: Options,
    timing: Timing,
    pc_name: String,
    /// Problems found while loading (an unreadable key), shown once on the status line.
    startup_notes: Vec<(bool, String)>,
}

/// The name this PC gives itself to the hosts (shown in the host's list of paired PCs).
pub fn pc_name() -> String {
    ["COMPUTERNAME", "HOSTNAME"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty())).unwrap_or_else(|| "Server Manager".to_string())
}

impl Remote {
    /// Loads `hosts.json` and starts a link for each host. The key is read here (a Windows user without a key yet gets one at the first pairing).
    pub fn load(data_dir: &Path, repaint: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self::load_with(data_dir, repaint, Options::default(), Timing::default())
    }

    pub fn load_with(data_dir: &Path, repaint: Arc<dyn Fn() + Send + Sync>, opts: Options, timing: Timing) -> Self {
        let store = Store::new(data_dir);
        let mut r = Remote { store, hosts: Vec::new(), pairing: None, lang_jar: None, unpairing: Vec::new(), repaint, opts, timing, pc_name: pc_name(), startup_notes: Vec::new() };
        let entries = r.store.load_hosts();
        if !entries.is_empty() {
            match r.store.manager_key() {
                Ok(key) => {
                    for e in entries {
                        r.start_link(e, key.clone());
                    }
                }
                Err(e) => {
                    // (the hosts stay in the file; they come back when the key can be read again)
                    r.startup_notes.push((false, format!("The remote hosts are not connected: {e}")));
                }
            }
        }
        r
    }

    fn start_link(&mut self, entry: HostEntry, key: Keypair) {
        let dir = self.store.host_dir(entry.id);
        self.hosts.push(HostLink::start(entry, key, dir, self.pc_name.clone(), self.opts.clone(), self.timing.clone(), self.repaint.clone()));
    }

    pub fn host(&self, id: u32) -> Option<&Arc<HostLink>> {
        self.hosts.iter().find(|h| h.entry.id == id)
    }

    pub fn pairing(&self) -> bool {
        self.pairing.is_some()
    }

    /// The jar the next pairing copies to the host (the dialog's "Copy the game's English console text" box); `None` = nothing is copied.
    pub fn set_lang_jar(&mut self, jar: Option<PathBuf>) {
        self.lang_jar = jar;
    }

    /// Pairs with a host: the handshake with the code, `pair.finish`, then the host is saved and connected. The result comes from [`Self::poll`].
    pub fn begin_pair(&mut self, req: PairRequest) -> Result<(), String> {
        if self.pairing.is_some() {
            return Err("A pairing is already running.".into());
        }
        let key = self.store.manager_key()?;
        let id = Store::next_id(&self.store.load_hosts().into_iter().chain(self.hosts.iter().map(|h| h.entry.clone())).collect::<Vec<_>>());
        let (tx, rx) = channel();
        let (pc, opts, repaint, jar) = (self.pc_name.clone(), self.opts.clone(), self.repaint.clone(), self.lang_jar.clone());
        self.pairing = Some(rx);
        std::thread::Builder::new()
            .name("remote-pair".into())
            .spawn(move || {
                let res = pair_host(id, &req, &key, &pc, &opts).map(|entry| {
                    let note = jar.map(|j| match send_lang_jar(&entry, &key, &j, &opts) {
                        Ok(()) => "The game's English console text was copied to the host.".to_string(),
                        Err(e) => format!("The English console text could not be copied ({e}): the console shows text keys until it is."),
                    });
                    (entry, note)
                });
                let _ = tx.send(res);
                repaint();
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// The finished pairing (the new host is saved and its link started) and the hosts' messages, for the status line.
    pub fn poll(&mut self) -> Polled {
        let mut out = Polled { pair: None, notes: std::mem::take(&mut self.startup_notes) };
        if let Some(rx) = &self.pairing {
            if let Ok(res) = rx.try_recv() {
                self.pairing = None;
                out.pair = Some(match res {
                    Ok((entry, note)) => self.store.manager_key().and_then(|key| {
                        // pairing again with a host that is listed already (it forgot this PC): the old entry goes, there is one row per host
                        let same = |h: &Arc<HostLink>| h.entry.address == entry.address && h.entry.port == entry.port;
                        for old in self.hosts.iter().filter(|h| same(h)) {
                            old.shutdown();
                        }
                        self.hosts.retain(|h| !same(h));
                        let mut all: Vec<HostEntry> = self.hosts.iter().map(|h| h.entry.clone()).collect();
                        all.push(entry.clone());
                        self.store.save_hosts(&all)?;
                        let text = format!("Paired with {} (key {}). Connecting...{}", entry.name, entry.fingerprint, note.map(|n| format!(" {n}")).unwrap_or_default());
                        self.start_link(entry, key);
                        Ok(text)
                    }),
                    Err(e) => Err(e),
                });
            }
        }
        self.unpairing.retain(|rx| match rx.try_recv() {
            Ok(text) => {
                out.notes.push((true, text));
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for h in &self.hosts {
            out.notes.extend(h.take_notes());
        }
        out
    }

    /// "Unpair this PC": forgets the host here at once; a worker asks the host to forget this PC (when it is reachable), closes the link and
    /// deletes the mirror. Which of the two happened comes back through [`Remote::poll`]'s notes (never blocks the UI thread, L6).
    pub fn unpair(&mut self, id: u32) -> Result<(), String> {
        let Some(pos) = self.hosts.iter().position(|h| h.entry.id == id) else { return Err("That host is not in the list.".into()) };
        let link = self.hosts.remove(pos);
        let all: Vec<HostEntry> = self.hosts.iter().map(|h| h.entry.clone()).collect();
        self.store.save_hosts(&all)?;
        let dir = self.store.host_dir(id);
        let (tx, rx) = channel();
        let repaint = self.repaint.clone();
        std::thread::Builder::new()
            .name("remote-unpair".into())
            .spawn(move || {
                let told = link.unpair_self();
                link.shutdown();
                let _ = std::fs::remove_dir_all(dir);
                let _ = tx.send(match told {
                    Ok(()) => format!("Unpaired from {}.", link.entry.name),
                    Err(_) => format!("Removed {} from this Manager. It was not reachable, so the machine keeps this PC's key until you run `mc-agent unpair` there.", link.entry.name),
                });
                repaint();
            })
            .map_err(|e| e.to_string())?;
        self.unpairing.push(rx);
        Ok(())
    }

    /// The Manager closes: the links end (the hosts' servers keep running).
    pub fn shutdown(&mut self) {
        for h in &self.hosts {
            h.shutdown();
        }
    }
}

/// Copies the game's `client.jar` to the host (`agent.put_lang_jar`): the server's console then speaks English instead of showing text keys
/// (`commands.players.list`). A session of its own, right after pairing.
pub fn send_lang_jar(entry: &HostEntry, key: &Keypair, jar: &Path, opts: &Options) -> Result<(), String> {
    let agent = entry.agent_key().ok_or("the host's key is not known")?;
    let addr = entry.resolve().map_err(|e| e.to_string())?;
    let bytes = std::fs::read(jar).map_err(|e| format!("{}: {e}", jar.display()))?;
    let (size, sha) = (bytes.len() as u64, mc_remote::sha256_hex(&bytes));
    let conn = Conn::connect_with(addr, key, &agent, opts).map_err(|e| e.to_string())?;
    let t = conn.upload("agent.put_lang_jar", json!({"size": size, "sha256": sha}), std::io::Cursor::new(bytes), size);
    t.wait().map(|_| ()).map_err(|e| match e {
        Error::Remote { code, msg } => format!("{msg} ({code})"),
        e => e.to_string(),
    })
}

/// The pairing attempt: SPAKE2 + Noise with the code, then `pair.finish {pc_name}` on the same connection.
pub fn pair_host(id: u32, req: &PairRequest, key: &Keypair, pc_name: &str, opts: &Options) -> Result<HostEntry, String> {
    let address = req.address.trim();
    if address.is_empty() {
        return Err("Type the host's address.".into());
    }
    let code = mc_remote::normalise_code(&req.code).ok_or("The pair code is 8 letters and digits, like K7QF-2MXD.")?;
    let probe = HostEntry { id, name: String::new(), address: address.to_string(), port: req.port, agent_pub: String::new(), fingerprint: String::new(), paired_unix: 0 };
    let addr = probe.resolve().map_err(|e| format!("Cannot find {address}: {e}"))?;
    let (conn, agent_pub) = Conn::pair_with(addr, &code, key, opts).map_err(|e| match e {
        Error::Rejected => "The host refused: the code is wrong, expired (they last 30 minutes), already used, or the agent has no code active. Run `sudo mc-agent pair` on the machine for a new one.".to_string(),
        Error::Version { .. } => "The agent and this Manager do not speak the same protocol version: update the older one.".to_string(),
        Error::Io(e) => format!("Cannot reach {address}:{}: {e}", req.port),
        e => e.to_string(),
    })?;
    let fin = conn.request("pair.finish", json!({"pc_name": pc_name})).wait(Duration::from_secs(15)).map_err(|e| format!("Pairing did not finish: {e}"))?;
    let name = if req.name.trim().is_empty() { address.to_string() } else { req.name.trim().to_string() };
    Ok(HostEntry {
        id,
        name,
        address: address.to_string(),
        port: req.port,
        agent_pub: hex(&agent_pub),
        fingerprint: fin["fingerprint"].as_str().map(String::from).unwrap_or_else(|| mc_remote::fingerprint(&agent_pub)),
        paired_unix: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0),
    })
}
