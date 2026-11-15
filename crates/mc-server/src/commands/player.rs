//! The commands that act on a player: `xp`, `tp`, `give`, `effect`, `enchant`, `spawnpoint`, `clear` and `playsound`.

use super::{jv, names, CmdErr, Net, Source, Tx, R};
use crate::handler::with_player;
use mc_core::entity::Entity;
use mc_net::packets_gen::SpawnPoint;
use mc_core::world::World;

/// `StatusEffect.BY_ID[id].getTranslationKey()` (1 to 23).
pub fn effect_key(id: i32) -> Option<&'static str> {
    Some(match id {
        1 => "potion.moveSpeed",
        2 => "potion.moveSlowdown",
        3 => "potion.digSpeed",
        4 => "potion.digSlowDown",
        5 => "potion.damageBoost",
        6 => "potion.heal",
        7 => "potion.harm",
        8 => "potion.jump",
        9 => "potion.confusion",
        10 => "potion.regeneration",
        11 => "potion.resistance",
        12 => "potion.fireResistance",
        13 => "potion.waterBreathing",
        14 => "potion.invisibility",
        15 => "potion.blindness",
        16 => "potion.nightVision",
        17 => "potion.hunger",
        18 => "potion.weakness",
        19 => "potion.poison",
        20 => "potion.wither",
        21 => "potion.healthBoost",
        22 => "potion.absorption",
        23 => "potion.saturation",
        _ => return None,
    })
}

/// `StatusEffect.isInstant()`: heal, harm and saturation.
pub fn effect_is_instant(id: i32) -> bool {
    matches!(id, 6 | 7 | 23)
}

/// `I18n.translate(Enchantment.getTranslationKey())` (en_US) of `Enchantment.BY_ID[id]`, None when the id is free.
pub fn enchantment_name(id: i32) -> Option<&'static str> {
    Some(match id {
        0 => "Protection",
        1 => "Fire Protection",
        2 => "Feather Falling",
        3 => "Blast Protection",
        4 => "Projectile Protection",
        5 => "Respiration",
        6 => "Aqua Affinity",
        7 => "Thorns",
        16 => "Sharpness",
        17 => "Smite",
        18 => "Bane of Arthropods",
        19 => "Knockback",
        20 => "Fire Aspect",
        21 => "Looting",
        32 => "Efficiency",
        33 => "Silk Touch",
        34 => "Unbreaking",
        35 => "Fortune",
        48 => "Power",
        49 => "Punch",
        50 => "Flame",
        51 => "Infinity",
        // (`bp_fishing_enchants`)
        61 if mc_core::bp_ext::fishing::enchants_active() => "Luck of the Sea",
        62 if mc_core::bp_ext::fishing::enchants_active() => "Lure",
        // (LIGHT-HELMET)
        8 if mc_core::illum::active() => mc_core::illum::NAME,
        _ => return None,
    })
}

/// `Enchantment.getName(level)`: the name and `enchantment.level.<level>` (a level the language has no word for stays the key).
pub fn enchantment_level_name(id: i32, level: i32) -> String {
    const ROMAN: [&str; 10] = ["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"];
    let lv = if (1..=10).contains(&level) { ROMAN[level as usize - 1].to_string() } else { format!("enchantment.level.{level}") };
    format!("{} {}", enchantment_name(id).unwrap_or(""), lv)
}

/// `Enchantment.canEnchant(stack)`.
pub fn enchantment_can_enchant(id: i32, stack: &mc_core::item::ItemStack) -> bool {
    let by_category = mc_core::enchant::category(id).can_enchant(stack.id);
    match id {
        // DamageEnchantment: an axe too
        16..=18 => matches!(stack.id, 258 | 271 | 275 | 279 | 286) || by_category,
        // EfficiencyEnchantment, SilkTouchEnchantment: shears too
        32 | 33 => stack.id == 359 || by_category,
        // ThornsEnchantment: any armour
        7 => (298..=317).contains(&stack.id) || by_category,
        // UnbreakingEnchantment: anything that can take damage
        34 => stack.max_damage() > 0 || by_category,
        _ => by_category,
    }
}

/// `Enchantment.isCompatible`: `mc_core::enchant::is_compatible` (a is the new one, b the enchantment on the item).
pub fn enchantment_compatible(new: i32, on_item: i32) -> bool {
    mc_core::enchant::is_compatible(new, on_item)
}

