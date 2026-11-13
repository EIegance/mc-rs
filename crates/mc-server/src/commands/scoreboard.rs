//! `/scoreboard` (D226): `ScoreboardCommand` - objectives (list, add, remove, setdisplay), players (list, add, remove, set,
//! reset), teams (list, add, remove, empty, join, leave, option) - and its tab completion, bug-for-bug: a color name is
//! not checked for being unknown (`var6 == null` instead of `var7 == null`: a `NullPointerException`), a modifier like
//! `bold` is a color; `option` reports the lower-cased option name; joining a team that does not exist takes the member out
//! of its old team first and then fails with a `NullPointerException`.

use super::{jv, selector, CmdErr, ErrKind, Net, Source, Tx, R};
use mc_core::scoreboard::{Criterion, ObjId, TeamId};
use mc_core::world::World;
use mc_jvm::{JString, JavaHashMap};

/// `Formatting` in declaration order: (name, code, is a modifier).
const FORMATTING: [(&str, char, bool); 22] = [
    ("black", '0', false),
    ("dark_blue", '1', false),
    ("dark_green", '2', false),
    ("dark_aqua", '3', false),
    ("dark_red", '4', false),
    ("dark_purple", '5', false),
    ("gold", '6', false),
    ("gray", '7', false),
    ("dark_gray", '8', false),
    ("blue", '9', false),
    ("green", 'a', false),
    ("aqua", 'b', false),
    ("red", 'c', false),
    ("light_purple", 'd', false),
    ("yellow", 'e', false),
    ("white", 'f', false),
    ("obfuscated", 'k', true),
    ("bold", 'l', true),
    ("strikethrough", 'm', true),
    ("underline", 'n', true),
    ("italic", 'o', true),
    ("reset", 'r', false),
];

/// `Formatting.getNames(true, false)`: the colors and `reset`, no modifiers.
fn color_names() -> Vec<String> {
    FORMATTING.iter().filter(|f| !f.2).map(|f| f.0.to_string()).collect()
}

/// `Formatting.byName(name)`: the `§` code string.
fn formatting_by_name(name: &str) -> Option<String> {
    let lower = name.to_lowercase();
    FORMATTING.iter().find(|f| f.0 == lower).map(|f| format!("\u{a7}{}", f.1))
}

fn usage_args(key: &str, args: Vec<Tx>) -> CmdErr {
    CmdErr { kind: ErrKind::Usage, key: key.to_string(), args }
}

fn js(s: &str) -> JString {
    JString::from(s)
}

/// `Scoreboard.getDisplaySlot(location)`.
fn display_slot(location: &str) -> i32 {
    if location.eq_ignore_ascii_case("list") {
        0
    } else if location.eq_ignore_ascii_case("sidebar") {
        1
    } else if location.eq_ignore_ascii_case("belowName") {
        2
    } else {
        -1
    }
}

/// `Scoreboard.getDisplayLocation(slot)`.
fn display_location(slot: i32) -> &'static str {
    match slot {
        0 => "list",
        1 => "sidebar",
        _ => "belowName",
    }
}

impl Net {
    /// A packet of `ServerScoreboard` to player `idx`.
    pub(crate) fn send_sb_packet(&mut self, idx: usize, tick: i32, p: &mc_core::scoreboard::SbPacket) {
        use mc_core::scoreboard::SbPacket as S;
        match p {
            S::Objective { name, display_name, action } => {
                self.send(idx, tick, &mc_net::packets_gen::ScoreboardObjective { name: name.clone(), displayName: display_name.clone(), action: *action })
            }
            S::Score { owner, objective, score, mode } => {
                self.send(idx, tick, &mc_net::packets::ScoreboardScore { owner: owner.clone(), objective: objective.clone(), score: *score, updateMode: *mode })
            }
            S::Display { slot, objective } => self.send(idx, tick, &mc_net::packets_gen::ScoreboardDisplay { slot: *slot, objective: objective.clone() }),
            S::Team { name, display_name, prefix, suffix, members, action, flags } => self.send(
                idx,
                tick,
                &mc_net::packets::Team {
                    name: name.clone(),
                    displayName: display_name.clone(),
                    prefix: prefix.clone(),
                    suffix: suffix.clone(),
                    members: members.clone(),
                    action: *action,
                    flags: *flags,
                },
            ),
        }
    }

