//! COMMANDS (the `modern-commands` extension): names for ids in `/give` `/effect` `/enchant`, `/summon` of any entity with NBT, `/locate`,
//! `/setblock`, `/fill`, `/clone`, `/kill` with a target, `/time query`, `/gamerule list`, `/tp` with a rotation, tab completion; and with the switch off
//! the vanilla command set (the new commands are unknown, a name is not a number).

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::entity::{Entity, MobKind};
use mc_server::commands::Source;
use mc_server::Server;

/// A world with the spawn area loaded and one player, "tester", standing at the world spawn.
fn stage(modern: bool) -> (Server, usize) {
    let started = mc_core::server::start_with(3, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.spawn_animals = false;
    world.do_mob_spawning = false;
    let mut server = Server::new(world, 3, 20, 0);
    server.net().modern_commands = modern;
    server.net().arbitrary_attr_hashes = true;
    let idx = server.login("tester");
    for _ in 0..3 {
        server.tick();
    }
    (server, idx)
}

fn run(s: &mut Server, line: &str) -> Vec<String> {
    s.net().console_lines.clear();
    s.with_net(|net, w| {
        net.run_command(w, &Source::Console, line);
    });
    s.net().console_lines.clone()
}

fn joined(s: &mut Server, line: &str) -> String {
    run(s, line).join(" | ")
}

fn spawn(s: &Server) -> (i32, i32, i32) {
    let (x, _, z) = s.world.spawn_point;
    (x, 90, z)
}

fn player_entity(s: &mut Server, idx: usize) -> &mut mc_core::entity::PlayerEntity {
    let eid = s.net().players[idx].eid;
    match s.world.entity_map.get_mut(&eid) {
        Some(Entity::Player(p)) => p,
        _ => panic!("the player"),
    }
}

fn count_kind(s: &Server, kind: MobKind) -> usize {
    s.world.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.kind == kind)).count()
}

// ---------------------------------------------------------------------------------------------------------------- off = vanilla

#[test]
fn with_the_switch_off_the_new_commands_are_unknown_and_names_are_not_numbers() {
    let (mut s, idx) = stage(false);
    let conn = s.net().players[idx].conn;
    let spawn_before = s.world.spawn_point;
    // every extension command is unknown, like a name that never existed: the text, the success count (a comparator) and, for a player, no permission line
    for c in [
        "locate village",
        "setblock 0 80 0 stone",
        "fill 0 80 0 1 81 1 stone",
        "clone 0 0 0 1 1 1 5 5 5",
        "setworldspawn",
        "setworldspawn 10 70 10",
        "summon Pig",
        "summon Pig ~ ~1 ~",
        "summon deep:cave_zombie",
        "mobdifficulty info",
        "art mine",
        "art list",
        "worldgen status",
    ] {
        let out = joined(&mut s, c);
        // (the test server has no language file: a message is its key)
        assert!(out.contains("commands.generic.notFound"), "{c}: {out}");
        assert!(!out.contains("is off") && !out.contains("Usage"), "{c}: {out}");
        let ran = s.with_net(|net, w| net.run_command(w, &Source::Console, c));
        assert_eq!(ran, 0, "{c}");
        let ran = s.with_net(|net, w| net.run_command(w, &Source::Player(conn), c));
        assert_eq!(ran, 0, "{c} as a player");
    }
    assert_eq!(s.world.spawn_point, spawn_before, "/setworldspawn did nothing");
    // /help does not know them either; completion neither
    assert!(joined(&mut s, "help summon").contains("commands.generic.notFound"));
    assert!(joined(&mut s, "help setworldspawn").contains("commands.generic.notFound"));
    for line in ["/setworldspawn ", "/summon ", "/mobdifficulty ", "/art ", "/worldgen ", "/setworldspawn"] {
        let sugg = s.with_net(|net, w| net.command_suggestions(w, &Source::Console, line));
        assert!(sugg.is_empty(), "{line}: {sugg:?}");
    }
    let out = joined(&mut s, "give tester diamond_sword");
    assert!(out.contains("commands.generic.num.invalid"), "{out}");
    let out = joined(&mut s, "effect tester speed");
    assert!(out.contains("commands.generic.num.invalid"), "{out}");
    let out = joined(&mut s, "enchant tester sharpness");
    assert!(out.contains("commands.generic.num.invalid"), "{out}");
    // the numbers keep working
    assert!(joined(&mut s, "give tester 276").contains("commands.give.success"));
    // /summon without the switch (and with the content packs off) does not exist
    let out = joined(&mut s, "summon zombie");
    assert!(out.contains("commands.generic.notFound"), "{out}");
    // with the content packs on it is the pack form only
    s.net().content_packs = true;
    let out = joined(&mut s, "summon zombie");
    assert!(out.contains("no entity variant") || out.contains("no entity variants"), "{out}");
    s.net().content_packs = false;
    // the extra forms of other commands are the vanilla ones: /time query is a usage error, /kill takes no target
    assert!(!joined(&mut s, "time query daytime").contains("The time is"));
    // tab completion offers no modern command
    let sugg = s.with_net(|net, w| net.command_suggestions(w, &Source::Console, "/loc"));
    assert!(sugg.is_empty(), "{sugg:?}");
}

