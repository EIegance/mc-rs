//! `/spreadplayers <x> <z> <spreadDistance> <maxRange> <respectTeams> <player ...>` (`SpreadPlayersCommand`), bug-for-bug: the
//! players (selectors and names; a player named twice is two entries), one pile of random coordinates per player or per team
//! (a `new Random()` made by the command: pinned in the oracle through `Net::spread_seeds`, the clock on a live server), the
//! iteration that pushes piles that are closer than the spread distance apart (at most 10000 rounds), the check that every pile
//! has no liquid or fire at the top of its column, and the teleports to the block above the highest one.

use super::{jv, selector, CmdErr, Net, Source, Tx, R};
use mc_core::block::{self, Material};
use mc_core::math_helper::{floor_d, next_double, sqrt_d};
use mc_core::world::World;
use mc_jvm::JavaRandom;

/// `SpreadPlayersCommand.Pile`.
#[derive(Clone, Copy, Debug, Default)]
struct Pile {
    x: f64,
    z: f64,
}

impl Pile {
    fn distance_to(&self, other: &Pile) -> f64 {
        let dx = self.x - other.x;
        let dz = self.z - other.z;
        (dx * dx + dz * dz).sqrt()
    }

    /// `absolute()`: `MathHelper.sqrt(double)`, a float.
    fn absolute(&self) -> f32 {
        sqrt_d(self.x * self.x + self.z * self.z)
    }

    fn normalize(&mut self) {
        let len = self.absolute() as f64;
        self.x /= len;
        self.z /= len;
    }

    fn subtract(&mut self, other: &Pile) {
        self.x -= other.x;
        self.z -= other.z;
    }

    /// `clamp(minX, minZ, maxX, maxZ)`: whether it had to move.
    fn clamp(&mut self, min_x: f64, min_z: f64, max_x: f64, max_z: f64) -> bool {
        let mut moved = false;
        if self.x < min_x {
            self.x = min_x;
            moved = true;
        } else if self.x > max_x {
            self.x = max_x;
            moved = true;
        }
        if self.z < min_z {
            self.z = min_z;
            moved = true;
        } else if self.z > max_z {
            self.z = max_z;
            moved = true;
        }
        moved
    }

    /// `getAboveHighestNonAir(world)`: `max_y + 1` (257 in vanilla) for a column of air.
    fn above_highest_non_air(&self, world: &mut World) -> i32 {
        let (x, z) = (floor_d(self.x), floor_d(self.z));
        for y in (world.min_y() + 1..=world.max_y()).rev() {
            if world.get_block(x, y, z) != 0 {
                return y + 1;
            }
        }
        world.max_y() + 1
    }

    /// `isNotFireOrLiquidAtTopOfWorld(world)`: the highest non-air block is neither a liquid nor fire; a column of air is no good.
    fn is_not_fire_or_liquid_at_top(&self, world: &mut World) -> R<bool> {
        let (x, z) = (floor_d(self.x), floor_d(self.z));
        for y in (world.min_y() + 1..=world.max_y()).rev() {
            let id = world.get_block(x, y, z);
            if id != 0 {
                let Some(b) = block::by_id(id) else { return Err(CmdErr::throwable("NullPointerException")) };
                return Ok(!b.material.props().liquid && b.material != Material::Fire);
            }
        }
        Ok(false)
    }

    /// `setPileLocation(random, minX, minZ, maxX, maxZ)`.
    fn set_location(&mut self, random: &JavaRandom, min_x: f64, min_z: f64, max_x: f64, max_z: f64) {
        self.x = next_double(random, min_x, max_x);
        self.z = next_double(random, min_z, max_z);
    }
}