    /// Hands the packets the scoreboard queued to the players.
    pub(crate) fn sb_sync(&mut self, world: &mut World) {
        world.sb_flush();
        self.drain_entity_events(world);
    }

    /// `AbstractCommand.parsePlayerName(source, s)`: the name of the one player a selector picks, a name as it is, or
    /// "player not found" for a selector that picks none (or several).
    fn parse_player_name(&mut self, world: &mut World, src: &Source, s: &str) -> R<String> {
        if let Some(v) = self.select(world, src, s)? {
            if v.len() == 1 {
                return Ok(self.players[v[0]].name.clone());
            }
        }
        if selector::is_valid(s) {
            return Err(CmdErr::no_player());
        }
        Ok(s.to_string())
    }

    fn sb_objective(&self, world: &World, name: &str, write: bool) -> R<ObjId> {
        let Some(o) = world.scoreboard.get_objective(&js(name)) else {
            return Err(CmdErr::cmd("commands.scoreboard.objectiveNotFound", vec![Tx::lit(name)]));
        };
        if write && world.scoreboard.objective(o).criterion.read_only() {
            return Err(CmdErr::cmd("commands.scoreboard.objectiveReadOnly", vec![Tx::lit(name)]));
        }
        Ok(o)
    }

    fn sb_team(&self, world: &World, name: &str) -> R<TeamId> {
        world.scoreboard.get_team(&js(name)).ok_or_else(|| CmdErr::cmd("commands.scoreboard.teamNotFound", vec![Tx::lit(name)]))
    }