// ---------------------------------------------------------------------------------------------------------------- names

#[test]
fn give_takes_a_name_with_or_without_the_prefix_and_a_damage() {
    let (mut s, idx) = stage(true);
    let ok = "commands.give.success";
    assert!(joined(&mut s, "give tester diamond_sword").contains(ok));
    assert!(joined(&mut s, "give tester minecraft:Stone 5").contains(ok));
    // `wool:14` is red wool; the damage argument wins
    assert!(joined(&mut s, "give tester minecraft:wool:14 2").contains(ok));
    assert!(joined(&mut s, "give tester wool 2 3").contains(ok));
    // a backport block and a number
    assert!(joined(&mut s, "give tester red_stained_glass").contains(ok));
    assert!(joined(&mut s, "give tester stonecutter").contains(ok));
    assert!(joined(&mut s, "give tester 276").contains(ok));
    assert!(joined(&mut s, "give tester 5:2").contains(ok));
    let out = joined(&mut s, "give tester not_an_item");
    assert!(out.contains("There is no item called 'not_an_item'"), "{out}");
    // the stacks are dropped at the player (or already picked up)
    let _ = idx;
    let mut stacks: Vec<(i32, i32, i32)> = s
        .world
        .entity_map
        .values()
        .filter_map(|e| match e {
            Entity::Item(i) => Some((i.stack.id, i.stack.metadata, i.stack.size)),
            _ => None,
        })
        .collect();
    stacks.sort();
    let has = |id: i32, meta: i32, size: i32| stacks.contains(&(id, meta, size));
    assert!(has(276, 0, 1) && has(1, 0, 5) && has(35, 14, 2) && has(35, 3, 2) && has(201, 14, 1) && has(200, 0, 1) && has(5, 2, 1), "{stacks:?}");
}

#[test]
fn effect_takes_modern_and_old_names_and_the_give_and_clear_forms() {
    let (mut s, idx) = stage(true);
    assert!(joined(&mut s, "effect tester speed 30 1").contains("commands.effect.success"));
    assert!(player_entity(&mut s, idx).living.has_effect(1));
    assert!(joined(&mut s, "effect tester minecraft:Jump_Boost 10").contains("commands.effect.success"));
    assert!(player_entity(&mut s, idx).living.has_effect(8));
    joined(&mut s, "effect tester movespeed 30");
    // the modern forms
    assert!(joined(&mut s, "effect give tester night_vision 20 0 true").contains("commands.effect.success"));
    assert!(player_entity(&mut s, idx).living.has_effect(16));
    joined(&mut s, "effect clear tester night_vision");
    assert!(!player_entity(&mut s, idx).living.has_effect(16));
    joined(&mut s, "effect clear tester");
    assert!(player_entity(&mut s, idx).living.effects.is_empty());
    // instant effects, numbers, errors
    assert!(joined(&mut s, "effect tester instant_health").contains("commands.effect.success"));
    assert!(joined(&mut s, "effect tester 1 5").contains("commands.effect.success"));
    let out = joined(&mut s, "effect tester flying");
    assert!(out.contains("There is no effect called 'flying'"), "{out}");
}

