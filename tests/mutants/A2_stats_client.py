"""A2 (statistics and achievements on the client): mutants of the file format, the formatters, the player rules, the counting of the body
and the records / aggregate."""
MUTS = [
    # BigInteger.toString(16) has no leading zeros; the formatters' thresholds are "more than" half
    ('crates/mc-core/src/stats.rs', "let t = hex.trim_start_matches('0');", "let t = hex.as_str();"),
    ('crates/mc-core/src/stats.rs', '} else if minutes > 0.5 {', '} else if minutes >= 0.5 {'),
    ('crates/mc-core/src/stats.rs', '} else if meters > 0.5 {', '} else if meters >= 0.5 {'),
    ('crates/mc-core/src/stats.rs', 'if km > 0.5 {', 'if km >= 0.5 {'),
    ('crates/mc-core/src/stats.rs', '(digits.len() - i).is_multiple_of(3)', '(digits.len() - i).is_multiple_of(4)'),
    # the file format and its checks
    ('crates/mc-core/src/stats.rs', 'out.push_str("},");', 'out.push_str("}");'),
    ('crates/mc-core/src/stats.rs', 'out.push_str("\\r\\n  ],\\r\\n");', 'out.push_str("\\n  ],\\r\\n");'),
    ('crates/mc-core/src/stats.rs', 'if md5_digest("local", &sums) != *checksum {', 'if md5_digest("Local", &sums) != *checksum {'),
    ('crates/mc-core/src/stats.rs', '        if known {\n            out.insert(id, amount);\n        }', '        out.insert(id, amount);'),
    ('crates/mc-core/src/stats.rs', 'self.stats.insert(*stat, value.wrapping_add(unsent));', 'self.stats.insert(*stat, *value);'),
    # the player's rules (InputClientPlayerEntity / LocalClientPlayerEntity)
    ('crates/client/src/client_stats.rs', 'let parent_ok = a.parent.is_none_or(|p| self.store.stats().has_achievement(ACHIEVEMENTS[p].id()));', 'let parent_ok = true;'),
    ('crates/client/src/client_stats.rs', 'if stats::is_known(stat) && !stats::is_local(stat) {', 'if stats::is_known(stat) {'),
    ('crates/client/src/client_stats.rs', '                if !self.store.stats().has_achievement(stat) {\n                    self.toast.set(a.index, now);', '                if true {\n                    self.toast.set(a.index, now);'),
    ('crates/client/src/client_stats.rs', 'self.start_time = now - 2500;', 'self.start_time = now - 2000;'),
    ('crates/client/src/client_stats.rs', '0 - (v * 36.0) as i32', '0 - (v * 30.0) as i32'),
    ('crates/client/src/client_stats.rs', '        self.creative = creative;\n        for (stat, amount) in local {', '        for (stat, amount) in local {'),
    # the statistics screen's lists
    ('crates/client/src/stats_screens.rs', 'let shown = stats.get(stats::ITEMS_USED_BASE + i) > 0', 'let shown = stats.get(stats::ITEMS_USED_BASE + i) >= 0'),
    ('crates/client/src/stats_screens.rs', '        } else if self.sort_order == -1 {\n            self.sort_order = 1;', '        } else if self.sort_order == -1 {\n            self.sort_order = 0;'),
    ('crates/client/src/stats_screens.rs', 'va.wrapping_sub(vb).wrapping_mul(order)', 'vb.wrapping_sub(va).wrapping_mul(order)'),
    # the body counts its local statistics
    ('crates/mc-core/src/world/players.rs', 'p.local_stat(crate::stats::JUMPS, 1);', 'p.local_stat(crate::stats::DROPS, 1);'),
    ('crates/mc-core/src/world/players.rs', '        p.local_stat(crate::stats::MINUTES_PLAYED, 1);\n', ''),
    ('crates/mc-core/src/world/players.rs', 'p.local_stat(CM_WALKED, n);', 'p.local_stat(CM_SWUM, n);'),
    ('crates/mc-core/src/world/players.rs', 'if n > 25 {', 'if n > 5 {'),
    ('crates/mc-core/src/world/client_player.rs', 'if distance >= 2.0f32 {', 'if distance >= 0.0f32 {'),
    ('crates/client/src/game/remote.rs', '"boat" => b.local_stat(mc_core::stats::CM_SAILED, cm),', '"boat" => b.local_stat(mc_core::stats::CM_PIG, cm),'),
    ('crates/client/src/player.rs', '        self.take_events(events);\n        self.stat_drops = counted;\n    }\n\n    /// `openMenu.onClickSlot', '        self.take_events(events);\n    }\n\n    /// `openMenu.onClickSlot'),
    ('crates/client/src/player.rs', 'self.stat_drops += 1;', 'self.stat_drops += 0;'),
    # the records
    ('crates/mc-core/src/stats_store.rs', 'self.save_cooldown -= 1;', 'self.save_cooldown -= 2;'),
    ('crates/mc-core/src/stats_store.rs', '        if !creative {\n            r.agg.add(stat, amount);', '        if creative {\n            r.agg.add(stat, amount);'),
    ('crates/mc-core/src/stats_store.rs', "matches!(c, '-' | '_' | '.')", "matches!(c, '-' | '_')"),
    ('crates/mc-core/src/stats_store.rs', 'if !self.cfg.per_scope || self.cfg.profile_dir.is_none() {', 'if self.cfg.profile_dir.is_none() {'),
    ('crates/mc-core/src/stats_store.rs', 'if name.starts_with("stats_") && name != format!("stats_{user_lower}_noncreative.dat") {', 'if false {'),
]
