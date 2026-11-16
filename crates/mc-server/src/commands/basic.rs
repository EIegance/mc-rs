//! The commands about the world and talking: `time`, `gamemode`, `defaultgamemode`, `difficulty`, `weather`, `toggledownfall`,
//! `kill`, `seed`, `help`, `tell`, `say`, `me`, `gamerule` and `testfor`.

use super::{jv, CmdErr, Net, Source, Tx, COMMANDS, R};
use mc_core::world::World;
use mc_jvm::JavaRandom;

/// `WorldSettings.GameMode.getKey()`.
fn game_mode_key(mode: i32) -> &'static str {
    match mode {
        0 => "survival",
        1 => "creative",
        2 => "adventure",
        3 => "spectator",
        _ => "",
    }
}

/// The text of a game mode in a command's answer: the vanilla modes are translated (`gameMode.survival` ...), the extension's is literal.
fn game_mode_text(mode: i32) -> Tx {
    if mode == mc_core::entity::SPECTATOR {
        Tx::lit("Spectator Mode".to_string())
    } else {
        Tx::key(&format!("gameMode.{}", game_mode_key(mode)))
    }
}

impl Net {
    /// A `new Random()` of a command (unpinned in vanilla): the oracle pins it through `cmd_random`, a live server seeds it
    /// from the clock.
    pub(crate) fn cmd_random(&mut self) -> &JavaRandom {
        self.cmd_random.get_or_insert_with(|| JavaRandom::new(clock_seed() ^ 0x1234_5678_9ABC))
    }

    /// `Collections.shuffle(list)`'s static `Random`.
    pub(crate) fn shuffle_random(&mut self) -> &JavaRandom {
        self.shuffle_random.get_or_insert_with(|| JavaRandom::new(clock_seed() ^ 0x0FED_CBA9_8765))
    }

    pub(crate) fn game_rule_names(&self, world: &World) -> Vec<String> {
        self.overworld_rules(world).all()
    }

    /// The overworld's rules (`MinecraftServer.getWorld(0).getGameRules()`).
    pub(crate) fn overworld_rules<'a>(&'a self, world: &'a World) -> &'a mc_core::game_rules::GameRules {
        if world.dimension == 0 {
            &world.game_rules
        } else {
            &self.others.iter().find(|o| o.world.dimension == 0).expect("the overworld").world.game_rules
        }
    }

    // ---- time

    pub(super) fn cmd_time(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        // COMMANDS (`modern_commands`): `query <daytime|gametime|day>`, and `noon` / `midnight` for `set`
        if self.modern_commands && args.len() == 2 && args[0] == "query" {
            return self.time_query(world, src, &args[1]);
        }
        if self.modern_commands && args.len() == 2 && args[0] == "set" && matches!(args[1].as_str(), "noon" | "midnight") {
            let t = if args[1] == "noon" { 6000 } else { 18000 };
            self.in_dim(world, 0, |_, w| w.day_time = t as i64);
            self.send_success(src, 0, "commands.time.set", vec![Tx::int(t as i64)]);
            return Ok(());
        }
        if args.len() > 1 {
            if args[0] == "set" {
                let t = if args[1] == "day" {
                    0
                } else if args[1] == "night" {
                    12500
                } else {
                    Self::parse_int_min(&args[1], 0)?
                };
                // (every world's setTimeOfDay: the others read the overworld's)
                self.in_dim(world, 0, |_, w| w.day_time = t as i64);
                self.send_success(src, 0, "commands.time.set", vec![Tx::int(t as i64)]);
                return Ok(());
            }
            if args[0] == "add" {
                let t = Self::parse_int_min(&args[1], 0)?;
                self.in_dim(world, 0, |_, w| w.day_time = w.day_time.wrapping_add(t as i64));
                self.send_success(src, 0, "commands.time.added", vec![Tx::int(t as i64)]);
                return Ok(());
            }
        }
        Err(CmdErr::usage("commands.time.usage"))
    }

    // ---- game modes