/// `String.format("%.2f", v)` of a non-negative finite double (`Formatter`, `FormattedFloatingDecimal`): the digits of
/// `Double.toString(v)` rounded half up at the second decimal (not the exact binary value: 1.005 is "1.01").
fn java_format_2f(v: f64) -> String {
    let s = jv::double_to_string(v.abs());
    let (mant, exp) = match s.split_once('E') {
        Some((m, e)) => (m.to_string(), e.parse::<i32>().expect("a Double.toString exponent")),
        None => (s.clone(), 0),
    };
    let (ip, fp) = mant.split_once('.').unwrap_or((mant.as_str(), ""));
    let mut digits: Vec<u8> = ip.bytes().chain(fp.bytes()).collect();
    // value = 0.DIGITS x 10^dec_exp
    let mut dec_exp = ip.len() as i32 + exp;
    while digits.first() == Some(&b'0') {
        digits.remove(0);
        dec_exp -= 1;
    }
    while digits.last() == Some(&b'0') {
        digits.pop();
    }
    if digits.is_empty() {
        return "0.00".to_string();
    }
    let n = digits.len() as i32;
    // applyPrecision(decExp, digits, nDigits, decExp + 2)
    let prec = dec_exp + 2;
    if prec >= 0 && prec < n {
        if prec == 0 {
            if digits[0] >= b'5' {
                digits.iter_mut().for_each(|d| *d = b'0');
                digits[0] = b'1';
                dec_exp += 1;
            } else {
                digits.iter_mut().for_each(|d| *d = b'0');
            }
        } else {
            let p = prec as usize;
            if digits[p] >= b'5' {
                let mut i = p - 1;
                let mut q = digits[i];
                if q == b'9' {
                    while q == b'9' && i > 0 {
                        i -= 1;
                        q = digits[i];
                    }
                    if q == b'9' {
                        digits.iter_mut().for_each(|d| *d = b'0');
                        digits[0] = b'1';
                        dec_exp += 1;
                        return fill_decimal(&digits, dec_exp);
                    }
                }
                digits[i] = q + 1;
                for d in digits.iter_mut().skip(i + 1) {
                    *d = b'0';
                }
            } else {
                for d in digits.iter_mut().skip(p) {
                    *d = b'0';
                }
            }
        }
    }
    fill_decimal(&digits, dec_exp)
}

/// `FormattedFloatingDecimal.fillDecimal` with precision 2.
fn fill_decimal(digits: &[u8], exp: i32) -> String {
    let mut int_part = String::new();
    let mut frac = String::new();
    if exp > 0 {
        for k in 0..exp as usize {
            int_part.push(*digits.get(k).unwrap_or(&b'0') as char);
        }
        for k in exp as usize..exp as usize + 2 {
            frac.push(*digits.get(k).unwrap_or(&b'0') as char);
        }
    } else {
        int_part.push('0');
        for k in 0..2i32 {
            let at = k + exp;
            frac.push(if at < 0 { '0' } else { *digits.get(at as usize).unwrap_or(&b'0') as char });
        }
    }
    format!("{int_part}.{frac}")
}

fn parse_boolean(s: &str) -> R<bool> {
    match s {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(CmdErr::cmd("commands.generic.boolean.invalid", vec![Tx::lit(s)])),
    }
}

impl Net {
    /// `new Random()` of the command: the oracle's recorded seed (`spread_seeds`, first in first out), else the clock.
    fn spread_random(&mut self) -> JavaRandom {
        let seed = self
            .spread_seeds
            .pop_front()
            .unwrap_or_else(|| std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(1) ^ 0x5EED_5EED_5EED);
        JavaRandom::new(seed)
    }

