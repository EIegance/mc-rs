//! The server's side of `MCRS|Vox` (see `mc_net::vox_channel`; the Balanced Villager Overhaul, `docs/extensions/villagers/PLAN.md` 2.3, 2.4 and 6): a Rust
//! client lists the channel in its `REGISTER`; a world with the overhaul on answers with `Hello`, and from then on the trading screen gets `Offers` and
//! `Needs` (after the vanilla `MC|TrList`, which a client with the channel ignores), a click on an offer is a `Pick` (the 1.14 click-to-fill), and the Ledger
//! (the block, or the Consul) shows the village (`VillageInfo`), where a King's `VillageEdit` is checked and applied. With the overhaul off the channel is
//! ignored altogether: not one byte is sent.

use mc_core::item::ItemStack;
use mc_core::village::TradeOffer;
use mc_core::vox_ext::ledger::{self, Edit, EditError, Role};
use mc_core::vox_ext::types::{Need, NeedState, Prof};
use mc_core::vox_ext::{view, VoxVillager};
use mc_core::world::vox_view::VillagerInfo;
use mc_core::world::World;
use mc_net::packets::CustomPayload;
use mc_net::packets_gen::ChatMessage;
use mc_net::vox_channel::{self as ch, Message};
use mc_net::JString;

use crate::Net;

/// How near (blocks) a player must be to a village's Ledger to edit it.
const EDIT_REACH: f64 = 48.0;

/// An item stack on the wire.
pub fn wire_slot(s: &ItemStack) -> ch::WireSlot {
    let mut out = mc_net::Out::new();
    if out.item(&Some(crate::tracker::net_item(s))).is_err() {
        return ch::WireSlot::empty();
    }
    ch::WireSlot::from_vanilla(&out.buf).unwrap_or_else(ch::WireSlot::empty)
}

/// The Offers message of a trader menu: `window`, the villager's network id, and its offers (the tier from the overhaul's own list when it matches).
pub fn offers_message(window: i32, network_id: i32, vox: &VoxVillager, offers: &[TradeOffer]) -> Message {
    let rows = offers
        .iter()
        .take(ch::MAX_OFFERS)
        .enumerate()
        .map(|(i, o)| ch::OfferRow {
            a: wire_slot(&o.primary),
            b: o.secondary.as_ref().map_or_else(ch::WireSlot::empty, wire_slot),
            r: wire_slot(&o.result),
            uses: o.uses.clamp(0, i32::from(i16::MAX)) as i16,
            max: o.max_uses.clamp(0, i32::from(i16::MAX)) as i16,
            tier: if vox.offers.len() == offers.len() { vox.offers[i].tier } else { 0 },
        })
        .collect();
    Message::Offers { window: window as i8, entity: network_id, prof: vox.prof.id(), level: vox.level.clamp(0, 5) as u8, offers: rows }
}

/// The hint of an unmet need until the dawn job stores richer ones (the codes are `mc_net::vox_channel::hint`).
pub fn default_hint(need: Need, vox: &VoxVillager) -> u8 {
    match need {
        Need::HomeBed => ch::hint::NO_BED,
        Need::HomeSpace => ch::hint::HOME_TOO_SMALL,
        Need::HomeDecor => ch::hint::NOT_ENOUGH_DECOR,
        Need::Food => ch::hint::NO_FOOD,
        Need::Social => ch::hint::NOT_AT_BELL,
        Need::Freedom | Need::GuardOutside => ch::hint::NO_WAY_OUT,
        Need::RoleBasic if vox.job.is_none() => ch::hint::NO_WORKSTATION,
        Need::RoleBasic | Need::RoleAdvanced => ch::hint::WORK_AREA_TOO_SMALL,
        Need::GuardMorale => ch::hint::GUARD_MORALE_LOW,
        Need::Family => ch::hint::FEW_BEDS,
    }
}