#[test]
fn enchant_takes_a_name_and_keeps_the_rules() {
    let (mut s, idx) = stage(true);
    assert!(joined(&mut s, "enchant tester sharpness").contains("commands.enchant.noItem"), "nothing in hand");
    let slot = player_entity(&mut s, idx).selected_slot as usize;
    player_entity(&mut s, idx).inventory.items[slot] = Some(mc_core::item::ItemStack::new(276, 1, 0));
    let out = joined(&mut s, "enchant tester sharpness 5");
    assert!(out.contains("commands.enchant.success"), "{out}");
    let out = joined(&mut s, "enchant tester minecraft:Fire_Aspect 2");
    assert!(out.contains("commands.enchant.success"), "{out}");
    let ench: Vec<(i32, i32)> = {
        let st = player_entity(&mut s, idx).inventory.items[slot].clone().unwrap();
        let mc_core::nbt::Nbt::List(l) = st.nbt.as_ref().unwrap().get("ench").unwrap().clone() else { panic!("ench") };
        l.elements
            .iter()
            .map(|e| match e {
                mc_core::nbt::Nbt::Compound(c) => (c.get_int("id").unwrap_or(-1), c.get_int("lvl").unwrap_or(-1)),
                _ => (-1, -1),
            })
            .collect()
    };
    assert!(ench.len() == 2, "{ench:?}");
    // vanilla's rules: smite does not combine with sharpness; a bow enchantment does not fit a sword; unknown names
    assert!(joined(&mut s, "enchant tester smite").contains("commands.enchant.cantCombine"), "combine");
    assert!(joined(&mut s, "enchant tester power").contains("commands.enchant.cantEnchant"), "bow on a sword");
    let out = joined(&mut s, "enchant tester mending");
    assert!(out.contains("There is no enchantment called 'mending'"), "{out}");
}

// ---------------------------------------------------------------------------------------------------------------- summon

#[test]
fn summon_makes_a_mob_by_name_where_told_with_tags() {
    let (mut s, _) = stage(true);
    let (x, y, z) = spawn(&s);
    let out = joined(&mut s, &format!("summon minecraft:Zombie {x} {y} {z} {{CustomName:\"Big Bob\",Health:5,CanPickUpLoot:1b}}"));
    assert!(out.contains("Summoned Zombie"), "{out}");
    let zombie = s.world.entity_map.values().find_map(|e| match e {
        Entity::PathMob(m) if m.kind == MobKind::Zombie => Some(m.clone()),
        _ => None,
    });
    let zombie = zombie.expect("a zombie");
    assert_eq!(zombie.living.custom_name.to_string_lossy(), "Big Bob");
    assert_eq!(zombie.living.health, 5.0);
    assert!(zombie.living.pickup_loot);
    assert!((zombie.base.x - (x as f64 + 0.5)).abs() < 1e-6, "an integer coordinate is the middle of its block, as in /tp");
    // without tags a mob is initialized (a skeleton gets its bow)
    assert!(joined(&mut s, &format!("summon skeleton {x} {y} {z}")).contains("Summoned Skeleton"));
    assert_eq!(count_kind(&s, MobKind::Skeleton), 1);
    // relative coordinates are the sender's (the console stands at the origin)
    let out = joined(&mut s, "summon pig ~ ~ ~");
    assert!(out.contains("Summoned Pig") || out.contains("not loaded"), "{out}");
}

#[test]
fn summon_riding_and_passengers_mount_the_entities() {
    let (mut s, _) = stage(true);
    let (x, y, z) = spawn(&s);
    joined(&mut s, &format!("summon pig {x} {y} {z} {{Riding:{{id:horse}}}}"));
    let find = |s: &Server, kind: MobKind| s.world.entity_map.iter().find_map(|(id, e)| matches!(e, Entity::PathMob(m) if m.kind == kind).then_some(*id)).unwrap();
    let (pig, horse) = (find(&s, MobKind::Pig), find(&s, MobKind::Horse));
    assert_eq!(s.world.entity_map[&pig].base().vehicle, Some(horse));
    assert_eq!(s.world.entity_map[&horse].base().rider, Some(pig));
    joined(&mut s, &format!("summon spider {x} {y} {z} {{Passengers:[{{id:skeleton}}]}}"));
    let (spider, skel) = (find(&s, MobKind::Spider), find(&s, MobKind::Skeleton));
    assert_eq!(s.world.entity_map[&skel].base().vehicle, Some(spider));
    for _ in 0..5 {
        s.tick();
    }
}

