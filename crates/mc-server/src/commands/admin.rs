//! The dedicated server's commands: `op`, `deop`, `stop`, `save-all`, `save-off`, `save-on`, `kick`, `list`, `setidletimeout`,
//! `ban`, `ban-ip`, `pardon`, `pardon-ip`, `banlist` and `whitelist`.

use super::{jv, CmdErr, Net, Source, Tx, R};
use mc_core::world::World;
use mc_jvm::{JString, JavaHashMap};

/// A ban list entry (`BanEntry`): who, when, by whom, until when and why.
#[derive(Clone, Debug)]
pub struct BanEntry {
    pub user: String,
    pub source: String,
    pub reason: String,
}

/// `BanList`: a map from the lower-cased name to the entry (a `LowercaseMap`, a `HashMap`).
#[derive(Debug)]
pub struct BanList {
    pub bans: JavaHashMap<BanEntry>,
    pub enabled: bool,
}

impl Default for BanList {
    fn default() -> Self {
        Self { bans: JavaHashMap::new(), enabled: true }
    }
}

impl BanList {
    pub fn add(&mut self, e: BanEntry) {
        self.bans.insert(JString::from(e.user.to_lowercase().as_str()), e);
    }

    pub fn unban(&mut self, user: &str) {
        self.bans.remove(&JString::from(user.to_lowercase().as_str()));
    }

    pub fn is_banned(&self, user: &str) -> bool {
        self.enabled && self.bans.contains_key(&JString::from(user.to_lowercase().as_str()))
    }

    /// The names in `HashMap` order (`getBans().keySet()`).
    pub fn names(&self) -> Vec<String> {
        self.bans.keys().map(|k| k.to_string_lossy()).collect()
    }

    pub fn len(&self) -> usize {
        self.bans.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bans.is_empty()
    }

    /// `BanEntry.serialize()` lines (the date and expiry fields as the original writes a ban made now, forever).
    pub fn lines(&self) -> Vec<String> {
        self.bans.values().map(|e| format!("{}|{}|{}|Forever|{}", e.user, "1970-01-01 00:00:00 +0000", e.source, e.reason)).collect()
    }

    /// `BanEntry.deserialize(line)`.
    pub fn load_line(&mut self, line: &str) {
        if line.starts_with('#') || line.trim().len() < 2 {
            return;
        }
        let parts: Vec<&str> = line.trim().splitn(5, '|').collect();
        let mut e = BanEntry { user: parts[0].trim().to_string(), source: "(Unknown)".into(), reason: "Banned by an operator.".into() };
        if parts.len() > 2 {
            e.source = parts[2].trim().to_string();
        }
        if parts.len() > 4 {
            e.reason = parts[4].trim().to_string();
        }
        self.add(e);
    }
}

/// `BanIpCommand.REGEX_PATTERN`: a dotted quad.
fn is_ip(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 4
        && parts.iter().all(|p| {
            !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()) && p.parse::<u32>().is_ok_and(|v| v <= 255)
        })
}

impl Net {
    /// Where the lists live (`ops.txt`, `whitelist.txt`, `banned-players.txt`, `banned-ips.txt`), when the server keeps them.
    fn list_file(&self, name: &str) -> Option<std::path::PathBuf> {
        self.files_dir.as_ref().map(|d| d.join(name))
    }

    /// `DedicatedPlayerManager.saveOps()`.
    pub fn save_ops(&self) {
        let Some(f) = self.list_file("ops.txt") else { return };
        let mut names: Vec<String> = self.ops.keys().map(|k| k.to_string_lossy()).collect();
        names.sort();
        let _ = std::fs::write(f, names.iter().map(|n| format!("{n}\n")).collect::<String>());
    }

    /// `DedicatedPlayerManager.loadOps()`.
    pub fn load_ops(&mut self) {
        let Some(f) = self.list_file("ops.txt") else { return };
        if let Ok(t) = std::fs::read_to_string(f) {
            self.ops.clear();
            for l in t.lines() {
                let n = l.trim().to_lowercase();
                if !n.is_empty() {
                    self.ops.insert(JString::from(n.as_str()), ());
                }
            }
        }
    }

    pub fn save_whitelist(&self) {
        let Some(f) = self.list_file("white-list.txt") else { return };
        let mut names: Vec<String> = self.whitelist_names();
        names.sort();
        let _ = std::fs::write(f, names.iter().map(|n| format!("{n}\n")).collect::<String>());
    }

    /// `getWhitelist()` in `HashSet` order.
    pub fn whitelist_names(&self) -> Vec<String> {
        self.whitelist.keys().map(|k| k.to_string_lossy()).collect()
    }