/// `PlayerInventory.removeAll(item, metadata)`: -1 matches any.
pub fn remove_all(inv: &mut mc_core::inventory::PlayerInventory, item: i32, metadata: i32) -> i32 {
    let mut n = 0;
    for s in inv.items.iter_mut().chain(inv.armor.iter_mut()) {
        if let Some(st) = s {
            if (item <= -1 || st.id == item) && (metadata <= -1 || st.metadata == metadata) {
                n += st.size;
                *s = None;
            }
        }
    }
    if let Some(c) = &inv.cursor {
        if (item > -1 && c.id != item) || (metadata > -1 && c.metadata != metadata) {
            return n;
        }
        n += c.size;
        inv.cursor = None;
    }
    n
}

impl Net {
    /// `ServerPlayerEntity.setGameMode(mode)` of player `idx` (the packets logged at `tick`).
    pub(crate) fn set_game_mode(&mut self, world: &mut World, idx: usize, tick: i32, mode: i32) {
        let dim = self.players[idx].dim;
        self.in_dim(world, dim, |net, world| {
            let mode = net.clamp_game_mode(mode);
            net.drop_kept_spectator(&net.players[idx].name.clone());
            let eid = net.players[idx].eid;
            if let Some(Entity::Player(p)) = world.entity_map.get_mut(&eid) {
                p.game_mode = mode;
                crate::apply_game_mode(p);
                let pkt = crate::abilities_packet(&p.abilities);
                net.send(idx, tick, &pkt);
            }
            net.send(idx, tick, &mc_net::packets_gen::GameEvent { event: 3, data: mode });
            net.spectator_mode_changed(world, idx, mode);
        });
    }

    // ---- xp

    pub(super) fn cmd_xp(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.is_empty() {
            return Err(CmdErr::usage("commands.xp.usage"));
        }
        let mut s = args[0].as_str();
        let levels = s.ends_with('l') || s.ends_with('L');
        if levels && s.len() > 1 {
            s = &s[..s.len() - 1];
        }
        let mut amount = Self::parse_int(s)?;
        let negative = amount < 0;
        if negative {
            amount = amount.wrapping_mul(-1);
        }
        let idx = if args.len() > 1 { self.parse_player(world, src, &args[1])? } else { self.as_player(src)? };
        let name = self.players[idx].name.clone();
        let dim = self.players[idx].dim;
        let eid = self.players[idx].eid;
        if levels {
            let delta = if negative { amount.wrapping_neg() } else { amount };
            self.in_dim(world, dim, |net, w| {
                with_player(w, eid, |w, p| w.player_add_levels(p, delta));
                // ServerPlayerEntity.addXp: the client is told again, whatever the total
                net.players[idx].last_sent_xp = -1;
                net.drain_entity_events(w);
            });
            let key = if negative { "commands.xp.success.negative.levels" } else { "commands.xp.success.levels" };
            self.send_success(src, 0, key, vec![Tx::int(amount as i64), Tx::lit(name)]);
        } else {
            if negative {
                return Err(CmdErr::usage("commands.xp.failure.widthdrawXp"));
            }
            self.in_dim(world, dim, |net, w| {
                with_player(w, eid, |w, p| w.player_increase_xp(p, amount));
                net.drain_entity_events(w);
            });
            self.send_success(src, 0, "commands.xp.success", vec![Tx::int(amount as i64), Tx::lit(name)]);
        }
        Ok(())
    }

    // ---- tp