#[test]
fn summon_other_entities_and_every_listed_name_works() {
    let (mut s, _) = stage(true);
    let (x, y, z) = spawn(&s);
    let out = joined(&mut s, &format!("summon item {x} {y} {z} {{Item:{{id:\"diamond\",Count:3}}}}"));
    assert!(out.contains("Summoned Item"), "{out}");
    let item = s.world.entity_map.values().find_map(|e| match e {
        Entity::Item(i) if i.stack.id == 264 => Some(i.stack.clone()),
        _ => None,
    });
    let st = item.expect("the diamonds");
    assert_eq!((st.id, st.size), (264, 3));
    let out = joined(&mut s, &format!("summon tnt {x} {y} {z} {{Fuse:100}}"));
    assert!(out.contains("Summoned PrimedTnt"), "{out}");
    assert!(s.world.entity_map.values().any(|e| matches!(e, Entity::PrimedTnt(t) if t.fuse == 100)));
    for name in mc_core::world::summon::ENTITY_NAMES.iter().copied().chain(mc_core::world::summon::ENTITY_ALIASES.iter().map(|a| a.0)) {
        // (the dragon and the wither are bosses: they are made, and tick below with the rest)
        let out = joined(&mut s, &format!("summon {name} {x} {y} {z}"));
        assert!(out.contains("Summoned"), "{name}: {out}");
        let out = joined(&mut s, &format!("summon {name} {x} {y} {z} {{Invulnerable:1b}}"));
        assert!(out.contains("Summoned"), "{name} with a tag: {out}");
    }
    // (all of them at one spot, ticking together)
    for _ in 0..10 {
        s.tick();
    }
}

#[test]
fn summon_errors_say_what_is_wrong() {
    let (mut s, _) = stage(true);
    let (x, y, z) = spawn(&s);
    assert!(joined(&mut s, "summon notanentity").contains("Unknown entity 'notanentity'"));
    assert!(joined(&mut s, &format!("summon zombie {x} {y} {z} {{CustomName:\"x\"")).contains("Invalid NBT tag"));
    assert!(joined(&mut s, "summon zombie 1 2").contains("Usage: /summon"));
    assert!(joined(&mut s, &format!("summon item {x} {y} {z} {{Item:{{id:\"nothing\"}}}}")).contains("no item called"));
    // far outside the loaded chunks
    let out = joined(&mut s, "summon pig 20000000 70 20000000");
    assert!(out.contains("not loaded"), "{out}");
    // a pack variant name still goes to the packs
    assert!(joined(&mut s, "summon deep:cave_zombie").contains("no entity variant"));
}

// ---------------------------------------------------------------------------------------------------------------- locate

fn parse_xz(out: &str) -> (i32, i32) {
    let a = out.split('[').nth(1).unwrap_or_else(|| panic!("no position in {out}"));
    let parts: Vec<&str> = a.split(']').next().unwrap().split(',').map(str::trim).collect();
    (parts[0].parse().unwrap(), parts[2].parse().unwrap())
}

