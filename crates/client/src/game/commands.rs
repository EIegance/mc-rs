//! The sandbox's commands (D208): the chat line `/...` of a single-player world, run as the integrated server's `CommandManager`
//! runs it for the host (the messages and number rules are mc-server's: `commands::jv`, `commands::Tx`, the enchantment and
//! effect tables). Cheats are allowed when the world allows commands (`allowCommands` in level.dat; a creative world is made with
//! them on); `help`, `me`, `tell` and `seed` need no cheats. The sandbox has no other players, scoreboard, spreadplayers, debug
//! profiler or command blocks: `tell` of anyone else is "player not found", the others say they are not ported.
//! Not as in the server: `give` throws the stack with the GUI's drop (a pickup delay of 40, not 0).

use super::*;
use mc_server::commands::jv;
use mc_server::commands::player as pl;
use mc_server::commands::Tx;

/// A failed command: a usage error (wrapped in `commands.generic.usage`) or a plain message.
struct Fail {
    usage: bool,
    key: String,
    args: Vec<Tx>,
}

type R<T> = Result<T, Fail>;

fn usage(key: &str) -> Fail {
    Fail { usage: true, key: key.to_string(), args: Vec::new() }
}

fn fail(key: &str, args: Vec<Tx>) -> Fail {
    Fail { usage: false, key: key.to_string(), args }
}

fn int(s: &str) -> R<i32> {
    jv::parse_int(s).ok_or_else(|| fail("commands.generic.num.invalid", vec![Tx::lit(s)]))
}

fn int_range(s: &str, min: i32, max: i32) -> R<i32> {
    let v = int(s)?;
    if v < min {
        Err(fail("commands.generic.num.tooSmall", vec![Tx::int(v as i64), Tx::int(min as i64)]))
    } else if v > max {
        Err(fail("commands.generic.num.tooBig", vec![Tx::int(v as i64), Tx::int(max as i64)]))
    } else {
        Ok(v)
    }
}

fn coordinate(c: f64, s: &str, min: i32, max: i32) -> R<f64> {
    let relative = s.starts_with('~');
    let mut v = if relative { c } else { 0.0 };
    if !relative || s.len() > 1 {
        let has_point = s.contains('.');
        let body = if relative { &s[1..] } else { s };
        v += jv::parse_double(body).ok_or_else(|| fail("commands.generic.double.invalid", vec![Tx::lit(body)]))?;
        if !has_point && !relative {
            v += 0.5;
        }
    }
    if min != 0 || max != 0 {
        if v < min as f64 {
            return Err(fail("commands.generic.double.tooSmall", vec![Tx::lit(jv::double_to_string(v)), Tx::int(min as i64)]));
        }
        if v > max as f64 {
            return Err(fail("commands.generic.double.tooBig", vec![Tx::lit(jv::double_to_string(v)), Tx::int(max as i64)]));
        }
    }
    Ok(v)
}

/// The sandbox's registry: name, aliases, the level cheats must allow (0: open to everybody), usage key.
const COMMANDS: &[(&str, &[&str], i32, &str)] = &[
    ("time", &[], 2, "commands.time.usage"),
    ("gamemode", &[], 2, "commands.gamemode.usage"),
    ("difficulty", &[], 2, "commands.difficulty.usage"),
    ("defaultgamemode", &[], 2, "commands.defaultgamemode.usage"),
    ("kill", &[], 0, "commands.kill.usage"),
    ("toggledownfall", &[], 2, "commands.downfall.usage"),
    ("weather", &[], 2, "commands.weather.usage"),
    ("xp", &[], 2, "commands.xp.usage"),
    ("tp", &[], 2, "commands.tp.usage"),
    ("give", &[], 2, "commands.give.usage"),
    ("effect", &[], 2, "commands.effect.usage"),
    ("enchant", &[], 2, "commands.enchant.usage"),
    ("me", &[], 0, "commands.me.usage"),
    ("seed", &[], 0, "commands.seed.usage"),
    ("help", &["?"], 0, "commands.help.usage"),
    ("debug", &[], 3, "commands.debug.usage"),
    ("tell", &["w", "msg"], 0, "commands.message.usage"),
    ("say", &[], 1, "commands.say.usage"),
    ("spawnpoint", &[], 2, "commands.spawnpoint.usage"),
    ("gamerule", &[], 2, "commands.gamerule.usage"),
    ("clear", &[], 2, "commands.clear.usage"),
    ("testfor", &[], 2, "commands.testfor.usage"),
    ("spreadplayers", &[], 2, "commands.spreadplayers.usage"),
    ("playsound", &[], 2, "commands.playsound.usage"),
    ("scoreboard", &[], 2, "commands.scoreboard.usage"),
    ("publish", &[], 4, "commands.publish.usage"),
];

