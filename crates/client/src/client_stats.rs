//! The client's statistics and achievements (`Minecraft.stats` and `Minecraft.toast`): the records (`mc_core::stats_store`), the
//! player's `incrementStat` rules (`LocalClientPlayerEntity` / `InputClientPlayerEntity`) and the achievement toast (`ToastGui`).

use crate::lang::Lang;
use crate::options::GameOptions;
use crate::Ctx;
use mc_core::stats::{self, Achievement, ACHIEVEMENTS};
use mc_core::stats_store::{StatsConfig, StatsStore};
use render_gl::gl;
use std::sync::Arc;

/// `keyBindings[9]`: the inventory key (`options.inventoryKey`), as `container.rs` reads it.
const INVENTORY_KEY: usize = 9;

/// `AchievementStat.getDescription()`. Only `Achievements.OPEN_INVENTORY` has a formatter (`Minecraft.java` sets
/// `StatStringFormatKeyInv`): its description is `String.format(description, GameOptions.getKeyName(options.inventoryKey.keyCode))`,
/// read at each use, so a rebound key shows at once. Every other achievement's description is the plain translation.
pub fn achievement_description(a: &Achievement, lang: &Lang, options: &GameOptions) -> String {
    if a.name == "openInventory" {
        let key = GameOptions::key_name(options.keys[INVENTORY_KEY].code, lang);
        lang.translate_format(&a.description_key(), &[&key])
    } else {
        lang.translate(&a.description_key())
    }
}

/// `ToastGui`: the achievement slid into the top right corner of the window, or the "Press E" hint.
#[derive(Default)]
pub struct Toast {
    achievement: Option<usize>,
    /// `startTime` in `Minecraft.getTime()` milliseconds (0: nothing shown).
    start_time: i64,
    tutorial: bool,
}

impl Toast {
    /// `set(achievement)`: "Achievement get!".
    pub fn set(&mut self, achievement: usize, now: i64) {
        self.achievement = Some(achievement);
        self.start_time = now;
        self.tutorial = false;
    }

    /// A scene's toast (`toast=`): shown from `start_time` on, as `set` / `setTutorial` leave it (the pinned clock is `TOAST_NOW`).
    pub fn set_at(&mut self, achievement: usize, start_time: i64, tutorial: bool) {
        self.achievement = Some(achievement);
        self.start_time = start_time;
        self.tutorial = tutorial;
    }

    /// `setTutorial(achievement)`: the hint, started 2.5 s in (fully slid in).
    pub fn set_tutorial(&mut self, achievement: usize, now: i64) {
        self.achievement = Some(achievement);
        self.start_time = now - 2500;
        self.tutorial = true;
    }

    /// The achievement shown and how far its animation is (`render`'s first lines); `None`: nothing to draw (and the toast is cleared when
    /// its three seconds are over).
    fn progress(&mut self, now: i64) -> Option<(usize, f64)> {
        let a = self.achievement?;
        if self.start_time == 0 {
            return None;
        }
        let d = (now - self.start_time) as f64 / 3000.0;
        if self.tutorial || (0.0..=1.0).contains(&d) {
            Some((a, d))
        } else {
            self.start_time = 0;
            None
        }
    }

    pub fn is_showing(&self) -> bool {
        self.achievement.is_some() && self.start_time != 0
    }

    pub fn achievement(&self) -> Option<usize> {
        self.achievement
    }

    pub fn is_tutorial(&self) -> bool {
        self.tutorial
    }
}

/// The `Minecraft.getTime()` a scene's toast is drawn at (SceneShot's `TOAST_NOW`: the same number, 100 s in).
pub const TOAST_NOW: i64 = 100_000;