#[test]
fn locate_finds_structures_and_leaves_the_world_random_alone() {
    let (mut s, _) = stage(true);
    let before = s.world.random.state();
    let out = joined(&mut s, "locate village");
    assert!(out.contains("The nearest village is at ["), "{out}");
    let (vx, vz) = parse_xz(&out);
    assert!(((vx as f64).powi(2) + (vz as f64).powi(2)).sqrt() < 1700.0, "{out}");
    // the chunk's centre biome is one villages stand in
    let biome = s.world.source.as_mut().unwrap().generator.biome_source.get_biome(vx, vz).id;
    assert!([1, 2].contains(&biome), "biome {biome}");
    assert_eq!(joined(&mut s, "locate village"), out, "the same answer twice");
    assert_eq!(joined(&mut s, "locate structure village"), out);
    assert_eq!(s.world.random.state(), before, "the world's Random is where it was");
    let out = joined(&mut s, "locate stronghold");
    assert!(out.contains("The nearest stronghold is at ["), "{out}");
    assert!(out.contains("/tp @s"), "{out}");
    let out = joined(&mut s, "locate mineshaft");
    assert!(out.contains("The nearest mineshaft is at ["), "{out}");
    // not in this dimension
    assert!(joined(&mut s, "locate fortress").contains("Could not find a fortress"));
    assert!(joined(&mut s, "locate ocean_monument").contains("Unknown structure"));
    assert!(joined(&mut s, "locate").contains("Usage: /locate"));
}

#[test]
fn locate_finds_the_temples_by_their_biome_and_the_fortress_in_the_nether() {
    let (mut s, _) = stage(true);
    for (name, ids) in [("desert_pyramid", [2, 17]), ("jungle_temple", [21, 22]), ("witch_hut", [6, 6])] {
        let out = joined(&mut s, &format!("locate {name}"));
        if out.contains("Could not find") {
            // (a seed need not have every kind within 1600 blocks)
            continue;
        }
        let (x, z) = parse_xz(&out);
        let biome = s.world.source.as_mut().unwrap().generator.biome_source.get_biome(x, z).id;
        assert!(ids.contains(&biome), "{name}: biome {biome} at {x} {z}");
    }
}

#[test]
fn locate_biome_finds_the_nearest_cell_of_it() {
    let (mut s, _) = stage(true);
    let here = s.world.source.as_mut().unwrap().generator.biome_source.get_noise_biomes(0, 0, 1, 1)[0];
    // the biome under the origin is found at the origin
    let name = mc_server::commands::names::biome_name(here);
    let out = joined(&mut s, &format!("locate biome {name}"));
    assert!(out.contains(&format!("The nearest {name} is at [")), "{out}");
    let (x, z) = parse_xz(&out);
    assert!(x.abs() <= 4 && z.abs() <= 4, "{out}");
    // another biome: the cell it names is of that biome
    let other = (0..23).find(|&b| b != here && b != 8 && b != 9).unwrap();
    let out = joined(&mut s, &format!("locate biome {}", mc_server::commands::names::biome_name(other)));
    if !out.contains("Could not find") {
        let (x, z) = parse_xz(&out);
        let got = s.world.source.as_mut().unwrap().generator.biome_source.get_noise_biomes(x >> 2, z >> 2, 1, 1)[0];
        assert_eq!(got, other, "{out}");
    }
    // the Nether's biome is not in the overworld
    assert!(joined(&mut s, "locate biome hell").contains("Could not find a hell"));
    assert!(joined(&mut s, "locate biome atlantis").contains("Unknown biome"));
}

// ---------------------------------------------------------------------------------------------------------------- blocks

