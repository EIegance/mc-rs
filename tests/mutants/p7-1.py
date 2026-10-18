# P7-1: mutants of the instant dimension travel option (client + launcher)
MUTS = [
    ('crates/client/src/game.rs', '            if !paused && !waiting {', '            if !paused || !waiting {'),
    ('crates/client/src/game/remote.rs', '                    r.travelling = false;', '                    r.travelling = true;'),
    ('crates/client/src/instant_travel.rs', '    !vanilla_flag && env.is_none_or(|v| v.trim() != "0")', '    !vanilla_flag || env.is_none_or(|v| v.trim() != "0")'),
    ('crates/client/src/instant_travel.rs', '    instant && travelling && !started', '    instant || travelling && !started'),
    ('crates/client/src/main.rs', '                self.stack.push(Box::new(connect::DownloadingTerrainScreen::new()));', '                // (mutant: deleted)'),
    ('crates/client/src/main.rs', '                self.set_grab(false);\n            } else {', '                // (mutant: deleted)\n            } else {'),
    ('crates/client/src/main.rs', '                self.set_grab(true);', '                // (mutant: deleted)'),
    ('crates/client/src/main.rs', '    let instant = instant_travel::parse(args.iter().any(|a| a == "--vanilla-dimension-screen"), std::env::var("MC_INSTANT_TRAVEL").ok().as_deref());', '    let instant = instant_travel::parse(args.iter().any(|a| a != "--vanilla-dimension-screen"), std::env::var("MC_INSTANT_TRAVEL").ok().as_deref());'),
    ('crates/launcher/src/game.rs', '            if !settings.instant_dimension_travel {', '            if settings.instant_dimension_travel {'),
]