fn lookup(name: &str) -> Option<&'static (&'static str, &'static [&'static str], i32, &'static str)> {
    COMMANDS.iter().find(|c| c.0 == name || c.1.contains(&name))
}

impl Game {
    /// What `Text.toString` gives, in the client's language.
    fn render(t: &Tx, lang: &crate::lang::Lang) -> String {
        match t {
            Tx::Lit { text, .. } => text.clone(),
            Tx::Seq(p) => p.concat(),
            Tx::Tr { key, args, .. } => {
                let a: Vec<String> = args.iter().map(|x| Self::render(x, lang)).collect();
                let r: Vec<&str> = a.iter().map(|s| s.as_str()).collect();
                lang.translate_format(key, &r)
            }
        }
    }

    fn chat_line(&self, ctx: &Ctx, text: &str) {
        ctx.chat.borrow_mut().add_message(&ctx.font, &ctx.options, text);
    }

    fn chat_tx(&self, ctx: &Ctx, t: &Tx) {
        let text = Self::render(t, &ctx.lang);
        self.chat_line(ctx, &text);
    }

    /// `CommandManager.sendSuccess(source, flags, ...)`: the host gets the feedback (unless flags & 1); nobody else is there.
    fn success(&self, ctx: &Ctx, flags: i32, key: &str, args: Vec<Tx>) {
        if flags & 1 != 1 {
            self.chat_tx(ctx, &Tx::tr(key, args));
        }
    }

    /// The selector forms that pick the host: `@p`, `@a`, `@r` (with or without arguments, which are not applied).
    fn selector_name(&self, s: &str) -> Option<String> {
        let b = s.as_bytes();
        let ok = b.len() >= 2 && b[0] == b'@' && matches!(b[1], b'p' | b'a' | b'r') && (b.len() == 2 || (b[2] == b'[' && s.ends_with(']')));
        ok.then(|| self.local_name.clone())
    }

    /// `parsePlayer`: the host by name or selector.
    fn command_player(&self, s: &str) -> R<()> {
        if self.selector_name(s).is_some() || s.eq_ignore_ascii_case(&self.local_name) {
            Ok(())
        } else {
            Err(fail("commands.generic.player.notFound", Vec::new()))
        }
    }

    /// `CommandRegistry.run` for the host: a chat line that starts with a slash.
    pub(super) fn sandbox_command(&mut self, ctx: &Ctx, line: &str) {
        let line = jv::trim(line);
        let line = line.strip_prefix('/').unwrap_or(line);
        let parts = jv::split_space(line);
        let name = parts[0].clone();
        let mut args: Vec<String> = parts[1..].to_vec();
        // the selector arguments name the host
        for a in args.iter_mut() {
            if let Some(n) = self.selector_name(a) {
                if matches!(name.as_str(), "gamemode" | "xp" | "tp" | "give" | "effect" | "enchant" | "tell" | "spawnpoint" | "clear" | "testfor" | "playsound") {
                    *a = n;
                }
            }
        }
        let result = (|| -> R<()> {
            let Some(c) = lookup(&name) else { return Err(fail("commands.generic.notFound", Vec::new())) };
            if c.2 > 0 && !self.allow_commands && c.0 != "seed" {
                self.chat_tx(ctx, &Tx::key("commands.generic.permission").red());
                return Ok(());
            }
            self.run_sandbox(ctx, c.0, &args)
        })();
        if let Err(f) = result {
            let t = if f.usage { Tx::tr("commands.generic.usage", vec![Tx::tr(&f.key, f.args)]) } else { Tx::tr(&f.key, f.args) };
            self.chat_tx(ctx, &t.red());
        }
    }

