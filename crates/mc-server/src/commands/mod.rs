//! The vanilla commands (D208): `CommandRegistry.run` and `CommandManager.sendSuccess`, `AbstractCommand`'s parsers, `TargetSelector`
//! and the commands of `net.minecraft.server.command` and its `dedicated` / `integrated` packages. One implementation serves
//! the chat packet (3), the console queue (`DedicatedServer.queueCommand`) and the tab-completion packet (203).
//!
//! `debug` answers as vanilla does; its report file has no profile dump (the server has no profiler sections): see NOT_PORTED.

pub mod admin;
mod art;
mod basic;
mod dmd;
mod modern;
pub mod names;
pub mod snbt;
mod worldgen;
pub mod jv;
pub mod player;
mod scoreboard;
mod selector;
mod spread;
mod suggest;
mod summon;
pub mod text;
pub mod village;

use crate::Net;
use mc_core::world::World;
use mc_jvm::{JString, JavaHashMap};
pub use text::{Lang, Tx};

/// Who runs a command: the server console, or the player on a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Console,
    Player(u32),
    /// A command block (`CommandBlockBlockEntity`): the one in [`Net::block_source`].
    Block,
    /// The remote console (`Console.INSTANCE`, named "Rcon"): what it is told is the reply to the RCON command ([`Net::run_rcon_command`]).
    Rcon,
}

/// The command block that runs a command: its dimension, position and name (`getCommandSourceName()`, "@" or the custom name).
#[derive(Clone, Debug)]
pub struct BlockSource {
    pub dim: i32,
    pub pos: (i32, i32, i32),
    pub name: String,
    /// The game rule `commandBlockOutput` as it is now.
    pub output: bool,
}

/// What went wrong in a command.
#[derive(Debug)]
pub enum ErrKind {
    /// `IncorrectUsageException`: the reply wraps the usage in `commands.generic.usage`.
    Usage,
    /// Any other `CommandException` (`InvalidNumberException`, `PlayerNotFoundException`, ...): the reply is the message.
    Command,
    /// An unexpected Java exception (`NullPointerException`, ...): `commands.generic.exception`.
    Throwable(String),
}

#[derive(Debug)]
pub struct CmdErr {
    pub kind: ErrKind,
    pub key: String,
    pub args: Vec<Tx>,
}

pub type R<T> = Result<T, CmdErr>;

impl CmdErr {
    /// `new IncorrectUsageException(key)`.
    pub fn usage(key: &str) -> Self {
        Self { kind: ErrKind::Usage, key: key.to_string(), args: Vec::new() }
    }

    /// `new CommandException(key, args...)` (and its subclasses, which differ only in their default key).
    pub fn cmd(key: &str, args: Vec<Tx>) -> Self {
        Self { kind: ErrKind::Command, key: key.to_string(), args }
    }

    /// `new PlayerNotFoundException()`.
    pub fn no_player() -> Self {
        Self::cmd("commands.generic.player.notFound", Vec::new())
    }

    /// A Java exception the command did not expect.
    pub fn throwable(what: &str) -> Self {
        Self { kind: ErrKind::Throwable(what.to_string()), key: String::new(), args: Vec::new() }
    }

    fn text(&self) -> Tx {
        Tx::tr(&self.key, self.args.clone())
    }
}

/// A registered command: its name, aliases, `getRequiredPermissionLevel()` and `getUsage()`.
pub struct CmdDef {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub level: i32,
    pub usage: &'static str,
}

