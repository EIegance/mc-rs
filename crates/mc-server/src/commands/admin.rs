//! The dedicated server's commands: `op`, `deop`, `stop`, `save-all`, `save-off`, `save-on`, `kick`, `list`, `setidletimeout`,
//! `ban`, `ban-ip`, `pardon`, `pardon-ip`, `banlist` and `whitelist`.

use super::{jv, CmdErr, Net, Source, Tx, R};
use mc_core::world::World;
use mc_jvm::JString;

/// `java.text.SimpleDateFormat` for the two patterns the ban lists use, in UTC (the original formats in the machine's time zone).
pub mod dates {
    /// Days since 1970-01-01 of a civil date (Howard Hinnant's algorithm); `m` 1 to 12.
    fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    fn civil_from_days(z: i64) -> (i64, i64, i64) {
        let z = z + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        (yoe + era * 400 + i64::from(m <= 2), m, d)
    }

    /// `BanEntry.DATE_FORMAT.format(date)`: `yyyy-MM-dd HH:mm:ss Z`.
    pub fn format(ms: i64) -> String {
        let secs = ms.div_euclid(1000);
        let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
        let t = secs.rem_euclid(86_400);
        format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} +0000", t / 3600, t % 3600 / 60, t % 60)
    }

    /// `PlayerManager.DATE_FORMAT.format(date)`: `yyyy-MM-dd 'at' HH:mm:ss z` (the zone's short name: "UTC").
    pub fn at(ms: i64) -> String {
        let f = format(ms);
        format!("{} at {} UTC", &f[..10], &f[11..19])
    }

    /// `new SimpleDateFormat().format(date)` of the locale `en_US` (`M/d/yy h:mm a`), the date line of a ban list's header.
    pub fn short(ms: i64) -> String {
        let secs = ms.div_euclid(1000);
        let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
        let t = secs.rem_euclid(86_400);
        let (h, pm) = (t / 3600, t / 3600 >= 12);
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        format!("{m}/{d}/{:02} {h12}:{:02} {}", y.rem_euclid(100), t % 3600 / 60, if pm { "PM" } else { "AM" })
    }

    /// `BanEntry.DATE_FORMAT.parse(text)` (lenient: a field out of range rolls over): `yyyy-MM-dd HH:mm:ss Z` with an RFC 822 zone
    /// (`+hhmm` / `-hhmm`) or `GMT` / `UTC` / `Z`.
    pub fn parse(text: &str) -> Option<i64> {
        let b = text.as_bytes();
        let mut i = 0;
        // (leading white space is skipped before a number field only when the pattern has it: the fields are digits)
        let num = |i: &mut usize, sign: bool| -> Option<i64> {
            let start = *i;
            let neg = sign && b.get(*i) == Some(&b'-');
            if neg {
                *i += 1;
            }
            let ds = *i;
            while *i < b.len() && b[*i].is_ascii_digit() {
                *i += 1;
            }
            if *i == ds {
                *i = start;
                return None;
            }
            let v: i64 = text[ds..*i].parse().ok()?;
            Some(if neg { -v } else { v })
        };
        let y = num(&mut i, false)?;
        let lit = |i: &mut usize, c: u8| -> Option<()> {
            if b.get(*i) == Some(&c) {
                *i += 1;
                Some(())
            } else {
                None
            }
        };
        lit(&mut i, b'-')?;
        let mo = num(&mut i, false)?;
        lit(&mut i, b'-')?;
        let d = num(&mut i, false)?;
        lit(&mut i, b' ')?;
        let h = num(&mut i, false)?;
        lit(&mut i, b':')?;
        let mi = num(&mut i, false)?;
        lit(&mut i, b':')?;
        let s = num(&mut i, false)?;
        lit(&mut i, b' ')?;
        let zone_ms = match b.get(i) {
            Some(b'+') | Some(b'-') => {
                let neg = b[i] == b'-';
                let hh = text.get(i + 1..i + 3)?.parse::<i64>().ok()?;
                let mm = text.get(i + 3..i + 5)?.parse::<i64>().ok()?;
                i += 5;
                (hh * 60 + mm) * 60_000 * if neg { -1 } else { 1 }
            }
            Some(_) if text[i..].starts_with("GMT") || text[i..].starts_with("UTC") => {
                i += 3;
                0
            }
            Some(b'Z') => {
                i += 1;
                0
            }
            _ => return None,
        };
        let _ = i;
        // (lenient: months and days beyond their range carry over)
        let (y, mo0) = (y + (mo - 1).div_euclid(12), (mo - 1).rem_euclid(12) + 1);
        let days = days_from_civil(y, mo0, 1) + (d - 1);
        Some(((days * 86_400 + h * 3600 + mi * 60 + s) * 1000) - zone_ms)
    }
}

