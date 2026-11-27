//! The op table (plan section 3). RM-2 registers `hello`, `pair.*`, `server.*` and `console.subscribe`; RM-3 (fs / worlds / backup) and RM-7
//! (update) each add ONE line to [`register`] and bring their own `register(&mut Table)`.
//!
//! Every handler gets the shared [`Ctx`] and the [`Request`] (its own thread) and must answer it. Errors use the plan's codes
//! (`not_found exists busy not_running running ...`) plus `bad_args` for a malformed request.

use crate::state::{self, AgentConfig, FilePolicy, Paths, ServerConfig};
use crate::supervisor::{self, status_json, SupErr, Supervisor, RING_LINES};
use mc_remote::{fingerprint, ConnHandle, Handler, Mode, Request};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub type OpFn = fn(&Ctx, Request);

/// The wire protocol version the agent speaks (mc-remote's `MAX_VERSION`).
pub const PROTOCOL: u16 = 1;

/// `pair.remove` of the caller's own key takes effect this long after the answer (see `pair_remove`).
const SELF_UNPAIR_DELAY: Duration = Duration::from_millis(300);

/// What every handler can reach.
pub struct Ctx {
    pub paths: Paths,
    pub sup: Supervisor,
    pub policy: Arc<FilePolicy>,
    pub config: AgentConfig,
    /// The agent's static public key.
    pub public_key: [u8; 32],
    /// Live connections (status EVENTs go to the paired ones).
    pub conns: Mutex<Vec<ConnHandle>>,
    pub caps: Vec<&'static str>,
    /// RM-7: the key bundles must be signed with (`mc_update::embedded_pubkey()`; `None` = this build refuses every update).
    pub update_key: Option<[u8; 32]>,
    /// RM-7: how long an update waits for the servers to stop / to reach "running".
    pub update_stop_wait: Duration,
    pub update_start_wait: Duration,
    /// RM-7: one update at a time.
    pub update_lock: Mutex<()>,
    /// RM-7: set (after the answer) when an update replaced the agent file: the daemon's `run` exits with `update::EXIT_RESTART`.
    pub restart: Arc<std::sync::atomic::AtomicBool>,
}

impl Ctx {
    pub fn fingerprint(&self) -> String {
        fingerprint(&self.public_key)
    }
}

/// The registration table: op name -> handler, plus the capabilities `hello` reports.
#[derive(Default)]
pub struct Table {
    ops: Vec<(&'static str, OpFn)>,
    caps: Vec<&'static str>,
}

impl Table {
    pub fn op(&mut self, name: &'static str, f: OpFn) {
        self.ops.push((name, f));
    }
    pub fn cap(&mut self, c: &'static str) {
        if !self.caps.contains(&c) {
            self.caps.push(c);
        }
    }
    pub fn caps(&self) -> Vec<&'static str> {
        self.caps.clone()
    }
}

/// The table of this build. RM-3 / RM-7: add `your_module::register(&mut t);` below.
pub fn table() -> Table {
    let mut t = Table::default();
    register(&mut t);
    t
}

fn register(t: &mut Table) {
    t.cap("console");
    t.cap("multi_server");
    t.op("hello", hello);
    t.op("pair.finish", pair_finish);
    t.op("pair.list", pair_list);
    t.op("pair.remove", pair_remove);
    t.op("agent.access.get", access_get);
    t.op("agent.access.set", access_set);
    t.op("server.list", server_list);
    t.op("server.create", server_create);
    t.op("server.status", server_status);
    t.op("server.start", |c, r| lifecycle(c, r, Supervisor::start));
    t.op("server.stop", |c, r| lifecycle(c, r, Supervisor::stop));
    t.op("server.restart", |c, r| lifecycle(c, r, Supervisor::restart));
    t.op("server.kill", |c, r| lifecycle(c, r, Supervisor::kill));
    t.op("server.command", server_command);
    t.op("server.config.get", config_get);
    t.op("server.config.set", config_set);
    t.op("console.subscribe", console_subscribe);
    crate::fs_api::register(t);
    crate::worlds_api::register(t);
    crate::backup::register(t);
    crate::update::register(t);
    crate::restore::register(t);
    crate::zips::register(t);
}