    pub(super) fn cmd_scoreboard(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        let n = args.len();
        if n >= 1 {
            if args[0].eq_ignore_ascii_case("objectives") {
                if n == 1 {
                    return Err(CmdErr::usage("commands.scoreboard.objectives.usage"));
                }
                if args[1].eq_ignore_ascii_case("list") {
                    self.sb_list_objectives(world, src)?;
                } else if args[1].eq_ignore_ascii_case("add") {
                    if n < 4 {
                        return Err(CmdErr::usage("commands.scoreboard.objectives.add.usage"));
                    }
                    self.sb_add_objective(world, src, args, 2)?;
                } else if args[1].eq_ignore_ascii_case("remove") {
                    if n != 3 {
                        return Err(CmdErr::usage("commands.scoreboard.objectives.remove.usage"));
                    }
                    self.sb_remove_objective(world, src, &args[2])?;
                } else {
                    if !args[1].eq_ignore_ascii_case("setdisplay") {
                        return Err(CmdErr::usage("commands.scoreboard.objectives.usage"));
                    }
                    if n != 3 && n != 4 {
                        return Err(CmdErr::usage("commands.scoreboard.objectives.setdisplay.usage"));
                    }
                    self.sb_set_display(world, src, args, 2)?;
                }
                return Ok(());
            }
            if args[0].eq_ignore_ascii_case("players") {
                if n == 1 {
                    return Err(CmdErr::usage("commands.scoreboard.players.usage"));
                }
                if args[1].eq_ignore_ascii_case("list") {
                    if n > 3 {
                        return Err(CmdErr::usage("commands.scoreboard.players.list.usage"));
                    }
                    self.sb_list_players(world, src, args, 2)?;
                } else if args[1].eq_ignore_ascii_case("add") {
                    if n != 5 {
                        return Err(CmdErr::usage("commands.scoreboard.players.add.usage"));
                    }
                    self.sb_set_score(world, src, args, 2)?;
                } else if args[1].eq_ignore_ascii_case("remove") {
                    if n != 5 {
                        return Err(CmdErr::usage("commands.scoreboard.players.remove.usage"));
                    }
                    self.sb_set_score(world, src, args, 2)?;
                } else if args[1].eq_ignore_ascii_case("set") {
                    if n != 5 {
                        return Err(CmdErr::usage("commands.scoreboard.players.set.usage"));
                    }
                    self.sb_set_score(world, src, args, 2)?;
                } else {
                    if !args[1].eq_ignore_ascii_case("reset") {
                        return Err(CmdErr::usage("commands.scoreboard.players.usage"));
                    }
                    if n != 3 {
                        return Err(CmdErr::usage("commands.scoreboard.players.reset.usage"));
                    }
                    self.sb_reset_score(world, src, args, 2)?;
                }
                return Ok(());
            }
            if args[0].eq_ignore_ascii_case("teams") {
                if n == 1 {
                    return Err(CmdErr::usage("commands.scoreboard.teams.usage"));
                }
                let is_player = matches!(src, Source::Player(_));
                if args[1].eq_ignore_ascii_case("list") {
                    if n > 3 {
                        return Err(CmdErr::usage("commands.scoreboard.teams.list.usage"));
                    }
                    self.sb_list_teams(world, src, args, 2)?;
                } else if args[1].eq_ignore_ascii_case("add") {
                    if n < 3 {
                        return Err(CmdErr::usage("commands.scoreboard.teams.add.usage"));
                    }
                    self.sb_add_team(world, src, args, 2)?;
                } else if args[1].eq_ignore_ascii_case("remove") {
                    if n != 3 {
                        return Err(CmdErr::usage("commands.scoreboard.teams.remove.usage"));
                    }
                    self.sb_remove_team(world, src, args, 2)?;
                } else if args[1].eq_ignore_ascii_case("empty") {
                    if n != 3 {
                        return Err(CmdErr::usage("commands.scoreboard.teams.empty.usage"));
                    }
                    self.sb_empty_team(world, src, args, 2)?;
                } else if args[1].eq_ignore_ascii_case("join") {
                    if n < 4 && (n != 3 || !is_player) {
                        return Err(CmdErr::usage("commands.scoreboard.teams.join.usage"));
                    }
                    self.sb_join_team(world, src, args, 2)?;
                } else if args[1].eq_ignore_ascii_case("leave") {
                    if n < 3 && !is_player {
                        return Err(CmdErr::usage("commands.scoreboard.teams.leave.usage"));
                    }
                    self.sb_leave_team(world, src, args, 2)?;
                } else {
                    if !args[1].eq_ignore_ascii_case("option") {
                        return Err(CmdErr::usage("commands.scoreboard.teams.usage"));
                    }
                    if n != 4 && n != 5 {
                        return Err(CmdErr::usage("commands.scoreboard.teams.option.usage"));
                    }
                    self.sb_update_team(world, src, args, 2)?;
                }
                return Ok(());
            }
        }
        Err(CmdErr::usage("commands.scoreboard.usage"))
    }

    fn sb_add_objective(&mut self, world: &mut World, src: &Source, args: &[String], mut index: usize) -> R<()> {
        let name = args[index].clone();
        let crit_name = args[index + 1].clone();
        index += 2;
        let Some(crit) = Criterion::by_name(&crit_name) else {
            return Err(usage_args("commands.scoreboard.objectives.add.wrongType", vec![Tx::lit(jv::list_args(&Criterion::names_in_order()))]));
        };
        if world.scoreboard.get_objective(&js(&name)).is_some() {
            return Err(CmdErr::cmd("commands.scoreboard.objectives.add.alreadyExists", vec![Tx::lit(name)]));
        }
        if js(&name).len() > 16 {
            return Err(CmdErr::cmd("commands.scoreboard.objectives.add.tooLong", vec![Tx::lit(name), Tx::int(16)]));
        }
        if name.is_empty() {
            return Err(CmdErr::usage("commands.scoreboard.objectives.add.usage"));
        }
        if args.len() > index {
            let display = self.parse_text(world, src, args, index, false)?;
            if js(&display).len() > 32 {
                return Err(CmdErr::cmd("commands.scoreboard.objectives.add.displayTooLong", vec![Tx::lit(display), Tx::int(32)]));
            }
            if !display.is_empty() {
                let o = world.scoreboard.create_objective(&js(&name), crit);
                world.scoreboard.set_objective_display_name(o, &js(&display));
            } else {
                world.scoreboard.create_objective(&js(&name), crit);
            }
        } else {
            world.scoreboard.create_objective(&js(&name), crit);
        }
        self.sb_sync(world);
        self.send_success(src, 0, "commands.scoreboard.objectives.add.success", vec![Tx::lit(name)]);
        Ok(())
    }