/// The commands in the order `CommandManager` registers them (dedicated server; `publish` for an integrated one).
const COMMANDS: &[CmdDef] = &[
    CmdDef { name: "time", aliases: &[], level: 2, usage: "commands.time.usage" },
    CmdDef { name: "gamemode", aliases: &[], level: 2, usage: "commands.gamemode.usage" },
    CmdDef { name: "difficulty", aliases: &[], level: 2, usage: "commands.difficulty.usage" },
    CmdDef { name: "defaultgamemode", aliases: &[], level: 2, usage: "commands.defaultgamemode.usage" },
    CmdDef { name: "kill", aliases: &[], level: 0, usage: "commands.kill.usage" },
    CmdDef { name: "toggledownfall", aliases: &[], level: 2, usage: "commands.downfall.usage" },
    CmdDef { name: "weather", aliases: &[], level: 2, usage: "commands.weather.usage" },
    CmdDef { name: "xp", aliases: &[], level: 2, usage: "commands.xp.usage" },
    CmdDef { name: "tp", aliases: &[], level: 2, usage: "commands.tp.usage" },
    CmdDef { name: "give", aliases: &[], level: 2, usage: "commands.give.usage" },
    CmdDef { name: "effect", aliases: &[], level: 2, usage: "commands.effect.usage" },
    CmdDef { name: "enchant", aliases: &[], level: 2, usage: "commands.enchant.usage" },
    CmdDef { name: "me", aliases: &[], level: 0, usage: "commands.me.usage" },
    CmdDef { name: "seed", aliases: &[], level: 2, usage: "commands.seed.usage" },
    CmdDef { name: "help", aliases: &["?"], level: 0, usage: "commands.help.usage" },
    CmdDef { name: "debug", aliases: &[], level: 3, usage: "commands.debug.usage" },
    CmdDef { name: "tell", aliases: &["w", "msg"], level: 0, usage: "commands.message.usage" },
    CmdDef { name: "say", aliases: &[], level: 1, usage: "commands.say.usage" },
    CmdDef { name: "spawnpoint", aliases: &[], level: 2, usage: "commands.spawnpoint.usage" },
    CmdDef { name: "gamerule", aliases: &[], level: 2, usage: "commands.gamerule.usage" },
    CmdDef { name: "clear", aliases: &[], level: 2, usage: "commands.clear.usage" },
    CmdDef { name: "testfor", aliases: &[], level: 2, usage: "commands.testfor.usage" },
    CmdDef { name: "spreadplayers", aliases: &[], level: 2, usage: "commands.spreadplayers.usage" },
    CmdDef { name: "playsound", aliases: &[], level: 2, usage: "commands.playsound.usage" },
    CmdDef { name: "scoreboard", aliases: &[], level: 2, usage: "commands.scoreboard.usage" },
    // dedicated servers
    CmdDef { name: "op", aliases: &[], level: 3, usage: "commands.op.usage" },
    CmdDef { name: "deop", aliases: &[], level: 3, usage: "commands.deop.usage" },
    CmdDef { name: "stop", aliases: &[], level: 4, usage: "commands.stop.usage" },
    CmdDef { name: "save-all", aliases: &[], level: 4, usage: "commands.save.usage" },
    CmdDef { name: "save-off", aliases: &[], level: 4, usage: "commands.save-off.usage" },
    CmdDef { name: "save-on", aliases: &[], level: 4, usage: "commands.save-on.usage" },
    CmdDef { name: "ban-ip", aliases: &[], level: 3, usage: "commands.banip.usage" },
    CmdDef { name: "pardon-ip", aliases: &[], level: 3, usage: "commands.unbanip.usage" },
    CmdDef { name: "ban", aliases: &[], level: 3, usage: "commands.ban.usage" },
    CmdDef { name: "banlist", aliases: &[], level: 3, usage: "commands.banlist.usage" },
    CmdDef { name: "pardon", aliases: &[], level: 3, usage: "commands.unban.usage" },
    CmdDef { name: "kick", aliases: &[], level: 3, usage: "commands.kick.usage" },
    CmdDef { name: "list", aliases: &[], level: 0, usage: "commands.players.usage" },
    CmdDef { name: "whitelist", aliases: &[], level: 3, usage: "commands.whitelist.usage" },
    CmdDef { name: "setidletimeout", aliases: &[], level: 3, usage: "commands.setidletimeout.usage" },
    // integrated servers
    CmdDef { name: "publish", aliases: &[], level: 4, usage: "commands.publish.usage" },
];

/// The extensions (PT3; not in 1.6.4): dispatched like the others, but not listed by `/help` nor completed, so the vanilla output of
/// those stays the same.
const EXTENSION_COMMANDS: &[CmdDef] = &[
    CmdDef { name: "setworldspawn", aliases: &[], level: 2, usage: "commands.setworldspawn.usage" },
    // DMD-3 (Dynamic Mob Difficulty): operators only; answers that it is off when the extension is
    CmdDef { name: "mobdifficulty", aliases: &[], level: 3, usage: "commands.mobdifficulty.usage" },
    // ART-MANAGE (Custom Art): the art store's operator commands; answers that Custom Art is off when it is
    CmdDef { name: "art", aliases: &[], level: 3, usage: "commands.art.usage" },
    // WG-UPG (the worldgen extension): upgrade an existing world to the deep & tall range; answers that it is off when the extension is
    CmdDef { name: "worldgen", aliases: &[], level: 4, usage: "commands.worldgen.usage" },
    // ST-5 (content packs): a mob of an entity variant of the world's packs
    CmdDef { name: "summon", aliases: &[], level: 2, usage: "commands.summon.usage" },
    // COMMANDS (the `modern_commands` extension): unknown unless the switch is on
    CmdDef { name: "locate", aliases: &[], level: 2, usage: "commands.locate.usage" },
    CmdDef { name: "setblock", aliases: &[], level: 2, usage: "commands.setblock.usage" },
    CmdDef { name: "fill", aliases: &[], level: 2, usage: "commands.fill.usage" },
    CmdDef { name: "clone", aliases: &[], level: 2, usage: "commands.clone.usage" },
    // VOX debug commands (the `villager-overhaul` extension): operators only (level 2, like /time); answers that the overhaul is off when it is
    CmdDef { name: "village", aliases: &[], level: 2, usage: "commands.village.usage" },
];

/// `CommandRegistry.commandsByName` (a `HashMap`: its iteration order is the tab-completion order of command names).
pub struct Registry {
    by_name: JavaHashMap<usize>,
    /// The indices into [`COMMANDS`] of the registered commands.
    all: Vec<usize>,
}

