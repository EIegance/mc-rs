//! ART-MANAGE M1: the `art` console commands (`docs/extensions/custom-art/MANAGE-PLAN.md` sections 2 and 5), the operator's way into the art store. They work on an
//! [`ArtState`] and return lines; [`crate::commands`] prints them and, when something changed, `[art] saved` (the Server Manager re-reads `index.json` / `players.json` on
//! that line). Every structured line starts with `[art] ` and is `key=value` words (a title comes last and may hold spaces) so the Manager can parse it:
//!
//! ```text
//! art list                 [art] player name=alice paintings=3/100 painting_bytes=5000/33554432 discs=1/20 disc_bytes=900/134217728 uploads=on   (one per player)
//!                          [art] total files=12 bytes=123456/2147483648 trash_files=2 trash_bytes=1234 players=3
//! art list <player>        the player line, then one file line per file the player owns (trash included), newest first:
//!                          [art] file hash=<64 hex> kind=painting size=2x1 bytes=1234 state=live created=<unix s> owners=alice,bob [removed_at=<s> removed_by=<name|#server>] title=Sunset
//! art info <hash>          that file line for one file (a unique prefix of at least 6 digits is enough); with a scan the line has `uses=<places>` before the title
//! art delete <hash> <player>   the player stops owning it; no owner left: to the trash        [art] deleted hash=.. owner=alice remaining=1 trashed=0
//! art delete <hash>        an operator's removal: the file goes to the trash for everybody    [art] deleted hash=.. by=#server trashed=1
//! art restore <hash>       out of the trash                                                   [art] restored hash=.. owners=2
//! art purge [all|<hash>]   deletes the trash for good (default: what is older than ca-trash-days; all; or one trashed file)   [art] purged count=2 bytes=3000
//! art instead <hash> <other|none>   what a removed file shows (another live file of the same kind, and size for paintings)    [art] instead hash=.. other=<hash|none>
//! art limit <player> <paintings|discs> <count|unlimited> <MB|unlimited>   an override; <count> = default drops it     [art] limit name=alice kind=paintings count=200 mb=64
//! art ban <player> / art unban <player>      the upload ban                                   [art] ban name=alice uploads=off
//! art fallback             the fallbacks the clients are told                                [art] fallback painting=canvas disc=silent [painting_hash=..] [disc_record=..] [disc_hash=..]
//! art fallback painting <canvas|placeholder|vanilla|default>   what a removed, missing or slow painting shows (default: the setting)
//! art fallback painting image <hash>                  a stored live painting, cropped to the painting's shape
//! art fallback disc <silent|default>                  silence that keeps "Now playing"
//! art fallback disc record <name>                     a vanilla record (13 cat blocks chirp far mall mellohi stal strad ward 11 wait), cut at the disc's length
//! art fallback disc sound <hash>                      a stored live disc, cut at the disc's length          (each: [art] fallback kind=painting mode=image hash=..)
//! art mine                 (any player, also without the operator level) the player's own art: the client opens its "My Art" screen, and the chat gets the usage line
//!                          (and, for a client without the channel, the files): not a structured line. The console has no art of its own: use `art list <player>`.
//! art scan                 (the console layer, which has the world: [`crate::commands`]) counts where each file is used and writes uses.json; progress lines `[art] scan started|progress|done ...`
//! art prune [days] [confirm]   the files no place uses (by the last scan), older than <days> (default 7, at least 1): without `confirm` only the list, then to the trash
//!                          [art] prune_file hash=.. kind=painting bytes=.. created=.. owners=a,b title=..   (one per file)      [art] prune files=2 bytes=3000 grace_days=7 used=4 recent=1 protected=0
//!                          confirm: [art] pruned files=2 bytes=3000
//! art reload               re-reads the ca-* keys of server.properties and players.json (the console layer, which has the properties)    [art] reloaded
//! ```
//! A limit of `unlimited` is printed as `unlimited`.