/// A ban list entry (`BanEntry`): who, when, by whom, until when and why.
#[derive(Clone, Debug)]
pub struct BanEntry {
    pub user: String,
    /// `startDate` (milliseconds since the epoch).
    pub start_ms: i64,
    pub source: String,
    /// `expirationDate`: None is "Forever".
    pub expiry_ms: Option<i64>,
    pub reason: String,
}

impl BanEntry {
    /// `new BanEntry(user)`: banned now, by "(Unknown)", forever, for "Banned by an operator.".
    pub fn new(user: impl Into<String>) -> Self {
        Self { user: user.into(), start_ms: crate::time_millis(), source: "(Unknown)".into(), expiry_ms: None, reason: "Banned by an operator.".into() }
    }

    /// `hasExpired()`: the expiry date is before now.
    pub fn has_expired(&self, now_ms: i64) -> bool {
        self.expiry_ms.is_some_and(|e| e < now_ms)
    }

    /// `serialize()`.
    pub fn serialize(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}",
            self.user,
            dates::format(self.start_ms),
            self.source,
            self.expiry_ms.map_or("Forever".to_string(), dates::format),
            self.reason
        )
    }

    /// `BanEntry.deserialize(line)`: None for a line shorter than 2 characters (trimmed).
    pub fn deserialize(line: &str) -> Option<BanEntry> {
        let t = jv::trim(line);
        if t.chars().count() < 2 {
            return None;
        }
        let parts: Vec<&str> = t.splitn(5, '|').collect();
        let mut e = BanEntry::new(jv::trim(parts[0]));
        if parts.len() <= 1 {
            return Some(e);
        }
        match dates::parse(jv::trim(parts[1])) {
            Some(ms) => e.start_ms = ms,
            None => crate::slog!("Could not read creation date format for ban entry '{}' (was: '{}')", e.user, parts[1]),
        }
        if parts.len() <= 2 {
            return Some(e);
        }
        e.source = jv::trim(parts[2]).to_string();
        if parts.len() <= 3 {
            return Some(e);
        }
        let x = jv::trim(parts[3]);
        if !x.eq_ignore_ascii_case("Forever") && !x.is_empty() {
            match dates::parse(x) {
                Some(ms) => e.expiry_ms = Some(ms),
                None => crate::slog!("Could not read expiry date format for ban entry '{}' (was: '{}')", e.user, parts[3]),
            }
        }
        if parts.len() <= 4 {
            return Some(e);
        }
        e.reason = jv::trim(parts[4]).to_string();
        Some(e)
    }
}

/// `BanList`: a `LowercaseMap` (a `LinkedHashMap` with lower-cased keys: entries stay in the order they were first put).
#[derive(Debug)]
pub struct BanList {
    pub bans: Vec<(String, BanEntry)>,
    pub enabled: bool,
}

impl Default for BanList {
    fn default() -> Self {
        Self { bans: Vec::new(), enabled: true }
    }
}

impl BanList {
    fn key(user: &str) -> String {
        user.to_lowercase()
    }

    /// `put(user, entry)` (the file is saved by the caller: [`Net::save_ban_list`]): a name already there keeps its place.
    pub fn add(&mut self, e: BanEntry) {
        let k = Self::key(&e.user);
        match self.bans.iter_mut().find(|(key, _)| *key == k) {
            Some(slot) => slot.1 = e,
            None => self.bans.push((k, e)),
        }
    }