    pub(super) fn cmd_spreadplayers(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.len() < 6 {
            return Err(CmdErr::usage("commands.spreadplayers.usage"));
        }
        let mut k = 0;
        let x = Self::parse_coordinate(f64::NAN, &args[k], -30000000, 30000000)?;
        k += 1;
        let z = Self::parse_coordinate(f64::NAN, &args[k], -30000000, 30000000)?;
        k += 1;
        let spread_distance = Self::parse_double_range(&args[k], 0.0, f64::MAX)?;
        k += 1;
        let max_range = Self::parse_double_range(&args[k], spread_distance + 1.0, f64::MAX)?;
        k += 1;
        let teams = parse_boolean(&args[k])?;
        k += 1;
        let mut players: Vec<usize> = Vec::new();
        while k < args.len() {
            let a = &args[k];
            k += 1;
            if selector::is_valid(a) {
                match self.select(world, src, a)? {
                    Some(v) if !v.is_empty() => players.extend(v),
                    _ => return Err(CmdErr::no_player()),
                }
            } else {
                players.push(self.find_player(a).ok_or_else(CmdErr::no_player)?);
            }
        }
        if players.is_empty() {
            return Err(CmdErr::no_player());
        }
        let names: Vec<String> = players.iter().map(|&i| world.player_display_name(&self.players[i].name)).collect();
        let kind = if teams { "teams" } else { "players" };
        let spreading = Tx::tr(
            &format!("commands.spreadplayers.spreading.{kind}"),
            vec![
                Tx::lit(jv::list_args(&names)),
                Tx::lit(jv::double_to_string(x)),
                Tx::lit(jv::double_to_string(z)),
                Tx::lit(jv::double_to_string(spread_distance)),
                Tx::lit(jv::double_to_string(max_range)),
            ],
        );
        self.source_message(src, &spreading);
        self.spread_players(world, src, &players, Pile { x, z }, spread_distance, max_range, teams)
    }