/// The Needs message of a villager: its levelling, the rows of the panel (not-applicable needs left out) and the village's numbers (happiness 255 when
/// the villager's village has no record).
pub fn needs_message(world: &World, eid: u64, network_id: i32) -> Option<Message> {
    let vox = world.vox.as_ref()?;
    let v = world.vox_villager(eid)?;
    let rows: Vec<ch::NeedRow> = view::need_states(&vox.cfg, v)
        .into_iter()
        .filter(|(_, s)| *s != NeedState::NotApplicable)
        .take(ch::MAX_NEEDS)
        .map(|(n, s)| {
            let (hint, have) = match s {
                NeedState::Met => (ch::hint::NONE, 0),
                NeedState::Warn => (ch::hint::LEVEL_WARNING, i16::from(view::days_to_decay(&vox.cfg, v))),
                _ => (default_hint(n, v), 0),
            };
            ch::NeedRow { need: n as u8, state: s as u8, hint, have, want: 0 }
        })
        .collect();
    let (stats, supply) = match world.vox_village_of_villager(eid).and_then(|vi| world.vox_village_stats(vi).map(|s| (vi, s))) {
        Some((vi, (stats, _))) => (Some(stats), (vox.villages[vi].supply_iron, vox.villages[vi].supply_diamond)),
        None => (None, (0, 0)),
    };
    Some(Message::Needs {
        entity: network_id,
        progress: v.progress,
        days_next: view::days_next(&vox.cfg, v),
        bad_days: v.bad_days.clamp(0, 255) as u8,
        needs: rows,
        happiness: stats.map_or(255, |s| s.happiness),
        size_pct: stats.map_or(0, |s| s.size_pct),
        happy_pct: stats.map_or(0, |s| s.happy_pct),
        mourn_pct: stats.map_or(0, |s| s.mourn_pct),
        mourn_days: stats.map_or(0, |s| s.mourn_days),
        days_to_reroll: stats.map_or(0, |s| s.days_to_reroll),
        supply_iron: supply.0.clamp(0, i32::from(i16::MAX)) as i16,
        supply_diamond: supply.1.clamp(0, i32::from(i16::MAX)) as i16,
    })
}

/// The VillageInfo message of village `vi` for a player of that name.
pub fn village_info_message(world: &World, vi: usize, player: &str) -> Option<Message> {
    let vox = world.vox.as_ref()?;
    let v = vox.villages.get(vi)?;
    let (stats, villagers) = world.vox_village_stats(vi)?;
    let role = match ledger::role_of(v, player) {
        Role::Stranger => ch::ROLE_STRANGER,
        Role::Member => ch::ROLE_MEMBER,
        Role::King => ch::ROLE_KING,
    };
    let rows = villagers.iter().take(ch::MAX_VILLAGERS).map(|i: &VillagerInfo| villager_row(&vox.cfg, i)).collect();
    Some(Message::VillageInfo {
        village: v.id,
        role,
        name: v.name.clone(),
        kingdom: ledger::kingdom_name(vox, v),
        kings: v.kings.iter().take(ch::MAX_KINGS).cloned().collect(),
        members: v.members.iter().take(ch::MAX_MEMBERS).cloned().collect(),
        ledger: v.ledger.map(|l| [l.x, l.y, l.z]),
        invite_only: v.invite_only,
        happiness: stats.happiness,
        population: stats.population,
        size_pct: stats.size_pct,
        mourn_pct: stats.mourn_pct,
        mourn_days: stats.mourn_days,
        guard_morale: stats.guard_morale,
        villagers: rows,
    })
}

fn villager_row(cfg: &mc_core::vox_ext::VoxConfig, i: &VillagerInfo) -> ch::VillagerRow {
    let states = view::need_states(cfg, &i.vox);
    ch::VillagerRow {
        entity: i.network_id,
        prof: i.vox.prof.id(),
        level: i.vox.level.clamp(0, 5) as u8,
        days_next: view::days_next(cfg, &i.vox),
        bad_days: i.vox.bad_days.clamp(0, 255) as u8,
        need_bits: (view::bits_of(&states) & 0xFFFF) as u16,
    }
}

