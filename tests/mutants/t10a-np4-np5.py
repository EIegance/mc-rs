"""T10a: the real survivors of the NP4/NP4b/NP5/NP5b batches of np-campaign.py (indices [8, 14, 16, 18, 24, 25, 30, 33, 35, 36, 38, 39, 42]), killed by the probes
boatfall2, npdata2, attrmod2."""
MUTS = [
    ('crates/mc-core/src/world/boats.rs', '                    Self::animal_fall_reset(m.kind, &mut m.living, &mut m.in_love, &mut m.fast_movement_cooldown, &mut m.mob);', '                    // (mutant: deleted)'),
    ('crates/mc-core/src/entity_nbt.rs', '                                t.potion_nbt = st.nbt.clone();', '                                // (mutant: deleted)'),
    ('crates/mc-core/src/potion.rs', '        13 => 3035801,', '        14 => 3035801,'),
    ('crates/mc-core/src/potion.rs', '        23 => 16262179,', '        24 => 16262179,'),
    ('crates/mc-core/src/world/dispense.rs', '            amount -= reduced;', '            amount += reduced;'),
    ('crates/mc-core/src/world/dispense.rs', '                return false;', '                return true;'),
    ('crates/mc-core/src/world/maps.rs', '            let (dx, dz) = ((128 - width) / 2, (128 - height) / 2);', '            let (dx, dz) = ((129 - width) / 2, (128 - height) / 2);'),
    ('crates/mc-core/src/entity_nbt.rs', '        crate::item_attrs::swap_equipment(&mut tmp, None, reg, Some(s), None);', '        // (mutant: deleted)'),
    ('crates/mc-core/src/item_attrs.rs', '    while n > cap * 3 / 4 {', '    while n >= cap * 3 / 4 {'),
    ('crates/mc-core/src/item_attrs.rs', '        cap *= 2;', '        cap *= 3;'),
    ('crates/mc-core/src/item_attrs.rs', '        return 0;\n    }\n    c.get_int(k).unwrap_or_else(|| panic!("{k}: not an int (a CrashException in the original)"))', '        return 1;\n    }\n    c.get_int(k).unwrap_or_else(|| panic!("{k}: not an int (a CrashException in the original)"))'),
    ('crates/mc-core/src/item_attrs.rs', '        return 0.0;', '        return 0.1;'),
    ('crates/mc-core/src/item_attrs.rs', '        if !kept.iter().any(|(kk, mm)| *kk == k && mm.id == m.id) {', '        if !kept.iter().any(|(kk, mm)| *kk == k || mm.id == m.id) {'),
]
