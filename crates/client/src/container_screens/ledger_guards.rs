//! VOX alpha 2 (E6): the Ledger's Guards tab (`docs/extensions/villagers/ALPHA2.md`, GUARDS-DESIGN "Ledger (Guards tab)"): the guards with rank, merit, morale, patrol,
//! level and gear, and the King's buttons (move a guard to the next patrol, pin its patrol to a sector, garrison, rename the patrol). The screen
//! (`vox_ledger_screen`) owns the widgets; this file is the rows' text, the choices the buttons make and the messages they send. Members and strangers read only:
//! the screen hides the buttons. Nobody has a name (user, round 17): a guard is its rank and its place in a patrol.

use crate::vox_ui::{self, GuardsInfo};
use mc_net::vox_channel as ch;

pub const MOVE: i32 = 30;
pub const PIN: i32 = 31;
pub const GARRISON: i32 = 32;
pub const RENAME: i32 = 33;

/// The height of one guard row (two lines).
pub const ROW_H: i32 = 20;

/// The 16 directions from east, turning towards south (the server counts a sector from +x towards +z): the eight compass points and the points between them.
const WIND16: [&str; 16] = ["East", "ESE", "South-east", "SSE", "South", "SSW", "South-west", "WSW", "West", "WNW", "North-west", "NNW", "North", "NNE", "North-east", "ENE"];
const GEAR: [&str; 4] = ["leather", "chain", "iron", "diamond"];

/// How many sectors the village has (the server sends it: 4, or 8 for a large village).
pub fn sector_count(info: &GuardsInfo) -> i8 {
    i8::try_from(info.sectors.clamp(1, 16)).unwrap_or(4)
}

/// The name of a sector by the direction of its middle ("South-east"), or "none".
pub fn sector_name(sector: i8, count: i8) -> &'static str {
    if sector < 0 || sector >= count || count < 1 {
        return "none";
    }
    let turns = (f64::from(sector) + 0.5) / f64::from(count);
    WIND16[(turns * 16.0).round() as usize % 16]
}