/// The y offset of the toast at `d` (0 to 1 of its three seconds): it slides down in the first sixth and up in the last.
pub fn toast_offset(d: f64) -> i32 {
    let mut v = d * 2.0;
    if v > 1.0 {
        v = 2.0 - v;
    }
    v *= 4.0;
    let mut w = 1.0 - v;
    if w < 0.0 {
        w = 0.0;
    }
    v = w * w;
    v *= v;
    0 - (v * 36.0) as i32
}

/// `Minecraft.stats` and `Minecraft.toast`.
pub struct ClientStats {
    pub store: StatsStore,
    pub toast: Toast,
    /// The player is in creative mode (the aggregate leaves out what it does): set by the game each tick.
    pub creative: bool,
    /// A scene's pinned `Minecraft.getTime()` for the toast (`toast=` in a scene; `None` in the game).
    pub toast_clock: Option<i64>,
    /// `stats-survival-only` (STATS-SURVIVAL): the local counts pause outside survival (the integrated server has the same setting).
    pub survival_only: bool,
    /// The player is in creative or adventure this tick, with `survival_only`: the local counts pause (achievements still count).
    paused: bool,
}

impl ClientStats {
    pub fn new(cfg: StatsConfig, uuids: Arc<stats::UuidMap>) -> Self {
        Self { store: StatsStore::new(cfg, uuids), toast: Toast::default(), creative: false, toast_clock: None, survival_only: false, paused: false }
    }

    /// `InputClientPlayerEntity.incrementStat(stat, amount)`.
    fn input_increment(&mut self, stat: i32, amount: i32, now: i64) {
        if let Some(a) = stats::achievement_of(stat) {
            let parent_ok = a.parent.is_none_or(|p| self.store.stats().has_achievement(ACHIEVEMENTS[p].id()));
            if parent_ok {
                if !self.store.stats().has_achievement(stat) {
                    self.toast.set(a.index, now);
                }
                self.store.increment(stat, amount, self.creative);
            }
        } else {
            self.store.increment(stat, amount, self.creative);
        }
    }

    /// `LocalClientPlayerEntity.incrementStat(stat, amount)`: only a local statistic counts here.
    pub fn increment_local(&mut self, stat: i32, amount: i32, now: i64) {
        if stats::is_known(stat) && stats::is_local(stat) && !self.is_paused(stat) {
            self.input_increment(stat, amount, now);
        }
    }

    /// `LocalClientPlayerEntity.incrementRemoteStat(Stats.byKey(id), amount)` (`handleStat`): an unknown id does nothing, a local
    /// statistic is not taken from the network.
    pub fn increment_remote(&mut self, stat: i32, amount: i32, now: i64) {
        // `bp_more_stats`: the server restarts a counter the client keeps (time since the last death or rest). Only the world's record is set back,
        // not the profile aggregate (it sums what was done, not a restartable timer).
        if amount == mc_core::bp_ext::stats::RESET {
            if mc_core::bp_ext::stats::is_resettable(stat) {
                let current = self.store.stats().get(stat);
                if current != 0 {
                    self.store.increment(stat, current.wrapping_neg(), true);
                }
            }
            return;
        }
        if stats::is_known(stat) && !stats::is_local(stat) {
            self.input_increment(stat, amount, now);
        }
    }

    /// `Minecraft.stats.increment(stat, amount)` (the game / world counters of the menus: no achievement rules).
    pub fn increment(&mut self, stat: i32, amount: i32) {
        if self.is_paused(stat) {
            return;
        }
        self.store.increment(stat, amount, self.creative);
    }

    /// `stats-survival-only`: a count of this statistic is paused now (not an achievement, outside survival, the setting on).
    fn is_paused(&self, stat: i32) -> bool {
        self.survival_only && self.paused && !stats::is_achievement(stat)
    }