    pub(super) fn cmd_tp(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.is_empty() {
            return Err(CmdErr::usage("commands.tp.usage"));
        }
        // COMMANDS (`modern_commands`): a rotation (`x y z yaw pitch`) or `facing`
        if self.modern_commands && self.tp_modern(world, src, args)? {
            return Ok(());
        }
        let who = if args.len() != 2 && args.len() != 4 { self.as_player(src)? } else { self.parse_player(world, src, &args[0])? };
        let (dim, eid) = (self.players[who].dim, self.players[who].eid);
        if args.len() != 3 && args.len() != 4 {
            if args.len() == 1 || args.len() == 2 {
                let to = self.parse_player(world, src, &args[args.len() - 1])?;
                if self.players[to].dim != dim {
                    self.send_success(src, 0, "commands.tp.notSameDimension", Vec::new());
                    return Ok(());
                }
                let (x, y, z, yaw, pitch) = {
                    let p = self.player_ref(world, to);
                    (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch)
                };
                self.in_dim(world, dim, |net, w| {
                    with_player(w, eid, |w, p| w.player_start_riding(p, None));
                    net.drain_entity_events(w);
                    net.handler_teleport(w, who, x, y, z, yaw, pitch);
                    net.drain_entity_events(w);
                });
                let (a, b) = (self.players[who].name.clone(), self.players[to].name.clone());
                self.send_success(src, 0, "commands.tp.success", vec![Tx::lit(a), Tx::lit(b)]);
            }
        } else {
            let mut k = args.len() - 3;
            let (px, py, pz) = {
                let p = self.player_ref(world, who);
                (p.base.x, p.base.y, p.base.z)
            };
            let x = Self::parse_coordinate(px, &args[k], -30000000, 30000000)?;
            k += 1;
            let y = Self::parse_coordinate(py, &args[k], 0, 0)?;
            k += 1;
            let z = Self::parse_coordinate(pz, &args[k], -30000000, 30000000)?;
            let (yaw, pitch) = {
                let p = self.player_ref(world, who);
                (p.base.yaw, p.living.pitch)
            };
            self.in_dim(world, dim, |net, w| {
                with_player(w, eid, |w, p| w.player_start_riding(p, None));
                net.drain_entity_events(w);
                net.handler_teleport(w, who, x, y, z, yaw, pitch);
                net.drain_entity_events(w);
            });
            let name = self.players[who].name.clone();
            self.send_success(
                src,
                0,
                "commands.tp.success.coordinates",
                vec![Tx::lit(name), Tx::lit(jv::double_to_string(x)), Tx::lit(jv::double_to_string(y)), Tx::lit(jv::double_to_string(z))],
            );
        }
        Ok(())
    }

    // ---- give

    pub(super) fn cmd_give(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.len() < 2 {
            return Err(CmdErr::usage("commands.give.usage"));
        }
        let idx = self.parse_player(world, src, &args[0])?;
        // COMMANDS (`modern_commands`): an item by its name (`diamond_sword`, `minecraft:stone:1`); a number stays the id
        let named = if self.modern_commands && jv::parse_int(&args[1]).is_none() {
            Some(names::item(&args[1]).ok_or_else(|| CmdErr::cmd(&format!("There is no item called '{}'", args[1]), Vec::new()))?)
        } else {
            None
        };
        let id = match named {
            Some((id, _)) => id,
            None => Self::parse_int_min(&args[1], 1)?,
        };
        let mut count = 1;
        let mut damage = named.map_or(0, |n| n.1);
        // Item.BY_ID has 32000 entries: a larger id is an ArrayIndexOutOfBoundsException
        if id >= 32000 {
            return Err(CmdErr::throwable("ArrayIndexOutOfBoundsException"));
        }
        if mc_core::item::registered(id).is_none() {
            return Err(CmdErr::cmd("commands.give.notFound", vec![Tx::int(id as i64)]));
        }
        if args.len() >= 3 {
            count = Self::parse_int_range(&args[2], 1, 64)?;
        }
        if args.len() >= 4 {
            damage = Self::parse_int(&args[3])?;
        }
        let stack = mc_core::item::ItemStack::new(id, count, damage);
        let name = crate::item_names::display_name(id, stack.metadata);
        let (dim, eid) = (self.players[idx].dim, self.players[idx].eid);
        self.in_dim(world, dim, |net, w| {
            let dropped = with_player(w, eid, |w, p| w.player_drop_item(p, stack));
            if let Some(Entity::Item(it)) = dropped.and_then(|d| w.entity_map.get_mut(&d)) {
                it.pickup_delay = 0;
            }
            net.drain_entity_events(w);
        });
        let target = self.players[idx].name.clone();
        self.send_success(src, 0, "commands.give.success", vec![Tx::lit(name), Tx::int(id as i64), Tx::int(count as i64), Tx::lit(target)]);
        Ok(())
    }

    // ---- effect