impl Registry {
    /// `new CommandManager()` for a dedicated (or integrated) server.
    pub fn new(dedicated: bool) -> Self {
        let mut by_name: JavaHashMap<usize> = JavaHashMap::new();
        let mut all = Vec::new();
        for (i, c) in COMMANDS.iter().enumerate() {
            let is_dedicated_only = (25..COMMANDS.len() - 1).contains(&i);
            let is_integrated_only = i == COMMANDS.len() - 1;
            if (is_dedicated_only && !dedicated) || (is_integrated_only && dedicated) {
                continue;
            }
            // CommandRegistry.register: the name, then each alias unless an other command's own name has it
            by_name.insert(JString::from(c.name), i);
            all.push(i);
            for a in c.aliases {
                let key = JString::from(*a);
                let existing = by_name.get(&key).copied();
                if existing.is_none_or(|e| COMMANDS[e].name != *a) {
                    by_name.insert(key, i);
                }
            }
        }
        Self { by_name, all }
    }

    /// The keys of `commandsByName` (every name and alias), in `HashMap` order.
    pub fn names(&self) -> Vec<String> {
        self.by_name.keys().map(|k| k.to_string_lossy()).collect()
    }

    /// The 1.6.4 commands only (an extension command is [`Net::find_command`]'s, and only while its extension is on).
    pub fn get(&self, name: &str) -> Option<&'static CmdDef> {
        self.by_name.get(&JString::from(name)).map(|&i| &COMMANDS[i])
    }
}

impl Net {
    /// Whether the extension that owns the extension command `name` is on (an off extension's command does not exist: `CommandRegistry.run` answers
    /// `commands.generic.notFound`, `/help` and tab completion do not know it).
    pub(crate) fn extension_command_on(&self, name: &str) -> bool {
        match name {
            // (`/setworldspawn` is one of the modern commands, from 1.7 on)
            "setworldspawn" | "locate" | "setblock" | "fill" | "clone" => self.modern_commands,
            // (the modern `/summon <entity>`, or the content packs' `/summon <pack:name>`)
            "summon" => self.modern_commands || self.content_packs,
            "mobdifficulty" => self.dmd_config.is_some(),
            "art" => self.art.enabled(),
            "worldgen" => self.worldgen_dir.is_some(),
            "village" => self.villager_overhaul,
            _ => false,
        }
    }