    #[allow(clippy::too_many_arguments)]
    fn spread_players(&mut self, world: &mut World, src: &Source, players: &[usize], center: Pile, spread_distance: f64, max_range: f64, teams: bool) -> R<()> {
        // the world of the first player: the piles, the heights and the checks are read there for every player (`((LivingEntity)
        // players.get(0)).world`); a player of another dimension is only teleported, in his own world
        let dim = self.players[players[0]].dim;
        let random = self.spread_random();
        let (min_x, min_z) = (center.x - max_range, center.z - max_range);
        let (max_x, max_z) = (center.x + max_range, center.z + max_range);
        // the team of each player: `getScoreboardTeam()`
        let team_of: Vec<Option<usize>> = players.iter().map(|&i| world.sb_team_of(&self.players[i].name)).collect();
        let count = if teams {
            let mut distinct: Vec<Option<usize>> = Vec::new();
            for t in &team_of {
                if !distinct.contains(t) {
                    distinct.push(*t);
                }
            }
            distinct.len()
        } else {
            players.len()
        };
        let mut piles = vec![Pile::default(); count];
        for p in piles.iter_mut() {
            p.set_location(&random, min_x, min_z, max_x, max_z);
        }
        // the iteration, in the first player's world
        let (iterations, last_min) = self.in_dim(world, dim, |_net, w| -> R<(i32, f64)> {
            let mut changed = true;
            let mut min_distance = f32::MAX as f64;
            let mut round = 0;
            while round < 10000 && changed {
                changed = false;
                min_distance = f32::MAX as f64;
                for a in 0..piles.len() {
                    let mut near = 0;
                    let mut push = Pile::default();
                    for b in 0..piles.len() {
                        if a != b {
                            let d = piles[a].distance_to(&piles[b]);
                            min_distance = d.min(min_distance);
                            if d < spread_distance {
                                near += 1;
                                push.x += piles[b].x - piles[a].x;
                                push.z += piles[b].z - piles[a].z;
                            }
                        }
                    }
                    if near > 0 {
                        push.x /= near as f64;
                        push.z /= near as f64;
                        let len = push.absolute() as f64;
                        if len > 0.0 {
                            push.normalize();
                            piles[a].subtract(&push);
                        } else {
                            piles[a].set_location(&random, min_x, min_z, max_x, max_z);
                        }
                        changed = true;
                    }
                    if piles[a].clamp(min_x, min_z, max_x, max_z) {
                        changed = true;
                    }
                }
                if !changed {
                    for p in piles.iter_mut() {
                        if !p.is_not_fire_or_liquid_at_top(w)? {
                            p.set_location(&random, min_x, min_z, max_x, max_z);
                            changed = true;
                        }
                    }
                }
                round += 1;
            }
            Ok((round, min_distance))
        })?;
        if iterations >= 10000 {
            return Err(CmdErr::cmd(
                &format!("commands.spreadplayers.failure.{}", if teams { "teams" } else { "players" }),
                vec![Tx::int(piles.len() as i64), Tx::lit(jv::double_to_string(center.x)), Tx::lit(jv::double_to_string(center.z)), Tx::lit(java_format_2f(last_min))],
            ));
        }
        // teleportPlayers
        let mut total = 0.0f64;
        let mut next_pile = 0;
        let mut by_team: Vec<(Option<usize>, usize)> = Vec::new();
        for (n, &who) in players.iter().enumerate() {
            let pile = if teams {
                let t = team_of[n];
                match by_team.iter().find(|(k, _)| *k == t) {
                    Some(&(_, p)) => p,
                    None => {
                        by_team.push((t, next_pile));
                        next_pile += 1;
                        next_pile - 1
                    }
                }
            } else {
                next_pile += 1;
                next_pile - 1
            };
            let me = piles[pile];
            let eid = self.players[who].eid;
            let (yaw, pitch) = {
                let p = self.player_ref(world, who);
                (p.base.yaw, p.living.pitch)
            };
            // (`floor(x) + 0.5F` is a float; the height is read from the first player's world)
            let tx = (floor_d(me.x) as f32 + 0.5f32) as f64;
            let ty = self.in_dim(world, dim, |_net, w| me.above_highest_non_air(w)) as f64;
            let tz = floor_d(me.z) as f64 + 0.5;
            let _ = eid;
            let own = self.players[who].dim;
            self.in_dim(world, own, |net, w| {
                net.handler_teleport(w, who, tx, ty, tz, yaw, pitch);
                net.drain_entity_events(w);
            });
            let mut nearest = f64::MAX;
            for (j, other) in piles.iter().enumerate() {
                if j != pile {
                    nearest = me.distance_to(other).min(nearest);
                }
            }
            total += nearest;
        }
        let average = total / players.len() as f64;
        self.send_success(
            src,
            0,
            &format!("commands.spreadplayers.success.{}", if teams { "teams" } else { "players" }),
            vec![Tx::int(piles.len() as i64), Tx::lit(jv::double_to_string(center.x)), Tx::lit(jv::double_to_string(center.z))],
        );
        if piles.len() > 1 {
            let info = Tx::tr(&format!("commands.spreadplayers.info.{}", if teams { "teams" } else { "players" }), vec![Tx::lit(java_format_2f(average)), Tx::int(iterations as i64)]);
            self.source_message(src, &info);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::java_format_2f;

    #[test]
    fn format_2f_rounds_the_digits_half_up() {
        assert_eq!(java_format_2f(0.0), "0.00");
        assert_eq!(java_format_2f(0.125), "0.13");
        assert_eq!(java_format_2f(1.005), "1.01");
        assert_eq!(java_format_2f(2.0), "2.00");
        assert_eq!(java_format_2f(9.995), "10.00");
        assert_eq!(java_format_2f(99.999), "100.00");
        assert_eq!(java_format_2f(0.004), "0.00");
        assert_eq!(java_format_2f(0.005), "0.01");
        assert_eq!(java_format_2f(0.0004), "0.00");
        assert_eq!(java_format_2f(123456.789), "123456.79");
        assert_eq!(java_format_2f(1.0E7), "10000000.00");
        assert_eq!(java_format_2f(f32::MAX as f64), "340282346638528860000000000000000000000.00");
        assert_eq!(java_format_2f(12.344999), "12.34");
    }
}