/// The edit a `VillageEdit` asks for (`None`: an operation this server does not know).
pub fn edit_of(op: u8, text: &str) -> Option<Edit> {
    let t = text.trim().to_string();
    Some(match op {
        ch::EDIT_RENAME => Edit::Rename(t),
        ch::EDIT_ADD_KING => Edit::AddKing(t),
        ch::EDIT_REMOVE_KING => Edit::RemoveKing(t),
        ch::EDIT_ADD_MEMBER => Edit::AddMember(t),
        ch::EDIT_REMOVE_MEMBER => Edit::RemoveMember(t),
        ch::EDIT_JOIN => Edit::Join,
        ch::EDIT_SET_KINGDOM => Edit::SetKingdom(t),
        ch::EDIT_INVITE_ONLY => Edit::InviteOnly(t == "1"),
        ch::EDIT_LEAVE => Edit::Leave,
        _ => return None,
    })
}

/// The parts bits of Hello (bit 0 levels, 1 economy, 2 happiness, 3 guards, 4 patrols, 5 cleric magic, 6 village life, 7 hostile).
pub fn parts_bits(p: mc_core::vox_ext::VoxParts) -> u8 {
    p.bits()
}

impl Net {
    pub(crate) fn vox_send(&mut self, to: usize, m: &Message) {
        let Ok(data) = ch::encode(m) else { return };
        let tick = self.ticks;
        let size = data.len() as i32;
        self.send(to, tick, &CustomPayload { channel: JString::from(ch::CHANNEL), size, data: Some(data) });
    }

    pub(crate) fn vox_chat(&mut self, idx: usize, text: &str) {
        let json = crate::commands::Tx::lit(text).to_json();
        let tick = self.ticks;
        self.send_chat(idx, tick, &ChatMessage { message: JString::from(json.as_str()), system: true });
    }

    /// `REGISTER` from player `idx`: a client that lists `MCRS|Vox`, in a world with the overhaul on, is sent the Hello, once.
    pub(crate) fn vox_register(&mut self, world: &World, idx: usize, data: Option<&[u8]>) {
        let Some(vox) = world.vox.as_ref() else { return };
        if self.players[idx].vox_registered || !data.is_some_and(ch::registers) {
            return;
        }
        self.players[idx].vox_registered = true;
        self.vox_send(idx, &Message::Hello { parts: parts_bits(vox.cfg.parts) });
    }

    /// A trader menu was opened by player `idx` (window `window`): the Offers and the Needs of the villager, for a client that registered the channel.
    pub(crate) fn vox_trader_opened(&mut self, world: &World, idx: usize, window: i32, villager: u64, offers: &[TradeOffer]) {
        if !self.players[idx].vox_registered || world.vox.is_none() {
            return;
        }
        let (Some(vox), Some(nid)) = (world.vox_villager(villager), world.entity_map.get(&villager).map(|e| e.base().network_id)) else { return };
        let offers = offers_message(window, nid, vox, offers);
        self.vox_send(idx, &offers);
        if let Some(n) = needs_message(world, villager, nid) {
            self.vox_send(idx, &n);
        }
    }

    /// A right-click on a Consul: with the channel, the Ledger UI of its village opens instead of a trading window. True when it did.
    pub(crate) fn vox_consul_opens(&mut self, world: &World, idx: usize, villager: u64) -> bool {
        if !self.players[idx].vox_registered || world.vox_villager(villager).is_none_or(|v| v.prof != Prof::Consul) {
            return false;
        }
        match world.vox_village_of_villager(villager) {
            Some(vi) => self.vox_show_village(world, idx, vi),
            None => self.vox_chat(idx, "This village has no Ledger yet."),
        }
        true
    }