    fn sb_add_team(&mut self, world: &mut World, src: &Source, args: &[String], mut index: usize) -> R<()> {
        let name = args[index].clone();
        index += 1;
        if world.scoreboard.get_team(&js(&name)).is_some() {
            return Err(CmdErr::cmd("commands.scoreboard.teams.add.alreadyExists", vec![Tx::lit(name)]));
        }
        if js(&name).len() > 16 {
            return Err(CmdErr::cmd("commands.scoreboard.teams.add.tooLong", vec![Tx::lit(name), Tx::int(16)]));
        }
        if name.is_empty() {
            return Err(CmdErr::usage("commands.scoreboard.teams.add.usage"));
        }
        if args.len() > index {
            let display = self.parse_text(world, src, args, index, false)?;
            if js(&display).len() > 32 {
                return Err(CmdErr::cmd("commands.scoreboard.teams.add.displayTooLong", vec![Tx::lit(display), Tx::int(32)]));
            }
            if !display.is_empty() {
                let t = world.scoreboard.add_team(&js(&name));
                world.scoreboard.set_team_display_name(t, &js(&display));
            } else {
                world.scoreboard.add_team(&js(&name));
            }
        } else {
            world.scoreboard.add_team(&js(&name));
        }
        self.sb_sync(world);
        self.send_success(src, 0, "commands.scoreboard.teams.add.success", vec![Tx::lit(name)]);
        Ok(())
    }

    fn sb_update_team(&mut self, world: &mut World, src: &Source, args: &[String], mut index: usize) -> R<()> {
        let team = self.sb_team(world, &args[index])?;
        index += 1;
        let option = args[index].to_lowercase();
        index += 1;
        if !option.eq_ignore_ascii_case("color") && !option.eq_ignore_ascii_case("friendlyfire") && !option.eq_ignore_ascii_case("seeFriendlyInvisibles") {
            return Err(CmdErr::usage("commands.scoreboard.teams.option.usage"));
        }
        let booleans = || jv::list_args(&["true".to_string(), "false".to_string()]);
        if args.len() == 4 {
            if option.eq_ignore_ascii_case("color") {
                return Err(usage_args("commands.scoreboard.teams.option.noValue", vec![Tx::lit(option), Tx::lit(jv::list_args(&color_names()))]));
            }
            return Err(usage_args("commands.scoreboard.teams.option.noValue", vec![Tx::lit(option), Tx::lit(booleans())]));
        }
        let value = args[index].clone();
        if option.eq_ignore_ascii_case("color") {
            // (`if (var6 == null)` tests the argument, not the lookup: an unknown name is a NullPointerException below)
            let Some(code) = formatting_by_name(&value) else {
                return Err(CmdErr::throwable("NullPointerException"));
            };
            world.scoreboard.set_team_prefix(team, &js(&code));
            world.scoreboard.set_team_suffix(team, &js("\u{a7}r"));
        } else if option.eq_ignore_ascii_case("friendlyfire") {
            if !value.eq_ignore_ascii_case("true") && !value.eq_ignore_ascii_case("false") {
                return Err(usage_args("commands.scoreboard.teams.option.noValue", vec![Tx::lit(option), Tx::lit(booleans())]));
            }
            world.scoreboard.set_allow_friendly_fire(team, value.eq_ignore_ascii_case("true"));
        } else if option.eq_ignore_ascii_case("seeFriendlyInvisibles") {
            if !value.eq_ignore_ascii_case("true") && !value.eq_ignore_ascii_case("false") {
                return Err(usage_args("commands.scoreboard.teams.option.noValue", vec![Tx::lit(option), Tx::lit(booleans())]));
            }
            world.scoreboard.set_show_friendly_invisibles(team, value.eq_ignore_ascii_case("true"));
        }
        self.sb_sync(world);
        let team_name = world.scoreboard.team(team).name.to_string_lossy();
        self.send_success(src, 0, "commands.scoreboard.teams.option.success", vec![Tx::lit(option), Tx::lit(team_name), Tx::lit(value)]);
        Ok(())
    }