#[test]
fn setblock_fill_and_clone_place_blocks_by_name_within_their_limits() {
    let (mut s, _) = stage(true);
    let (x, y, z) = spawn(&s);
    let (x, z) = (x - 6, z - 6);
    let y = y + 20;
    let at = |s: &mut Server, dx: i32, dy: i32, dz: i32| (s.world.get_block(x + dx, y + dy, z + dz), s.world.get_block_metadata(x + dx, y + dy, z + dz));
    // setblock: name and data, relative to the console (the origin), the modes
    assert!(joined(&mut s, &format!("setblock {x} {y} {z} wool 14")).contains("Block placed"));
    assert_eq!(at(&mut s, 0, 0, 0), (35, 14));
    assert!(joined(&mut s, &format!("setblock {x} {y} {z} stone 0 keep")).contains("Could not set"), "keep leaves a block");
    assert!(joined(&mut s, &format!("setblock {x} {y} {z} minecraft:Stone replace")).contains("Block placed"));
    assert!(joined(&mut s, &format!("setblock {x} {y} {z} diamond_sword")).contains("is not a block"));
    assert!(joined(&mut s, &format!("setblock {x} {y} {z} nothing")).contains("no block called"));
    assert!(joined(&mut s, &format!("setblock {x} 999 {z} stone")).contains("outside of the world"));
    assert!(joined(&mut s, "setblock 30000000 70 30000000 stone").contains("not loaded"));
    // fill: a 3x3x3 of stone, hollow, outline, keep, replace with a filter
    assert!(joined(&mut s, &format!("fill {x} {y} {z} {} {} {} stone", x + 2, y + 2, z + 2)).contains("26 blocks filled"), "the block at the corner is stone already");
    assert!(joined(&mut s, &format!("fill {x} {y} {z} {} {} {} glass 0 hollow", x + 2, y + 2, z + 2)).contains("blocks filled"));
    assert_eq!(at(&mut s, 1, 1, 1), (0, 0), "hollow empties the inside");
    assert_eq!(at(&mut s, 0, 0, 0).0, 20, "and the faces are glass");
    assert!(joined(&mut s, &format!("fill {x} {y} {z} {} {} {} dirt replace glass", x + 2, y + 2, z + 2)).contains("blocks filled"));
    assert_eq!(at(&mut s, 0, 0, 0).0, 3);
    assert!(joined(&mut s, &format!("fill {x} {y} {z} {} {} {} stone 0 keep", x + 2, y + 2, z + 2)).contains("blocks filled"), "keep fills the air inside");
    assert_eq!(at(&mut s, 1, 1, 1).0, 1);
    assert_eq!(at(&mut s, 0, 0, 0).0, 3, "and leaves the dirt");
    assert!(joined(&mut s, &format!("fill {x} {y} {z} {x} {y} {z} dirt")).contains("No blocks were filled"));
    // the limit
    let out = joined(&mut s, &format!("fill {x} 1 {z} {} 40 {} stone", x + 40, z + 40));
    assert!(out.contains("Too many blocks in the specified area (67240 > 32768)"), "{out}");
    assert!(joined(&mut s, "fill 0 0 0 1 1 1").contains("Usage: /fill"));
    // clone: the 3x3x3 to the side; overlapping needs force
    let out = joined(&mut s, &format!("clone {x} {y} {z} {} {} {} {} {y} {z}", x + 2, y + 2, z + 2, x + 6));
    assert!(out.contains("27 blocks cloned"), "{out}");
    assert_eq!(at(&mut s, 7, 1, 1).0, 1);
    assert_eq!(at(&mut s, 6, 0, 0).0, 3);
    let out = joined(&mut s, &format!("clone {x} {y} {z} {} {} {} {} {y} {z}", x + 2, y + 2, z + 2, x + 1));
    assert!(out.contains("cannot overlap"), "{out}");
    let out = joined(&mut s, &format!("clone {x} {y} {z} {} {} {} {} {y} {z} replace move", x + 2, y + 2, z + 2, x + 1));
    assert!(out.contains("27 blocks cloned"), "{out}");
    assert_eq!(at(&mut s, 0, 0, 0).0, 0, "move clears the source");
    assert_eq!(at(&mut s, 1, 0, 0).0, 3, "and the copy is where it goes");
    let out = joined(&mut s, &format!("clone {x} {} {z} {} {} {} {x} {y} {z} masked", y + 30, x + 2, y + 32, z + 2));
    assert!(out.contains("No blocks were cloned"), "masked skips air: {out}");
    let out = joined(&mut s, &format!("clone {x} {y} {z} {} 400 {z} {x} {y} {z}", x + 2));
    assert!(out.contains("outside of the world"), "{out}");
}