    /// `GameModeCommand.parseGameMode`.
    fn parse_game_mode(&self, s: &str) -> R<i32> {
        // SPECTATOR (extension): `spectator`, `sp` or 3 while the switch is on
        if self.spectator_mode && (s.eq_ignore_ascii_case("spectator") || s.eq_ignore_ascii_case("sp")) {
            return Ok(mc_core::entity::SPECTATOR);
        }
        if s.eq_ignore_ascii_case("survival") || s.eq_ignore_ascii_case("s") {
            Ok(0)
        } else if s.eq_ignore_ascii_case("creative") || s.eq_ignore_ascii_case("c") {
            Ok(1)
        } else if s.eq_ignore_ascii_case("adventure") || s.eq_ignore_ascii_case("a") {
            Ok(2)
        } else {
            Self::parse_int_range(s, 0, if self.spectator_mode { 3 } else { 2 })
        }
    }

    pub(super) fn cmd_gamemode(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.is_empty() {
            return Err(CmdErr::usage("commands.gamemode.usage"));
        }
        let mode = self.parse_game_mode(&args[0])?;
        let idx = if args.len() >= 2 { self.parse_player(world, src, &args[1])? } else { self.as_player(src)? };
        let tick = self.ticks;
        self.set_game_mode(world, idx, tick, mode);
        let dim = self.players[idx].dim;
        let eid = self.players[idx].eid;
        self.in_dim(world, dim, |_, w| {
            if let Some(mc_core::entity::Entity::Player(p)) = w.entity_map.get_mut(&eid) {
                p.base.fall_distance = 0.0;
            }
        });
        let mode_text = game_mode_text(mode);
        if self.source_index(src) != Some(idx) {
            let name = self.players[idx].name.clone();
            self.send_success(src, 1, "commands.gamemode.success.other", vec![Tx::lit(name), mode_text]);
        } else {
            self.send_success(src, 1, "commands.gamemode.success.self", vec![mode_text]);
        }
        Ok(())
    }

    pub(super) fn cmd_defaultgamemode(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.is_empty() {
            return Err(CmdErr::usage("commands.defaultgamemode.usage"));
        }
        let mode = self.parse_game_mode(&args[0])?;
        // MinecraftServer.setDefaultGameMode: every world's data; new players start in it. (`IntegratedServer.setDefaultGameMode`
        // gives it to the player manager only: level.dat keeps its GameType, the next login takes the manager's mode.)
        if self.dedicated {
            self.default_game_mode = mode;
        } else {
            self.pm_default_game_mode = Some(mode);
        }
        if self.force_game_mode {
            let tick = self.ticks;
            for i in 0..self.players.len() {
                self.set_game_mode(world, i, tick, mode);
                let dim = self.players[i].dim;
                let eid = self.players[i].eid;
                self.in_dim(world, dim, |_, w| {
                    if let Some(mc_core::entity::Entity::Player(p)) = w.entity_map.get_mut(&eid) {
                        p.base.fall_distance = 0.0;
                    }
                });
            }
        }
        self.send_success(src, 0, "commands.defaultgamemode.success", vec![game_mode_text(mode)]);
        Ok(())
    }

    // ---- difficulty

    pub(super) fn cmd_difficulty(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        const NAMES: [&str; 4] = ["options.difficulty.peaceful", "options.difficulty.easy", "options.difficulty.normal", "options.difficulty.hard"];
        if args.is_empty() {
            return Err(CmdErr::usage("commands.difficulty.usage"));
        }
        let a = &args[0];
        let d = if a.eq_ignore_ascii_case("peaceful") || a.eq_ignore_ascii_case("p") {
            0
        } else if a.eq_ignore_ascii_case("easy") || a.eq_ignore_ascii_case("e") {
            1
        } else if a.eq_ignore_ascii_case("normal") || a.eq_ignore_ascii_case("n") {
            2
        } else if a.eq_ignore_ascii_case("hard") || a.eq_ignore_ascii_case("h") {
            3
        } else {
            Self::parse_int_range(a, 0, 3)?
        };
        // MinecraftServer.setDifficulty: every world (a hardcore one stays hard; single-player: monsters unless peaceful)
        self.set_difficulty(world, d);
        self.send_success(src, 0, "commands.difficulty.success", vec![Tx::key(NAMES[d as usize])]);
        Ok(())
    }