    /// The Ledger block was used: the Ledger UI of the village it belongs to.
    pub(crate) fn vox_open_ledger_block(&mut self, world: &World, idx: usize, pos: (i32, i32, i32)) {
        if !self.players[idx].vox_registered {
            return;
        }
        match world.vox_village_with_ledger(pos.0, pos.1, pos.2) {
            Some(vi) => self.vox_show_village(world, idx, vi),
            None => self.vox_chat(idx, "This Ledger is not part of a village yet."),
        }
    }

    fn vox_show_village(&mut self, world: &World, idx: usize, vi: usize) {
        let name = self.players[idx].name.clone();
        if let Some(m) = village_info_message(world, vi, &name) {
            self.vox_send(idx, &m);
        }
        // alpha 2: the Guards tab's rows (E1; nothing without patrols)
        if let Some(m) = crate::vox_patrol_net::guards_message(world, vi) {
            self.vox_send(idx, &m);
        }
    }

    /// Sends the titles the world queued (a village's tier-up, a conquest) to the registered players within 64 blocks of the village.
    pub(crate) fn vox_flush_titles(&mut self, world: &mut World) {
        let Some(vox) = world.vox.as_mut() else { return };
        if vox.rt.titles.is_empty() {
            return;
        }
        let titles = std::mem::take(&mut vox.rt.titles);
        for (kind, tier, name, at) in titles {
            for idx in 0..self.players.len() {
                if !self.players[idx].vox_registered {
                    continue;
                }
                let near = world.entity_map.get(&self.players[idx].eid).is_some_and(|p| {
                    let (dx, dz) = (p.base().x - f64::from(at.0), p.base().z - f64::from(at.2));
                    dx * dx + dz * dz <= 64.0 * 64.0
                });
                if near {
                    self.vox_send(idx, &Message::Title { kind, tier, name: name.clone() });
                }
            }
        }
    }

    /// `MCRS|Vox` from player `idx`: a Pick, a VillageEdit or an Inspect. Anything that does not decode, comes from a player the Hello was never sent to, or
    /// from a world with the overhaul off is ignored.
    pub(crate) fn vox_message(&mut self, world: &mut World, idx: usize, data: Option<&[u8]>) {
        if world.vox.is_none() || !self.players[idx].vox_registered {
            return;
        }
        let Some(Ok(m)) = data.map(ch::decode) else { return };
        match m {
            Message::Pick { window, offer } => self.vox_pick(world, idx, window, offer),
            Message::Inspect { entity } => {
                if let Some(eid) = world.vox_villager_by_network_id(entity) {
                    if self.vox_near(world, idx, eid) {
                        if let Some(n) = needs_message(world, eid, entity) {
                            self.vox_send(idx, &n);
                        }
                    }
                }
            }
            Message::VillageEdit { village, op, text } => self.vox_edit(world, idx, village, op, &text),
            Message::PatrolEdit { village, op, entity, patrol, sector, name } => self.vox_patrol_edit(world, idx, village, op, entity, patrol, sector, &name),
            _ => {}
        }
    }

    /// Whether the player is within a Ledger UI's reach of the entity.
    pub(crate) fn vox_near(&self, world: &World, idx: usize, eid: u64) -> bool {
        let (Some(p), Some(e)) = (world.entity_map.get(&self.players[idx].eid), world.entity_map.get(&eid)) else { return false };
        let (dx, dz) = (p.base().x - e.base().x, p.base().z - e.base().z);
        dx * dx + dz * dz <= EDIT_REACH * EDIT_REACH * 4.0
    }

    /// Pick: the offer's payments move from the inventory into the payment slots, when the player has that trade window open.
    fn vox_pick(&mut self, world: &mut World, idx: usize, window: i8, offer: u8) {
        if self.players[idx].open_id != i32::from(window) {
            return;
        }
        let eid = self.players[idx].eid;
        let open = matches!(world.entity_map.get(&eid), Some(mc_core::entity::Entity::Player(p)) if matches!(p.open_menu.as_ref().map(|m| &m.kind), Some(mc_core::menu::MenuKind::Trade(_))));
        if open {
            self.with_menu(world, idx, |m| {
                m.trade_fill(offer as usize);
            });
        }
    }