    pub(super) fn cmd_effect(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.len() < 2 {
            return Err(CmdErr::usage("commands.effect.usage"));
        }
        let idx = self.parse_player(world, src, &args[0])?;
        let name = self.players[idx].name.clone();
        let (dim, eid) = (self.players[idx].dim, self.players[idx].eid);
        if args[1] == "clear" {
            if self.player_ref(world, idx).living.effects.is_empty() {
                return Err(CmdErr::cmd("commands.effect.failure.notActive.all", vec![Tx::lit(name)]));
            }
            self.in_dim(world, dim, |net, w| {
                with_player(w, eid, |w, p| w.player_clear_effects(p));
                net.drain_entity_events(w);
            });
            self.send_success(src, 0, "commands.effect.success.removed.all", vec![Tx::lit(name)]);
            return Ok(());
        }
        // COMMANDS (`modern_commands`): an effect by its name (`speed`, `minecraft:instant_health`); a number stays the id
        let id = if self.modern_commands && jv::parse_int(&args[1]).is_none() {
            names::effect(&args[1]).ok_or_else(|| CmdErr::cmd(&format!("There is no effect called '{}'", args[1]), Vec::new()))?
        } else {
            Self::parse_int_min(&args[1], 1)?
        };
        let mut duration = 600;
        let mut seconds = 30;
        let mut amplifier = 0;
        let Some(key) = effect_key(id) else { return Err(CmdErr::cmd("commands.effect.notFound", vec![Tx::int(id as i64)])) };
        if args.len() >= 3 {
            seconds = Self::parse_int_range(&args[2], 0, 1_000_000)?;
            duration = if effect_is_instant(id) { seconds } else { seconds.wrapping_mul(20) };
        } else if effect_is_instant(id) {
            duration = 1;
        }
        if args.len() >= 4 {
            amplifier = Self::parse_int_range(&args[3], 0, 255)?;
        }
        if seconds == 0 {
            if !self.player_ref(world, idx).living.has_effect(id) {
                return Err(CmdErr::cmd("commands.effect.failure.notActive", vec![Tx::key(key), Tx::lit(name)]));
            }
            self.in_dim(world, dim, |net, w| {
                with_player(w, eid, |w, p| w.player_remove_effect(p, id));
                net.drain_entity_events(w);
            });
            self.send_success(src, 0, "commands.effect.success.removed", vec![Tx::key(key), Tx::lit(name)]);
        } else {
            self.in_dim(world, dim, |net, w| {
                with_player(w, eid, |w, p| w.player_add_effect(p, mc_core::entity::EffectInstance::new(id, duration, amplifier)));
                net.drain_entity_events(w);
            });
            self.send_success(
                src,
                0,
                "commands.effect.success",
                vec![Tx::key(key), Tx::int(id as i64), Tx::int(amplifier as i64), Tx::lit(name), Tx::int(seconds as i64)],
            );
        }
        Ok(())
    }

    // ---- enchant

    pub(super) fn cmd_enchant(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.len() < 2 {
            return Err(CmdErr::usage("commands.enchant.usage"));
        }
        let idx = self.parse_player(world, src, &args[0])?;
        // Enchantment.BY_ID.length is 256
        // COMMANDS (`modern_commands`): an enchantment by its name (`sharpness`, `minecraft:fire_aspect`); a number stays the id
        let id = if self.modern_commands && jv::parse_int(&args[1]).is_none() {
            names::enchantment(&args[1]).ok_or_else(|| CmdErr::cmd(&format!("There is no enchantment called '{}'", args[1]), Vec::new()))?
        } else {
            Self::parse_int_range(&args[1], 0, 255)?
        };
        let mut level = 1;
        let held = {
            let p = self.player_ref(world, idx);
            p.inventory.items[p.held_idx()].clone()
        };
        let Some(stack) = held else { return Err(CmdErr::cmd("commands.enchant.noItem", Vec::new())) };
        if enchantment_name(id).is_none() {
            return Err(CmdErr::cmd("commands.enchant.notFound", vec![Tx::int(id as i64)]));
        }
        if !enchantment_can_enchant(id, &stack) {
            return Err(CmdErr::cmd("commands.enchant.cantEnchant", Vec::new()));
        }
        if args.len() >= 3 {
            level = Self::parse_int_range(&args[2], mc_core::enchant::min_level(id), mc_core::enchant::max_level(id))?;
        }
        if let Some(tag) = &stack.nbt {
            if let Some(mc_core::nbt::Nbt::List(list)) = tag.get("ench") {
                for e in list.elements.iter() {
                    if let mc_core::nbt::Nbt::Compound(c) = e {
                        let short = |k: &str| match c.get(k) {
                            Some(mc_core::nbt::Nbt::Short(v)) => *v as i32,
                            _ => 0,
                        };
                        let other = short("id");
                        if enchantment_name(other).is_some() && !enchantment_compatible(id, other) {
                            return Err(CmdErr::cmd(
                                "commands.enchant.cantCombine",
                                vec![Tx::lit(enchantment_level_name(id, level)), Tx::lit(enchantment_level_name(other, short("lvl")))],
                            ));
                        }
                    }
                }
            }
        }
        let (dim, eid) = (self.players[idx].dim, self.players[idx].eid);
        self.in_dim(world, dim, |_, w| {
            with_player(w, eid, |_, p| {
                let slot = p.held_idx();
                if let Some(st) = p.inventory.items[slot].as_mut() {
                    mc_core::enchant::add_enchantment(st, id, level);
                }
            });
        });
        self.send_success(src, 0, "commands.enchant.success", Vec::new());
        Ok(())
    }