    /// One tick of the player: its local statistics (`game_mode`: 0 survival, 1 creative, 2 adventure; the mode they were counted in), the
    /// `player.dropItem` calls of the menus, and the hint.
    pub fn tick_player(&mut self, game_mode: i32, local: impl IntoIterator<Item = (i32, i32)>, drops: i32, now: i64) {
        self.creative = game_mode == 1;
        self.paused = game_mode != 0;
        for (stat, amount) in local {
            self.increment_local(stat, amount, now);
        }
        for _ in 0..drops {
            self.increment_local(stats::DROPS, 1, now);
        }
        self.tick_tutorial(now);
    }

    /// `InputClientPlayerEntity.tick`: the hint while the inventory has not been opened.
    pub fn tick_tutorial(&mut self, now: i64) {
        if !self.store.stats().has_achievement(stats::ACHIEVEMENT_BASE) {
            self.toast.set_tutorial(0, now);
        }
    }
}

/// What the tutorial toast's text was built from: the language (`Lang::id`), the achievement and the inventory key.
type TextKey = (u64, usize, i32);

/// `ToastGui.render()` after the whole frame: `sw` x `sh` is the scaled window.
pub fn render_toast(ctx: &mut Ctx, sw: i32, sh: i32) {
    let hub = ctx.stats.clone();
    let (a, d, tutorial) = {
        let mut h = hub.borrow_mut();
        let now = h.toast_clock.unwrap_or_else(|| ctx.time_ms());
        let Some((a, d)) = h.toast.progress(now) else { return };
        (a, d, h.toast.is_tutorial())
    };
    let ach: &Achievement = &ACHIEVEMENTS[a];
    let (dw, dh) = (ctx.display_width, ctx.display_height);
    // setupToastsState
    unsafe {
        gl::Viewport(0, 0, dw, dh);
        gl::MatrixMode(gl::PROJECTION);
        gl::LoadIdentity();
        gl::MatrixMode(gl::MODELVIEW);
        gl::LoadIdentity();
        gl::Clear(gl::DEPTH_BUFFER_BIT);
        gl::MatrixMode(gl::PROJECTION);
        gl::LoadIdentity();
        gl::Ortho(0.0, sw as f64, sh as f64, 0.0, 1000.0, 3000.0);
        gl::MatrixMode(gl::MODELVIEW);
        gl::LoadIdentity();
        gl::Translatef(0.0, 0.0, -2000.0);
        gl::Disable(gl::DEPTH_TEST);
        gl::DepthMask(gl::FALSE);
    }
    let x = sw - 160;
    let y = toast_offset(d);
    unsafe {
        gl::Color4f(1.0, 1.0, 1.0, 1.0);
        gl::Enable(gl::TEXTURE_2D);
    }
    ctx.bind("textures/gui/achievement/achievement_background.png");
    unsafe { gl::Disable(gl::LIGHTING) };
    crate::gui::draw_texture(&mut ctx.tess, 0.0, x, y, 96, 202, 160, 32);
    if tutorial {
        // (the hint stays up until the inventory is opened: its text is built once per language and key, not every frame)
        thread_local! {
            static TEXT: std::cell::RefCell<Option<(TextKey, String)>> = const { std::cell::RefCell::new(None) };
        }
        let key = (ctx.lang.id(), a, ctx.options.keys[INVENTORY_KEY].code);
        let mut slot = TEXT.with(|t| t.borrow_mut().take()).filter(|(k, _)| *k == key);
        let (_, text) = slot.get_or_insert_with(|| (key, achievement_description(ach, &ctx.lang, &ctx.options)));
        ctx.font.split_and_draw(&mut ctx.res, &mut ctx.tess, text, x + 30, y + 7, 120, -1);
        TEXT.with(|t| *t.borrow_mut() = slot);
    } else {
        let title = ctx.lang.translate("achievement.get");
        let name = ctx.lang.translate(&ach.key());
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, &title, x + 30, y + 7, -256, false);
        ctx.font.draw(&mut ctx.res, &mut ctx.tess, &name, x + 30, y + 18, -1, false);
    }
    crate::item_render::lighting::turn_on_gui();
    unsafe {
        gl::Disable(gl::LIGHTING);
        gl::Enable(crate::item_render::RESCALE_NORMAL);
        gl::Enable(gl::COLOR_MATERIAL);
        gl::Enable(gl::LIGHTING);
    }
    let icon = mc_core::item::ItemStack::new(ach.icon, 1, 0);
    let mut items = crate::item_render::ItemRenderer::default();
    items.render_gui_item_with_glint(ctx, Some(&icon), x + 8, y + 8);
    unsafe {
        gl::Disable(gl::LIGHTING);
        gl::DepthMask(gl::TRUE);
        gl::Enable(gl::DEPTH_TEST);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_core::stats::*;

    fn stats(dir: &std::path::Path) -> ClientStats {
        let cfg = StatsConfig { game_dir: dir.to_path_buf(), user: "Steve".into(), profile_dir: None, per_scope: false };
        ClientStats::new(cfg, Arc::new(UuidMap::parse("")))
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mc-cstats-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn packet_200_counts_only_the_non_local_known_statistics() {
        let d = temp("p200");
        let mut s = stats(&d);
        // mobs killed (non-local): counted
        s.increment_remote(MOBS_KILLED, 1, 100);
        s.increment_remote(MOBS_KILLED, 2, 100);
        assert_eq!(s.store.stats().get(MOBS_KILLED), 3);
        // a local statistic from the network is ignored (the client counts its own jumps)
        s.increment_remote(JUMPS, 5, 100);
        assert_eq!(s.store.stats().get(JUMPS), 0);
        // an id nobody knows: nothing
        s.increment_remote(123456, 1, 100);
        assert_eq!(s.store.stats().get(123456), 0);
        // the client's own local statistics: counted; a non-local one from the player code is not
        s.increment_local(JUMPS, 1, 100);
        s.increment_local(MOBS_KILLED, 1, 100);
        assert_eq!((s.store.stats().get(JUMPS), s.store.stats().get(MOBS_KILLED)), (1, 3));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_extended_counters_come_by_packet_the_timers_restart_and_all_of_it_survives_a_file() {
        use mc_core::bp_ext::stats as bs;
        let d = temp("bp4");
        let mut s = stats(&d);
        s.increment_remote(bs::PICKED_UP + 264, 3, 0);
        s.increment_remote(bs::PICKED_UP + 264, 2, 0);
        s.increment_remote(bs::OPEN_CHEST, 1, 0);
        s.increment_remote(bs::KILLED + 50, 1, 0);
        // the client's own timers: a packet cannot set a local counter, the body's ticks do
        s.increment_remote(bs::SNEAK_TIME, 5, 0);
        assert_eq!(s.store.stats().get(bs::SNEAK_TIME), 0);
        s.increment_local(bs::SNEAK_TIME, 5, 0);
        s.increment_local(bs::TIME_SINCE_DEATH, 100, 0);
        // the server restarts the time since the last death; a counter that is not a timer ignores the restart
        s.increment_remote(bs::TIME_SINCE_DEATH, bs::RESET, 0);
        s.increment_remote(bs::SNEAK_TIME, bs::RESET, 0);
        s.increment_remote(bs::OPEN_CHEST, bs::RESET, 0);
        s.increment_local(bs::TIME_SINCE_DEATH, 7, 0);
        // an id of the range that is no counter
        s.increment_remote(bs::KILLED + 49, 1, 0);
        let get = |s: &ClientStats, k: i32| s.store.stats().get(k);
        assert_eq!((get(&s, bs::PICKED_UP + 264), get(&s, bs::OPEN_CHEST), get(&s, bs::KILLED + 50)), (5, 1, 1));
        assert_eq!((get(&s, bs::SNEAK_TIME), get(&s, bs::TIME_SINCE_DEATH), get(&s, bs::KILLED + 49)), (5, 7, 0));
        // saved and read again by a new run
        s.store.save();
        let again = stats(&d);
        assert_eq!((get(&again, bs::PICKED_UP + 264), get(&again, bs::OPEN_CHEST), get(&again, bs::KILLED + 50), get(&again, bs::TIME_SINCE_DEATH)), (5, 1, 1, 7));
        // with the feature never on, the record has no key of the range
        let e = stats(&temp("bp4-off"));
        let mut e = e;
        e.increment_remote(stats::MOBS_KILLED, 2, 0);
        e.increment_local(stats::JUMPS, 1, 0);
        assert!(e.store.stats().all().keys().all(|k| !(bs::BASE..bs::END).contains(k)));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_achievement_needs_its_parent_and_shows_the_toast_once() {
        let d = temp("ach");
        let mut s = stats(&d);
        let mine_wood = ACHIEVEMENT_BASE + 1;
        // the parent (openInventory) is not taken: the server's achievement is dropped on the client
        s.increment_remote(mine_wood, 1, 1000);
        assert!(!s.store.stats().has_achievement(mine_wood) && !s.toast.is_showing());
        // openInventory has no parent: taken, with the toast
        s.increment_local(ACHIEVEMENT_BASE, 1, 2000);
        assert!(s.store.stats().has_achievement(ACHIEVEMENT_BASE));
        assert_eq!((s.toast.achievement(), s.toast.is_tutorial()), (Some(0), false));
        assert!(s.toast.progress(2000).is_some());
        // now the child works, and a second time shows no new toast
        s.increment_remote(mine_wood, 1, 5000);
        assert!(s.store.stats().has_achievement(mine_wood));
        assert_eq!(s.toast.achievement(), Some(1));
        s.toast.start_time = 0;
        s.increment_remote(mine_wood, 1, 9000);
        assert!(!s.toast.is_showing(), "already taken: no toast");
        assert_eq!(s.store.stats().get(mine_wood), 2, "but the count goes on");
        // a local statistic cannot be sent by the server: openInventory from packet 200 is ignored
        let mut t = stats(&temp("ach2"));
        t.increment_remote(ACHIEVEMENT_BASE, 1, 0);
        assert!(!t.store.stats().has_achievement(ACHIEVEMENT_BASE));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_toast_lasts_three_seconds_and_the_hint_stays() {
        let mut t = Toast::default();
        t.set(3, 10_000);
        assert!(t.progress(10_000).is_some());
        assert!(t.progress(12_999).is_some());
        assert!(t.progress(13_001).is_none(), "over: cleared");
        assert!(!t.is_showing());
        // the hint is drawn at any age, started 2.5 s in
        let mut h = Toast::default();
        h.set_tutorial(0, 50_000);
        assert_eq!(h.progress(50_000).map(|p| p.0), Some(0));
        assert_eq!(h.progress(50_000).map(|p| p.1), Some(2500.0 / 3000.0), "2.5 s in");
        assert!(h.progress(50_000 + 40_000).is_some(), "a tutorial never expires by itself");
    }

    #[test]
    fn the_slide_follows_the_original_curve() {
        // d 0: fully up (-36), d 1/6 (v = 0.667 .. ) starts to be fully down (0) from 0.125 on
        assert_eq!(toast_offset(0.0), -36);
        assert_eq!(toast_offset(0.125), 0);
        assert_eq!(toast_offset(0.5), 0);
        assert_eq!(toast_offset(0.875), 0);
        assert_eq!(toast_offset(1.0), -36);
        assert!(toast_offset(0.0625) < 0 && toast_offset(0.0625) > -36);
        // the hint at 2.5 s of 3 is in place
        assert_eq!(toast_offset(2500.0 / 3000.0), 0);
    }

    /// The file format against the jar's own `achievement/map.txt` (the uuids of the checksum): the digest was computed with Python's
    /// hashlib over `"local" + "uuid,value,..."`, `BigInteger.toString(16)` being the hex without leading zeros. Skipped without the jar.
    #[test]
    fn the_checksum_over_the_jars_uuid_map_matches_an_independent_md5() {
        let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor-private/1.6.4/client.jar");
        let Ok(mut res) = crate::resources::Resources::open(&jar) else {
            eprintln!("no client jar: skipped");
            return;
        };
        let uuids = UuidMap::parse(&String::from_utf8_lossy(&res.root("achievement/map.txt").unwrap()));
        assert_eq!(uuids.get(1000), Some("43ddd8b48469d9a8c011718aa846facb"));
        // (this one is 31 digits long in the jar, as the original reads it)
        assert_eq!(uuids.get(1004), Some("6d2591e94464b8327afadbdba44978d"));
        // the last achievement (bookcase) has no uuid in the map: its text in the checksum is "null"
        assert_eq!(uuids.get(ACHIEVEMENT_BASE + 26), None);
        let mut m = std::collections::HashMap::new();
        for (k, v) in [(1000, 3), (1100, 1200), (2000, 150), (2010, 4), (ACHIEVEMENT_BASE, 1), (ACHIEVEMENT_BASE + 1, 2)] {
            m.insert(k, v);
        }
        let text = serialize(Some("Steve"), "local", &m, &uuids);
        assert!(text.ends_with("  \"checksum\":\"111868189fe35e3457d2ea072134eebc\"\r\n}"), "{text}");
        assert_eq!(deserialize(&text.replace("\r\n", ""), &uuids), Deserialized::Stats(m));
        // every general statistic and the first sixteen achievements have a line in the map; the later ones (snipeSkeleton to bookcase)
        // have none
        let missing: Vec<i32> = GENERAL.iter().map(|g| g.id).chain((0..27).map(|i| ACHIEVEMENT_BASE + i)).filter(|id| uuids.get(*id).is_none()).collect();
        assert_eq!(missing, (16..27).map(|i| ACHIEVEMENT_BASE + i).collect::<Vec<_>>());
    }

    #[test]
    fn creative_play_is_in_the_record_but_not_in_the_aggregate() {
        let d = temp("creative");
        {
            let mut s = stats(&d);
            // 100 ticks of survival, then 40 in creative with a jump and a drop
            s.tick_player(0, (0..100).map(|_| (MINUTES_PLAYED, 1)), 0, 0);
            s.tick_player(1, (0..40).map(|_| (MINUTES_PLAYED, 1)).chain([(JUMPS, 1)]), 1, 0);
            assert_eq!((s.store.stats().get(MINUTES_PLAYED), s.store.stats().get(JUMPS), s.store.stats().get(DROPS)), (140, 1, 1));
            // the server's statistics in creative are kept out as well
            s.creative = true;
            s.increment_remote(MOBS_KILLED, 2, 0);
            s.creative = false;
            s.increment_remote(MOBS_KILLED, 1, 0);
        }
        let sum = mc_core::stats_store::sum_aggregates(&[d.join("stats")], "steve", &UuidMap::parse(""));
        assert_eq!(sum.get(&MINUTES_PLAYED), Some(&100));
        assert_eq!(sum.get(&MOBS_KILLED), Some(&1));
        assert!(!sum.contains_key(&JUMPS) && !sum.contains_key(&DROPS), "{sum:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// STATS-SURVIVAL: with the setting on, the local counts pause in creative and adventure; an achievement still counts; survival counts.
    #[test]
    fn the_local_counts_pause_outside_survival_when_the_setting_is_on() {
        let d = temp("survival_only");
        {
            let mut s = stats(&d);
            s.survival_only = true;
            s.tick_player(0, [(MINUTES_PLAYED, 1)], 0, 0);
            s.tick_player(1, [(MINUTES_PLAYED, 1), (JUMPS, 1)], 1, 0);
            s.tick_player(2, [(MINUTES_PLAYED, 1)], 0, 0);
            s.increment(MOBS_KILLED, 3);
            s.tick_player(0, [(MINUTES_PLAYED, 1)], 0, 0);
            assert_eq!((s.store.stats().get(MINUTES_PLAYED), s.store.stats().get(JUMPS), s.store.stats().get(DROPS)), (2, 0, 0));
            assert_eq!(s.store.stats().get(MOBS_KILLED), 0, "a menu count made in adventure is paused");
            // an achievement is not paused (openInventory, a local achievement)
            s.tick_player(1, std::iter::empty(), 0, 0);
            s.increment_local(stats::ACHIEVEMENT_BASE, 1, 0);
            assert!(s.store.stats().has_achievement(stats::ACHIEVEMENT_BASE));
        }
        let _ = std::fs::remove_dir_all(&d);
        // the setting off: vanilla, every count in creative too
        let d = temp("survival_only_off");
        {
            let mut s = stats(&d);
            s.tick_player(1, [(MINUTES_PLAYED, 4)], 0, 0);
            assert_eq!(s.store.stats().get(MINUTES_PLAYED), 4);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_hint_only_while_the_inventory_was_never_opened() {
        let d = temp("hint");
        let mut s = stats(&d);
        s.tick_tutorial(1000);
        assert_eq!((s.toast.achievement(), s.toast.is_tutorial()), (Some(0), true));
        s.toast = Toast::default();
        s.increment_local(ACHIEVEMENT_BASE, 1, 1000);
        s.toast = Toast::default();
        s.tick_tutorial(2000);
        assert!(!s.toast.is_showing(), "taken: no hint");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_inventory_description_names_the_bound_inventory_key_as_vanilla_formats_it() {
        // `achievement.openInventory.desc` and `key.mouseButton` as in 1.6.4's en_US.lang (only the lines these tests read)
        let lang = Lang::load(b"achievement.openInventory.desc=Press '%1$s' to open your inventory.\nkey.mouseButton=Button %d\nachievement.mineWood.desc=Mine %1$s\n");
        let dir = temp("inv-key");
        let mut options = GameOptions::new(&dir);
        let inventory = &ACHIEVEMENTS[0];
        assert_eq!(inventory.name, "openInventory");
        // the default: `key.inventory` is E (keyCode 18)
        assert_eq!(options.keys[INVENTORY_KEY].code, 18);
        assert_eq!(achievement_description(inventory, &lang, &options), "Press 'E' to open your inventory.");
        // rebound on the Controls screen: the next description shows the new key (F = 33)
        options.keys[INVENTORY_KEY].code = 33;
        assert_eq!(achievement_description(inventory, &lang, &options), "Press 'F' to open your inventory.");
        // a mouse button: `getKeyName` is `key.mouseButton` with keyCode + 101 (-100 is button 1)
        options.keys[INVENTORY_KEY].code = -100;
        assert_eq!(achievement_description(inventory, &lang, &options), "Press 'Button 1' to open your inventory.");
        // no other achievement has a formatter: its text is the plain translation, placeholders and all
        assert_eq!(achievement_description(&ACHIEVEMENTS[1], &lang, &options), "Mine %1$s");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The same on the jar's own lang file (skipped without the jar): the default key shows as E in the original text too.
    #[test]
    fn the_jars_inventory_description_formats_the_default_key() {
        let jar = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor-private/1.6.4/client.jar");
        let Ok(mut res) = crate::resources::Resources::open(&jar) else {
            eprintln!("no client jar: skipped");
            return;
        };
        let lang = Lang::load_many(&res.get_all("lang/en_US.lang"));
        let dir = temp("inv-jar");
        let options = GameOptions::new(&dir);
        let text = achievement_description(&ACHIEVEMENTS[0], &lang, &options);
        assert!(text.starts_with("Press 'E'"), "the jar's description formats to {text:?}");
        assert!(!text.contains('%'), "the jar's description keeps a placeholder: {text:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