    fn run_sandbox(&mut self, ctx: &Ctx, name: &str, args: &[String]) -> R<()> {
        match name {
            "help" => self.sb_help(ctx, args),
            "me" => {
                if args.is_empty() {
                    return Err(usage("commands.me.usage"));
                }
                let text = args.join(" ");
                self.chat_tx(ctx, &Tx::tr("chat.type.emote", vec![Tx::lit(self.local_name.clone()), Tx::lit(text)]));
                Ok(())
            }
            "say" => {
                if args.is_empty() || args[0].is_empty() {
                    return Err(usage("commands.say.usage"));
                }
                let text = args.join(" ");
                self.chat_tx(ctx, &Tx::tr("chat.type.announcement", vec![Tx::lit(self.local_name.clone()), Tx::lit(text)]));
                Ok(())
            }
            "tell" => {
                if args.len() < 2 {
                    return Err(usage("commands.message.usage"));
                }
                self.command_player(&args[0])?;
                Err(fail("commands.message.sameTarget", Vec::new()))
            }
            "seed" => {
                let seed = self.world.as_ref().and_then(|w| w.source.as_ref().map(|s| s.seed)).unwrap_or(0);
                self.chat_tx(ctx, &Tx::tr("commands.seed.success", vec![Tx::int(seed)]));
                Ok(())
            }
            "time" => {
                if args.len() > 1 {
                    if args[0] == "set" {
                        let t = match args[1].as_str() {
                            "day" => 0,
                            "night" => 12500,
                            s => {
                                let v = int(s)?;
                                if v < 0 {
                                    return Err(fail("commands.generic.num.tooSmall", vec![Tx::int(v as i64), Tx::int(0)]));
                                }
                                v
                            }
                        };
                        self.each_world(|w| w.day_time = t as i64);
                        self.success(ctx, 0, "commands.time.set", vec![Tx::int(t as i64)]);
                        return Ok(());
                    }
                    if args[0] == "add" {
                        let v = int(&args[1])?;
                        if v < 0 {
                            return Err(fail("commands.generic.num.tooSmall", vec![Tx::int(v as i64), Tx::int(0)]));
                        }
                        self.each_world(|w| w.day_time = w.day_time.wrapping_add(v as i64));
                        self.success(ctx, 0, "commands.time.added", vec![Tx::int(v as i64)]);
                        return Ok(());
                    }
                }
                Err(usage("commands.time.usage"))
            }
            "gamemode" | "defaultgamemode" => {
                if args.is_empty() {
                    return Err(usage(if name == "gamemode" { "commands.gamemode.usage" } else { "commands.defaultgamemode.usage" }));
                }
                let mode = match args[0].to_lowercase().as_str() {
                    "survival" | "s" => 0,
                    "creative" | "c" => 1,
                    "adventure" | "a" => 2,
                    _ => int_range(&args[0], 0, 2)?,
                };
                if name == "gamemode" && args.len() >= 2 {
                    self.command_player(&args[1])?;
                }
                if mode == 2 {
                    self.say("Not ported: adventure mode in the sandbox");
                    return Ok(());
                }
                if name == "gamemode" {
                    let creative = mode == 1;
                    if self.player.borrow().creative != creative {
                        self.toggle_game_mode();
                    }
                    if let Some(b) = self.body.as_mut() {
                        b.base.fall_distance = 0.0;
                    }
                    self.chat_line(ctx, &ctx.lang.translate("gameMode.changed"));
                } else {
                    let key = ["gameMode.survival", "gameMode.creative"][mode as usize];
                    self.success(ctx, 0, "commands.defaultgamemode.success", vec![Tx::key(key)]);
                }
                Ok(())
            }
            "difficulty" => {
                const NAMES: [&str; 4] = ["options.difficulty.peaceful", "options.difficulty.easy", "options.difficulty.normal", "options.difficulty.hard"];
                if args.is_empty() {
                    return Err(usage("commands.difficulty.usage"));
                }
                let a = args[0].to_lowercase();
                let d = match a.as_str() {
                    "peaceful" | "p" => 0,
                    "easy" | "e" => 1,
                    "normal" | "n" => 2,
                    "hard" | "h" => 3,
                    _ => int_range(&args[0], 0, 3)?,
                };
                self.each_world(|w| w.difficulty = d);
                self.success(ctx, 0, "commands.difficulty.success", vec![Tx::key(NAMES[d as usize])]);
                Ok(())
            }
            "weather" | "toggledownfall" => {
                if name == "toggledownfall" {
                    self.with_overworld(|w| {
                        w.weather.rain_time = 1;
                        w.weather.thundering = true;
                    });
                    self.success(ctx, 0, "commands.downfall.success", Vec::new());
                    return Ok(());
                }
                if !(1..=2).contains(&args.len()) {
                    return Err(usage("commands.weather.usage"));
                }
                let mut duration = (300 + self.math_random.next_int_bounded(600)).wrapping_mul(20);
                if args.len() >= 2 {
                    duration = int_range(&args[1], 1, 1_000_000)?.wrapping_mul(20);
                }
                let (rain, thunder, key) = match args[0].to_lowercase().as_str() {
                    "clear" => (false, false, "commands.weather.clear"),
                    "rain" => (true, false, "commands.weather.rain"),
                    "thunder" => (true, true, "commands.weather.thunder"),
                    _ => {
                        self.with_overworld(|w| {
                            w.weather.rain_time = duration;
                            w.weather.thunder_time = duration;
                        });
                        return Err(usage("commands.weather.usage"));
                    }
                };
                self.with_overworld(|w| {
                    w.weather.rain_time = duration;
                    w.weather.thunder_time = duration;
                    w.weather.raining = rain;
                    w.weather.thundering = thunder;
                });
                self.success(ctx, 0, key, Vec::new());
                Ok(())
            }
            "gamerule" => self.sb_gamerule(ctx, args),
            "kill" => {
                if let (Some(w), Some(b)) = (self.world.as_mut(), self.body.as_mut()) {
                    w.player_take_damage(b, mc_core::world::mining::PlayerDamage::OutOfWorld, f32::MAX);
                }
                self.chat_tx(ctx, &Tx::key("commands.kill.success"));
                Ok(())
            }
            "xp" => self.sb_xp(ctx, args),
            "tp" => self.sb_tp(ctx, args),
            "give" => self.sb_give(ctx, args),
            "effect" => self.sb_effect(ctx, args),
            "enchant" => self.sb_enchant(ctx, args),
            "clear" => self.sb_clear(ctx, args),
            "spawnpoint" => {
                if !args.is_empty() {
                    self.command_player(&args[0])?;
                }
                let pos = if args.len() == 4 {
                    let big = 30_000_000;
                    (int_range(&args[1], -big, big)?, int_range(&args[2], 0, 256)?, int_range(&args[3], -big, big)?)
                } else {
                    if args.len() > 1 {
                        return Err(usage("commands.spawnpoint.usage"));
                    }
                    let b = self.body.as_ref().ok_or_else(|| fail("commands.generic.exception", Vec::new()))?;
                    (math_helper::floor_d(b.base.x), math_helper::floor_d(b.base.y + 0.5), math_helper::floor_d(b.base.z))
                };
                if let Some(b) = self.body.as_mut() {
                    b.spawn_point = Some(pos);
                    b.respawn_forced = true;
                }
                self.success(ctx, 0, "commands.spawnpoint.success", vec![Tx::lit(self.local_name.clone()), Tx::int(pos.0 as i64), Tx::int(pos.1 as i64), Tx::int(pos.2 as i64)]);
                Ok(())
            }
            "testfor" => {
                if args.len() != 1 {
                    return Err(usage("commands.testfor.usage"));
                }
                Err(fail("commands.testfor.failed", Vec::new()))
            }
            _ => {
                self.chat_line(ctx, &format!("/{name} is not ported in the sandbox"));
                Ok(())
            }
        }
    }