/// The line over the list: the tier, the coverage, the numbers.
pub fn header_line(g: &GuardsInfo) -> String {
    format!("{} - {} guard{}, {} patrol{}, {} % covered", mc_core::vox_ext::types::tier::name(g.tier), g.guards.len(), plural(g.guards.len()), g.patrols.len(), plural(g.patrols.len()), g.coverage)
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

/// The patrol's name ("I Century"), or "No patrol".
pub fn patrol_name(patrols: &[ch::PatrolRow], id: u8) -> &str {
    patrols.iter().find(|p| p.id == id).map_or("No patrol", |p| p.name.as_str())
}

/// The two lines of a guard's row: rank and patrol; level, morale, gear and billet.
pub fn guard_lines(g: &ch::GuardRow, patrols: &[ch::PatrolRow], garrison_note: bool) -> (String, String) {
    let first = format!("{}, {}", vox_ui::rank_name(g.rank), patrol_name(patrols, g.patrol));
    let mut second = format!(
        "{}, morale {}, {} / {}",
        mc_core::vox_ext::types::LEVEL_NAMES[(usize::from(g.level.max(1)) - 1).min(4)],
        g.morale,
        GEAR[usize::from(g.armour).min(3)],
        GEAR[usize::from(g.weapon).min(3)]
    );
    if g.billeted {
        second.push_str(", billeted");
    }
    if garrison_note {
        second.push_str(", garrison");
    }
    (first, second)
}

/// The merit text at the right of the first line.
pub fn merit_text(g: &ch::GuardRow) -> String {
    format!("Merit {}", g.merit)
}

/// The patrol after the guard's own (wrapping; the first when it has none): where "Move" sends it. `None` without patrols.
pub fn next_patrol(g: &ch::GuardRow, patrols: &[ch::PatrolRow]) -> Option<u8> {
    if patrols.is_empty() {
        return None;
    }
    let at = patrols.iter().position(|p| p.id == g.patrol);
    Some(patrols[at.map_or(0, |i| (i + 1) % patrols.len())].id)
}

/// The pin after `pin`: none, then each sector, then none again.
pub fn next_pin(pin: i8, count: i8) -> i8 {
    if pin + 1 >= count {
        -1
    } else {
        pin + 1
    }
}

/// The message the King's button `id` sends for the selected guard, or nothing (no selected guard, nothing to choose, an empty name). A member's click never gets
/// here (the buttons are hidden), and the server refuses a non-King anyway. `garrison` is what this screen sent (a row does not say whether a guard is a garrison
/// guard): the button toggles it.
pub fn edit_for(id: i32, village: i32, info: &GuardsInfo, selected: Option<i32>, name: &str, garrison: &mut std::collections::HashSet<i32>) -> Option<ch::Message> {
    let g = selected.and_then(|e| info.guards.iter().find(|g| g.entity == e))?;
    let edit = |op: u8, patrol: u8, sector: i8, name: &str| Some(ch::Message::PatrolEdit { village, op, entity: g.entity, patrol, sector, name: name.to_string() });
    match id {
        MOVE => edit(ch::PATROL_MOVE, next_patrol(g, &info.patrols)?, -1, ""),
        PIN => {
            let p = info.patrols.iter().find(|p| p.id == g.patrol)?;
            edit(ch::PATROL_PIN, p.id, next_pin(p.pin, sector_count(info)), "")
        }
        GARRISON => {
            let on = garrison.insert(g.entity);
            if !on {
                garrison.remove(&g.entity);
            }
            edit(ch::PATROL_GARRISON, u8::from(on), -1, "")
        }
        RENAME => {
            let name = name.trim();
            if name.is_empty() || g.patrol == 0 {
                return None;
            }
            edit(ch::PATROL_RENAME, g.patrol, -1, name)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patrol(id: u8, pin: i8, sector: i8) -> ch::PatrolRow {
        ch::PatrolRow { id, name: format!("P{id}"), pin, sector }
    }

    fn guard(entity: i32, rank: u8, patrol: u8) -> ch::GuardRow {
        ch::GuardRow { entity, rank, merit: 40, form: 2, morale: 70, patrol, level: 3, armour: 2, weapon: 1, billeted: true }
    }

    #[test]
    fn rows_say_rank_patrol_and_gear() {
        let ps = [ch::PatrolRow { id: 1, name: "I Century".into(), pin: -1, sector: 0 }];
        let (a, b) = guard_lines(&guard(5, 3, 1), &ps, false);
        assert_eq!(a, "Centurion, I Century");
        assert_eq!(b, "Journeyman, morale 70, iron / chain, billeted");
        assert_eq!(guard_lines(&guard(6, 0, 0), &ps, true).0, "Recruit, No patrol");
        assert!(guard_lines(&guard(6, 0, 0), &ps, true).1.ends_with(", garrison"));
        assert_eq!(merit_text(&guard(5, 3, 1)), "Merit 40");
    }

    #[test]
    fn the_buttons_choose_the_next_patrol_and_pin() {
        let ps = [patrol(1, -1, 0), patrol(2, 3, -1)];
        assert_eq!(next_patrol(&guard(1, 1, 1), &ps), Some(2));
        assert_eq!(next_patrol(&guard(1, 1, 2), &ps), Some(1), "wraps");
        assert_eq!(next_patrol(&guard(1, 1, 0), &ps), Some(1), "a guard in no patrol goes to the first");
        assert_eq!(next_patrol(&guard(1, 1, 0), &[]), None);
        assert_eq!([-1, 0, 2, 3].map(|p| next_pin(p, 4)), [0, 1, 3, -1]);
        let info = |sectors| GuardsInfo { sectors, ..GuardsInfo::default() };
        assert_eq!((sector_count(&info(4)), sector_count(&info(8)), sector_count(&info(0))), (4, 8, 1));
        // sector 0 runs from east towards south: its middle is south-east of a 4-ring; the server counts the same way
        assert_eq!((sector_name(0, 4), sector_name(1, 4), sector_name(2, 4), sector_name(3, 4)), ("South-east", "South-west", "North-west", "North-east"));
        assert_eq!((sector_name(0, 8), sector_name(7, 8), sector_name(-1, 8), sector_name(8, 8)), ("ESE", "ENE", "none", "none"));
    }

    #[test]
    fn the_buttons_send_their_edits_only_for_a_selected_guard() {
        let info = GuardsInfo { village: 1, coverage: 50, tier: 1, sectors: 4, patrols: vec![patrol(1, -1, 0), patrol(2, -1, 1)], guards: vec![guard(5, 1, 1)] };
        let mut garrison = std::collections::HashSet::new();
        assert_eq!(edit_for(MOVE, 1, &info, None, "", &mut garrison), None);
        assert_eq!(edit_for(MOVE, 1, &info, Some(99), "", &mut garrison), None);
        assert_eq!(edit_for(RENAME, 1, &info, Some(5), "  ", &mut garrison), None);
        assert_eq!(edit_for(MOVE, 1, &info, Some(5), "", &mut garrison), Some(ch::Message::PatrolEdit { village: 1, op: ch::PATROL_MOVE, entity: 5, patrol: 2, sector: -1, name: String::new() }));
        assert_eq!(edit_for(PIN, 1, &info, Some(5), "", &mut garrison), Some(ch::Message::PatrolEdit { village: 1, op: ch::PATROL_PIN, entity: 5, patrol: 1, sector: 0, name: String::new() }));
        let on = edit_for(GARRISON, 1, &info, Some(5), "", &mut garrison);
        let off = edit_for(GARRISON, 1, &info, Some(5), "", &mut garrison);
        assert!(matches!(on, Some(ch::Message::PatrolEdit { op: ch::PATROL_GARRISON, patrol: 1, .. })), "on");
        assert!(matches!(off, Some(ch::Message::PatrolEdit { op: ch::PATROL_GARRISON, patrol: 0, .. })), "off again");
        assert!(matches!(edit_for(RENAME, 1, &info, Some(5), " Ironsides ", &mut garrison), Some(ch::Message::PatrolEdit { op: ch::PATROL_RENAME, name, patrol: 1, .. }) if name == "Ironsides"));
    }

    #[test]
    fn the_header_counts() {
        let info = GuardsInfo { village: 1, coverage: 75, tier: 2, sectors: 4, patrols: vec![patrol(1, -1, 0)], guards: vec![guard(1, 1, 1), guard(2, 0, 1)] };
        assert_eq!(header_line(&info), "Town - 2 guards, 1 patrol, 75 % covered");
    }
}