    pub fn load_whitelist(&mut self) {
        let Some(f) = self.list_file("white-list.txt") else { return };
        self.whitelist.clear();
        if let Ok(t) = std::fs::read_to_string(f) {
            for l in t.lines() {
                let n = l.trim().to_lowercase();
                if !n.is_empty() {
                    self.whitelist.insert(JString::from(n.as_str()), ());
                }
            }
        }
    }

    pub fn save_bans(&self) {
        for (name, list) in [("banned-players.txt", &self.bans), ("banned-ips.txt", &self.ip_bans)] {
            if let Some(f) = self.list_file(name) {
                let mut s = String::from("# victim name | ban date | banned by | banned until | reason\n\n");
                for l in list.lines() {
                    s.push_str(&l);
                    s.push('\n');
                }
                let _ = std::fs::write(f, s);
            }
        }
    }

    pub fn load_bans(&mut self) {
        for (name, ip) in [("banned-players.txt", false), ("banned-ips.txt", true)] {
            if let Some(f) = self.list_file(name) {
                if let Ok(t) = std::fs::read_to_string(f) {
                    for l in t.lines() {
                        if ip { self.ip_bans.load_line(l) } else { self.bans.load_line(l) }
                    }
                }
            }
        }
    }

    /// `PlayerManager.getSavedIds()`: the players that have a file in `players/`.
    pub(crate) fn saved_player_names(&self) -> Vec<String> {
        let Some(dir) = &self.player_dir else { return Vec::new() };
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .map(|d| d.flatten().filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".dat").map(|s| s.to_string())).collect())
            .unwrap_or_default();
        v.sort();
        v
    }

    /// `PlayerManager.canLogin(address, name)`: the reason a player may not log in (a ban, the white list, an IP ban), or None.
    pub fn can_login(&self, ip: &str, name: &str) -> Option<String> {
        // IntegratedPlayerManager.canLogin: the owner's own name is taken (a LAN guest may not use it)
        if self.singleplayer && name.eq_ignore_ascii_case(&self.single_user) {
            return Some("That name is already taken.".to_string());
        }
        if self.bans.is_banned(name) {
            let e = self.bans.bans.get(&JString::from(name.to_lowercase().as_str()))?;
            return Some(format!("You are banned from this server!
Reason: {}", e.reason));
        }
        // isWhitelisted: not enforced, an operator, or listed
        let n = jv::trim(name).to_lowercase();
        let listed = self.whitelist.contains_key(&JString::from(n.as_str()));
        if self.enforce_whitelist && !self.is_op(name) && !listed {
            return Some("You are not white-listed on this server!".to_string());
        }
        if self.ip_bans.is_banned(ip) {
            let e = self.ip_bans.bans.get(&JString::from(ip.to_lowercase().as_str()))?;
            return Some(format!("Your IP address is banned from this server!
Reason: {}", e.reason));
        }
        None
    }

    // ---- ops

    pub(super) fn cmd_op(&mut self, src: &Source, args: &[String]) -> R<()> {
        if args.len() == 1 && !args[0].is_empty() {
            self.ops.insert(JString::from(args[0].to_lowercase().as_str()), ());
            self.save_ops();
            self.send_success(src, 0, "commands.op.success", vec![Tx::lit(args[0].clone())]);
            Ok(())
        } else {
            Err(CmdErr::usage("commands.op.usage"))
        }
    }

    pub(super) fn cmd_deop(&mut self, src: &Source, args: &[String]) -> R<()> {
        if args.len() == 1 && !args[0].is_empty() {
            self.ops.remove(&JString::from(args[0].to_lowercase().as_str()));
            self.save_ops();
            self.send_success(src, 0, "commands.deop.success", vec![Tx::lit(args[0].clone())]);
            Ok(())
        } else {
            Err(CmdErr::usage("commands.deop.usage"))
        }
    }

    // ---- the server

    pub(super) fn cmd_stop(&mut self, src: &Source) -> R<()> {
        self.send_success(src, 0, "commands.stop.start", Vec::new());
        self.stop_requested = true;
        Ok(())
    }

    pub(super) fn cmd_save_all(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        let _ = world;
        self.source_message(src, &Tx::key("commands.save.start"));
        // (the binary saves the players, the worlds and the data files after the tick)
        self.save_requested = true;
        if args.first().is_some_and(|a| a == "flush") {
            self.source_message(src, &Tx::key("commands.save.flushStart"));
            self.source_message(src, &Tx::key("commands.save.flushEnd"));
        }
        self.send_success(src, 0, "commands.save.success", Vec::new());
        Ok(())
    }

    pub(super) fn cmd_save_off(&mut self, world: &mut World, src: &Source) -> R<()> {
        let _ = world;
        if !self.saving_disabled {
            self.saving_disabled = true;
            self.send_success(src, 0, "commands.save.disabled", Vec::new());
            Ok(())
        } else {
            Err(CmdErr::cmd("commands.save-off.alreadyOff", Vec::new()))
        }
    }

    pub(super) fn cmd_save_on(&mut self, world: &mut World, src: &Source) -> R<()> {
        let _ = world;
        if self.saving_disabled {
            self.saving_disabled = false;
            self.send_success(src, 0, "commands.save.enabled", Vec::new());
            Ok(())
        } else {
            Err(CmdErr::cmd("commands.save-on.alreadyOn", Vec::new()))
        }
    }

    pub(super) fn cmd_list(&mut self, src: &Source) -> R<()> {
        let count = self.players.len() as i64;
        let max = self.max_players as i64;
        self.source_message(src, &Tx::tr("commands.players.list", vec![Tx::int(count), Tx::int(max)]));
        let names: Vec<String> = self.players.iter().map(|p| p.name.clone()).collect();
        self.source_message(src, &Tx::lit(names.join(", ")));
        Ok(())
    }

    pub(super) fn cmd_setidletimeout(&mut self, src: &Source, args: &[String]) -> R<()> {
        if args.len() == 1 {
            let t = Self::parse_int_min(&args[0], 0)?;
            self.idle_timeout = t;
            self.send_success(src, 0, "commands.setidletimeout.success", vec![Tx::int(t as i64)]);
            Ok(())
        } else {
            Err(CmdErr::usage("commands.setidletimeout.usage"))
        }
    }

    // ---- kick and bans

    pub(super) fn cmd_kick(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if !args.is_empty() && args[0].chars().count() > 1 {
            let Some(idx) = self.find_player(&args[0]) else { return Err(CmdErr::no_player()) };
            let mut reason = "Kicked by an operator.".to_string();
            let mut given = false;
            if args.len() >= 2 {
                reason = self.parse_text(world, src, args, 1, false)?;
                given = true;
            }
            let name = self.players[idx].name.clone();
            self.kick_player(world, idx, &reason);
            if given {
                self.send_success(src, 0, "commands.kick.success.reason", vec![Tx::lit(name), Tx::lit(reason)]);
            } else {
                self.send_success(src, 0, "commands.kick.success", vec![Tx::lit(name)]);
            }
            Ok(())
        } else {
            Err(CmdErr::usage("commands.kick.usage"))
        }
    }

    /// `player.networkHandler.disconnect(reason)`, in the player's own world.
    pub(crate) fn kick_player(&mut self, world: &mut World, idx: usize, reason: &str) {
        let dim = self.players[idx].dim;
        self.in_dim(world, dim, |net, w| net.disconnect(w, idx, reason));
    }

    pub(super) fn cmd_ban(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if !self.bans.enabled {
            return Err(CmdErr::cmd("commands.generic.permission", Vec::new()));
        }
        if !args.is_empty() && !args[0].is_empty() {
            let target = self.find_player(&args[0]);
            let mut e = BanEntry { user: args[0].clone(), source: self.source_name(src), reason: "Banned by an operator.".into() };
            if args.len() >= 2 {
                e.reason = self.parse_text(world, src, args, 1, false)?;
            }
            self.bans.add(e);
            self.save_bans();
            if let Some(i) = target {
                self.kick_player(world, i, "You are banned from this server.");
            }
            self.send_success(src, 0, "commands.ban.success", vec![Tx::lit(args[0].clone())]);
            Ok(())
        } else {
            Err(CmdErr::usage("commands.ban.usage"))
        }
    }

    pub(super) fn cmd_ban_ip(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if !args.is_empty() && args[0].chars().count() > 1 {
            let reason = if args.len() >= 2 { Some(self.parse_text(world, src, args, 1, false)?) } else { None };
            if is_ip(&args[0]) {
                self.ban_ip(world, src, &args[0], reason)?;
            } else {
                // (the address of the named player's connection)
                let Some(i) = self.find_player(&args[0]) else { return Err(CmdErr::cmd("commands.banip.invalid", Vec::new())) };
                // (getIp(): the address of the connection)
                let Some(ip) = self.players[i].ip.clone() else { return Err(CmdErr::throwable("NullPointerException: getIp")) };
                self.ban_ip(world, src, &ip, reason)?;
            }
            Ok(())
        } else {
            Err(CmdErr::usage("commands.banip.usage"))
        }
    }

    fn ban_ip(&mut self, world: &mut World, src: &Source, ip: &str, reason: Option<String>) -> R<()> {
        let mut e = BanEntry { user: ip.to_string(), source: self.source_name(src), reason: "Banned by an operator.".into() };
        if let Some(r) = reason {
            e.reason = r;
        }
        self.ip_bans.add(e);
        self.save_bans();
        // getAtIp(ip): every player's address is read (a connection without one throws)
        if self.players.iter().any(|p| p.ip.is_none()) {
            return Err(CmdErr::throwable("NullPointerException: getIp"));
        }
        let victims: Vec<usize> = (0..self.players.len()).filter(|&i| self.players[i].ip.as_deref() == Some(ip)).collect();
        let mut names = Vec::new();
        for &i in victims.iter().rev() {
            names.insert(0, self.players[i].name.clone());
            self.kick_player(world, i, "You have been IP banned.");
        }
        if victims.is_empty() {
            self.send_success(src, 0, "commands.banip.success", vec![Tx::lit(ip)]);
        } else {
            self.send_success(src, 0, "commands.banip.success.players", vec![Tx::lit(ip), Tx::lit(jv::list_args(&names))]);
        }
        Ok(())
    }

    pub(super) fn cmd_pardon(&mut self, src: &Source, args: &[String]) -> R<()> {
        if args.len() == 1 && !args[0].is_empty() {
            self.bans.unban(&args[0]);
            self.save_bans();
            self.send_success(src, 0, "commands.unban.success", vec![Tx::lit(args[0].clone())]);
            Ok(())
        } else {
            Err(CmdErr::usage("commands.unban.usage"))
        }
    }

    pub(super) fn cmd_pardon_ip(&mut self, src: &Source, args: &[String]) -> R<()> {
        if args.len() == 1 && args[0].chars().count() > 1 {
            if is_ip(&args[0]) {
                self.ip_bans.unban(&args[0]);
                self.save_bans();
                self.send_success(src, 0, "commands.unbanip.success", vec![Tx::lit(args[0].clone())]);
                Ok(())
            } else {
                Err(CmdErr::cmd("commands.unbanip.invalid", Vec::new()))
            }
        } else {
            Err(CmdErr::usage("commands.unbanip.usage"))
        }
    }

    pub(super) fn cmd_banlist(&mut self, src: &Source, args: &[String]) -> R<()> {
        if !args.is_empty() && args[0].eq_ignore_ascii_case("ips") {
            let n = self.ip_bans.len() as i64;
            self.source_message(src, &Tx::tr("commands.banlist.ips", vec![Tx::int(n)]));
            let names = self.ip_bans.names();
            self.source_message(src, &Tx::lit(jv::list_args(&names)));
        } else {
            let n = self.bans.len() as i64;
            self.source_message(src, &Tx::tr("commands.banlist.players", vec![Tx::int(n)]));
            let names = self.bans.names();
            self.source_message(src, &Tx::lit(jv::list_args(&names)));
        }
        Ok(())
    }

    // ---- whitelist

    /// `DedicatedPlayerManager.setEnforceWhitelist`: the flag, then the `white-list` property and `saveProperties()`.
    pub fn set_enforce_whitelist(&mut self, enforce: bool) {
        self.enforce_whitelist = enforce;
        if let Some(p) = &mut self.properties {
            p.set("white-list", enforce);
            p.save();
        }
    }

    pub(super) fn cmd_whitelist(&mut self, src: &Source, args: &[String]) -> R<()> {
        if let Some(a) = args.first() {
            match a.as_str() {
                "on" => {
                    self.set_enforce_whitelist(true);
                    self.send_success(src, 0, "commands.whitelist.enabled", Vec::new());
                    return Ok(());
                }
                "off" => {
                    self.set_enforce_whitelist(false);
                    self.send_success(src, 0, "commands.whitelist.disabled", Vec::new());
                    return Ok(());
                }
                "list" => {
                    let saved = self.saved_player_names().len() as i64;
                    let names: Vec<String> = self.whitelist_names();
                    self.source_message(src, &Tx::tr("commands.whitelist.list", vec![Tx::int(names.len() as i64), Tx::int(saved)]));
                    self.source_message(src, &Tx::lit(jv::list_args(&names)));
                    return Ok(());
                }
                "add" => {
                    if args.len() < 2 {
                        return Err(CmdErr::usage("commands.whitelist.add.usage"));
                    }
                    self.whitelist.insert(JString::from(args[1].to_lowercase().as_str()), ());
                    self.save_whitelist();
                    self.send_success(src, 0, "commands.whitelist.add.success", vec![Tx::lit(args[1].clone())]);
                    return Ok(());
                }
                "remove" => {
                    if args.len() < 2 {
                        return Err(CmdErr::usage("commands.whitelist.remove.usage"));
                    }
                    self.whitelist.remove(&JString::from(args[1].to_lowercase().as_str()));
                    self.save_whitelist();
                    self.send_success(src, 0, "commands.whitelist.remove.success", vec![Tx::lit(args[1].clone())]);
                    return Ok(());
                }
                "reload" => {
                    self.load_whitelist();
                    self.send_success(src, 0, "commands.whitelist.reloaded", Vec::new());
                    return Ok(());
                }
                _ => {}
            }
        }
        Err(CmdErr::usage("commands.whitelist.usage"))
    }
}
