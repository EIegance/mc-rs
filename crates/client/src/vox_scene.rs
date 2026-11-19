//! VOX-UI: the menu scenes of the overhaul's screens (`--menu`, `menu_scene.rs`), with made-up data fed through the real `MCRS|Vox` decoder
//! ([`crate::vox_ui::on_message`]), so a screenshot shows exactly what a server's messages would draw. Keys: `prof=` (the profession id, default 1 the
//! farmer), `level=` (1..=5), `tab=trades|needs|village`, `soldout=1` (the selected offer is used up), `select=<n>` (the selected offer).

use crate::menu_scene::MenuSpec;
use crate::player::{OpenContainer, SandboxPlayer, SharedPlayer};
use crate::screen::Screen;
use crate::Ctx;
use mc_core::item::ItemStack;
use mc_net::vox_channel as ch;

fn key<T: std::str::FromStr>(spec: &MenuSpec, k: &str, default: T) -> T {
    spec.keys.get(k).and_then(|v| v.trim().parse().ok()).unwrap_or(default)
}

fn feed(m: &ch::Message) {
    if let Ok(b) = ch::encode(m) {
        crate::vox_ui::on_message(&b);
    }
}

/// (cost A, cost B, result, uses, max) of the made-up offers: the farmer's of 1.14, then a bow so a long tooltip shows over the list.
fn offers(prof: u8) -> Vec<(ItemStack, Option<ItemStack>, ItemStack, i32, i32)> {
    let s = ItemStack::new;
    let em = |n| s(388, n, 0);
    if prof == 4 {
        return vec![
            (s(280, 32, 0), None, em(1), 0, 16),
            (em(1), None, s(262, 16, 0), 0, 12),
            (s(13, 10, 0), Some(em(1)), s(318, 10, 0), 12, 12),
            (s(318, 26, 0), None, em(1), 3, 12),
            (em(2), None, s(261, 1, 0), 0, 12),
            (s(287, 14, 0), None, em(1), 0, 16),
            (em(3), Some(s(280, 4, 0)), s(261, 1, 0), 0, 3),
            (s(288, 24, 0), None, em(1), 0, 12),
        ];
    }
    vec![
        (s(296, 20, 0), None, em(1), 0, 16),
        (s(392, 26, 0), None, em(1), 16, 16),
        (s(391, 22, 0), None, em(1), 2, 16),
        (em(1), None, s(297, 6, 0), 0, 16),
        (s(86, 6, 0), None, em(1), 0, 12),
        (em(1), None, s(400, 4, 0), 0, 12),
        (em(1), None, s(260, 4, 0), 0, 16),
        (s(360, 4, 0), None, em(1), 0, 12),
        (em(3), None, s(357, 18, 0), 0, 12),
        (em(1), Some(s(296, 3, 0)), s(354, 1, 0), 0, 12),
    ]
}

/// The workstation screen of a made-up composter (`worker=0` for a station nobody works at, `unknown=1` for the incomplete note).
pub fn station(_ctx: &mut Ctx, spec: &MenuSpec) -> Box<dyn Screen> {
    use mc_core::vox_ext::station::req;
    crate::vox_ui::new_connection();
    feed(&ch::Message::Hello { parts: 0xFF });
    let prof: u8 = key(spec, "prof", 1);
    let worker: u8 = key(spec, "worker", 2);
    let r = |level: u8, kind: u8, have: i16, want: i16| ch::StationReq { level, kind, have, want };
    let reqs = if prof == 15 {
        vec![r(2, req::MORALE, 42, 30), r(2, req::XP, 34, 10), r(3, req::XP, 34, 70), r(4, req::MORALE, 42, 60), r(4, req::BARRACKS, 0, 1), r(4, req::XP, 34, 150), r(5, req::XP, 34, 250), r(5, req::HAPPINESS, 64, 60)]
    } else {
        vec![
            r(2, req::FARMLAND, 12, 16),
            r(2, req::PLANTED, 20, 8),
            r(2, req::XP, 34, 10),
            r(3, req::XP, 34, 70),
            r(4, req::FARMLAND, 12, 32),
            r(4, req::CROP_KINDS, 1, 3),
            r(4, req::CHEST, 1, 1),
            r(4, req::XP, 34, 150),
            r(5, req::XP, 34, 250),
            r(5, req::HAPPINESS, 64, 60),
        ]
    };
    let item = |item: i16, count: u8| ch::StoreItem { item, damage: 0, count };
    feed(&ch::Message::Station {
        x: 0,
        y: 64,
        z: 0,
        prof,
        worker_level: worker,
        worker_xp: 34,
        unknown: spec.keys.get("unknown").is_some_and(|v| v == "1"),
        store: vec![item(296, 64), item(296, 40), item(392, 23), item(391, 9), item(297, 6), item(351, 3), item(295, 12)],
        reqs,
    });
    // (the message would open the screen in a game; the scene opens it itself)
    let _ = crate::vox_ui::take_open_station();
    Box::new(crate::vox_station_screen::VoxStationScreen::new())
}