use crate::art_limits::KindLimit;
use crate::art_net::{ArtState, Who};
use crate::art_store::{OwnerRemoved, Row, State, BY_OPERATOR};
use mc_net::art_channel::{DiscFallback, Kind, Meta, PaintingFallback, RECORDS};
use std::collections::BTreeMap;

pub const USAGE: &str = "Usage: art <list [player]|info <hash>|delete <hash> [player]|restore <hash>|purge [all|<hash>]|instead <hash> <other|none>|scan|prune [days] [confirm]|limit <player> <paintings|discs> <count> <MB>|ban <player>|unban <player>|fallback [painting|disc ...]|reload>";
const OFF: &str = "Custom Art is off: turn on ca-enabled to use art.";

/// A byte count as megabytes with one decimal ("3.1").
fn mb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1u64 << 20) as f64)
}

/// A limit as text: the number, or nothing for "no limit".
fn of(limit: Option<String>) -> String {
    limit.map_or(String::new(), |l| format!(" / {l}"))
}

/// What a command printed and whether it changed the store (the caller then logs `[art] saved`).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub lines: Vec<String>,
    pub changed: bool,
}

fn valid_name(name: &str) -> bool {
    (1..=16).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn lim_text(v: Option<u64>) -> String {
    v.map_or("unlimited".to_string(), |v| v.to_string())
}

fn parse_kind(s: &str) -> Option<Kind> {
    match s.to_ascii_lowercase().as_str() {
        "painting" | "paintings" => Some(Kind::Painting),
        "disc" | "discs" => Some(Kind::Disc),
        _ => None,
    }
}

/// The `[art] file ...` line of a row; `uses` (the last scan's count, when there is a scan) is a word before the title.
pub fn file_line(r: &Row, uses: Option<u32>) -> String {
    let (kind, size) = match r.meta {
        Meta::Painting { w, h, .. } => ("painting", format!("{w}x{h}")),
        Meta::Disc { seconds, .. } => ("disc", format!("{seconds}s")),
    };
    let mut s = format!("[art] file hash={} kind={kind} size={size} bytes={} state={} created={} owners={}", r.hash, r.bytes, r.state.name(), r.created, r.owners.join(","));
    if let Some(t) = r.removed_at {
        s += &format!(" removed_at={t}");
    }
    if let Some(b) = &r.removed_by {
        s += &format!(" removed_by={b}");
    }
    if let Some(u) = uses {
        s += &format!(" uses={u}");
    }
    s + &format!(" title={}", r.title)
}

impl ArtState {
    /// `art mine` for a player (ART-MANAGE M3): the usage line and, with `files`, up to 10 of their files, newest first.
    pub fn mine_lines(&self, who: &Who, files: bool) -> Vec<String> {
        let Some(store) = self.store() else { return vec![OFF.to_string()] };
        let u = self.usage(who);
        let n = store.usage(who.name);
        let mut lines = vec![format!(
            "Your art: paintings {}{} ({}{} MB), discs {}{} ({}{} MB)",
            n.paintings,
            of(u.paintings.count_limit().map(|c| c.to_string())),
            mb(n.painting_bytes),
            of(u.paintings.bytes_limit().map(mb)),
            n.discs,
            of(u.discs.count_limit().map(|c| c.to_string())),
            mb(n.disc_bytes),
            of(u.discs.bytes_limit().map(mb)),
        )];
        if files {
            let mut mine: Vec<&Row> = store.rows().filter(|r| r.state != State::Removed && r.owned_by(who.name)).collect();
            mine.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| a.hash.cmp(&b.hash)));
            for r in mine.iter().take(10) {
                let what = match r.meta {
                    Meta::Painting { w, h, .. } => format!("painting {w}x{h}"),
                    Meta::Disc { seconds, .. } => format!("disc {seconds}s"),
                };
                lines.push(format!("  {} ({what}, {} MB)", r.title, mb(r.bytes)));
            }
            if mine.len() > 10 {
                lines.push(format!("  and {} more", mine.len() - 10));
            }
        }
        lines
    }

    /// Every name with an upload or an override or a ban, once (lower case key; the display name is the owner's own spelling when there is one).
    fn known_players(&self) -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        let Some(store) = self.store() else { return m };
        for r in store.rows() {
            for o in &r.owners {
                m.entry(o.to_ascii_lowercase()).or_insert_with(|| o.clone());
            }
        }
        for n in store.players().names() {
            m.entry(n.to_string()).or_insert_with(|| n.to_string());
        }
        m
    }

    fn player_line(&self, name: &str, op: bool) -> String {
        let store = self.store().expect("the store");
        let u = store.usage(name);
        let (lp, ld) = self.limits(name, op);
        let on = if store.players().uploads_off(name) { "off" } else { "on" };
        format!(
            "[art] player name={name} paintings={}/{} painting_bytes={}/{} discs={}/{} disc_bytes={}/{} uploads={on}",
            u.paintings,
            lim_text(lp.count.map(u64::from)),
            u.painting_bytes,
            lim_text(lp.bytes),
            u.discs,
            lim_text(ld.count.map(u64::from)),
            u.disc_bytes,
            lim_text(ld.bytes),
        )
    }

    /// A full hash, or a unique prefix of at least 6 digits.
    fn resolve(&self, s: &str) -> Result<String, String> {
        let store = self.store().expect("the store");
        let s = s.to_ascii_lowercase();
        if mc_core::custom_art::tag::valid_hash(&s) {
            return store.row(&s).map(|r| r.hash.clone()).ok_or_else(|| format!("No stored file {s}"));
        }
        if s.len() < 6 || !s.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("'{s}' is not a file hash (64 hex digits, or a prefix of at least 6)"));
        }
        let mut hits = store.rows().filter(|r| r.hash.starts_with(&s));
        match (hits.next(), hits.next()) {
            (Some(r), None) => Ok(r.hash.clone()),
            (None, _) => Err(format!("No stored file starts with {s}")),
            _ => Err(format!("More than one stored file starts with {s}")),
        }
    }

    /// Runs `art <args>` (everything but `reload`, which needs `server.properties`; see the module comment). `Err` is a message for the operator.
    pub fn command(&mut self, args: &[String], is_op: &dyn Fn(&str) -> bool) -> Result<Outcome, String> {
        if !self.enabled() {
            return Err(OFF.to_string());
        }
        let now = self.now();
        let words: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut out = Outcome::default();
        match words.as_slice() {
            ["list"] => {
                let names = self.known_players();
                for name in names.values() {
                    out.lines.push(self.player_line(name, is_op(name)));
                }
                let store = self.store().expect("the store");
                let (tf, tb) = store.trash_stats();
                let files = store.rows().filter(|r| r.state != State::Removed).count();
                out.lines.push(format!("[art] total files={files} bytes={}/{} trash_files={tf} trash_bytes={tb} players={}", store.total_bytes(), self.cfg.total_bytes, names.len()));
            }
            ["list", player] => {
                if !valid_name(player) {
                    return Err(format!("'{player}' is not a valid username"));
                }
                let display = self.known_players().get(&player.to_ascii_lowercase()).cloned().unwrap_or_else(|| player.to_string());
                out.lines.push(self.player_line(&display, is_op(&display)));
                let store = self.store().expect("the store");
                let mut mine: Vec<&Row> = store.rows().filter(|r| r.owned_by(player)).collect();
                mine.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| a.hash.cmp(&b.hash)));
                out.lines.extend(mine.into_iter().map(|r| file_line(r, self.uses_of(&r.hash))));
            }
            ["info", hash] => {
                let h = self.resolve(hash)?;
                out.lines.push(file_line(self.store().expect("the store").row(&h).expect("resolved"), self.uses_of(&h)));
            }
            ["delete", hash] => {
                let h = self.resolve(hash)?;
                let store = self.store_mut().expect("the store");
                if !store.trash(&h, BY_OPERATOR, now).map_err(|e| e.to_string())? {
                    return Err(format!("{h} is already in the trash"));
                }
                out.lines.push(format!("[art] deleted hash={h} by={BY_OPERATOR} trashed=1"));
                self.push_revoked(&h);
                out.changed = true;
            }
            ["delete", hash, player] => {
                let h = self.resolve(hash)?;
                let store = self.store_mut().expect("the store");
                let owner = store.row(&h).and_then(|r| r.owners.iter().find(|o| o.eq_ignore_ascii_case(player)).cloned());
                match store.remove_owner(&h, player, now).map_err(|e| e.to_string())? {
                    OwnerRemoved::NotOwner => return Err(format!("{player} does not own {h} (or it is in the trash already)")),
                    OwnerRemoved::Shared { remaining } => out.lines.push(format!("[art] deleted hash={h} owner={} remaining={remaining} trashed=0", owner.unwrap_or_default())),
                    OwnerRemoved::Trashed => {
                        out.lines.push(format!("[art] deleted hash={h} owner={} remaining=0 trashed=1", owner.unwrap_or_default()));
                        self.push_revoked(&h);
                    }
                }
                out.changed = true;
            }
            ["restore", hash] => {
                let h = self.resolve(hash)?;
                let store = self.store_mut().expect("the store");
                match store.restore(&h) {
                    Ok(true) => {}
                    Ok(false) => return Err(format!("{h} is not in the trash")),
                    Err(e) => return Err(format!("Could not restore {h}: {e}")),
                }
                let owners = store.row(&h).map_or(0, |r| r.owners.len());
                out.lines.push(format!("[art] restored hash={h} owners={owners}"));
                self.push_restored(&h);
                out.changed = true;
            }
            ["purge", rest @ ..] if rest.len() <= 1 => {
                let days = self.cfg.trash_days;
                let store = self.store_mut().expect("the store");
                let before = store.trash_stats();
                let done = match rest.first().copied() {
                    None => store.purge_trash(now, Some(days)).map_err(|e| e.to_string())?,
                    Some("all") => store.purge_trash(now, None).map_err(|e| e.to_string())?,
                    Some(hash) => {
                        let h = self.resolve(hash)?;
                        let store = self.store_mut().expect("the store");
                        if !store.purge(&h).map_err(|e| e.to_string())? {
                            return Err(format!("{h} is not in the trash"));
                        }
                        vec![h]
                    }
                };
                let after = self.store().expect("the store").trash_stats();
                out.lines.push(format!("[art] purged count={} bytes={}", done.len(), before.1 - after.1));
                out.changed = !done.is_empty();
            }
            ["prune", rest @ ..] => {
                let (mut days, mut confirm) = (crate::art_prune::GRACE_DAYS, false);
                for w in rest {
                    if w.eq_ignore_ascii_case("confirm") {
                        confirm = true;
                    } else if let Ok(d) = w.parse::<u32>() {
                        days = d;
                    } else {
                        return Err(USAGE.to_string());
                    }
                }
                let plan = self.prune_plan(days)?;
                if !confirm {
                    for c in &plan.candidates {
                        out.lines.push(format!(
                            "[art] prune_file hash={} kind={} bytes={} created={} owners={} title={}",
                            c.hash,
                            if c.painting { "painting" } else { "disc" },
                            c.bytes,
                            c.created,
                            c.owners.join(","),
                            c.title
                        ));
                    }
                    out.lines.push(format!("[art] prune files={} bytes={} grace_days={} used={} recent={} protected={}", plan.candidates.len(), plan.bytes(), plan.grace_days, plan.used, plan.recent, plan.protected));
                    if !plan.candidates.is_empty() {
                        out.lines.push(format!("Nothing was moved. Run 'art prune{} confirm' to move these {} file(s) to the trash.", if days == crate::art_prune::GRACE_DAYS { String::new() } else { format!(" {days}") }, plan.candidates.len()));
                    }
                } else {
                    let (files, bytes) = (self.prune(&plan)?, plan.bytes());
                    out.lines.push(format!("[art] pruned files={files} bytes={bytes}"));
                    out.changed = files > 0;
                }
            }
            ["instead", hash, other] => {
                let h = self.resolve(hash)?;
                let meta = self.store().expect("the store").row(&h).expect("resolved").meta;
                let new = if other.eq_ignore_ascii_case("none") {
                    None
                } else {
                    let o = self.resolve_live(other, meta.kind())?;
                    if o == h {
                        return Err("A file cannot be shown instead of itself".to_string());
                    }
                    if let (Meta::Painting { w, h: hh, .. }, Meta::Painting { w: w2, h: h2, .. }) = (meta, self.store().expect("the store").row(&o).expect("resolved").meta) {
                        if (w, hh) != (w2, h2) {
                            return Err(format!("{o} is {w2}x{h2} blocks; {h} is {w}x{hh}: a painting is shown instead by one of the same size"));
                        }
                    }
                    Some(o)
                };
                let store = self.store_mut().expect("the store");
                store.set_instead(&h, new.clone()).map_err(|e| e.to_string())?;
                let removed = store.row(&h).is_some_and(|r| r.state == State::Removed);
                out.lines.push(format!("[art] instead hash={h} other={}", new.as_deref().unwrap_or("none")));
                if removed {
                    self.push_revoked(&h);
                }
                out.changed = true;
            }
            ["limit", player, kind, count] if count.eq_ignore_ascii_case("default") => {
                let (player, kind) = self.limit_target(player, kind)?;
                let store = self.store_mut().expect("the store");
                store.players_mut().edit(player, |e| *Self::slot(e, kind) = None).map_err(|e| e.to_string())?;
                out.lines.push(format!("[art] limit name={player} kind={} count=default mb=default", kind_name(kind)));
                out.changed = true;
            }
            ["limit", player, kind, count, mb] => {
                let (player, kind) = self.limit_target(player, kind)?;
                let parse = |s: &str| -> Result<Option<u64>, String> {
                    if s.eq_ignore_ascii_case("unlimited") {
                        Ok(None)
                    } else {
                        s.parse::<u64>().map(Some).map_err(|_| format!("'{s}' is not a number (or unlimited)"))
                    }
                };
                let (count, mb) = (parse(count)?, parse(mb)?);
                if count.is_some_and(|c| c > u32::MAX as u64) || mb.is_some_and(|m| m > 1 << 40) {
                    return Err("That limit is too large".to_string());
                }
                let l = KindLimit { count: count.map(|c| c as u32), bytes: mb.map(|m| m << 20) };
                let store = self.store_mut().expect("the store");
                store.players_mut().edit(player, |e| *Self::slot(e, kind) = Some(l)).map_err(|e| e.to_string())?;
                out.lines.push(format!("[art] limit name={player} kind={} count={} mb={}", kind_name(kind), lim_text(count), lim_text(mb)));
                out.changed = true;
            }
            [cmd @ ("ban" | "unban"), player] => {
                if !valid_name(player) {
                    return Err(format!("'{player}' is not a valid username"));
                }
                let off = *cmd == "ban";
                let store = self.store_mut().expect("the store");
                store.players_mut().edit(player, |e| e.uploads_off = off).map_err(|e| e.to_string())?;
                out.lines.push(format!("[art] ban name={player} uploads={}", if off { "off" } else { "on" }));
                out.changed = true;
            }
            ["fallback"] => out.lines.push(self.fallback_line()),
            ["fallback", "painting", mode @ ("canvas" | "placeholder" | "vanilla" | "default")] => {
                let f = if *mode == "default" { None } else { crate::art_fallback::parse_painting_setting(mode) };
                self.set_fallbacks(Some(f), None).map_err(|e| e.to_string())?;
                out.lines.push(format!("[art] fallback kind=painting mode={}", if f.is_none() { "default" } else { mode }));
                out.changed = true;
            }
            ["fallback", "painting", "image", hash] => {
                let h = self.resolve_live(hash, Kind::Painting)?;
                let f = PaintingFallback::Image(mc_net::art_channel::unhex(&h).expect("a resolved hash"));
                self.set_fallbacks(Some(Some(f)), None).map_err(|e| e.to_string())?;
                out.lines.push(format!("[art] fallback kind=painting mode=image hash={h}"));
                out.changed = true;
            }
            ["fallback", "disc", mode @ ("silent" | "default")] => {
                let f = if *mode == "default" { None } else { Some(DiscFallback::Silent) };
                self.set_fallbacks(None, Some(f)).map_err(|e| e.to_string())?;
                out.lines.push(format!("[art] fallback kind=disc mode={}", if f.is_none() { "default" } else { mode }));
                out.changed = true;
            }
            ["fallback", "disc", "record", name] => {
                let Some(i) = crate::art_fallback::record_index(name) else {
                    return Err(format!("'{name}' is not a vanilla record ({})", RECORDS.join(" ")));
                };
                self.set_fallbacks(None, Some(Some(DiscFallback::Record(i)))).map_err(|e| e.to_string())?;
                out.lines.push(format!("[art] fallback kind=disc mode=record record={}", RECORDS[i as usize]));
                out.changed = true;
            }
            ["fallback", "disc", "sound", hash] => {
                let h = self.resolve_live(hash, Kind::Disc)?;
                let f = DiscFallback::Sound(mc_net::art_channel::unhex(&h).expect("a resolved hash"));
                self.set_fallbacks(None, Some(Some(f))).map_err(|e| e.to_string())?;
                out.lines.push(format!("[art] fallback kind=disc mode=sound hash={h}"));
                out.changed = true;
            }
            _ => return Err(USAGE.to_string()),
        }
        Ok(out)
    }

    /// A stored live file of `kind` (a full hash, or a unique prefix): what a fallback picture or sound may be.
    fn resolve_live(&self, s: &str, kind: Kind) -> Result<String, String> {
        let h = self.resolve(s)?;
        let row = self.store().expect("the store").row(&h).expect("resolved");
        if row.kind() != kind || row.state != State::Live {
            return Err(format!("{h} is not a stored, live {}", if kind == Kind::Painting { "painting" } else { "disc" }));
        }
        Ok(h)
    }

    /// The `[art] fallback ...` line: what the clients are told now.
    fn fallback_line(&self) -> String {
        use crate::art_fallback::{disc_name, painting_name};
        let (p, d) = (self.painting_fallback(), self.disc_fallback());
        let mut s = format!("[art] fallback painting={} disc={}", painting_name(p), disc_name(d));
        if let PaintingFallback::Image(h) = p {
            s += &format!(" painting_hash={}", mc_net::art_channel::hex(&h));
        }
        match d {
            DiscFallback::Record(i) => s += &format!(" disc_record={}", RECORDS[(i as usize).min(RECORDS.len() - 1)]),
            DiscFallback::Sound(h) => s += &format!(" disc_hash={}", mc_net::art_channel::hex(&h)),
            DiscFallback::Silent => {}
        }
        s
    }

    fn limit_target<'a>(&self, player: &'a str, kind: &str) -> Result<(&'a str, Kind), String> {
        if !valid_name(player) {
            return Err(format!("'{player}' is not a valid username"));
        }
        let kind = parse_kind(kind).ok_or_else(|| format!("'{kind}' is not a kind of art (paintings or discs)"))?;
        Ok((player, kind))
    }

    fn slot(e: &mut crate::art_limits::PlayerEntry, kind: Kind) -> &mut Option<KindLimit> {
        match kind {
            Kind::Painting => &mut e.paintings,
            Kind::Disc => &mut e.discs,
        }
    }
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Painting => "paintings",
        Kind::Disc => "discs",
    }
}