    /// Runs `f` on every world (the slot's and the other dimensions').
    fn each_world(&mut self, f: impl Fn(&mut World)) {
        if let Some(w) = self.world.as_mut() {
            f(w);
        }
        for o in self.others.iter_mut() {
            f(o);
        }
    }

    /// Runs `f` on the overworld (`worlds[0]`).
    fn with_overworld(&mut self, f: impl FnOnce(&mut World)) {
        if let Some(w) = self.world.as_mut() {
            if w.dimension == 0 {
                return f(w);
            }
        }
        if let Some(o) = self.others.iter_mut().find(|o| o.dimension == 0) {
            f(o);
        }
    }

    fn sb_help(&mut self, ctx: &Ctx, args: &[String]) -> R<()> {
        let mut list: Vec<_> = COMMANDS.iter().filter(|c| c.2 == 0 || self.allow_commands).collect();
        list.sort_by(|a, b| a.0.cmp(b.0));
        let per = 7usize;
        let pages = (list.len() as i32 - 1) / per as i32;
        let page = if args.is_empty() {
            0
        } else {
            match int_range(&args[0], 1, pages + 1) {
                Ok(p) => p - 1,
                Err(_) => {
                    return match lookup(&args[0]) {
                        Some(c) => Err(usage(c.3)),
                        None => Err(fail("commands.generic.notFound", Vec::new())),
                    }
                }
            }
        };
        let last = ((page as usize + 1) * per).min(list.len());
        self.chat_tx(ctx, &Tx::tr("commands.help.header", vec![Tx::int(page as i64 + 1), Tx::int(pages as i64 + 1)]).color("dark_green"));
        for c in &list[(page as usize * per).min(last)..last] {
            self.chat_tx(ctx, &Tx::key(c.3));
        }
        if page == 0 {
            self.chat_tx(ctx, &Tx::key("commands.help.footer").color("green"));
        }
        Ok(())
    }