    // ---- weather

    pub(super) fn cmd_weather(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if !(1..=2).contains(&args.len()) {
            return Err(CmdErr::usage("commands.weather.usage"));
        }
        let mut duration = (300 + self.cmd_random().next_int_bounded(600)).wrapping_mul(20);
        if args.len() >= 2 {
            duration = Self::parse_int_range(&args[1], 1, 1_000_000)?.wrapping_mul(20);
        }
        // (the overworld's data)
        let kind = args[0].to_lowercase();
        self.in_dim(world, 0, |_, w| {
            w.weather.rain_time = duration;
            w.weather.thunder_time = duration;
        });
        let (rain, thunder, key) = match kind.as_str() {
            "clear" => (false, false, "commands.weather.clear"),
            "rain" => (true, false, "commands.weather.rain"),
            "thunder" => (true, true, "commands.weather.thunder"),
            _ => return Err(CmdErr::usage("commands.weather.usage")),
        };
        self.in_dim(world, 0, |_, w| {
            w.weather.raining = rain;
            w.weather.thundering = thunder;
        });
        self.send_success(src, 0, key, Vec::new());
        Ok(())
    }

    pub(super) fn cmd_toggledownfall(&mut self, world: &mut World, src: &Source) -> R<()> {
        // ToggleDownfallCommand.toggleDownfall: the rain time to 1 (the weather flips at the next tick), thundering on
        self.in_dim(world, 0, |_, w| {
            w.weather.rain_time = 1;
            w.weather.thundering = true;
            if w.weather_frozen() {
                // (`doWeatherCycle` false: the timer does not run, so the command flips the rain itself)
                w.weather.raining = !w.weather.raining;
            }
        });
        self.send_success(src, 0, "commands.downfall.success", Vec::new());
        Ok(())
    }

    // ---- kill, seed

    pub(super) fn cmd_kill(&mut self, world: &mut World, src: &Source) -> R<()> {
        let idx = self.as_player(src)?;
        let dim = self.players[idx].dim;
        let eid = self.players[idx].eid;
        self.in_dim(world, dim, |net, w| {
            crate::handler::with_player(w, eid, |w, p| w.player_take_damage(p, mc_core::world::mining::PlayerDamage::OutOfWorld, f32::MAX));
            net.drain_entity_events(w);
        });
        self.source_message(src, &Tx::key("commands.kill.success"));
        Ok(())
    }

    pub(super) fn cmd_seed(&mut self, world: &mut World, src: &Source) -> R<()> {
        // (the sender's world, else the overworld: they share the seed)
        let seed = world.source.as_ref().map_or(0, |s| s.seed);
        self.source_message(src, &Tx::tr("commands.seed.success", vec![Tx::int(seed)]));
        Ok(())
    }

    /// `PublishCommand.run`: `server.publish(SURVIVAL, false)` (the listener, the pinger, new players start in survival and are no operators), and
    /// the answer to the sender: the port, or "commands.publish.failed" (`sendSuccess`: the other operators are told as well).
    pub(super) fn cmd_publish(&mut self, src: &Source) -> R<()> {
        let lan = self.lan.clone().unwrap_or_else(|| panic!("/publish without an integrated server is not ported"));
        let port = lan.borrow_mut().publish(self, 0, false);
        match port {
            Some(port) => self.send_success(src, 0, "commands.publish.started", vec![Tx::lit(port)]),
            None => self.send_success(src, 0, "commands.publish.failed", vec![]),
        }
        Ok(())
    }

    // ---- debug

    /// `MinecraftServer.getTimeMillis()` (`System.nanoTime() / 1000000L`).
    fn time_millis() -> i64 {
        use std::sync::OnceLock;
        use std::time::Instant;
        static ORIGIN: OnceLock<Instant> = OnceLock::new();
        ORIGIN.get_or_init(Instant::now).elapsed().as_millis() as i64
    }