    fn sb_remove_team(&mut self, world: &mut World, src: &Source, args: &[String], index: usize) -> R<()> {
        let team = self.sb_team(world, &args[index])?;
        world.scoreboard.remove_team(team);
        self.sb_sync(world);
        let name = world.scoreboard.team(team).name.to_string_lossy();
        self.send_success(src, 0, "commands.scoreboard.teams.remove.success", vec![Tx::lit(name)]);
        Ok(())
    }

    fn sb_list_teams(&mut self, world: &mut World, src: &Source, args: &[String], index: usize) -> R<()> {
        if args.len() > index {
            let team = self.sb_team(world, &args[index])?;
            let t = world.scoreboard.team(team);
            let members: Vec<String> = t.members.keys().map(|m| m.to_string_lossy()).collect();
            let name = t.name.to_string_lossy();
            if members.is_empty() {
                return Err(CmdErr::cmd("commands.scoreboard.teams.list.player.empty", vec![Tx::lit(name)]));
            }
            self.source_message(src, &Tx::tr("commands.scoreboard.teams.list.player.count", vec![Tx::int(members.len() as i64), Tx::lit(name)]).color("dark_green"));
            self.source_message(src, &Tx::lit(jv::list_args(&members)));
        } else {
            let teams = world.scoreboard.teams();
            if teams.is_empty() {
                return Err(CmdErr::cmd("commands.scoreboard.teams.list.empty", Vec::new()));
            }
            self.source_message(src, &Tx::tr("commands.scoreboard.teams.list.count", vec![Tx::int(teams.len() as i64)]).color("dark_green"));
            for t in teams {
                let team = world.scoreboard.team(t);
                let msg = Tx::tr(
                    "commands.scoreboard.teams.list.entry",
                    vec![Tx::lit(team.name.to_string_lossy()), Tx::lit(team.display_name.to_string_lossy()), Tx::int(team.members.len() as i64)],
                );
                self.source_message(src, &msg);
            }
        }
        Ok(())
    }

    fn sb_join_team(&mut self, world: &mut World, src: &Source, args: &[String], mut index: usize) -> R<()> {
        let team = world.scoreboard.get_team(&js(&args[index]));
        index += 1;
        let mut added: JavaHashMap<()> = JavaHashMap::new();
        if matches!(src, Source::Player(_)) && index == args.len() {
            let name = self.source_name(src);
            self.sb_join_one(world, team, &name)?;
            added.insert(js(&name), ());
        } else {
            // (each name is parsed and joined in turn: a failure in a later one leaves the earlier ones joined)
            while index < args.len() {
                let m = self.parse_player_name(world, src, &args[index])?;
                index += 1;
                self.sb_join_one(world, team, &m)?;
                added.insert(js(&m), ());
            }
        }
        if !added.is_empty() {
            let names: Vec<String> = added.keys().map(|k| k.to_string_lossy()).collect();
            let team_name = world.scoreboard.team(team.expect("a team to report")).name.to_string_lossy();
            self.send_success(src, 0, "commands.scoreboard.teams.join.success", vec![Tx::int(added.len() as i64), Tx::lit(team_name), Tx::lit(jv::list_args(&names))]);
        }
        Ok(())
    }

    /// `addMemberToTeam(member, team)`; a team that does not exist takes the member off its old team and then fails.
    fn sb_join_one(&mut self, world: &mut World, team: Option<TeamId>, member: &str) -> R<()> {
        match team {
            Some(t) => {
                world.scoreboard.add_member_to_team(&js(member), t);
                self.sb_sync(world);
                Ok(())
            }
            None => {
                if world.scoreboard.team_of_member(&js(member)).is_some() {
                    world.scoreboard.remove_member_from_any_team(&js(member));
                    self.sb_sync(world);
                }
                Err(CmdErr::throwable("NullPointerException"))
            }
        }
    }