#[test]
fn clone_copies_a_chest_with_its_items() {
    let (mut s, _) = stage(true);
    let (x, y, z) = spawn(&s);
    let (x, z, y) = (x - 6, z - 6, y + 20);
    joined(&mut s, &format!("setblock {x} {y} {z} chest"));
    let t = s.net().ticks + 1;
    s.world_edit_at(t, |w| {
        if let Some(mc_core::block_entity::BlockEntity::Chest(c)) = w.get_block_entity(x, y, z) {
            c.inventory[0] = Some(mc_core::item::ItemStack::new(264, 7, 0));
        }
    });
    joined(&mut s, &format!("clone {x} {y} {z} {x} {y} {z} {} {y} {z}", x + 3));
    match s.world.get_block_entity(x + 3, y, z) {
        Some(mc_core::block_entity::BlockEntity::Chest(c)) => assert_eq!(c.inventory[0].as_ref().map(|i| (i.id, i.size)), Some((264, 7))),
        other => panic!("{other:?}"),
    }
}

// ---------------------------------------------------------------------------------------------------------------- kill, time, gamerule, tp

#[test]
fn kill_with_a_selector_takes_type_radius_count_and_name() {
    let (mut s, _) = stage(true);
    let (x, y, z) = spawn(&s);
    for i in 0..3 {
        joined(&mut s, &format!("summon zombie {} {y} {z}", x + i * 4));
    }
    joined(&mut s, &format!("summon pig {x} {y} {z}"));
    joined(&mut s, &format!("summon cow {x} {y} {z} {{CustomName:\"Daisy\"}}"));
    let dead = |s: &Server| s.world.entity_map.values().filter(|e| matches!(e, Entity::PathMob(m) if m.living.health <= 0.0)).count();
    // the closest zombie to the point (c=1)
    let out = joined(&mut s, &format!("kill @e[type=zombie,c=1,x={x},y={y},z={z}]"));
    assert!(out.contains("Killed 1 entity"), "{out}");
    assert_eq!(dead(&s), 1);
    // all zombies within 5 of the first point: the 2 left are at +4 and +8
    let out = joined(&mut s, &format!("kill @e[type=minecraft:Zombie,r=5,x={x},y={y},z={z}]"));
    assert!(out.contains("Killed"), "{out}");
    let out = joined(&mut s, "kill @e[name=Daisy]");
    assert!(out.contains("Killed 1 entity"), "{out}");
    let out = joined(&mut s, "kill @e[name=Nobody]");
    assert!(out.contains("No entity was found"), "{out}");
    let out = joined(&mut s, "kill @e[type=notathing]");
    assert!(out.contains("Unknown entity type"), "{out}");
    let out = joined(&mut s, "kill @e[colour=red]");
    assert!(out.contains("Unknown selector option"), "{out}");
    // `@e` alone kills every non-player entity, never a player
    joined(&mut s, "kill @e");
    for _ in 0..30 {
        s.tick();
    }
    assert_eq!(s.world.entity_map.values().filter(|e| matches!(e, Entity::PathMob(_))).count(), 0, "the dead are gone");
    assert!(s.world.entity_map.values().any(|e| matches!(e, Entity::Player(_))), "the player lives");
}

#[test]
fn kill_a_player_by_name_and_the_permissions() {
    let (mut s, idx) = stage(true);
    let conn = s.net().players[idx].conn;
    // a player who is no operator may /kill himself and nobody else
    s.net().allow_commands = false;
    let ran = s.with_net(|net, w| net.run_command(w, &Source::Player(conn), "kill tester"));
    assert_eq!(ran, 0, "a target needs operator rights");
    let ran = s.with_net(|net, w| net.run_command(w, &Source::Player(conn), "locate village"));
    assert_eq!(ran, 0);
    let ran = s.with_net(|net, w| net.run_command(w, &Source::Player(conn), "summon pig"));
    assert_eq!(ran, 0);
    s.net().allow_commands = true;
    let out = joined(&mut s, "kill tester");
    assert!(out.contains("Killed tester"), "{out}");
    let ran = s.with_net(|net, w| net.run_command(w, &Source::Player(conn), "locate village"));
    assert_eq!(ran, 1);
}