    pub fn unban(&mut self, user: &str) {
        let k = Self::key(user);
        self.bans.retain(|(key, _)| *key != k);
    }

    /// `removeExpiredBans()`.
    pub fn remove_expired(&mut self) {
        let now = crate::time_millis();
        self.bans.retain(|(_, e)| !e.has_expired(now));
    }

    /// `isBanned(user)`: only while the list is enabled; expired bans go first.
    pub fn is_banned(&mut self, user: &str) -> bool {
        if !self.enabled {
            return false;
        }
        self.remove_expired();
        let k = Self::key(user);
        self.bans.iter().any(|(key, _)| *key == k)
    }

    /// `getBans().get(user)`.
    pub fn get(&mut self, user: &str) -> Option<&BanEntry> {
        self.remove_expired();
        let k = Self::key(user);
        self.bans.iter().find(|(key, _)| *key == k).map(|(_, e)| e)
    }

    /// The (lower-cased) names in order (`getBans().keySet()`).
    pub fn names(&mut self) -> Vec<String> {
        self.remove_expired();
        self.bans.iter().map(|(k, _)| k.clone()).collect()
    }

    pub fn len(&mut self) -> usize {
        self.remove_expired();
        self.bans.len()
    }

    pub fn is_empty(&mut self) -> bool {
        self.len() == 0
    }

    /// `BanList.save(true)` as text: the header (the date in the machine's format, then the column names, then an empty line) and each
    /// entry's `serialize()` in order.
    pub fn file_text(&mut self) -> String {
        self.remove_expired();
        let mut s = format!("# Updated {} by Minecraft 1.6.4\n# victim name | ban date | banned by | banned until | reason\n\n", dates::short(crate::time_millis()));
        for (_, e) in &self.bans {
            s.push_str(&e.serialize());
            s.push('\n');
        }
        s
    }