    /// `DebugCommand.run`: `start` asks the server for profiling (the next tick turns it on) and remembers the time and the tick;
    /// `stop` writes the report file and says how long it took (`notStarted` until a tick has turned the profiler on).
    pub(super) fn cmd_debug(&mut self, src: &Source, args: &[String]) -> R<()> {
        if args.len() == 1 {
            if args[0] == "start" {
                self.send_success(src, 0, "commands.debug.start", vec![]);
                self.profile_requested = true;
                self.debug_start = (Self::time_millis(), self.ticks);
                return Ok(());
            }
            if args[0] == "stop" {
                if !self.profiler_on {
                    return Err(CmdErr::cmd("commands.debug.notStarted", vec![]));
                }
                let now = Self::time_millis();
                let millis = now - self.debug_start.0;
                let span = self.ticks - self.debug_start.1;
                self.write_profile_report(millis, span);
                self.profiler_on = false;
                // (the arguments are a Float and an Integer: `Text` renders them with `toString`)
                let secs = millis as f32 / 1000.0f32;
                self.send_success(src, 0, "commands.debug.stop", vec![Tx::lit(jv::float_to_string(secs)), Tx::int(span as i64)]);
                return Ok(());
            }
        }
        Err(CmdErr::usage("commands.debug.usage"))
    }