    fn sb_gamerule(&mut self, ctx: &Ctx, args: &[String]) -> R<()> {
        let Some(w) = self.world.as_ref() else { return Ok(()) };
        match args.len() {
            2 => {
                if w.game_rules.contains(&args[0]) {
                    let (n, v) = (args[0].clone(), args[1].clone());
                    self.each_world(|w| {
                        w.game_rules.set(&n, &v);
                        w.apply_game_rule(&n);
                    });
                    self.success(ctx, 0, "commands.gamerule.success", Vec::new());
                } else {
                    self.success(ctx, 0, "commands.gamerule.norule", vec![Tx::lit(args[0].clone())]);
                }
            }
            1 => {
                if w.game_rules.contains(&args[0]) {
                    let line = format!("{} = {}", args[0], w.game_rules.get(&args[0]));
                    self.chat_line(ctx, &line);
                } else {
                    self.success(ctx, 0, "commands.gamerule.norule", vec![Tx::lit(args[0].clone())]);
                }
            }
            0 => {
                let line = jv::list_args(&w.game_rules.all());
                self.chat_line(ctx, &line);
            }
            _ => return Err(usage("commands.gamerule.usage")),
        }
        Ok(())
    }

    fn sb_xp(&mut self, ctx: &Ctx, args: &[String]) -> R<()> {
        if args.is_empty() {
            return Err(usage("commands.xp.usage"));
        }
        let mut s = args[0].as_str();
        let levels = s.ends_with('l') || s.ends_with('L');
        if levels && s.len() > 1 {
            s = &s[..s.len() - 1];
        }
        let mut amount = int(s)?;
        let negative = amount < 0;
        if negative {
            amount = amount.wrapping_mul(-1);
        }
        if args.len() > 1 {
            self.command_player(&args[1])?;
        }
        let name = self.local_name.clone();
        if levels {
            let delta = if negative { amount.wrapping_neg() } else { amount };
            if let (Some(w), Some(b)) = (self.world.as_mut(), self.body.as_mut()) {
                w.player_add_levels(b, delta);
            }
            let key = if negative { "commands.xp.success.negative.levels" } else { "commands.xp.success.levels" };
            self.success(ctx, 0, key, vec![Tx::int(amount as i64), Tx::lit(name)]);
        } else {
            if negative {
                return Err(usage("commands.xp.failure.widthdrawXp"));
            }
            if let (Some(w), Some(b)) = (self.world.as_mut(), self.body.as_mut()) {
                w.player_increase_xp(b, amount);
            }
            self.success(ctx, 0, "commands.xp.success", vec![Tx::int(amount as i64), Tx::lit(name)]);
        }
        Ok(())
    }