    /// `commandsByName.get(name)`: a 1.6.4 command, or an extension command whose extension is on.
    pub(crate) fn find_command(&mut self, name: &str) -> Option<&'static CmdDef> {
        if let Some(d) = self.registry().get(name) {
            return Some(d);
        }
        EXTENSION_COMMANDS.iter().find(|c| c.name == name).filter(|c| self.extension_command_on(c.name))
    }

    pub(crate) fn registry(&mut self) -> &Registry {
        let dedicated = self.dedicated;
        self.registry.get_or_insert_with(|| Box::new(Registry::new(dedicated)))
    }

    // ---- who is running the command

    /// `getCommandSourceName()`.
    pub fn source_name(&self, src: &Source) -> String {
        match src {
            Source::Console => "Server".to_string(),
            Source::Rcon => "Rcon".to_string(),
            Source::Player(conn) => self.players.iter().find(|p| p.conn == *conn).map(|p| p.name.clone()).unwrap_or_default(),
            Source::Block => self.block_source.as_ref().expect("a command block runs").name.clone(),
        }
    }

    /// The index of the player a source is (None for the console).
    pub fn source_index(&self, src: &Source) -> Option<usize> {
        match src {
            Source::Console | Source::Block | Source::Rcon => None,
            Source::Player(conn) => self.players.iter().position(|p| p.conn == *conn),
        }
    }

    /// `PlayerManager.isOp(name)`.
    pub fn is_op(&self, name: &str) -> bool {
        let n = jv::trim(name).to_lowercase();
        self.ops.contains_key(&JString::from(n.as_str()))
            || (self.singleplayer && self.cheats && self.single_user.eq_ignore_ascii_case(name))
            || self.allow_commands
    }

    /// `CommandSource.canUseCommand(level, command)`.
    pub fn source_can_use(&self, src: &Source, level: i32, command: &str) -> bool {
        match src {
            // MinecraftServer.canUseCommand (Console.canUseCommand is true too)
            Source::Console | Source::Rcon => true,
            // CommandBlockBlockEntity.canUseCommand: `permissionLevel <= 2`, whatever the command
            Source::Block => level <= 2,
            Source::Player(conn) => {
                let Some(p) = self.players.iter().find(|p| p.conn == *conn) else { return false };
                // ServerPlayerEntity.canUseCommand
                if command == "seed" && !self.dedicated {
                    true
                } else if !matches!(command, "tell" | "help" | "me") {
                    self.is_op(&p.name) && self.op_level >= level
                } else {
                    true
                }
            }
        }
    }

    /// `Command.canUse(source)`.
    fn command_can_use(&self, src: &Source, c: &CmdDef) -> bool {
        // SeedCommand: `isSingleplayer() || super.canUse`
        if c.name == "seed" && self.singleplayer {
            return true;
        }
        self.source_can_use(src, c.level, c.name)
    }

    /// `getCommandSourceBlockPos()`: the console is at the origin; a player at its feet block (the eye side: `y + 0.5`).
    pub(crate) fn source_block_pos(&self, world: &World, src: &Source) -> (i32, i32, i32) {
        match self.source_index(src) {
            None if *src == Source::Block => self.block_source.as_ref().expect("a command block runs").pos,
            None => (0, 0, 0),
            Some(i) => self.player_block_pos(world, i),
        }
    }

    /// `ServerPlayerEntity.getCommandSourceBlockPos()`.
    pub(crate) fn player_block_pos(&self, world: &World, idx: usize) -> (i32, i32, i32) {
        let p = self.player_ref(world, idx);
        (mc_core::math_helper::floor_d(p.base.x), mc_core::math_helper::floor_d(p.base.y + 0.5), mc_core::math_helper::floor_d(p.base.z))
    }

    /// `getCommandSourceWorld()`'s dimension.
    pub(crate) fn source_dimension(&self, src: &Source) -> i32 {
        match self.source_index(src) {
            None if *src == Source::Block => self.block_source.as_ref().expect("a command block runs").dim,
            None => 0,
            Some(i) => self.players[i].dim,
        }
    }

    /// The entity of player `idx`, in whichever dimension it is.
    pub(crate) fn player_ref<'a>(&'a self, world: &'a World, idx: usize) -> &'a mc_core::entity::PlayerEntity {
        let sp = &self.players[idx];
        let w = if sp.dim == world.dimension {
            world
        } else {
            &self.others.iter().find(|o| o.world.dimension == sp.dim).expect("the player's dimension").world
        };
        match w.entity_map.get(&sp.eid) {
            Some(mc_core::entity::Entity::Player(p)) => p,
            _ => panic!("the player entity of {}", sp.name),
        }
    }

    /// Runs `f` with dimension `dim` in the world slot (the dimension that was there afterwards).
    pub(crate) fn in_dim<T>(&mut self, world: &mut World, dim: i32, f: impl FnOnce(&mut Net, &mut World) -> T) -> T {
        let orig = world.dimension;
        self.enter_dim(world, dim);
        let r = f(self, world);
        self.enter_dim(world, orig);
        r
    }

    /// `getPlayerManager().get(name)`: the player with that name, ignoring case.
    pub(crate) fn find_player(&self, name: &str) -> Option<usize> {
        self.players.iter().position(|p| p.name.eq_ignore_ascii_case(name))
    }

    // ---- replies

    /// `source.sendMessage(text)`: the player gets a chat packet, the console a log line.
    pub fn source_message(&mut self, src: &Source, t: &Tx) {
        match src {
            Source::Console => self.console_log(t),
            // Console.sendMessage: the text is appended (`message.toString()`), it is not logged
            Source::Rcon => self.rcon_text.get_or_insert_with(String::new).push_str(&t.render(&self.lang)),
            // CommandBlockBlockEntity.sendMessage: nothing
            Source::Block => {}
            Source::Player(_) => {
                if let Some(i) = self.source_index(src) {
                    self.player_message(i, t);
                }
            }
        }
    }

    /// `ServerPlayerEntity.sendMessage(text)`: a system chat message.
    pub fn player_message(&mut self, idx: usize, t: &Tx) {
        let tick = self.ticks;
        let msg = mc_net::packets_gen::ChatMessage { message: mc_net::JString::from(t.to_json().as_str()), system: true };
        self.send_chat(idx, tick, &msg);
    }

    /// `MinecraftServer.sendMessage(text)`: the console.
    pub fn console_log(&mut self, t: &Tx) {
        let line = t.render(&self.lang);
        // (the log keeps the message's own text; a color or the italic flag are not part of `toString()`)
        crate::slog!("{line}");
        self.console_lines.push(line);
    }

    /// `PlayerManager.sendMessage(text, system)`: the console, then everyone.
    pub fn broadcast_message(&mut self, t: &Tx) {
        self.console_log(t);
        let tick = self.ticks;
        let msg = mc_net::packets_gen::ChatMessage { message: mc_net::JString::from(t.to_json().as_str()), system: true };
        self.broadcast_chat(tick, &msg);
    }

    /// `CommandManager.sendSuccess(source, flags, feedback, args)`: the other operators are told (`chat.type.admin`), the
    /// console logs it when the sender is not the console, and the sender gets the feedback unless `flags & 1`.
    pub fn send_success(&mut self, src: &Source, flags: i32, key: &str, args: Vec<Tx>) {
        let feedback = Tx::tr(key, args);
        let admin = Tx::tr("chat.type.admin", vec![Tx::lit(self.source_name(src)), feedback.clone()]).color("gray").italic();
        let me = self.source_index(src);
        // (a command block tells the operators only with the game rule commandBlockOutput: `output`, kept current by /gamerule)
        let tell_ops = *src != Source::Block || self.block_source.as_ref().is_some_and(|b| b.output);
        for i in 0..self.players.len() {
            if tell_ops && Some(i) != me && self.is_op(&self.players[i].name.clone()) {
                self.player_message(i, &admin);
            }
        }
        if *src != Source::Console {
            self.console_log(&admin);
        }
        if flags & 1 != 1 {
            self.source_message(src, &feedback);
        }
    }

    /// `MinecraftServer.runRconCommand(command)`: `Console.INSTANCE` is emptied, the command runs as the `Rcon` source, and the
    /// text it was told is the reply.
    pub fn run_rcon_command(&mut self, world: &mut World, command: &str) -> String {
        self.rcon_text = Some(String::new());
        self.run_command(world, &Source::Rcon, command);
        self.rcon_text.take().unwrap_or_default()
    }

    // ---- CommandRegistry.run

    /// `CommandRegistry.run(source, command)`: returns the number of times the command ran.
    pub fn run_command(&mut self, world: &mut World, src: &Source, command: &str) -> i32 {
        let mut line = jv::trim(command);
        if let Some(rest) = line.strip_prefix('/') {
            line = rest;
        }
        let parts = jv::split_space(line);
        let name = parts[0].clone();
        let mut args: Vec<String> = parts[1..].to_vec();
        let def = self.find_command(&name);
        // COMMANDS (`modern_commands`): `/effect give|clear <target> ...` is the vanilla form with the word dropped
        if self.modern_commands && name == "effect" && args.len() >= 2 && args[0] == "give" {
            args.remove(0);
        } else if self.modern_commands && name == "effect" && args.len() >= 2 && args[0] == "clear" && args[1] != "clear" {
            let target = args[1].clone();
            args = match args.get(2) {
                Some(effect) => vec![target, effect.clone(), "0".to_string()],
                None => vec![target, "clear".to_string()],
            };
        }
        let sel_index = match def {
            Some(d) => (0..args.len()).find(|&i| Self::has_selector_at(d.name, &args, i) && selector::matches_multiple(&args[i])),
            None => None,
        };
        let mut ran = 0;
        let result: R<()> = (|| {
            let Some(d) = def else { return Err(CmdErr::cmd("commands.generic.notFound", Vec::new())) };
            // ART-MANAGE M3: `/art mine` is every player's own (the rest of `art` is for operators)
            let own_art = d.name == "art" && args.len() == 1 && args[0].eq_ignore_ascii_case("mine") && matches!(src, Source::Player(_));
            if !own_art && !self.command_can_use(src, d) {
                self.source_message(src, &Tx::key("commands.generic.permission").red());
                return Ok(());
            }
            if let Some(si) = sel_index {
                // (`null` (`@f`) is a NullPointerException in the `for` loop)
                let Some(targets) = self.select(world, src, &args[si])? else { return Err(CmdErr::throwable("NullPointerException")) };
                let original = args[si].clone();
                for t in targets {
                    // (the player's name: a player removed by an earlier run is not there any more)
                    let Some(sp) = self.players.get(t) else { continue };
                    args[si] = sp.name.clone();
                    match self.exec(world, src, d.name, &args) {
                        Ok(()) => ran += 1,
                        // (every CommandException, incorrect usage too, is shown by itself)
                        Err(e) if !matches!(e.kind, ErrKind::Throwable(_)) => {
                            let t = e.text().red();
                            self.source_message(src, &t);
                        }
                        Err(e) => return Err(e),
                    }
                }
                args[si] = original;
            } else {
                self.exec(world, src, d.name, &args)?;
                ran += 1;
            }
            Ok(())
        })();
        if let Err(e) = result {
            match e.kind {
                ErrKind::Usage => self.source_message(src, &Tx::tr("commands.generic.usage", vec![e.text()]).red()),
                ErrKind::Command => {
                    let t = e.text().red();
                    self.source_message(src, &t);
                }
                ErrKind::Throwable(ref what) => {
                    crate::slog!("command exception: {what}");
                    self.source_message(src, &Tx::key("commands.generic.exception").red());
                }
            }
        }
        ran
    }

    /// `CommandBlockBlockEntity.run(world)` on the server (the block's tick): with command blocks enabled
    /// (`areCommandBlocksEnabled`) `CommandHandler.run(this, command)`, else 0. The world is the block's own (the dimension in
    /// the slot). What the command made the world say goes out at once, as in vanilla (the entity events are drained).
    pub(crate) fn command_block_run_impl(&mut self, world: &mut World, x: i32, y: i32, z: i32) -> i32 {
        if !self.command_blocks {
            return 0;
        }
        let (command, name) = match world.get_block_entity(x, y, z) {
            Some(mc_core::block_entity::BlockEntity::Command { command, name, .. }) => (command.to_string_lossy(), name.to_string_lossy()),
            other => panic!("ClassCastException: not a command block ({other:?})"),
        };
        let output = self.overworld_rules(world).get_bool("commandBlockOutput");
        let outer = self.block_source.replace(BlockSource { dim: world.dimension, pos: (x, y, z), name, output });
        let ran = self.run_command(world, &Source::Block, &command);
        self.block_source = outer;
        self.drain_entity_events(world);
        ran
    }

    /// `Command.hasTargetSelectorAt(args, index)`.
    fn has_selector_at(name: &str, args: &[String], index: usize) -> bool {
        match name {
            "gamemode" | "xp" | "playsound" => index == 1,
            "tp" | "give" | "effect" | "enchant" | "tell" | "spawnpoint" | "clear" | "testfor" => index == 0,
            "scoreboard" => match args.first().map(|a| a.to_lowercase()) {
                Some(a) if a == "players" => index == 2,
                Some(a) if a == "teams" => index == 2 || index == 3,
                _ => false,
            },
            _ => false,
        }
    }

    /// One run of a command with its arguments (`Command.run`).
    fn exec(&mut self, world: &mut World, src: &Source, name: &str, args: &[String]) -> R<()> {
        match name {
            "time" => self.cmd_time(world, src, args),
            "gamemode" => self.cmd_gamemode(world, src, args),
            "difficulty" => self.cmd_difficulty(world, src, args),
            "defaultgamemode" => self.cmd_defaultgamemode(world, src, args),
            "kill" if self.modern_commands && !args.is_empty() => self.cmd_kill_modern(world, src, args),
            "kill" => self.cmd_kill(world, src),
            "toggledownfall" => self.cmd_toggledownfall(world, src),
            "weather" => self.cmd_weather(world, src, args),
            "xp" => self.cmd_xp(world, src, args),
            "tp" => self.cmd_tp(world, src, args),
            "give" => self.cmd_give(world, src, args),
            "effect" => self.cmd_effect(world, src, args),
            "enchant" => self.cmd_enchant(world, src, args),
            "me" => self.cmd_me(world, src, args),
            "seed" => self.cmd_seed(world, src),
            "help" => self.cmd_help(world, src, args),
            "tell" => self.cmd_tell(world, src, args),
            "say" => self.cmd_say(world, src, args),
            "spawnpoint" => self.cmd_spawnpoint(world, src, args),
            "setworldspawn" => self.cmd_setworldspawn(world, src, args),
            "mobdifficulty" => self.cmd_mobdifficulty(world, src, args),
            "art" => self.cmd_art(world, src, args),
            "village" => self.cmd_village(world, src, args),
            "worldgen" => self.cmd_worldgen(world, src, args),
            "summon" => self.cmd_summon(world, src, args),
            "locate" => self.cmd_locate(world, src, args),
            "setblock" => self.cmd_setblock(world, src, args),
            "fill" => self.cmd_fill(world, src, args),
            "clone" => self.cmd_clone(world, src, args),
            "gamerule" => self.cmd_gamerule(world, src, args),
            "clear" => self.cmd_clear(world, src, args),
            "testfor" => self.cmd_testfor(world, src, args),
            "playsound" => self.cmd_playsound(world, src, args),
            "op" => self.cmd_op(src, args),
            "deop" => self.cmd_deop(src, args),
            "stop" => self.cmd_stop(src),
            "save-all" => self.cmd_save_all(world, src, args),
            "save-off" => self.cmd_save_off(world, src),
            "save-on" => self.cmd_save_on(world, src),
            "kick" => self.cmd_kick(world, src, args),
            "list" => self.cmd_list(src),
            "setidletimeout" => self.cmd_setidletimeout(src, args),
            "ban" => self.cmd_ban(world, src, args),
            "ban-ip" => self.cmd_ban_ip(world, src, args),
            "pardon" => self.cmd_pardon(src, args),
            "pardon-ip" => self.cmd_pardon_ip(src, args),
            "banlist" => self.cmd_banlist(src, args),
            "whitelist" => self.cmd_whitelist(src, args),
            "scoreboard" => self.cmd_scoreboard(world, src, args),
            "spreadplayers" => self.cmd_spreadplayers(world, src, args),
            "publish" => self.cmd_publish(src),
            "debug" => self.cmd_debug(src, args),
            // (NP4, unreachable: `run_command` looks the name up in the registry, whose 41 names are the arms above)
            other => panic!("the command {other} is not ported"),
        }
    }

    // ---- the parsers of AbstractCommand

    /// `parseInt(source, s)`.
    pub(crate) fn parse_int(s: &str) -> R<i32> {
        jv::parse_int(s).ok_or_else(|| CmdErr::cmd("commands.generic.num.invalid", vec![Tx::lit(s)]))
    }

    /// `parseInt(source, s, min)`.
    pub(crate) fn parse_int_min(s: &str, min: i32) -> R<i32> {
        Self::parse_int_range(s, min, i32::MAX)
    }

    /// `parseInt(source, s, min, max)`.
    pub(crate) fn parse_int_range(s: &str, min: i32, max: i32) -> R<i32> {
        let v = Self::parse_int(s)?;
        if v < min {
            Err(CmdErr::cmd("commands.generic.num.tooSmall", vec![Tx::int(v as i64), Tx::int(min as i64)]))
        } else if v > max {
            Err(CmdErr::cmd("commands.generic.num.tooBig", vec![Tx::int(v as i64), Tx::int(max as i64)]))
        } else {
            Ok(v)
        }
    }

    /// `parseDouble(source, s)`.
    pub(crate) fn parse_double(s: &str) -> R<f64> {
        jv::parse_double(s).ok_or_else(|| CmdErr::cmd("commands.generic.double.invalid", vec![Tx::lit(s)]))
    }

    /// `parseDouble(source, s, min, max)`.
    pub(crate) fn parse_double_range(s: &str, min: f64, max: f64) -> R<f64> {
        let v = Self::parse_double(s)?;
        if v < min {
            Err(CmdErr::cmd("commands.generic.double.tooSmall", vec![Tx::lit(jv::double_to_string(v)), Tx::lit(jv::double_to_string(min))]))
        } else if v > max {
            Err(CmdErr::cmd("commands.generic.double.tooBig", vec![Tx::lit(jv::double_to_string(v)), Tx::lit(jv::double_to_string(max))]))
        } else {
            Ok(v)
        }
    }

    /// `parseCoordinate(source, c, s, min, max)` (`~` is relative to `c`; a plain number without a decimal point is the middle
    /// of its block; `min == max == 0` turns the range check off).
    pub(crate) fn parse_coordinate(c: f64, s: &str, min: i32, max: i32) -> R<f64> {
        let relative = s.starts_with('~');
        if relative && c.is_nan() {
            return Err(CmdErr::cmd("commands.generic.num.invalid", vec![Tx::lit(jv::double_to_string(c))]));
        }
        let mut v = if relative { c } else { 0.0 };
        if !relative || s.len() > 1 {
            let has_point = s.contains('.');
            let body = if relative { &s[1..] } else { s };
            v += Self::parse_double(body)?;
            if !has_point && !relative {
                v += 0.5;
            }
        }
        if min != 0 || max != 0 {
            if v < min as f64 {
                return Err(CmdErr::cmd("commands.generic.double.tooSmall", vec![Tx::lit(jv::double_to_string(v)), Tx::int(min as i64)]));
            }
            if v > max as f64 {
                return Err(CmdErr::cmd("commands.generic.double.tooBig", vec![Tx::lit(jv::double_to_string(v)), Tx::int(max as i64)]));
            }
        }
        Ok(v)
    }

    /// `asPlayer(source)`: the sender, which must be a player.
    pub(crate) fn as_player(&self, src: &Source) -> R<usize> {
        self.source_index(src).ok_or_else(|| CmdErr::cmd("You must specify which player you wish to perform this action on.", Vec::new()))
    }

    /// `parsePlayer(source, s)`: a selector that picks one player, else a name.
    pub(crate) fn parse_player(&mut self, world: &mut World, src: &Source, s: &str) -> R<usize> {
        if let Some(v) = self.select(world, src, s)? {
            if v.len() == 1 {
                return Ok(v[0]);
            }
        }
        self.find_player(s).ok_or_else(CmdErr::no_player)
    }

    /// `parseText(source, args, index, parseTargetSelector)`: the arguments from `index` on, joined by spaces; with the
    /// flag a selector becomes the names it selects.
    pub(crate) fn parse_text(&mut self, world: &mut World, src: &Source, args: &[String], index: usize, selectors: bool) -> R<String> {
        let mut out = String::new();
        for (i, a) in args.iter().enumerate().skip(index) {
            if i > index {
                out.push(' ');
            }
            let mut s = a.clone();
            if selectors {
                match self.selection_as_text(world, src, &s)? {
                    Some(t) => s = t,
                    None if selector::is_valid(&s) => return Err(CmdErr::no_player()),
                    None => {}
                }
            }
            out.push_str(&s);
        }
        Ok(out)
    }

    // ---- tab completion

    /// `ServerPlayNetworkHandler.handleCommandSuggestions(packet)`: the suggestions, joined with NUL, go back.
    pub(crate) fn handle_command_suggestions(&mut self, world: &World, idx: usize, command: &str) {
        // (`server-hardening`, audit 11-13 row 16: vanilla answers every request; 4 a tick, the rest unanswered)
        if self.hardening {
            let p = &mut self.players[idx];
            if p.tab_tick != self.ticks {
                (p.tab_tick, p.tab_count) = (self.ticks, 0);
            }
            if p.tab_count >= crate::hardening::TAB_PER_TICK {
                return;
            }
            p.tab_count += 1;
        }
        let src = Source::Player(self.players[idx].conn);
        let list = self.command_suggestions(world, &src, command);
        let tick = self.ticks;
        let pkt = mc_net::packets::CommandSuggestions { command: mc_net::JString::from(list.join("\0").as_str()) };
        self.send(idx, tick, &pkt);
    }

    /// `MinecraftServer.getCommandSuggestions(source, command)`.
    pub fn command_suggestions(&mut self, world: &World, src: &Source, command: &str) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(rest) = command.strip_prefix('/') {
            let only_name = !rest.contains(' ');
            if let Some(list) = self.registry_suggestions(world, src, rest) {
                for s in list {
                    out.push(if only_name { format!("/{s}") } else { s });
                }
            }
            out
        } else {
            let pieces = jv::split_space_all(command);
            let last = pieces.last().cloned().unwrap_or_default();
            for n in self.players.iter().map(|p| p.name.clone()) {
                if jv::starts_with_ignore_case(&last, &n) {
                    out.push(n);
                }
            }
            out
        }
    }

    /// `CommandRegistry.getSuggestions(source, command)`.
    fn registry_suggestions(&mut self, world: &World, src: &Source, command: &str) -> Option<Vec<String>> {
        let pieces = jv::split_space_all(command);
        let first = pieces[0].clone();
        if pieces.len() == 1 {
            let mut out = Vec::new();
            let entries: Vec<(String, usize)> = self.registry().by_name.iter().map(|(k, v)| (k.to_string_lossy(), *v)).collect();
            for (k, v) in entries {
                if jv::starts_with_ignore_case(&first, &k) && self.command_can_use(src, &COMMANDS[v]) {
                    out.push(k);
                }
            }
            // COMMANDS (`modern_commands`): the commands of the extension, after the vanilla ones
            if self.modern_commands {
                for c in EXTENSION_COMMANDS.iter().filter(|c| modern::MODERN_ONLY.contains(&c.name) || c.name == "summon") {
                    if jv::starts_with_ignore_case(&first, c.name) && self.command_can_use(src, c) {
                        out.push(c.name.to_string());
                    }
                }
            }
            return Some(out);
        }
        let d = self.find_command(&first)?;
        self.command_args_suggestions(world, src, d.name, &pieces[1..])
    }

    /// `Command.getSuggestions(source, args)` (None: `null`).
    fn command_args_suggestions(&mut self, world: &World, _src: &Source, name: &str, args: &[String]) -> Option<Vec<String>> {
        let n = args.len();
        let last = args[n - 1].clone();
        let m = |options: &[&str]| -> Vec<String> { options.iter().filter(|o| jv::starts_with_ignore_case(&last, o)).map(|o| o.to_string()).collect() };
        let names = |net: &Net| -> Vec<String> { net.players.iter().map(|p| p.name.clone()).collect() };
        let matching = |opts: Vec<String>| -> Vec<String> { opts.into_iter().filter(|o| jv::starts_with_ignore_case(&last, o)).collect() };
        let _ = world;
        if self.modern_commands {
            if let Some(list) = self.modern_suggestions(name, args) {
                return Some(list);
            }
        }
        match name {
            "time" => {
                if n == 1 {
                    Some(m(&["set", "add"]))
                } else if n == 2 && args[0] == "set" {
                    Some(m(&["day", "night"]))
                } else {
                    None
                }
            }
            "gamemode" | "defaultgamemode" => {
                if n == 1 {
                    Some(if self.spectator_mode { m(&["survival", "creative", "adventure", "spectator"]) } else { m(&["survival", "creative", "adventure"]) })
                } else if n == 2 {
                    Some(matching(names(self)))
                } else {
                    None
                }
            }
            "debug" => (n == 1).then(|| m(&["start", "stop"])),
            "difficulty" => (n == 1).then(|| m(&["peaceful", "easy", "normal", "hard"])),
            "weather" => (n == 1).then(|| m(&["clear", "rain", "thunder"])),
            "xp" => (n == 2).then(|| matching(names(self))),
            "give" | "effect" | "enchant" | "clear" => (n == 1).then(|| matching(names(self))),
            "tp" | "spawnpoint" => (n == 1 || n == 2).then(|| matching(names(self))),
            "me" | "tell" => Some(matching(names(self))),
            "say" | "kick" | "ban" => (n >= 1).then(|| matching(names(self))),
            "gamerule" => {
                if n == 1 {
                    Some(matching(self.game_rule_names(world)))
                } else if n == 2 {
                    Some(m(&["true", "false"]))
                } else {
                    None
                }
            }
            "op" => (n == 1).then(|| {
                let mut out = Vec::new();
                for nm in names(self) {
                    if !self.is_op(&nm) && jv::starts_with_ignore_case(&last, &nm) {
                        out.push(nm);
                    }
                }
                out
            }),
            "deop" => (n == 1).then(|| matching(self.ops.keys().map(|k| k.to_string_lossy()).collect())),
            "scoreboard" => self.sb_suggestions(world, args),
            "banlist" => (n == 1).then(|| m(&["players", "ips"])),
            "pardon" => (n == 1).then(|| matching(self.bans.names())),
            "pardon-ip" => (n == 1).then(|| matching(self.ip_bans.names())),
            "ban-ip" => (n == 1).then(|| matching(names(self))),
            "whitelist" => {
                if n == 1 {
                    Some(m(&["on", "off", "list", "add", "remove", "reload"]))
                } else if n == 2 && args[0] == "add" {
                    let mut out = Vec::new();
                    for nm in self.saved_player_names() {
                        if jv::starts_with_ignore_case(&last, &nm) && !self.whitelist.contains_key(&JString::from(nm.as_str())) {
                            out.push(nm);
                        }
                    }
                    Some(out)
                } else if n == 2 && args[0] == "remove" {
                    Some(matching(self.whitelist_names()))
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}
