//! `StatsSyncer` and the client's statistics files, plus the extension of the remake (not vanilla, `docs/decisions/pending/a2-stats-scope.md`):
//! a record per world / server instead of one per user, and a per-profile aggregate that leaves out everything done in creative mode.
//!
//! Vanilla (`Minecraft.stats = new PlayerStats(session, gameDir)`): `<gameDir>/stats/stats_<user>_unsent.dat` holds what the player did
//! (every increment, loaded again at the next start: it is never emptied), `stats_<user>.dat` is only read (the totals an older version
//! synced from a server; they are added to the unsent ones). Each file is written to `.tmp`, the old file moves to `.old`, the `.tmp`
//! becomes the file. With the scope option on, the files are `<profile>/stats/<scope>.dat` (the role of the unsent file) and
//! `<scope>.base.dat` (the role of the totals file), with `.old` / `.tmp` the same way. Both modes also keep `...noncreative.dat`:
//! the same statistics, counting only what was done outside creative mode (the profile aggregate sums these).

use crate::stats::{self, Deserialized, PlayerStats, UuidMap};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// `StatsSyncer`'s six file names.
#[derive(Clone, Debug)]
pub struct SyncNames {
    pub unsent: PathBuf,
    pub stats: PathBuf,
    pub old_unsent: PathBuf,
    pub old_stats: PathBuf,
    pub temp_unsent: PathBuf,
    pub temp_stats: PathBuf,
}

impl SyncNames {
    /// Vanilla: `stats_<lower case user>[_unsent].dat / .old / .tmp` in `dir`.
    pub fn vanilla(dir: &Path, user_lower: &str) -> Self {
        Self {
            unsent: dir.join(format!("stats_{user_lower}_unsent.dat")),
            stats: dir.join(format!("stats_{user_lower}.dat")),
            old_unsent: dir.join(format!("stats_{user_lower}_unsent.old")),
            old_stats: dir.join(format!("stats_{user_lower}.old")),
            temp_unsent: dir.join(format!("stats_{user_lower}_unsent.tmp")),
            temp_stats: dir.join(format!("stats_{user_lower}.tmp")),
        }
    }

    /// The scoped record: `<scope>.dat` plays the unsent file, `<scope>.base.dat` the totals file.
    pub fn scoped(dir: &Path, scope: &str) -> Self {
        Self {
            unsent: dir.join(format!("{scope}.dat")),
            stats: dir.join(format!("{scope}.base.dat")),
            old_unsent: dir.join(format!("{scope}.old")),
            old_stats: dir.join(format!("{scope}.base.old")),
            temp_unsent: dir.join(format!("{scope}.tmp")),
            temp_stats: dir.join(format!("{scope}.base.tmp")),
        }
    }
}

/// `StatsSyncer`. The original loads and saves on a thread and polls `busy`; here the files are written on the calling thread (they are
/// small), so `busy` is never seen set; the cooldowns are the original's.
pub struct StatsSyncer {
    names: SyncNames,
    user: String,
    uuids: Arc<UuidMap>,
    /// The saved totals read by `load()`, waiting for the next `tick()`.
    stats: Option<HashMap<i32, i32>>,
    save_cooldown: i32,
    save_unsent_cooldown: i32,
}