/// The `mc_remote::Handler` of the daemon: looks the op up and runs it.
pub struct Dispatcher {
    pub ctx: Arc<Ctx>,
    ops: HashMap<&'static str, OpFn>,
}

impl Dispatcher {
    pub fn new(ctx: Arc<Ctx>, table: Table) -> Self {
        Dispatcher { ctx, ops: table.ops.into_iter().collect() }
    }
}

impl Handler for Dispatcher {
    fn handle(&self, req: Request) {
        match self.ops.get(req.op.as_str()) {
            Some(f) => f(&self.ctx, req),
            None => {
                let msg = format!("unknown op '{}'", req.op);
                let _ = req.err("unsupported", &msg);
            }
        }
    }

    fn connected(&self, conn: &ConnHandle) {
        self.ctx.conns.lock().unwrap_or_else(|e| e.into_inner()).push(conn.clone());
    }

    fn disconnected(&self, conn: &ConnHandle) {
        self.ctx.conns.lock().unwrap_or_else(|e| e.into_inner()).retain(|c| !c.same_conn(conn));
    }
}

// ---- helpers ----

fn answer(req: Request, r: Result<Value, SupErr>) {
    let _ = match r {
        Ok(v) => req.ok(v),
        Err(e) => req.err(e.code, &e.msg),
    };
}

fn str_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, SupErr> {
    args.get(key).and_then(Value::as_str).ok_or_else(|| SupErr::new("bad_args", format!("'{key}' is missing")))
}

// ---- ops ----

fn hello(ctx: &Ctx, req: Request) {
    let build = std::fs::read_link(ctx.paths.current()).ok().and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).unwrap_or_else(|| "none".into());
    let servers: Vec<Value> = ctx.sup.names().into_iter().map(|n| {
        let st = ctx.sup.server(&n).map(|s| s.status().as_str()).unwrap_or("stopped");
        json!({"name": n, "status": st})
    }).collect();
    let v = json!({
        "agent_version": env!("CARGO_PKG_VERSION"),
        "agent_name": ctx.config.name,
        "build_version": build,
        "protocol": PROTOCOL,
        "caps": ctx.caps,
        "servers": servers,
        "fingerprint": ctx.fingerprint(),
    });
    answer(req, Ok(v));
}

fn pair_finish(ctx: &Ctx, req: Request) {
    if req.conn.mode() != Mode::Pair {
        return answer(req, Err(SupErr::new("denied", "this connection is not a pairing")));
    }
    let name = req.args.get("pc_name").and_then(Value::as_str).unwrap_or("PC");
    let r = ctx.policy.finish_pairing(name, req.conn.peer_key()).map(|stored| json!({"agent_name": ctx.config.name, "fingerprint": ctx.fingerprint(), "name": stored})).map_err(|m| SupErr::new("io", m));
    answer(req, r);
}

/// `agent.access.get` -> `{mode: "lan" | "any"}`: who may manage this host (the Host tab's "Manage from the internet" switch).
fn access_get(ctx: &Ctx, req: Request) {
    let mode = if ctx.policy.remote_any() { state::ACCESS_ANY } else { state::ACCESS_LAN };
    answer(req, Ok(json!({"mode": mode})));
}

/// `agent.access.set {mode}`: live (the next connection is judged by it) and saved to `config.json`. A Manager on a public address cannot switch
/// the internet off: that would be the PC locking itself out. The firewall is not touched (the agent is not root): `sudo mc-agent install` does that.
fn access_set(ctx: &Ctx, req: Request) {
    let r = (|| {
        let any = match str_arg(&req.args, "mode")? {
            state::ACCESS_ANY => true,
            state::ACCESS_LAN => false,
            _ => return Err(SupErr::new("bad_args", "'mode' is \"lan\" or \"any\"")),
        };
        if !any && req.conn.peer_addr().is_some_and(|a| !state::is_private_ip(a.ip())) {
            return Err(SupErr::new("denied", "This PC reaches the host over the internet; switching the internet off would lock it out. Do it from a PC on the host's network, or on the Linux PC run `sudo mc-agent install --lan-only`."));
        }
        let mut cfg = AgentConfig::load(&ctx.paths);
        cfg.remote_access = (if any { state::ACCESS_ANY } else { state::ACCESS_LAN }).into();
        cfg.save(&ctx.paths).map_err(|m| SupErr::new("io", m))?;
        ctx.policy.set_remote_any(any);
        Ok(json!({"mode": cfg.remote_access}))
    })();
    answer(req, r);
}