    fn sb_leave_team(&mut self, world: &mut World, src: &Source, args: &[String], mut index: usize) -> R<()> {
        let mut left: JavaHashMap<()> = JavaHashMap::new();
        let mut stayed: JavaHashMap<()> = JavaHashMap::new();
        if matches!(src, Source::Player(_)) && index == args.len() {
            let name = self.source_name(src);
            if world.scoreboard.remove_member_from_any_team(&js(&name)) {
                left.insert(js(&name), ());
            } else {
                stayed.insert(js(&name), ());
            }
            self.sb_sync(world);
        } else {
            while index < args.len() {
                let m = self.parse_player_name(world, src, &args[index])?;
                index += 1;
                if world.scoreboard.remove_member_from_any_team(&js(&m)) {
                    left.insert(js(&m), ());
                } else {
                    stayed.insert(js(&m), ());
                }
                self.sb_sync(world);
            }
        }
        if !left.is_empty() {
            let names: Vec<String> = left.keys().map(|k| k.to_string_lossy()).collect();
            self.send_success(src, 0, "commands.scoreboard.teams.leave.success", vec![Tx::int(left.len() as i64), Tx::lit(jv::list_args(&names))]);
        }
        if !stayed.is_empty() {
            let names: Vec<String> = stayed.keys().map(|k| k.to_string_lossy()).collect();
            return Err(CmdErr::cmd("commands.scoreboard.teams.leave.failure", vec![Tx::int(stayed.len() as i64), Tx::lit(jv::list_args(&names))]));
        }
        Ok(())
    }

    fn sb_empty_team(&mut self, world: &mut World, src: &Source, args: &[String], index: usize) -> R<()> {
        let team = self.sb_team(world, &args[index])?;
        let members: Vec<JString> = world.scoreboard.team(team).members.keys().cloned().collect();
        let name = world.scoreboard.team(team).name.to_string_lossy();
        if members.is_empty() {
            return Err(CmdErr::cmd("commands.scoreboard.teams.empty.alreadyEmpty", vec![Tx::lit(name)]));
        }
        for m in &members {
            world.scoreboard.remove_member_from_team(m, team);
            self.sb_sync(world);
        }
        self.send_success(src, 0, "commands.scoreboard.teams.empty.success", vec![Tx::int(members.len() as i64), Tx::lit(name)]);
        Ok(())
    }

    fn sb_remove_objective(&mut self, world: &mut World, src: &Source, name: &str) -> R<()> {
        let o = self.sb_objective(world, name, false)?;
        world.scoreboard.remove_objective(o);
        self.sb_sync(world);
        self.send_success(src, 0, "commands.scoreboard.objectives.remove.success", vec![Tx::lit(name)]);
        Ok(())
    }

    fn sb_list_objectives(&mut self, world: &mut World, src: &Source) -> R<()> {
        let list = world.scoreboard.objectives();
        if list.is_empty() {
            return Err(CmdErr::cmd("commands.scoreboard.objectives.list.empty", Vec::new()));
        }
        self.source_message(src, &Tx::tr("commands.scoreboard.objectives.list.count", vec![Tx::int(list.len() as i64)]).color("dark_green"));
        for o in list {
            let ob = world.scoreboard.objective(o);
            let msg = Tx::tr(
                "commands.scoreboard.objectives.list.entry",
                vec![Tx::lit(ob.name.to_string_lossy()), Tx::lit(ob.display_name.to_string_lossy()), Tx::lit(ob.criterion.name())],
            );
            self.source_message(src, &msg);
        }
        Ok(())
    }