/// `PlayerStats.save` / `StatsSyncer.save(stats, file, tempFile, oldFile)`: write the temp file, `old` is deleted, the file moves to
/// `old`, the temp file becomes the file.
fn write_rotating(file: &Path, temp: &Path, old: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // (SAVE-LOAD-FIX S6: the temporary file is synced before it is renamed, and the old copy is not deleted first: `rename` replaces it, so a
    // failure in between leaves the previous `.old` instead of none, and a power cut leaves no zero-filled file under the real name)
    {
        use std::io::Write;
        let mut f = std::fs::File::create(temp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    if file.exists() {
        let _ = std::fs::rename(file, old);
    }
    std::fs::rename(temp, file)
}

/// `loadStats(file)`: the lines joined without breaks, `PlayerStats.deserialize`; `None` for `null` or an exception.
fn load_file(file: &Path, uuids: &UuidMap) -> Option<HashMap<i32, i32>> {
    let bytes = std::fs::read(file).ok()?;
    let text = String::from_utf8_lossy(&bytes).replace(['\r', '\n'], "");
    match stats::deserialize(&text, uuids) {
        Deserialized::Stats(m) => Some(m),
        Deserialized::Null => None,
    }
}

/// Whether the file holds a statistics record that can be used (it reads, is JSON and passes the checksum).
fn parses(file: &Path, uuids: &UuidMap) -> bool {
    let Ok(bytes) = std::fs::read(file) else { return false };
    let text = String::from_utf8_lossy(&bytes).replace(['\r', '\n'], "");
    crate::stats_json::parse(&text).is_ok() && matches!(stats::deserialize(&text, uuids), Deserialized::Stats(_))
}

/// `loadStats(file, tempFile, oldFile)`: the file, else the old one, else the temp one.
fn load_any(file: &Path, temp: &Path, old: &Path, uuids: &UuidMap) -> Option<HashMap<i32, i32>> {
    // SAVE-LOAD-FIX S6: a file that exists but does not parse (zero-filled after a power cut, a cut-off write) is not "no statistics": the old copy, then the
    // temporary one, are used when they parse (the original reads an unparseable file as an empty record, and the next save then replaced the good `.old`)
    if file.exists() && !parses(file, uuids) {
        for alt in [old, temp] {
            if alt.exists() && parses(alt, uuids) {
                eprintln!("[stats] {} does not parse: using {}", file.display(), alt.display());
                return load_file(alt, uuids);
            }
        }
    }
    if file.exists() {
        load_file(file, uuids)
    } else if old.exists() {
        load_file(old, uuids)
    } else if temp.exists() {
        load_file(temp, uuids)
    } else {
        None
    }
}

impl StatsSyncer {
    /// `new StatsSyncer(session, stats, dir)`: loads the unsent file into `handler`, then `load()` the totals.
    pub fn new(names: SyncNames, user: &str, uuids: Arc<UuidMap>, handler: &mut PlayerStats) -> Self {
        let mut s = Self { names, user: user.to_string(), uuids, stats: None, save_cooldown: 0, save_unsent_cooldown: 0 };
        if s.names.unsent.exists() {
            let loaded = load_any(&s.names.unsent, &s.names.temp_unsent, &s.names.old_unsent, &s.uuids);
            handler.increment_map(loaded.as_ref());
        }
        s.load();
        s
    }

    /// `load()`: the cooldown, and the saved totals (read now, handed over by the next `tick`).
    pub fn load(&mut self) {
        self.save_cooldown = 100;
        if let Some(stats) = self.stats.clone() {
            let text = stats::serialize(Some(&self.user), "local", &stats, &self.uuids);
            let _ = write_rotating(&self.names.stats, &self.names.temp_stats, &self.names.old_stats, &text);
        } else if self.names.stats.exists() {
            self.stats = load_any(&self.names.stats, &self.names.temp_stats, &self.names.old_stats, &self.uuids);
        }
    }

    fn write(&self, stats: &HashMap<i32, i32>) {
        let text = stats::serialize(Some(&self.user), "local", stats, &self.uuids);
        if let Err(e) = write_rotating(&self.names.unsent, &self.names.temp_unsent, &self.names.old_unsent, &text) {
            eprintln!("[stats] {}: {e}", self.names.unsent.display());
        }
    }

    /// `save(stats)`: the unsent file, and the cooldown.
    pub fn save(&mut self, stats: &HashMap<i32, i32>) {
        self.save_cooldown = 100;
        self.write(stats);
    }

    /// `saveUnsent(stats)`: now, without the cooldown.
    pub fn save_unsent(&mut self, stats: &HashMap<i32, i32>) {
        self.write(stats);
    }

    /// `canSave()`.
    pub fn can_save(&self) -> bool {
        self.save_cooldown <= 0
    }

    /// `tick()`: the cooldowns, and the totals that were read are handed to the statistics.
    pub fn tick(&mut self, handler: &mut PlayerStats) {
        if self.save_cooldown > 0 {
            self.save_cooldown -= 1;
        }
        if self.save_unsent_cooldown > 0 {
            self.save_unsent_cooldown -= 1;
        }
        if let Some(stats) = self.stats.take() {
            handler.tick_stats(Some(&stats));
        }
    }
}

/// `PlayerStats(session, parentDir)`'s move of `stats_*.dat` from the game folder into `stats/` (when not there already).
pub fn relocate_legacy(parent: &Path, stats_dir: &Path) {
    let _ = std::fs::create_dir_all(stats_dir);
    let Ok(rd) = std::fs::read_dir(parent) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("stats_") && name.ends_with(".dat") {
            let to = stats_dir.join(&name);
            if !to.exists() {
                println!("Relocating {name}");
                let _ = std::fs::rename(e.path(), to);
            }
        }
    }
}

/// The renames of `StatsSyncer`'s constructor for a user name with capitals (older versions wrote the name as typed).
fn rename_mixed_case(dir: &Path, user: &str, names: &SyncNames) {
    let lower = user.to_lowercase();
    if lower == user {
        return;
    }
    let pairs = [
        (format!("stats_{user}_unsent.dat"), &names.unsent),
        (format!("stats_{user}.dat"), &names.stats),
        (format!("stats_{user}_unsent.old"), &names.old_unsent),
        (format!("stats_{user}.old"), &names.old_stats),
        (format!("stats_{user}_unsent.tmp"), &names.temp_unsent),
        (format!("stats_{user}.tmp"), &names.temp_stats),
    ];
    for (from, to) in pairs {
        let from = dir.join(from);
        if from.exists() && !from.is_dir() && !to.exists() {
            let _ = std::fs::rename(from, to);
        }
    }
}

/// The statistics counted outside creative mode (a plain map in the same file format, written like the others).
struct Aggregate {
    file: PathBuf,
    temp: PathBuf,
    old: PathBuf,
    stats: HashMap<i32, i32>,
    dirty: bool,
}

impl Aggregate {
    fn open(file: PathBuf, uuids: &UuidMap) -> Self {
        let (temp, old) = (PathBuf::from(format!("{}.tmp", file.display())), PathBuf::from(format!("{}.old", file.display())));
        let stats = load_any(&file, &temp, &old, uuids).unwrap_or_default();
        Self { file, temp, old, stats, dirty: false }
    }

    fn add(&mut self, stat: i32, amount: i32) {
        let v = self.stats.entry(stat).or_insert(0);
        *v = v.wrapping_add(amount);
        self.dirty = true;
    }

    fn save(&mut self, user: &str, uuids: &UuidMap) {
        if !self.dirty {
            return;
        }
        let text = stats::serialize(Some(user), "local", &self.stats, uuids);
        match write_rotating(&self.file, &self.temp, &self.old, &text) {
            Ok(()) => self.dirty = false,
            Err(e) => eprintln!("[stats] {}: {e}", self.file.display()),
        }
    }
}

/// One record: the vanilla `PlayerStats` with its syncer, and its non-creative aggregate.
pub struct Record {
    pub stats: PlayerStats,
    syncer: StatsSyncer,
    agg: Aggregate,
    /// The scope this record is for (`global` for the vanilla record).
    pub scope: String,
}

/// How the client keeps its records.
#[derive(Clone, Debug)]
pub struct StatsConfig {
    /// `Minecraft.gameDir`.
    pub game_dir: PathBuf,
    /// `session.getUsername()`.
    pub user: String,
    /// The launcher profile's statistics folder (`profiles/<profile>/stats`); `None`: run from the command line without a launcher.
    pub profile_dir: Option<PathBuf>,
    /// The option "Stats and achievements per world / server".
    pub per_scope: bool,
}

/// The client's `Minecraft.stats`, with the scopes of the extension.
pub struct StatsStore {
    cfg: StatsConfig,
    uuids: Arc<UuidMap>,
    global: Record,
    scoped: Option<Record>,
    /// A world or server is open ([`StatsStore::enter`] ran, [`StatsStore::leave`] did not).
    in_world: bool,
    /// EXT-UI: the option "per world / server" was switched in the game; it applies when no world is open (see [`StatsStore::set_per_scope`]).
    pending_per_scope: Option<bool>,
}

/// A scope id safe as a file name (`world-<folder>`, `server-<host>_<port>`).
pub fn scope_file_name(scope: &str) -> String {
    scope.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' }).collect()
}

/// The scope of a single-player world (its save folder name).
pub fn world_scope(folder: &str) -> String {
    format!("world-{}", scope_file_name(folder))
}

/// The scope of a server (host and port).
pub fn server_scope(host: &str, port: u16) -> String {
    format!("server-{}", scope_file_name(&format!("{host}_{port}")))
}

impl StatsStore {
    pub fn new(cfg: StatsConfig, uuids: Arc<UuidMap>) -> Self {
        let global = Self::open_global(&cfg, &uuids);
        Self { cfg, uuids, global, scoped: None, in_world: false, pending_per_scope: None }
    }

    /// EXT-UI: the option "Stats and achievements per world / server" was switched in the game. The record that is open stays until the world
    /// or server is left (or the next one entered); then the global record is the other kind (the profile's, or vanilla's one per user) and
    /// the scopes follow the option.
    pub fn set_per_scope(&mut self, on: bool) {
        self.pending_per_scope = (on != self.cfg.per_scope).then_some(on);
        if !self.in_world {
            self.apply_pending();
        }
    }

    /// Switches to the pending kind of records: the open one is saved, the global one opened again.
    fn apply_pending(&mut self) {
        let Some(on) = self.pending_per_scope.take() else { return };
        self.save();
        self.scoped = None;
        self.cfg.per_scope = on;
        self.global = Self::open_global(&self.cfg, &self.uuids);
    }

    fn open_global(cfg: &StatsConfig, uuids: &Arc<UuidMap>) -> Record {
        let mut stats = PlayerStats::new();
        let lower = cfg.user.to_lowercase();
        if cfg.per_scope && cfg.profile_dir.is_some() {
            let dir = cfg.profile_dir.clone().unwrap();
            let _ = std::fs::create_dir_all(&dir);
            let syncer = StatsSyncer::new(SyncNames::scoped(&dir, "global"), &cfg.user, uuids.clone(), &mut stats);
            let agg = Aggregate::open(dir.join("global.noncreative.dat"), uuids);
            Record { stats, syncer, agg, scope: "global".into() }
        } else {
            // vanilla: `new PlayerStats(session, gameDir)`
            let dir = cfg.game_dir.join("stats");
            relocate_legacy(&cfg.game_dir, &dir);
            let names = SyncNames::vanilla(&dir, &lower);
            rename_mixed_case(&dir, &cfg.user, &names);
            let syncer = StatsSyncer::new(names, &cfg.user, uuids.clone(), &mut stats);
            let agg = Aggregate::open(dir.join(format!("stats_{lower}_noncreative.dat")), uuids);
            Record { stats, syncer, agg, scope: "global".into() }
        }
    }

    pub fn config(&self) -> &StatsConfig {
        &self.cfg
    }

    fn current(&self) -> &Record {
        self.scoped.as_ref().unwrap_or(&self.global)
    }

    fn current_mut(&mut self) -> &mut Record {
        self.scoped.as_mut().unwrap_or(&mut self.global)
    }

    /// The record the screens read (`Minecraft.stats`).
    pub fn stats(&self) -> &PlayerStats {
        &self.current().stats
    }

    /// The scope of the open record.
    pub fn scope(&self) -> &str {
        &self.current().scope
    }

    /// A world or server is entered: with the option on, its own record is opened (the one before is saved).
    pub fn enter(&mut self, scope: &str) {
        self.apply_pending();
        self.in_world = true;
        if !self.cfg.per_scope || self.cfg.profile_dir.is_none() {
            return;
        }
        if self.scoped.as_ref().is_some_and(|r| r.scope == scope) {
            return;
        }
        self.save();
        let dir = self.cfg.profile_dir.clone().unwrap();
        let mut stats = PlayerStats::new();
        let file = scope_file_name(scope);
        let syncer = StatsSyncer::new(SyncNames::scoped(&dir, &file), &self.cfg.user, self.uuids.clone(), &mut stats);
        let agg = Aggregate::open(dir.join(format!("{file}.noncreative.dat")), &self.uuids);
        self.scoped = Some(Record { stats, syncer, agg, scope: scope.to_string() });
    }

    /// The world or server is left (`setWorld(null)`): the record is saved and closed; the profile's own record is back.
    pub fn leave(&mut self) {
        self.save();
        self.scoped = None;
        self.in_world = false;
        self.apply_pending();
    }

    /// `PlayerStats.increment(stat, amount)`; `creative`: the player is in creative mode (not counted in the aggregate).
    pub fn increment(&mut self, stat: i32, amount: i32, creative: bool) {
        let r = self.current_mut();
        r.stats.increment(stat, amount);
        if !creative {
            r.agg.add(stat, amount);
        }
    }

    /// `PlayerStats.tick()`: the periodic save and the syncer's tick.
    pub fn tick(&mut self) {
        let uuids = self.uuids.clone();
        let user = self.cfg.user.clone();
        let r = self.current_mut();
        if r.stats.dirty && r.syncer.can_save() {
            let unsent = r.stats.unsent();
            r.syncer.save(&unsent);
            r.agg.save(&user, &uuids);
        }
        r.syncer.tick(&mut r.stats);
    }

    /// `PlayerStats.save()` (opening a screen, leaving a world, shutdown).
    pub fn save(&mut self) {
        let uuids = self.uuids.clone();
        let user = self.cfg.user.clone();
        let r = self.current_mut();
        let unsent = r.stats.unsent();
        r.syncer.save_unsent(&unsent);
        r.agg.save(&user, &uuids);
    }
}

impl Drop for StatsStore {
    fn drop(&mut self) {
        self.save();
    }
}

/// The aggregate of a profile: every `*noncreative.dat` of the folders summed (a missing folder counts nothing; a file whose checksum
/// fails counts nothing, as the original ignores it).
pub fn sum_aggregates(dirs: &[PathBuf], user_lower: &str, uuids: &UuidMap) -> HashMap<i32, i32> {
    let mut sum: HashMap<i32, i32> = HashMap::new();
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        files.sort();
        for f in files {
            let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if !name.ends_with("noncreative.dat") {
                continue;
            }
            // (a vanilla-mode file belongs to one user: stats_<user>_noncreative.dat)
            if name.starts_with("stats_") && name != format!("stats_{user_lower}_noncreative.dat") {
                continue;
            }
            if let Some(m) = load_file(&f, uuids) {
                for (k, v) in m {
                    let e = sum.entry(k).or_insert(0);
                    *e = e.wrapping_add(v);
                }
            }
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mc-stats-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn uuids() -> Arc<UuidMap> {
        Arc::new(UuidMap::parse("1000,aa\r\n2010,bb\r\n1100,cc\r\n5242880,dd\r\n5242881,ee\r\n"))
    }

    fn cfg(dir: &Path, per_scope: bool) -> StatsConfig {
        StatsConfig { game_dir: dir.join("game"), user: "Steve".into(), profile_dir: Some(dir.join("profiles/Steve/stats")), per_scope }
    }

    /// SAVE-LOAD-FIX S6: a statistics file that exists but is zero-filled / cut off falls back to the `.old` copy instead of reading as an empty record.
    #[test]
    fn a_zero_filled_statistics_file_falls_back_to_the_old_copy() {
        let d = temp("zerofill");
        std::fs::create_dir_all(d.join("game")).unwrap();
        {
            let mut s = StatsStore::new(cfg(&d, false), uuids());
            s.increment(JUMPS, 3, false);
            s.save();
            s.increment(JUMPS, 4, false);
            s.save();
        }
        let dir = d.join("game/stats");
        let file = dir.join("stats_steve_unsent.dat");
        let old = dir.join("stats_steve_unsent.old");
        assert!(old.exists(), "the second save rotated the first file to .old");
        let good = std::fs::read(&old).unwrap();
        // a power cut: the real name holds zeros
        std::fs::write(&file, vec![0u8; 400]).unwrap();
        let uuids = uuids();
        let want = load_file(&old, &uuids).expect("the old copy parses");
        assert!(want.get(&JUMPS).is_some_and(|&j| j >= 3), "it holds the jumps");
        let got = load_any(&file, &dir.join("stats_steve_unsent.tmp"), &old, &uuids).expect("the old copy is used");
        assert_eq!(got, want);
        // a cut-off file as well, and the good copy is not touched by the load
        std::fs::write(&file, &std::fs::read(&old).unwrap()[..40]).unwrap();
        assert_eq!(load_any(&file, &dir.join("stats_steve_unsent.tmp"), &old, &uuids).unwrap(), want);
        assert_eq!(std::fs::read(&old).unwrap(), good);
        // a good file is read as before, whatever the old copy says
        let mut s = StatsStore::new(cfg(&d, false), uuids.clone());
        s.increment(JUMPS, 1, false);
        s.save();
        assert!(load_any(&file, &dir.join("stats_steve_unsent.tmp"), &old, &uuids).unwrap().get(&JUMPS).is_some_and(|&j| j >= 1));
    }

    #[test]
    fn vanilla_mode_writes_the_original_file_names_and_loads_them_again() {
        let d = temp("vanilla");
        std::fs::create_dir_all(d.join("game")).unwrap();
        {
            let mut s = StatsStore::new(cfg(&d, false), uuids());
            s.increment(JUMPS, 3, false);
            s.increment(1100, 5, true);
            s.save();
        }
        let f = d.join("game/stats/stats_steve_unsent.dat");
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains("\"name\":\"Steve\""), "{text}");
        assert!(text.contains("{\"1100\":5}") && text.contains("{\"2010\":3}"));
        // a second start reads them back (the unsent file is never emptied)
        let mut s = StatsStore::new(cfg(&d, false), uuids());
        assert_eq!((s.stats().get(JUMPS), s.stats().get(1100)), (3, 5));
        s.increment(JUMPS, 1, false);
        s.save();
        // and the second save moved the first to .old
        assert!(d.join("game/stats/stats_steve_unsent.old").exists());
        let s = StatsStore::new(cfg(&d, false), uuids());
        assert_eq!(s.stats().get(JUMPS), 4);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_legacy_file_in_the_game_folder_moves_into_stats() {
        let d = temp("legacy");
        std::fs::create_dir_all(d.join("game")).unwrap();
        std::fs::write(d.join("game/stats_steve.dat"), "x").unwrap();
        let _ = StatsStore::new(cfg(&d, false), uuids());
        assert!(d.join("game/stats/stats_steve.dat").exists() && !d.join("game/stats_steve.dat").exists());
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_saved_totals_arrive_at_the_next_tick_plus_the_unsent() {
        let d = temp("totals");
        std::fs::create_dir_all(d.join("game/stats")).unwrap();
        // stats_steve.dat as an older version synced it
        let mut base = HashMap::new();
        base.insert(JUMPS, 100);
        let text = serialize(Some("Steve"), "local", &base, &uuids());
        std::fs::write(d.join("game/stats/stats_steve.dat"), text).unwrap();
        let mut s = StatsStore::new(cfg(&d, false), uuids());
        s.increment(JUMPS, 2, false);
        assert_eq!(s.stats().get(JUMPS), 2, "before the first tick");
        s.tick();
        assert_eq!(s.stats().get(JUMPS), 102);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_periodic_save_waits_for_the_cooldown() {
        let d = temp("cooldown");
        std::fs::create_dir_all(d.join("game")).unwrap();
        let mut s = StatsStore::new(cfg(&d, false), uuids());
        let f = d.join("game/stats/stats_steve_unsent.dat");
        s.increment(JUMPS, 1, false);
        for _ in 0..99 {
            s.tick();
        }
        assert!(!f.exists(), "within the first 100 ticks nothing is written");
        s.tick();
        s.tick();
        assert!(f.exists(), "dirty and the cooldown over: saved");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn scopes_have_their_own_records_and_switching_saves() {
        let d = temp("scopes");
        let mut s = StatsStore::new(cfg(&d, true), uuids());
        s.enter(&world_scope("New World"));
        s.increment(JUMPS, 2, false);
        s.leave();
        s.enter(&server_scope("play.example.com", 25565));
        assert_eq!(s.stats().get(JUMPS), 0, "another record");
        s.increment(JUMPS, 7, false);
        assert_eq!(s.scope(), "server-play.example.com_25565");
        s.enter(&world_scope("New World"));
        assert_eq!(s.stats().get(JUMPS), 2, "the world's record again");
        s.leave();
        assert_eq!(s.scope(), "global");
        let dir = d.join("profiles/Steve/stats");
        assert!(dir.join("world-New_World.dat").exists() && dir.join("server-play.example.com_25565.dat").exists());
        drop(s);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_aggregate_leaves_out_creative_and_sums_over_scopes() {
        let d = temp("aggregate");
        {
            let mut s = StatsStore::new(cfg(&d, true), uuids());
            s.enter(&world_scope("A"));
            s.increment(MINUTES_PLAYED, 100, false);
            s.increment(MINUTES_PLAYED, 40, true);
            s.increment(JUMPS, 5, true);
            s.leave();
            s.enter(&world_scope("B"));
            s.increment(MINUTES_PLAYED, 20, false);
            s.increment(ACHIEVEMENT_BASE + 1, 1, false);
            s.leave();
        }
        let sum = sum_aggregates(&[d.join("profiles/Steve/stats")], "steve", &uuids());
        assert_eq!(sum.get(&MINUTES_PLAYED), Some(&120), "creative ticks are out: {sum:?}");
        assert_eq!(sum.get(&JUMPS), None);
        assert_eq!(sum.get(&(ACHIEVEMENT_BASE + 1)), Some(&1));
        // the world's own record counts everything (vanilla)
        let s = StatsStore::new(cfg(&d, true), uuids());
        let mut s = s;
        s.enter(&world_scope("A"));
        assert_eq!((s.stats().get(MINUTES_PLAYED), s.stats().get(JUMPS)), (140, 5));
        drop(s);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_vanilla_aggregate_file_of_another_user_is_not_summed() {
        let d = temp("users");
        let dir = d.join("game/stats");
        std::fs::create_dir_all(&dir).unwrap();
        let mut a = HashMap::new();
        a.insert(JUMPS, 5);
        let mut b = HashMap::new();
        b.insert(JUMPS, 7);
        std::fs::write(dir.join("stats_steve_noncreative.dat"), serialize(Some("Steve"), "local", &a, &uuids())).unwrap();
        std::fs::write(dir.join("stats_alex_noncreative.dat"), serialize(Some("Alex"), "local", &b, &uuids())).unwrap();
        // a scoped file belongs to the profile whose folder it is in
        std::fs::write(dir.join("world-x.noncreative.dat"), serialize(Some("Steve"), "local", &a, &uuids())).unwrap();
        let sum = sum_aggregates(std::slice::from_ref(&dir), "steve", &uuids());
        assert_eq!(sum.get(&JUMPS), Some(&10));
        // a file with a bad checksum counts nothing
        std::fs::write(dir.join("world-y.noncreative.dat"), "{\"stats-change\":[{\"2010\":99}],\"checksum\":\"0\"}").unwrap();
        assert_eq!(sum_aggregates(&[dir], "steve", &uuids()).get(&JUMPS), Some(&10));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_names_of_scopes_are_file_names() {
        assert_eq!(world_scope("New World"), "world-New_World");
        assert_eq!(world_scope("a/b:c"), "world-a_b_c");
        assert_eq!(server_scope("my.host-1", 25565), "server-my.host-1_25565");
        assert_eq!(server_scope("[::1]", 1), "server-___1__1");
    }

    #[test]
    fn without_the_option_scopes_change_nothing() {
        let d = temp("noscope");
        std::fs::create_dir_all(d.join("game")).unwrap();
        let mut s = StatsStore::new(cfg(&d, false), uuids());
        s.increment(JUMPS, 1, false);
        s.enter(&world_scope("A"));
        assert_eq!(s.stats().get(JUMPS), 1, "one record for every world");
        s.leave();
        assert_eq!(s.stats().get(JUMPS), 1);
        std::fs::remove_dir_all(&d).unwrap();
    }

    /// EXT-UI: the option switched in the game applies when no world is open: at once at the title screen, else when the world is left.
    #[test]
    fn the_option_switched_in_the_game_waits_for_the_world_to_be_left() {
        let d = temp("switch");
        std::fs::create_dir_all(d.join("game")).unwrap();
        let mut s = StatsStore::new(cfg(&d, false), uuids());
        s.increment(JUMPS, 5, false);
        // at the title screen: the profile's own global record is open at once (vanilla's record stays in the game folder)
        s.set_per_scope(true);
        assert_eq!(s.stats().get(JUMPS), 0);
        assert!(s.config().per_scope);
        s.enter(&world_scope("A"));
        s.increment(JUMPS, 2, false);
        // in a world: the switch back waits
        s.set_per_scope(false);
        assert!(s.config().per_scope, "still the scoped record");
        assert_eq!((s.scope(), s.stats().get(JUMPS)), ("world-A", 2));
        s.leave();
        assert!(!s.config().per_scope);
        assert_eq!(s.stats().get(JUMPS), 5, "vanilla's one record is back");
        // switching to what it already is changes nothing
        s.set_per_scope(false);
        assert_eq!(s.stats().get(JUMPS), 5);
        // a switch made in a world and undone in it changes nothing either
        s.enter(&world_scope("B"));
        s.set_per_scope(true);
        s.set_per_scope(false);
        s.leave();
        assert!(!s.config().per_scope);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_corrupt_file_is_ignored_and_the_old_one_is_the_fallback() {
        let d = temp("corrupt");
        std::fs::create_dir_all(d.join("game/stats")).unwrap();
        let mut m = HashMap::new();
        m.insert(JUMPS, 9);
        std::fs::write(d.join("game/stats/stats_steve_unsent.old"), serialize(Some("Steve"), "local", &m, &uuids())).unwrap();
        // `StatsSyncer`'s constructor asks `unsentStatsFile.exists()` first: with no .dat the .old is never looked at (vanilla)
        let s = StatsStore::new(cfg(&d, false), uuids());
        assert_eq!(s.stats().get(JUMPS), 0);
        drop(s);
        // a damaged .dat (the checksum fails): nothing is read from it. (SAVE-LOAD-FIX S6: vanilla then read an empty record and the next save replaced the
        // good .old; the .old is the fallback now, as the test's name says)
        std::fs::write(d.join("game/stats/stats_steve_unsent.dat"), "{\"stats-change\":[{\"2010\":1}],\"checksum\":\"0\"}").unwrap();
        let s = StatsStore::new(cfg(&d, false), uuids());
        assert_eq!(s.stats().get(JUMPS), 9);
        std::fs::remove_dir_all(&d).unwrap();
    }
}