    fn sb_tp(&mut self, ctx: &Ctx, args: &[String]) -> R<()> {
        if args.is_empty() {
            return Err(usage("commands.tp.usage"));
        }
        if args.len() == 2 || args.len() == 4 {
            self.command_player(&args[0])?;
        }
        if args.len() == 3 || args.len() == 4 {
            let Some(b) = self.body.as_ref() else { return Ok(()) };
            let (px, py, pz, yaw, pitch) = (b.base.x, b.base.shape.min_y, b.base.z, b.base.yaw, b.living.pitch);
            let mut k = args.len() - 3;
            let x = coordinate(px, &args[k], -30000000, 30000000)?;
            k += 1;
            let y = coordinate(py, &args[k], 0, 0)?;
            k += 1;
            let z = coordinate(pz, &args[k], -30000000, 30000000)?;
            if let Some(b) = self.body.as_mut() {
                survival::place(b, x, y, z, yaw, pitch);
                // `setPositionAndUpdate` / `setLocationAndAngles`: the player and the view are at the target at once (the camera is
                // what loads the chunks around it and what the body waits on: a body moved alone would stand over an empty
                // chunk that is never loaded, as the camera stays behind), no interpolation from where it was
                self.pos = (b.base.x, b.base.y, b.base.z);
                self.prev = self.pos;
            }
            let name = self.local_name.clone();
            self.success(
                ctx,
                0,
                "commands.tp.success.coordinates",
                vec![Tx::lit(name), Tx::lit(jv::double_to_string(x)), Tx::lit(jv::double_to_string(y)), Tx::lit(jv::double_to_string(z))],
            );
        } else {
            // tp to a player: the host itself
            let target = &args[args.len() - 1];
            self.command_player(target)?;
            let name = self.local_name.clone();
            self.success(ctx, 0, "commands.tp.success", vec![Tx::lit(name.clone()), Tx::lit(name)]);
        }
        Ok(())
    }

    fn sb_give(&mut self, ctx: &Ctx, args: &[String]) -> R<()> {
        if args.len() < 2 {
            return Err(usage("commands.give.usage"));
        }
        self.command_player(&args[0])?;
        let id = int_range(&args[1], 1, i32::MAX)?;
        if id >= 32000 {
            return Err(fail("commands.generic.exception", Vec::new()));
        }
        if mc_core::item::by_id(id).is_none() {
            return Err(fail("commands.give.notFound", vec![Tx::int(id as i64)]));
        }
        let count = if args.len() >= 3 { int_range(&args[2], 1, 64)? } else { 1 };
        let damage = if args.len() >= 4 { int(&args[3])? } else { 0 };
        let stack = ItemStack::new(id, count, damage);
        let item = mc_server::item_names::display_name(id, stack.metadata);
        self.player.borrow_mut().drops.push(stack);
        self.success(ctx, 0, "commands.give.success", vec![Tx::lit(item), Tx::int(id as i64), Tx::int(count as i64), Tx::lit(self.local_name.clone())]);
        Ok(())
    }