    fn sb_set_display(&mut self, world: &mut World, src: &Source, args: &[String], mut index: usize) -> R<()> {
        let location = args[index].clone();
        index += 1;
        let slot = display_slot(&location);
        let mut objective = None;
        if args.len() == 4 {
            objective = Some(self.sb_objective(world, &args[index], false)?);
        }
        if slot < 0 {
            return Err(CmdErr::cmd("commands.scoreboard.objectives.setdisplay.invalidSlot", vec![Tx::lit(location)]));
        }
        world.scoreboard.set_display_objective(slot as usize, objective);
        self.sb_sync(world);
        match objective {
            Some(o) => {
                let name = world.scoreboard.objective(o).name.to_string_lossy();
                self.send_success(src, 0, "commands.scoreboard.objectives.setdisplay.successSet", vec![Tx::lit(display_location(slot)), Tx::lit(name)]);
            }
            None => self.send_success(src, 0, "commands.scoreboard.objectives.setdisplay.successCleared", vec![Tx::lit(display_location(slot))]),
        }
        Ok(())
    }

    fn sb_list_players(&mut self, world: &mut World, src: &Source, args: &[String], index: usize) -> R<()> {
        if args.len() > index {
            let name = self.parse_player_name(world, src, &args[index])?;
            let scores = world.scoreboard.scores_of_owner(&js(&name));
            if scores.is_empty() {
                return Err(CmdErr::cmd("commands.scoreboard.players.list.player.empty", vec![Tx::lit(name)]));
            }
            self.source_message(src, &Tx::tr("commands.scoreboard.players.list.player.count", vec![Tx::int(scores.len() as i64), Tx::lit(name)]).color("dark_green"));
            for (o, v) in scores {
                let ob = world.scoreboard.objective(o);
                let msg = Tx::tr(
                    "commands.scoreboard.players.list.player.entry",
                    vec![Tx::int(v as i64), Tx::lit(ob.display_name.to_string_lossy()), Tx::lit(ob.name.to_string_lossy())],
                );
                self.source_message(src, &msg);
            }
        } else {
            let owners = world.scoreboard.score_owners();
            if owners.is_empty() {
                return Err(CmdErr::cmd("commands.scoreboard.players.list.empty", Vec::new()));
            }
            self.source_message(src, &Tx::tr("commands.scoreboard.players.list.count", vec![Tx::int(owners.len() as i64)]).color("dark_green"));
            let names: Vec<String> = owners.iter().map(|o| o.to_string_lossy()).collect();
            self.source_message(src, &Tx::lit(jv::list_args(&names)));
        }
        Ok(())
    }

    fn sb_set_score(&mut self, world: &mut World, src: &Source, args: &[String], mut index: usize) -> R<()> {
        let action = args[index - 1].clone();
        let player = self.parse_player_name(world, src, &args[index])?;
        index += 1;
        let o = self.sb_objective(world, &args[index], true)?;
        index += 1;
        let value = if action.eq_ignore_ascii_case("set") { Self::parse_int(&args[index])? } else { Self::parse_int_min(&args[index], 1)? };
        let owner = js(&player);
        // getScore(player, objective) makes the entry
        world.scoreboard.get_score(&owner, o);
        if action.eq_ignore_ascii_case("set") {
            world.scoreboard.set_score(&owner, o, value);
        } else if action.eq_ignore_ascii_case("add") {
            world.scoreboard.increase_score(&owner, o, value);
        } else {
            world.scoreboard.decrease_score(&owner, o, value);
        }
        self.sb_sync(world);
        let now = world.scoreboard.get_score(&owner, o);
        let oname = world.scoreboard.objective(o).name.to_string_lossy();
        self.send_success(src, 0, "commands.scoreboard.players.set.success", vec![Tx::lit(oname), Tx::lit(player), Tx::int(now as i64)]);
        Ok(())
    }

    fn sb_reset_score(&mut self, world: &mut World, src: &Source, args: &[String], index: usize) -> R<()> {
        let player = self.parse_player_name(world, src, &args[index])?;
        world.scoreboard.remove_scores(&js(&player));
        self.sb_sync(world);
        self.send_success(src, 0, "commands.scoreboard.players.reset.success", vec![Tx::lit(player)]);
        Ok(())
    }

    // ---- tab completion