#[test]
fn time_query_gamerule_list_and_noon() {
    let (mut s, _) = stage(true);
    joined(&mut s, "time set 30500");
    assert_eq!(joined(&mut s, "time query daytime"), "The time is 6500");
    assert_eq!(joined(&mut s, "time query day"), "The time is 1");
    assert!(joined(&mut s, "time query gametime").starts_with("The time is "));
    assert!(joined(&mut s, "time query nothing").contains("Usage: /time query"));
    joined(&mut s, "time set noon");
    assert_eq!(joined(&mut s, "time query daytime"), "The time is 6000");
    joined(&mut s, "time set midnight");
    assert_eq!(joined(&mut s, "time query daytime"), "The time is 18000");
    joined(&mut s, "time set day");
    assert_eq!(joined(&mut s, "time query daytime"), "The time is 0");
    let rules = run(&mut s, "gamerule list");
    assert!(rules.len() > 5 && rules.iter().any(|l| l == "doDaylightCycle = true"), "{rules:?}");
}

#[test]
fn tp_takes_a_rotation_and_facing() {
    let (mut s, idx) = stage(true);
    let (x, y, z) = spawn(&s);
    let out = joined(&mut s, &format!("tp tester {x} {y} {z} 90 30"));
    assert!(out.contains("commands.tp.success.coordinates"), "{out}");
    for _ in 0..2 {
        s.tick();
    }
    let (yaw, pitch) = {
        let p = player_entity(&mut s, idx);
        (p.base.yaw, p.living.pitch)
    };
    assert!((yaw - 90.0).abs() < 0.01 && (pitch - 30.0).abs() < 0.01, "{yaw} {pitch}");
    // relative angles
    joined(&mut s, "tp tester ~ ~ ~ ~10 ~-5");
    for _ in 0..2 {
        s.tick();
    }
    let (yaw, pitch) = {
        let p = player_entity(&mut s, idx);
        (p.base.yaw, p.living.pitch)
    };
    assert!((yaw - 100.0).abs() < 0.01 && (pitch - 25.0).abs() < 0.01, "{yaw} {pitch}");
    // facing a point 10 blocks to the west (-x) at the same height: yaw 90
    let y2 = player_entity(&mut s, idx).base.y;
    joined(&mut s, &format!("tp tester {x} {y} {z} facing {} {y2} {z}", x - 10));
    for _ in 0..2 {
        s.tick();
    }
    let (yaw, pitch) = {
        let p = player_entity(&mut s, idx);
        (p.base.yaw, p.living.pitch)
    };
    assert!((yaw - 90.0).abs() < 0.5 && pitch.abs() < 30.0, "{yaw} {pitch}");
    // the vanilla forms are unchanged
    assert!(joined(&mut s, &format!("tp tester {x} {y} {z}")).contains("commands.tp.success.coordinates"));
}

// ---------------------------------------------------------------------------------------------------------------- tab completion

#[test]
fn tab_completion_offers_the_names() {
    let (mut s, _) = stage(true);
    let mut sugg = |line: &str| s.with_net(|net, w| net.command_suggestions(w, &Source::Console, line));
    assert!(sugg("/give tester diamond_sw").contains(&"diamond_sword".to_string()));
    assert!(sugg("/give tester MINECRAFT:diamond_sw").contains(&"MINECRAFT:diamond_sword".to_string()));
    assert!(sugg("/give tester stonec").contains(&"stonecutter".to_string()));
    assert!(sugg("/effect tester sp").contains(&"speed".to_string()));
    assert!(sugg("/enchant tester sharp").contains(&"sharpness".to_string()));
    assert!(sugg("/summon zomb").contains(&"Zombie".to_string()));
    assert!(sugg("/summon pigz").contains(&"PigZombie".to_string()));
    assert!(!sugg("/summon ").iter().any(|n| n.contains("piglin") || n.contains('_')), "only the 1.6.4 names are shown");
    assert!(sugg("/locate vill").contains(&"village".to_string()));
    assert!(sugg("/locate bio").contains(&"biome".to_string()));
    assert!(sugg("/locate biome des").contains(&"desert".to_string()));
    assert!(sugg("/loc").contains(&"/locate".to_string()));
    assert!(sugg("/setb").contains(&"/setblock".to_string()));
    assert!(sugg("/setblock 0 0 0 cobblest").contains(&"cobblestone".to_string()));
    assert!(sugg("/time query d").contains(&"daytime".to_string()));
    // the vanilla completions stay (players first)
    assert!(sugg("/give te").contains(&"tester".to_string()));
}