    /// `BanList.load()`: the lines not starting with `#`, each `BanEntry.deserialize`d (a later line for the same name replaces the entry).
    pub fn load_text(&mut self, text: &str) {
        for line in jv::read_lines(text) {
            if !line.starts_with('#') {
                if let Some(e) = BanEntry::deserialize(&line) {
                    self.add(e);
                }
            }
        }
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
    /// Where the lists live (`ops.txt`, `white-list.txt`, `banned-players.txt`, `banned-ips.txt`), when the server keeps them.
    fn list_file(&self, name: &str) -> Option<std::path::PathBuf> {
        self.files_dir.as_ref().map(|d| d.join(name))
    }

    /// `DedicatedPlayerManager.<init>`'s list handling: the ban lists are loaded and saved (the second save writes the header), the
    /// operators and the white list loaded, the operators saved, and the white list saved when its file is missing.
    pub fn init_lists(&mut self) {
        self.load_bans();
        self.save_ban_list(false);
        self.save_ban_list(true);
        self.load_ops();
        self.load_whitelist();
        self.save_ops();
        if self.list_file("white-list.txt").is_some_and(|f| !f.exists()) {
            self.save_whitelist();
        }
    }

    /// `PrintWriter.println` of each name (an iteration of the `HashSet`), in a new file.
    fn write_names(&self, file: &str, names: &[String], what: &str) {
        let Some(f) = self.list_file(file) else { return };
        let mut text = String::new();
        for n in names {
            text.push_str(n);
            text.push('\n');
        }
        if let Err(e) = mc_core::atomic_io::write_atomic(f.as_ref(), text.as_bytes()) {
            crate::slog!("Failed to save {what}: {e}");
        }
    }

    /// `DedicatedPlayerManager.saveOps()`: the names in `HashSet` order.
    pub fn save_ops(&self) {
        let names: Vec<String> = self.ops.keys().map(|k| k.to_string_lossy()).collect();
        self.write_names("ops.txt", &names, "operators list");
    }

    /// `DedicatedPlayerManager.loadOps()`: the set is cleared; every line of the file (an empty one too) is trimmed, lower-cased and added.
    pub fn load_ops(&mut self) {
        let Some(f) = self.list_file("ops.txt") else { return };
        self.ops.clear();
        match std::fs::read(&f) {
            Ok(bytes) => {
                for l in jv::read_lines(&String::from_utf8_lossy(&bytes)) {
                    self.ops.insert(JString::from(jv::trim(&l).to_lowercase().as_str()), ());
                }
            }
            Err(e) => crate::slog!("Failed to load operators list: {e}"),
        }
    }

    /// `DedicatedPlayerManager.saveWhitelist()`.
    pub fn save_whitelist(&self) {
        let names = self.whitelist_names();
        self.write_names("white-list.txt", &names, "white-list");
    }

    /// `getWhitelist()` in `HashSet` order.
    pub fn whitelist_names(&self) -> Vec<String> {
        self.whitelist.keys().map(|k| k.to_string_lossy()).collect()
    }

    /// `DedicatedPlayerManager.loadWhitelist()`: cleared, then every line (an empty one too) trimmed, lower-cased and added.
    pub fn load_whitelist(&mut self) {
        let Some(f) = self.list_file("white-list.txt") else { return };
        self.whitelist.clear();
        match std::fs::read(&f) {
            Ok(bytes) => {
                for l in jv::read_lines(&String::from_utf8_lossy(&bytes)) {
                    self.whitelist.insert(JString::from(jv::trim(&l).to_lowercase().as_str()), ());
                }
            }
            Err(e) => crate::slog!("Failed to load white-list: {e}"),
        }
    }

    /// `BanList.save()` of the player list (`ip` false) or the address list: expired bans go, the header and every entry are written.
    pub fn save_ban_list(&mut self, ip: bool) {
        let file = if ip { "banned-ips.txt" } else { "banned-players.txt" };
        let text = if ip { self.ip_bans.file_text() } else { self.bans.file_text() };
        if let Some(f) = self.list_file(file) {
            if let Err(e) = mc_core::atomic_io::write_atomic(f.as_ref(), text.as_bytes()) {
                crate::slog!("Could not save ban list: {e}");
            }
        }
    }

    /// `BanList.load()` of both lists (the files that exist).
    pub fn load_bans(&mut self) {
        for (name, ip) in [("banned-players.txt", false), ("banned-ips.txt", true)] {
            if let Some(f) = self.list_file(name) {
                if f.is_file() {
                    if let Ok(bytes) = std::fs::read(&f) {
                        let text = String::from_utf8_lossy(&bytes);
                        if ip {
                            self.ip_bans.load_text(&text)
                        } else {
                            self.bans.load_text(&text)
                        }
                    }
                }
            }
        }
    }

    /// `PlayerManager.getSavedIds()`: the players that have a file in `players/`.
    pub(crate) fn saved_player_names(&self) -> Vec<String> {
        let Some(dir) = &self.player_dir else { return Vec::new() };
        crate::save_writer::drain_pending();
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .map(|d| d.flatten().filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".dat").map(|s| s.to_string())).collect())
            .unwrap_or_default();
        v.sort();
        v
    }

    /// `PlayerManager.isWhitelisted(name)` (`DedicatedPlayerManager`): not enforced, an operator, or listed.
    pub fn is_whitelisted(&self, name: &str) -> bool {
        let n = jv::trim(name).to_lowercase();
        !self.enforce_whitelist || self.is_op(&n) || self.whitelist.contains_key(&JString::from(n.as_str()))
    }

    /// `PlayerManager.canLogin(address, name)`: the reason a player may not log in (a ban, the white list, an IP ban, a full
    /// server), or None. (`ip` is the part of the address before the port.)
    pub fn can_login(&mut self, ip: &str, name: &str) -> Option<String> {
        // IntegratedPlayerManager.canLogin: the owner's own name is taken (a LAN guest may not use it)
        if self.singleplayer && name.eq_ignore_ascii_case(&self.single_user) {
            return Some("That name is already taken.".to_string());
        }
        fn ban_message(head: &str, e: &BanEntry) -> String {
            let mut m = format!("{head}\nReason: {}", e.reason);
            if let Some(x) = e.expiry_ms {
                m.push_str(&format!("\nYour ban will be removed on {}", dates::at(x)));
            }
            m
        }
        if self.bans.is_banned(name) {
            let e = self.bans.get(name)?;
            return Some(ban_message("You are banned from this server!", e));
        }
        if !self.is_whitelisted(name) {
            return Some("You are not white-listed on this server!".to_string());
        }
        if self.ip_bans.is_banned(ip) {
            let e = self.ip_bans.get(ip)?;
            return Some(ban_message("Your IP address is banned from this server!", e));
        }
        if self.players.len() as i32 >= self.max_players {
            return Some("The server is full!".to_string());
        }
        // (SAVE-LOAD-FIX M2: a player file that exists but cannot be read - locked by a scanner or backup tool - must not log the player in
        // as a new player: the next save would replace it. The read is retried; the player can try again in a moment)
        if let Some(dir) = self.player_dir.clone().filter(|_| crate::path_safe(name)) {
            crate::save_writer::drain_pending();
            if let Err(e) = mc_core::atomic_io::read_existing(&dir.join(format!("{name}.dat"))) {
                crate::slog!("{name} was not let in: the player file cannot be read: {e}");
                return Some("Your player data could not be read (the file is in use).\nTry again in a moment.".to_string());
            }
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
        if !args.is_empty() && args[0].encode_utf16().count() > 1 {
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
            let mut e = BanEntry::new(args[0].clone());
            e.source = self.source_name(src);
            if args.len() >= 2 {
                e.reason = self.parse_text(world, src, args, 1, false)?;
            }
            self.bans.add(e);
            self.save_ban_list(false);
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
        if !args.is_empty() && args[0].encode_utf16().count() > 1 {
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
        let mut e = BanEntry::new(ip);
        e.source = self.source_name(src);
        if let Some(r) = reason {
            e.reason = r;
        }
        self.ip_bans.add(e);
        self.save_ban_list(true);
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
            self.save_ban_list(false);
            self.send_success(src, 0, "commands.unban.success", vec![Tx::lit(args[0].clone())]);
            Ok(())
        } else {
            Err(CmdErr::usage("commands.unban.usage"))
        }
    }

    pub(super) fn cmd_pardon_ip(&mut self, src: &Source, args: &[String]) -> R<()> {
        if args.len() == 1 && args[0].encode_utf16().count() > 1 {
            if is_ip(&args[0]) {
                self.ip_bans.unban(&args[0]);
                self.save_ban_list(true);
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
                    self.whitelist.insert(JString::from(args[1].as_str()), ());
                    self.save_whitelist();
                    self.send_success(src, 0, "commands.whitelist.add.success", vec![Tx::lit(args[1].clone())]);
                    return Ok(());
                }
                "remove" => {
                    if args.len() < 2 {
                        return Err(CmdErr::usage("commands.whitelist.remove.usage"));
                    }
                    self.whitelist.remove(&JString::from(args[1].as_str()));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_format_and_parse_like_the_original() {
        // 2020-02-29 23:59:58 UTC
        let ms = 1_583_020_798_000;
        assert_eq!(dates::format(ms), "2020-02-29 23:59:58 +0000");
        assert_eq!(dates::at(ms), "2020-02-29 at 23:59:58 UTC");
        assert_eq!(dates::short(ms), "2/29/20 11:59 PM");
        assert_eq!(dates::short(1_583_020_798_000 - 12 * 3_600_000), "2/29/20 11:59 AM");
        assert_eq!(dates::short(1_583_020_798_000 - 23 * 3_600_000 - 59 * 60_000), "2/29/20 12:00 AM");
        assert_eq!(dates::parse("2020-02-29 23:59:58 +0000"), Some(ms));
        // a zone: 01:59:58 on the next day at +0200 is the same instant
        assert_eq!(dates::parse("2020-03-01 01:59:58 +0200"), Some(ms));
        assert_eq!(dates::parse("2020-02-29 18:59:58 -0500"), Some(ms));
        // lenient: month 13 is January of the next year, minute 61 rolls the hour
        assert_eq!(dates::parse("2021-13-01 00:00:00 +0000"), dates::parse("2022-01-01 00:00:00 +0000"));
        assert_eq!(dates::parse("2021-01-01 00:61:00 +0000"), dates::parse("2021-01-01 01:01:00 +0000"));
        assert_eq!(dates::parse("garbage date"), None);
        assert_eq!(dates::parse(""), None);
        assert_eq!(dates::parse("2020-02-29 23:59:58"), None, "the zone is part of the pattern");
    }

    #[test]
    fn a_ban_entry_round_trips_and_reads_the_short_forms() {
        let mut e = BanEntry::new("Griefer");
        e.start_ms = 1_583_020_798_000;
        e.source = "Admin".into();
        e.reason = "Griefing | a lot".into();
        assert_eq!(e.serialize(), "Griefer|2020-02-29 23:59:58 +0000|Admin|Forever|Griefing | a lot");
        let back = BanEntry::deserialize(&e.serialize()).expect("the entry");
        assert_eq!((back.user.as_str(), back.start_ms, back.source.as_str(), back.expiry_ms, back.reason.as_str()), ("Griefer", e.start_ms, "Admin", None, "Griefing | a lot"));
        // only a name, name and date, an expiry in any case of "Forever", a line too short
        assert_eq!(BanEntry::deserialize(" ab ").unwrap().user, "ab");
        assert!(BanEntry::deserialize("x").is_none());
        assert!(BanEntry::deserialize("   ").is_none());
        let d = BanEntry::deserialize("Bar|2021-03-04 05:06:07 +0000").unwrap();
        assert_eq!((d.source.as_str(), d.reason.as_str(), d.expiry_ms), ("(Unknown)", "Banned by an operator.", None));
        assert_eq!(BanEntry::deserialize("A|2021-03-04 05:06:07 +0000|S|fOrEvEr|r").unwrap().expiry_ms, None);
        let x = BanEntry::deserialize("A|2021-03-04 05:06:07 +0000|S|2021-03-05 05:06:07 +0000|r").unwrap();
        assert_eq!(x.expiry_ms, dates::parse("2021-03-05 05:06:07 +0000"));
        assert!(x.has_expired(x.expiry_ms.unwrap() + 1) && !x.has_expired(x.expiry_ms.unwrap()));
    }

    #[test]
    fn the_ban_list_keeps_insertion_order_and_drops_expired_bans() {
        let mut l = BanList::default();
        for n in ["zed", "Alpha", "mid"] {
            l.add(BanEntry::new(n));
        }
        assert_eq!(l.names(), ["zed", "alpha", "mid"], "a LinkedHashMap with lower-cased keys");
        let mut again = BanEntry::new("ALPHA");
        again.reason = "again".into();
        l.add(again);
        assert_eq!(l.names(), ["zed", "alpha", "mid"], "a name that is put again keeps its place");
        assert_eq!(l.get("alpha").unwrap().reason, "again");
        let mut old = BanEntry::new("old");
        old.expiry_ms = Some(1);
        l.add(old);
        assert!(!l.is_banned("old"), "an expired ban is gone at the first look");
        assert_eq!(l.len(), 3);
        l.unban("ZED");
        assert_eq!(l.names(), ["alpha", "mid"]);
        l.enabled = false;
        assert!(!l.is_banned("alpha"));
        let text = l.file_text();
        assert!(text.starts_with("# Updated "), "{text}");
        assert!(text.contains(" by Minecraft 1.6.4\n# victim name | ban date | banned by | banned until | reason\n\n"), "{text}");
        // the entries keep the name as it was put last ("ALPHA"), in order
        assert!(text.find("\nALPHA|").unwrap() < text.find("\nmid|").unwrap(), "{text}");
    }
}