    // ---- spawnpoint

    pub(super) fn cmd_spawnpoint(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        let idx = if args.is_empty() { self.as_player(src)? } else { self.parse_player(world, src, &args[0])? };
        let (dim, eid) = (self.players[idx].dim, self.players[idx].eid);
        let name = self.players[idx].name.clone();
        let pos = if args.len() == 4 {
            let big = 30_000_000;
            let x = Self::parse_int_range(&args[1], -big, big)?;
            // (the player's world rows: 0..=256 in vanilla, the bounds of an extended world)
            let (lo, hi) = self.in_dim(world, dim, |_, w| (w.min_y(), w.max_y()));
            let y = Self::parse_int_range(&args[2], lo, hi)?;
            let z = Self::parse_int_range(&args[3], -big, big)?;
            (x, y, z)
        } else {
            if args.len() > 1 {
                return Err(CmdErr::usage("commands.spawnpoint.usage"));
            }
            self.player_block_pos(world, idx)
        };
        self.in_dim(world, dim, |_, w| {
            with_player(w, eid, |_, p| {
                p.spawn_point = Some(pos);
                p.respawn_forced = true;
            });
        });
        self.send_success(src, 0, "commands.spawnpoint.success", vec![Tx::lit(name), Tx::int(pos.0 as i64), Tx::int(pos.1 as i64), Tx::int(pos.2 as i64)]);
        Ok(())
    }

    // ---- setworldspawn (PT3, an extension: 1.7's command, not in 1.6.4)

    /// `/setworldspawn [x y z]`: the overworld's spawn point (`WorldInfo.setSpawnPosition`), saved with the level data (`save_requested`,
    /// as `save-all`), and told to every player (packet 6). Without coordinates: the executor's block (the console's is the origin).
    pub(super) fn cmd_setworldspawn(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        let pos = match args.len() {
            0 => self.source_block_pos(world, src),
            3 => {
                let big = 30_000_000;
                let (lo, hi) = self.in_dim(world, 0, |_, w| (w.min_y(), w.max_y()));
                (Self::parse_int_range(&args[0], -big, big)?, Self::parse_int_range(&args[1], lo, hi)?, Self::parse_int_range(&args[2], -big, big)?)
            }
            _ => {
                // (a plain line: the usage is not in the lang file the clients have)
                self.source_message(src, &Tx::lit("Usage: /setworldspawn [x y z]").red());
                return Ok(());
            }
        };
        // (one `WorldInfo` in vanilla: the Nether's and the End's views of it, which are copies here, follow the overworld's)
        for dim in [0, -1, 1] {
            if self.has_dimension(world, dim) {
                self.in_dim(world, dim, |_, w| w.spawn_point = pos);
            }
        }
        self.save_requested = true;
        let tick = self.ticks;
        for i in 0..self.players.len() {
            self.send(i, tick, &SpawnPoint { x: pos.0, y: pos.1, z: pos.2 });
        }
        self.source_message(src, &Tx::lit(format!("Set the world spawn point to {}, {}, {}", pos.0, pos.1, pos.2)));
        Ok(())
    }

    // ---- clear