    /// `ScoreboardCommand.getSuggestions(source, args)` (None: `null`).
    pub(super) fn sb_suggestions(&self, world: &World, args: &[String]) -> Option<Vec<String>> {
        let n = args.len();
        let last = args[n - 1].clone();
        let m = |options: &[&str]| -> Vec<String> { options.iter().filter(|o| jv::starts_with_ignore_case(&last, o)).map(|o| o.to_string()).collect() };
        let matching = |opts: Vec<String>| -> Vec<String> { opts.into_iter().filter(|o| jv::starts_with_ignore_case(&last, o)).collect() };
        let objectives = |write: bool| -> Vec<String> {
            world
                .scoreboard
                .objectives()
                .into_iter()
                .filter(|&o| !write || !world.scoreboard.objective(o).criterion.read_only())
                .map(|o| world.scoreboard.objective(o).name.to_string_lossy())
                .collect()
        };
        let players = || -> Vec<String> { self.players.iter().map(|p| p.name.clone()).collect() };
        let team_names = || -> Vec<String> { world.scoreboard.team_names().iter().map(|t| t.to_string_lossy()).collect() };
        if n == 1 {
            return Some(m(&["objectives", "players", "teams"]));
        }
        if args[0].eq_ignore_ascii_case("objectives") {
            if n == 2 {
                return Some(m(&["list", "add", "remove", "setdisplay"]));
            }
            if args[1].eq_ignore_ascii_case("add") {
                if n == 4 {
                    return Some(matching(Criterion::names_in_order()));
                }
            } else if args[1].eq_ignore_ascii_case("remove") {
                if n == 3 {
                    return Some(matching(objectives(false)));
                }
            } else if args[1].eq_ignore_ascii_case("setdisplay") {
                if n == 3 {
                    return Some(m(&["list", "sidebar", "belowName"]));
                }
                if n == 4 {
                    return Some(matching(objectives(false)));
                }
            }
        } else if args[0].eq_ignore_ascii_case("players") {
            if n == 2 {
                return Some(m(&["set", "add", "remove", "reset", "list"]));
            }
            if !args[1].eq_ignore_ascii_case("set") && !args[1].eq_ignore_ascii_case("add") && !args[1].eq_ignore_ascii_case("remove") {
                if (args[1].eq_ignore_ascii_case("reset") || args[1].eq_ignore_ascii_case("list")) && n == 3 {
                    return Some(matching(world.scoreboard.score_owners().iter().map(|o| o.to_string_lossy()).collect()));
                }
            } else {
                if n == 3 {
                    return Some(matching(players()));
                }
                if n == 4 {
                    return Some(matching(objectives(true)));
                }
            }
        } else if args[0].eq_ignore_ascii_case("teams") {
            if n == 2 {
                return Some(m(&["add", "remove", "join", "leave", "empty", "list", "option"]));
            }
            if args[1].eq_ignore_ascii_case("join") {
                if n == 3 {
                    return Some(matching(team_names()));
                }
                if n >= 4 {
                    return Some(matching(players()));
                }
            } else {
                if args[1].eq_ignore_ascii_case("leave") {
                    return Some(matching(players()));
                }
                if !args[1].eq_ignore_ascii_case("empty") && !args[1].eq_ignore_ascii_case("list") && !args[1].eq_ignore_ascii_case("remove") {
                    if args[1].eq_ignore_ascii_case("option") {
                        if n == 3 {
                            return Some(matching(team_names()));
                        }
                        if n == 4 {
                            return Some(m(&["color", "friendlyfire", "seeFriendlyInvisibles"]));
                        }
                        if n == 5 {
                            if args[3].eq_ignore_ascii_case("color") {
                                return Some(matching(color_names()));
                            }
                            if args[3].eq_ignore_ascii_case("friendlyfire") || args[3].eq_ignore_ascii_case("seeFriendlyInvisibles") {
                                return Some(m(&["true", "false"]));
                            }
                        }
                    }
                } else if n == 3 {
                    return Some(matching(team_names()));
                }
            }
        }
        None
    }
}