    fn sb_effect(&mut self, ctx: &Ctx, args: &[String]) -> R<()> {
        if args.len() < 2 {
            return Err(usage("commands.effect.usage"));
        }
        self.command_player(&args[0])?;
        let name = self.local_name.clone();
        let (Some(w), Some(b)) = (self.world.as_mut(), self.body.as_mut()) else { return Ok(()) };
        if args[1] == "clear" {
            if b.living.effects.is_empty() {
                return Err(fail("commands.effect.failure.notActive.all", vec![Tx::lit(name)]));
            }
            w.player_clear_effects(b);
            self.success(ctx, 0, "commands.effect.success.removed.all", vec![Tx::lit(name)]);
            return Ok(());
        }
        let id = int_range(&args[1], 1, i32::MAX)?;
        let Some(key) = pl::effect_key(id) else { return Err(fail("commands.effect.notFound", vec![Tx::int(id as i64)])) };
        let (mut duration, mut seconds, mut amp) = (600, 30, 0);
        if args.len() >= 3 {
            seconds = int_range(&args[2], 0, 1_000_000)?;
            duration = if pl::effect_is_instant(id) { seconds } else { seconds.wrapping_mul(20) };
        } else if pl::effect_is_instant(id) {
            duration = 1;
        }
        if args.len() >= 4 {
            amp = int_range(&args[3], 0, 255)?;
        }
        if seconds == 0 {
            if !b.living.has_effect(id) {
                return Err(fail("commands.effect.failure.notActive", vec![Tx::key(key), Tx::lit(name)]));
            }
            w.player_remove_effect(b, id);
            self.success(ctx, 0, "commands.effect.success.removed", vec![Tx::key(key), Tx::lit(name)]);
        } else {
            w.player_add_effect(b, mc_core::entity::EffectInstance::new(id, duration, amp));
            self.success(ctx, 0, "commands.effect.success", vec![Tx::key(key), Tx::int(id as i64), Tx::int(amp as i64), Tx::lit(name), Tx::int(seconds as i64)]);
        }
        Ok(())
    }

    fn sb_enchant(&mut self, ctx: &Ctx, args: &[String]) -> R<()> {
        if args.len() < 2 {
            return Err(usage("commands.enchant.usage"));
        }
        self.command_player(&args[0])?;
        let id = int_range(&args[1], 0, 255)?;
        let held = self.player.borrow().selected_stack().cloned();
        let Some(stack) = held else { return Err(fail("commands.enchant.noItem", Vec::new())) };
        if pl::enchantment_name(id).is_none() {
            return Err(fail("commands.enchant.notFound", vec![Tx::int(id as i64)]));
        }
        if !pl::enchantment_can_enchant(id, &stack) {
            return Err(fail("commands.enchant.cantEnchant", Vec::new()));
        }
        let level = if args.len() >= 3 { int_range(&args[2], mc_core::enchant::min_level(id), mc_core::enchant::max_level(id))? } else { 1 };
        if let Some(mc_core::nbt::Nbt::List(list)) = stack.nbt.as_ref().and_then(|t| t.get("ench")) {
            for e in list.elements.iter() {
                if let mc_core::nbt::Nbt::Compound(c) = e {
                    let short = |k: &str| match c.get(k) {
                        Some(mc_core::nbt::Nbt::Short(v)) => *v as i32,
                        _ => 0,
                    };
                    let other = short("id");
                    if pl::enchantment_name(other).is_some() && !pl::enchantment_compatible(id, other) {
                        return Err(fail(
                            "commands.enchant.cantCombine",
                            vec![Tx::lit(pl::enchantment_level_name(id, level)), Tx::lit(pl::enchantment_level_name(other, short("lvl")))],
                        ));
                    }
                }
            }
        }
        {
            let mut p = self.player.borrow_mut();
            let sel = p.selected;
            if let Some(st) = p.inv.items[sel].as_mut() {
                mc_core::enchant::add_enchantment(st, id, level);
            }
        }
        self.success(ctx, 0, "commands.enchant.success", Vec::new());
        Ok(())
    }

    fn sb_clear(&mut self, ctx: &Ctx, args: &[String]) -> R<()> {
        if !args.is_empty() {
            self.command_player(&args[0])?;
        }
        let item = if args.len() >= 2 { int_range(&args[1], 1, i32::MAX)? } else { -1 };
        let metadata = if args.len() >= 3 { int_range(&args[2], 0, i32::MAX)? } else { -1 };
        let removed = pl::remove_all(&mut self.player.borrow_mut().inv, item, metadata);
        if removed == 0 {
            return Err(fail("commands.clear.failure", vec![Tx::lit(self.local_name.clone())]));
        }
        self.success(ctx, 0, "commands.clear.success", vec![Tx::lit(self.local_name.clone()), Tx::int(removed as i64)]);
        Ok(())
    }
}