    /// `DebugCommand.stop(durationMillis, durationTicks)`: `debug/profile-results-<date>.txt` under the run directory. The profile dump
    /// between its markers is empty (the port records no profiler sections); a server that keeps no files writes nothing.
    fn write_profile_report(&self, millis: i64, ticks: i32) {
        let Some(dir) = self.files_dir.as_ref().map(|d| d.join("debug")) else { return };
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let (days, rem) = (secs.div_euclid(86400), secs.rem_euclid(86400));
        // (civil date from the day count, UTC)
        let z = days + 719468;
        let era = z.div_euclid(146097);
        let doe = z.rem_euclid(146097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        let name = format!("profile-results-{y:04}-{m:02}-{d:02}_{:02}.{:02}.{:02}.txt", rem / 3600, rem % 3600 / 60, rem % 60);
        let tps = ticks as f32 / (millis as f32 / 1000.0f32);
        let report = format!(
            "---- Minecraft Profiler Results ----\n// Shiny numbers!\n\nTime span: {millis} ms\nTick span: {ticks} ticks\n// This is approximately {tps:.2} ticks per second. It should be 20 ticks per second\n\n--- BEGIN PROFILE DUMP ---\n\n--- END PROFILE DUMP ---\n\n"
        );
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = std::fs::write(dir.join(name), report) {
            crate::slog!("Could not save profiler results: {e}");
        }
    }

    // ---- help

    pub(super) fn cmd_help(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        let _ = world;
        // getAvailableCommands: the usable commands, sorted by name
        let all: Vec<usize> = self.registry().all.clone();
        let mut list: Vec<&'static super::CmdDef> = all.iter().map(|&i| &COMMANDS[i]).filter(|c| self.command_can_use(src, c)).collect();
        list.sort_by(|a, b| a.name.cmp(b.name));
        let per_page = 7usize;
        let pages = (list.len() as i32 - 1) / per_page as i32;
        let page = if args.is_empty() {
            Ok(0)
        } else {
            Self::parse_int_range(&args[0], 1, pages + 1).map(|p| p - 1)
        };
        let page = match page {
            Ok(p) => p,
            Err(_) => {
                // InvalidNumberException: the argument is a command name, whose usage is shown
                return match self.find_command(&args[0]) {
                    Some(d) => Err(CmdErr::usage(d.usage)),
                    None => Err(CmdErr::cmd("commands.generic.notFound", Vec::new())),
                };
            }
        };
        let last = ((page as usize + 1) * per_page).min(list.len());
        self.source_message(src, &Tx::tr("commands.help.header", vec![Tx::int(page as i64 + 1), Tx::int(pages as i64 + 1)]).color("dark_green"));
        for c in &list[(page as usize * per_page).min(last)..last] {
            self.source_message(src, &Tx::key(c.usage));
        }
        if page == 0 && self.source_index(src).is_some() {
            self.source_message(src, &Tx::key("commands.help.footer").color("green"));
        }
        Ok(())
    }

    // ---- talking

    pub(super) fn cmd_tell(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.len() < 2 {
            return Err(CmdErr::usage("commands.message.usage"));
        }
        let target = self.parse_player(world, src, &args[0])?;
        if self.source_index(src) == Some(target) {
            return Err(CmdErr::cmd("commands.message.sameTarget", Vec::new()));
        }
        let text = self.parse_text(world, src, args, 1, self.source_index(src).is_none())?;
        let from = self.source_name(src);
        let to = self.players[target].name.clone();
        self.player_message(target, &Tx::tr("commands.message.display.incoming", vec![Tx::lit(from), Tx::lit(text.clone())]).color("gray").italic());
        self.source_message(src, &Tx::tr("commands.message.display.outgoing", vec![Tx::lit(to), Tx::lit(text)]).color("gray").italic());
        Ok(())
    }

    pub(super) fn cmd_say(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.is_empty() || args[0].is_empty() {
            return Err(CmdErr::usage("commands.say.usage"));
        }
        let text = self.parse_text(world, src, args, 0, true)?;
        let name = self.source_name(src);
        self.broadcast_message(&Tx::tr("chat.type.announcement", vec![Tx::lit(name), Tx::lit(text)]));
        Ok(())
    }

    pub(super) fn cmd_me(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.is_empty() {
            return Err(CmdErr::usage("commands.me.usage"));
        }
        // (`source.canUseCommand(1, "me")`: "me" is open to everybody)
        let text = self.parse_text(world, src, args, 0, self.source_can_use(src, 1, "me"))?;
        let name = self.source_name(src);
        self.broadcast_message(&Tx::tr("chat.type.emote", vec![Tx::lit(name), Tx::lit(text)]));
        Ok(())
    }

    // ---- game rules, testfor

    pub(super) fn cmd_gamerule(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        match args.len() {
            2 => {
                let (name, value) = (&args[0], &args[1]);
                if self.overworld_rules(world).contains(name) {
                    // (every world's rules are the overworld's: `DerivedWorldData`)
                    world.game_rules.set(name, value);
                    world.apply_game_rule(name);
                    // (a command block's next `sendSuccess` reads the rule as it is now)
                    if let Some(b) = self.block_source.as_mut() {
                        b.output = world.game_rules.get_bool("commandBlockOutput");
                    }
                    for o in self.others.iter_mut() {
                        o.world.game_rules.set(name, value);
                        o.world.apply_game_rule(name);
                    }
                    self.send_success(src, 0, "commands.gamerule.success", Vec::new());
                } else {
                    self.send_success(src, 0, "commands.gamerule.norule", vec![Tx::lit(name.clone())]);
                }
            }
            1 if self.modern_commands && args[0] == "list" && !self.overworld_rules(world).contains("list") => self.gamerule_list(world, src),
            1 => {
                let name = &args[0];
                let rules = self.overworld_rules(world);
                if rules.contains(name) {
                    let v = rules.get(name);
                    self.source_message(src, &Tx::Seq(vec![name.clone(), " = ".to_string(), v]));
                } else {
                    self.send_success(src, 0, "commands.gamerule.norule", vec![Tx::lit(name.clone())]);
                }
            }
            0 => {
                let names = self.overworld_rules(world).all();
                self.source_message(src, &Tx::lit(jv::list_args(&names)));
            }
            _ => return Err(CmdErr::usage("commands.gamerule.usage")),
        }
        Ok(())
    }

    pub(super) fn cmd_testfor(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.len() != 1 {
            return Err(CmdErr::usage("commands.testfor.usage"));
        }
        // (only a command block may test: `source instanceof CommandBlockBlockEntity`)
        if *src != Source::Block {
            return Err(CmdErr::cmd("commands.testfor.failed", Vec::new()));
        }
        self.parse_player(world, src, &args[0]).map(|_| ())
    }
}

fn clock_seed() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(1)
}
