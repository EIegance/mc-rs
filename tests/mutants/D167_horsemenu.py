"""D167 survivors killed by oracle_horsemenu (strengthened oracle): menu.rs quick move from the horse, the lead as horse armour, horses.rs non-food right-click."""
MUTS = [
    ('crates/mc-core/src/menu.rs', '                self.move_item_from_slot(slot, &mut st, n, n + 36, true)\n            } else if self.allowed(1, &orig) && self.menu.grid[1].is_none() {', '                self.move_item_from_slot(slot, &mut st, n, n + 36, false)\n            } else if self.allowed(1, &orig) && self.menu.grid[1].is_none() {'),
    ('crates/mc-core/src/world/horse_inv.rs', '    matches!(id, 417..=419)', '    matches!(id, 417..=420)'),
    ('crates/mc-core/src/world/horses.rs', '            if !done && adult && !saddled && id == 329 {', '            if !done || adult && !saddled && id == 329 {'),
]