/// The trade screen of a made-up villager (VOX-UI shots): the Hello, the Ui flags, the Offers, the Needs, the Happy split, the XP Progress and the station store.
pub fn trade(_ctx: &mut Ctx, spec: &MenuSpec) -> Box<dyn Screen> {
    let prof: u8 = key(spec, "prof", 1);
    let level: u8 = key(spec, "level", 2);
    let select: usize = key(spec, "select", 0);
    let window = 3i8;
    let entity = 4242;
    crate::vox_ui::new_connection();
    feed(&ch::Message::Hello { parts: 0xFF });
    feed(&ch::Message::Ui { flags: ch::ui::NEED_HINTS | ch::ui::HAPPY_PARTS | ch::ui::PRICE | ch::ui::VILLAGE_WORK });
    let list = offers(prof);
    let wire = |s: &ItemStack| ch::WireSlot::new(s.id as i16, s.size as i8, s.metadata as i16);
    let rows = list
        .iter()
        .enumerate()
        .map(|(i, (a, b, r, uses, max))| ch::OfferRow { a: wire(a), b: b.as_ref().map_or_else(ch::WireSlot::empty, wire), r: wire(r), uses: *uses as i16, max: *max as i16, tier: (i / 2 + 1).min(5) as u8 })
        .collect();
    feed(&ch::Message::Offers { window, entity, prof, level, offers: rows });
    let need = |need: u8, state: u8, hint: u8, have: i16, want: i16| ch::NeedRow { need, state, hint, have, want };
    feed(&ch::Message::Needs {
        entity,
        progress: 1.5,
        days_next: 2,
        bad_days: 0,
        needs: vec![
            need(0, 0, 0, 0, 0),
            need(1, 0, 0, 0, 0),
            need(2, 1, ch::hint::NOT_ENOUGH_DECOR, 2, 3),
            need(3, 0, 0, 0, 0),
            need(4, 1, ch::hint::NOT_AT_BELL, 0, 0),
            need(5, 0, 0, 0, 0),
            need(6, 0, 0, 0, 0),
            need(7, 1, ch::hint::WORK_AREA_TOO_SMALL, 12, 24),
            need(10, 1, 0, 0, 0),
        ],
        happiness: 64,
        size_pct: -10,
        happy_pct: -6,
        mourn_pct: 15,
        mourn_days: 3,
        days_to_reroll: 4,
        supply_iron: 12,
        supply_diamond: 2,
    });
    feed(&ch::Message::Happy { village: 7, needs: 30, needs_max: 50, safety: 19, leisure: 15, rows: Vec::new() });
    feed(&ch::Message::Progress { window, entity, xp: 34, from: 10, to: 70, locked: false, needs: Vec::new() });
    let item = |item: i16, count: u8| ch::StoreItem { item, damage: 0, count };
    feed(&ch::Message::Stores { village: 7, stores: vec![ch::StoreRow { x: 0, y: 64, z: 0, prof, carrying: false, items: vec![item(296, 64), item(296, 40), item(392, 23), item(391, 9), item(297, 6), item(351, 3)] }] });
    let player: SharedPlayer = std::rc::Rc::new(std::cell::RefCell::new(SandboxPlayer::new()));
    {
        let mut offers_core = Vec::new();
        for (a, b, r, uses, max) in &list {
            let mut o = mc_core::village::TradeOffer::new(a.clone(), b.clone(), r.clone());
            o.uses = *uses;
            o.max_uses = *max;
            offers_core.push(o);
        }
        let ctx = mc_core::menu::TradeCtx { villager: 1, offers: offers_core, offer_index: select as i32, current: None };
        let mut open = OpenContainer::new(mc_core::menu::MenuKind::Trade(ctx), "Villager");
        open.menu.client = true;
        if let Some((a, b, _, _, _)) = list.get(select) {
            open.menu.grid[0] = Some(a.clone());
            open.menu.grid[1] = b.clone();
        }
        let mut p = player.borrow_mut();
        // (the hotbar and the inventory: a bow, the farmer's goods, emeralds)
        let inv = [(0, 261, 1), (1, 388, 23), (2, 296, 64), (3, 392, 30), (4, 297, 12), (9, 391, 22), (10, 86, 6), (18, 388, 64), (27, 260, 5)];
        for (slot, id, n) in inv {
            p.inv.items[slot] = Some(ItemStack::new(id, n, 0));
        }
        p.open = Some(open);
    }
    let tab = spec.keys.get("tab").cloned().unwrap_or_default();
    let mut s = crate::container_screens::ContainerScreen::new(player);
    s.scene_vox_tab(&tab);
    Box::new(s)
}