    /// VillageEdit: the permission is checked by `ledger::apply_edit`; the answer is a fresh VillageInfo, and a chat line when the edit was refused.
    fn vox_edit(&mut self, world: &mut World, idx: usize, village: i32, op: u8, text: &str) {
        let Some(edit) = edit_of(op, text) else { return };
        let Some(vox) = world.vox.as_mut() else { return };
        let Some(vi) = vox.villages.iter().position(|v| v.id == village) else { return };
        let name = self.players[idx].name.clone();
        let result = match vox.villages[vi].ledger {
            Some(l) => {
                let near = world.entity_map.get(&self.players[idx].eid).is_some_and(|p| {
                    let (dx, dz) = (p.base().x - f64::from(l.x), p.base().z - f64::from(l.z));
                    dx * dx + dz * dz <= EDIT_REACH * EDIT_REACH
                });
                if near {
                    let vox = world.vox.as_mut().expect("the overhaul is on");
                    ledger::apply_edit(vox, vi, &name, &edit)
                } else {
                    Err(EditError::TooFar)
                }
            }
            None => ledger::apply_edit(vox, vi, &name, &edit),
        };
        if let Err(e) = result {
            self.vox_chat(idx, e.text());
        }
        self.vox_show_village(world, idx, vi);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stack_goes_over_the_wire_and_back() {
        let s = ItemStack::new(388, 24, 0);
        assert_eq!(wire_slot(&s), ch::WireSlot::new(388, 24, 0));
    }

    #[test]
    fn offers_carry_stock_and_tier() {
        let mut o = TradeOffer::new(ItemStack::new(388, 3, 0), Some(ItemStack::new(265, 1, 0)), ItemStack::new(276, 1, 0));
        o.uses = 2;
        o.max_uses = 3;
        let mut v = VoxVillager::fresh(3);
        v.prof = Prof::Weaponsmith;
        v.level = 3;
        let Message::Offers { window, entity, prof, level, offers } = offers_message(5, 77, &v, &[o.clone(), o]) else { panic!() };
        assert_eq!((window, entity, prof, level, offers.len()), (5, 77, 9, 3, 2));
        assert_eq!((offers[0].uses, offers[0].max, offers[0].tier), (2, 3, 0));
        assert_eq!((offers[0].a.id, offers[0].b.id, offers[0].r.id), (388, 265, 276));
        // the whole message fits the channel
        assert!(ch::encode(&offers_message(5, 77, &v, &vec![TradeOffer::new(ItemStack::new(388, 1, 0), None, ItemStack::new(1, 1, 0)); 64])).is_ok());
    }

    #[test]
    fn an_edit_comes_out_of_the_wire_ops() {
        assert_eq!(edit_of(ch::EDIT_RENAME, "  Oakvale "), Some(Edit::Rename("Oakvale".into())));
        assert_eq!(edit_of(ch::EDIT_INVITE_ONLY, "1"), Some(Edit::InviteOnly(true)));
        assert_eq!(edit_of(ch::EDIT_INVITE_ONLY, "0"), Some(Edit::InviteOnly(false)));
        assert_eq!(edit_of(ch::EDIT_LEAVE, ""), Some(Edit::Leave));
        assert_eq!(edit_of(99, ""), None);
        assert_eq!(parts_bits(mc_core::vox_ext::VoxParts::default()), 0b1111);
    }

    #[test]
    fn every_need_has_a_hint() {
        let v = VoxVillager::fresh(0);
        for n in Need::ALL {
            assert_ne!(default_hint(n, &v), ch::hint::NONE, "{n:?}");
        }
        let mut w = v.clone();
        w.job = Some([1, 2, 3]);
        assert_eq!((default_hint(Need::RoleBasic, &v), default_hint(Need::RoleBasic, &w)), (ch::hint::NO_WORKSTATION, ch::hint::WORK_AREA_TOO_SMALL));
    }
}