fn pair_list(ctx: &Ctx, req: Request) {
    let me = *req.conn.peer_key();
    let pcs: Vec<Value> = ctx
        .policy
        .paired
        .list()
        .into_iter()
        .map(|p| {
            let fp = p.key().map(|k| fingerprint(&k)).unwrap_or_default();
            json!({"name": p.name, "fingerprint": fp, "paired_unix": p.paired_unix, "you": p.key() == Some(me)})
        })
        .collect();
    answer(req, Ok(json!({"pcs": pcs})));
}

fn pair_remove(ctx: &Ctx, req: Request) {
    // Removing the caller's own key closes its session at the next still-paired check, which can run before the answer is written
    // (mc-remote checks on every writer turn): answer first, take the key away a moment later.
    let me = *req.conn.peer_key();
    if let Some(name) = req.args.get("name").and_then(Value::as_str) {
        let own = name == "self" || ctx.policy.paired.list().iter().any(|p| p.name == name && p.key() == Some(me));
        if own && ctx.policy.paired.is_paired(&me) {
            let policy = ctx.policy.clone();
            let _ = std::thread::Builder::new().name("mc-agent-unpair-self".into()).spawn(move || {
                std::thread::sleep(SELF_UNPAIR_DELAY);
                let _ = policy.paired.remove_key(&me);
            });
            return answer(req, Ok(json!({"removed": 1})));
        }
    }
    let r = (|| {
        let name = str_arg(&req.args, "name")?;
        let n = if name == "self" { ctx.policy.paired.remove_key(req.conn.peer_key()) } else { ctx.policy.paired.remove_name(name) }.map_err(|m| SupErr::new("io", m))?;
        if n == 0 {
            return Err(SupErr::new("not_found", format!("no paired PC named '{name}'")));
        }
        Ok(json!({"removed": n}))
    })();
    answer(req, r);
}

fn server_list(ctx: &Ctx, req: Request) {
    let servers: Vec<Value> = ctx.sup.names().into_iter().map(|n| {
        let st = ctx.sup.server(&n).map(|s| s.status().as_str()).unwrap_or("stopped");
        json!({"name": n, "status": st})
    }).collect();
    answer(req, Ok(json!({"servers": servers})));
}

fn server_create(ctx: &Ctx, req: Request) {
    let r = str_arg(&req.args, "name").and_then(|n| ctx.sup.create(n).map(|()| json!({"name": n})));
    answer(req, r);
}

fn server_status(ctx: &Ctx, req: Request) {
    let r = str_arg(&req.args, "server").and_then(|n| {
        let s = ctx.sup.server(n)?;
        let mut v = status_json(n, &s.info());
        let port = supervisor::server_port(&ctx.paths.server_dir(n)).unwrap_or(25565);
        if let Some(o) = v.as_object_mut() {
            o.remove("t");
            o.insert("port".into(), json!(port));
        }
        Ok(v)
    });
    answer(req, r);
}

fn lifecycle(ctx: &Ctx, req: Request, f: fn(&Supervisor, &str) -> Result<(), SupErr>) {
    let r = str_arg(&req.args, "server").and_then(|n| f(&ctx.sup, n).map(|()| json!({})));
    answer(req, r);
}

fn server_command(ctx: &Ctx, req: Request) {
    let r = (|| {
        let n = str_arg(&req.args, "server")?;
        let line = str_arg(&req.args, "line")?;
        if line.contains(['\n', '\r']) {
            return Err(SupErr::new("bad_args", "a command is one line"));
        }
        ctx.sup.command(n, line).map(|()| json!({}))
    })();
    answer(req, r);
}