    pub(super) fn cmd_clear(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        let idx = if args.is_empty() { self.as_player(src)? } else { self.parse_player(world, src, &args[0])? };
        let item = if args.len() >= 2 { Self::parse_int_min(&args[1], 1)? } else { -1 };
        let metadata = if args.len() >= 3 { Self::parse_int_min(&args[2], 0)? } else { -1 };
        let (dim, eid) = (self.players[idx].dim, self.players[idx].eid);
        let name = self.players[idx].name.clone();
        let tick = self.ticks;
        let removed = self.in_dim(world, dim, |net, w| {
            let (n, creative, cursor) = with_player(w, eid, |_, p| {
                let n = remove_all(&mut p.inventory, item, metadata);
                (n, p.abilities.creative_mode, p.inventory.cursor.clone())
            });
            // playerMenu.updateListeners()
            if let Some(Entity::Player(p)) = w.entity_map.get(&eid) {
                let p = p.clone();
                net.menu_update_player(&p, idx, true);
            }
            // use(): the cursor stack goes to the client (survival only)
            if !creative {
                net.send(idx, tick, &mc_net::packets_gen::InventoryMenuSlotContent { menuId: -1, slot: -1, item: cursor.as_ref().map(crate::tracker::net_item) });
            }
            net.drain_entity_events(w);
            n
        });
        if removed == 0 {
            return Err(CmdErr::cmd("commands.clear.failure", vec![Tx::lit(name)]));
        }
        self.send_success(src, 0, "commands.clear.success", vec![Tx::lit(name), Tx::int(removed as i64)]);
        Ok(())
    }

    // ---- playsound

    pub(super) fn cmd_playsound(&mut self, world: &mut World, src: &Source, args: &[String]) -> R<()> {
        if args.len() < 2 {
            return Err(CmdErr::usage("commands.playsound.usage"));
        }
        let mut k = 0;
        let sound = args[k].clone();
        k += 1;
        let idx = self.parse_player(world, src, &args[k])?;
        k += 1;
        let (bx, by, bz) = self.player_block_pos(world, idx);
        let (mut x, mut y, mut z) = (bx as f64, by as f64, bz as f64);
        let (mut volume, mut pitch, mut min_volume) = (1.0f64, 1.0f64, 0.0f64);
        if args.len() > k {
            x = Self::parse_coordinate(x, &args[k], -30000000, 30000000)?;
            k += 1;
        }
        if args.len() > k {
            y = Self::parse_coordinate(y, &args[k], 0, 0)?;
            k += 1;
        }
        if args.len() > k {
            z = Self::parse_coordinate(z, &args[k], -30000000, 30000000)?;
            k += 1;
        }
        if args.len() > k {
            volume = Self::parse_double_range(&args[k], 0.0, f32::MAX as f64)?;
            k += 1;
        }
        if args.len() > k {
            pitch = Self::parse_double_range(&args[k], 0.0, 2.0)?;
            k += 1;
        }
        if args.len() > k {
            min_volume = Self::parse_double_range(&args[k], 0.0, 1.0)?;
        }
        let range = if volume > 1.0 { volume * 16.0 } else { 16.0 };
        let (px, py, pz) = {
            let p = self.player_ref(world, idx);
            (p.base.x, p.base.y, p.base.z)
        };
        let (dx, dy, dz) = (px - x, py - y, pz - z);
        // Entity.distanceTo: MathHelper.sqrt returns a float
        let dist = mc_core::math_helper::sqrt_d(dx * dx + dy * dy + dz * dz) as f64;
        let name = self.players[idx].name.clone();
        let (at, vol) = if dist > range {
            if min_volume <= 0.0 {
                return Err(CmdErr::cmd("commands.playsound.playerTooFar", vec![Tx::lit(name)]));
            }
            let (ex, ey, ez) = (x - px, y - py, z - pz);
            let len = (ex * ex + ey * ey + ez * ez).sqrt();
            let (mut sx, mut sy, mut sz) = (px, py, pz);
            if len > 0.0 {
                sx += ex / len * 2.0;
                sy += ey / len * 2.0;
                sz += ez / len * 2.0;
            }
            ((sx, sy, sz), min_volume as f32)
        } else {
            ((x, y, z), volume as f32)
        };
        let mut p8 = ((pitch as f32) * 63.0f32) as i32;
        p8 = p8.clamp(0, 255);
        let pkt = mc_net::packets_gen::SoundEvent {
            name: mc_net::JString::from(sound.as_str()),
            x: (at.0 * 8.0) as i32,
            y: (at.1 * 8.0) as i32,
            z: (at.2 * 8.0) as i32,
            volume: vol,
            pitch: p8,
        };
        let tick = self.ticks;
        self.send(idx, tick, &pkt);
        self.send_success(src, 0, "commands.playsound.success", vec![Tx::lit(sound), Tx::lit(name)]);
        Ok(())
    }
}