fn config_get(ctx: &Ctx, req: Request) {
    let r = str_arg(&req.args, "server").and_then(|n| {
        ctx.sup.server(n)?;
        serde_json::to_value(ServerConfig::load(&ctx.paths, n)).map_err(|e| SupErr::new("io", e.to_string()))
    });
    answer(req, r);
}

fn config_set(ctx: &Ctx, req: Request) {
    let r = (|| {
        let n = str_arg(&req.args, "server")?;
        ctx.sup.server(n)?;
        let mut cur = serde_json::to_value(ServerConfig::load(&ctx.paths, n)).map_err(|e| SupErr::new("io", e.to_string()))?;
        let bad = |m: &str| SupErr::new("bad_args", m.to_string());
        for key in ["auto_restart", "start_at_boot", "retry_crashed_hourly"] {
            if let Some(v) = req.args.get(key) {
                if !v.is_boolean() {
                    return Err(bad(&format!("'{key}' must be true or false")));
                }
                cur[key] = v.clone();
            }
        }
        if let Some(b) = req.args.get("backup") {
            let b: &Map<String, Value> = b.as_object().ok_or_else(|| bad("'backup' must be an object"))?;
            for (k, v) in b {
                let ok = match k.as_str() {
                    "every_hours" => v.as_u64().is_some_and(|n| (1..=24 * 30).contains(&n)),
                    "keep" => v.as_u64().is_some_and(|n| (1..=1000).contains(&n)),
                    "at" => v.as_str().is_some_and(state::valid_clock),
                    "only_if_played" => v.is_boolean(),
                    _ => return Err(bad(&format!("unknown backup setting '{k}'"))),
                };
                if !ok {
                    return Err(bad(&format!("bad value for backup.{k}")));
                }
                cur["backup"][k] = v.clone();
            }
        }
        let cfg: ServerConfig = serde_json::from_value(cur).map_err(|e| SupErr::new("bad_args", e.to_string()))?;
        cfg.save(&ctx.paths, n).map_err(|m| SupErr::new("io", m))?;
        serde_json::to_value(cfg).map_err(|e| SupErr::new("io", e.to_string()))
    })();
    answer(req, r);
}

/// `console.subscribe {server, since_seq?}`: a header RES (`more`: `first_seq`, `next_seq`, `missed`, `reset`, `status`), then EVENTs on the stream:
/// `{"t":"line","seq","text","level","stamp","approx"}` for every console line from `since_seq` (default: the last 2 000) and live, and
/// `{"t":"status",...}` when the status changes. It ends when the client cancels the stream or the connection closes.
fn console_subscribe(ctx: &Ctx, req: Request) {
    let s = match str_arg(&req.args, "server").and_then(|n| ctx.sup.server(n)) {
        Ok(s) => s,
        Err(e) => return answer(req, Err(e)),
    };
    let since = req.args.get("since_seq").and_then(Value::as_u64);
    let stream = &req.stream;
    let first = s.ring.read(since, RING_LINES);
    let head = json!({
        "server": s.name,
        "first_seq": first.lines.first().map(|e| e.seq).unwrap_or(first.next_seq),
        "next_seq": first.next_seq,
        "missed": first.missed,
        "reset": first.reset,
        "status": status_json(&s.name, &s.info()),
    });
    if stream.res_more(head).is_err() {
        return;
    }
    let mut cursor = first.next_seq;
    for e in &first.lines {
        if stream.event(&e.to_event()).is_err() {
            return;
        }
    }
    let mut version = s.ring.version();
    let mut last_status = s.status();
    while !stream.is_cancelled() {
        version = s.ring.wait(cursor, version, Duration::from_millis(500));
        let r = s.ring.read(Some(cursor), 1000);
        if r.missed > 0 && stream.event(&json!({"t": "missed", "count": r.missed})).is_err() {
            return;
        }
        for e in &r.lines {
            if stream.event(&e.to_event()).is_err() {
                return;
            }
            cursor = e.seq + 1;
        }
        let now = s.status();
        if now != last_status {
            last_status = now;
            if stream.event(&status_json(&s.name, &s.info())).is_err() {
                return;
            }
        }
    }
}
