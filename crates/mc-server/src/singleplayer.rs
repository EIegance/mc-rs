//! The integrated server's single-player rules: the `isSingleplayer()` / `isDedicated()` branches of `MinecraftServer`,
//! `PlayerManager`, `ServerPlayerEntity` and `ServerPlayNetworkHandler`, as methods on the [`Net`] (the flags they read are
//! `Net::dedicated`, `singleplayer`, `cheats`, `single_user`; `integrated::apply_rules` sets them for an integrated server).

use crate::commands::admin::BanEntry;
use crate::Net;
use mc_core::world::World;
use mc_net::packets::{GeneratorType, GEN_DEFAULT};

impl Net {
    /// `player.getCommandSourceName().equals(server.getUsername())` of an integrated server (`isSingleplayer()` is `username != null`):
    /// the player is the owner of the world.
    pub fn is_owner(&self, name: &str) -> bool {
        self.singleplayer && self.single_user == name
    }

    /// `world.getData().getGeneratorType()` as the login and respawn packets carry it.
    pub fn generator_type(&self) -> GeneratorType {
        GeneratorType::by_key(&mc_jvm::JString::from(self.generator_key.as_str())).unwrap_or(GEN_DEFAULT)
    }

    /// `MinecraftServer.setDifficulty(difficulty)` for every world (`world` is the one in the slot, the others are `self.others`):
    /// a hardcore world is difficulty 3 with every spawn allowed; in single-player the difficulty is the given one and monsters spawn
    /// unless peaceful (animals always); a dedicated server takes the difficulty and keeps the spawn flags it started with
    /// (`isMonsterSpawningEnabled()` and `spawnAnimals` do not change while it runs).
    pub fn set_difficulty(&mut self, world: &mut World, difficulty: i32) {
        let (hardcore, singleplayer) = (self.hardcore, self.singleplayer);
        let apply = |w: &mut World| {
            if hardcore {
                w.difficulty = 3;
                w.set_allowed_mob_spawns(true, true);
            } else if singleplayer {
                w.difficulty = difficulty;
                w.set_allowed_mob_spawns(difficulty > 0, true);
            } else {
                w.difficulty = difficulty;
            }
        };
        apply(world);
        for o in self.others.iter_mut() {
            apply(&mut o.world);
        }
    }

    /// `ServerPlayNetworkHandler.handleClientStatus(1)` of a hardcore world: the owner of an integrated world is disconnected and the
    /// world is deleted with the server stopping (`deleteWorldAndStop`: nothing is saved); on a dedicated server the player is banned
    /// ("Death in Hardcore") and disconnected.
    pub(crate) fn hardcore_death(&mut self, world: &mut World, idx: usize) {
        let name = self.players[idx].name.clone();
        if self.is_owner(&name) {
            self.disconnect(world, idx, "You have died. Game over, man, it's game over!");
            self.delete_world_requested = true;
            self.stop_requested = true;
        } else {
            let mut e = BanEntry::new(name);
            e.reason = "Death in Hardcore".into();
            self.bans.add(e);
            self.save_ban_list(false);
            self.disconnect(world, idx, "You have died. Game over, man, it's game over!");
        }
    }

    /// The names the command registry knows (`CommandRegistry.commandsByName`'s keys, sorted): what an integrated server has is the
    /// shared set plus `publish`, no operator or save commands.
    pub fn command_names(&mut self) -> Vec<String> {
        let mut v = self.registry().names();
        v.sort();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_net::packets::{GEN_DEFAULT, GEN_LARGE_BIOMES};

    fn net(singleplayer: bool, owner: &str) -> Net {
        let mut n = Net::new(10, 8, 16);
        n.singleplayer = singleplayer;
        n.single_user = owner.to_string();
        n
    }

    #[test]
    fn only_the_owner_of_an_integrated_world_is_the_owner() {
        let n = net(true, "Steve");
        assert!(n.is_owner("Steve"));
        assert!(!n.is_owner("steve"), "`getUsername().equals(name)`: case counts here");
        assert!(!n.is_owner("Alex"));
        assert!(!net(false, "Steve").is_owner("Steve"), "a dedicated server has no owner");
    }

    #[test]
    fn can_login_refuses_the_owners_name_in_any_case_only_in_single_player() {
        let mut n = net(true, "Steve");
        assert_eq!(n.can_login("127.0.0.1", "steve").as_deref(), Some("That name is already taken."));
        assert_eq!(n.can_login("127.0.0.1", "STEVE").as_deref(), Some("That name is already taken."));
        assert_eq!(n.can_login("127.0.0.1", "Alex"), None);
        assert_eq!(net(false, "Steve").can_login("127.0.0.1", "Steve"), None);
    }

    #[test]
    fn set_difficulty_follows_the_kind_of_server() {
        let flags = |w: &World| (w.difficulty, w.spawn_monsters, w.spawn_animals);
        // single player: monsters unless peaceful, animals always
        let mut n = net(true, "Steve");
        let mut w = World::new(false);
        n.set_difficulty(&mut w, 0);
        assert_eq!(flags(&w), (0, false, true));
        n.set_difficulty(&mut w, 2);
        assert_eq!(flags(&w), (2, true, true));
        // a hardcore world: 3 whatever is asked, everything allowed
        n.hardcore = true;
        w.set_allowed_mob_spawns(false, false);
        n.set_difficulty(&mut w, 0);
        assert_eq!(flags(&w), (3, true, true));
        // a dedicated server takes the difficulty and keeps its own spawn settings
        let mut d = net(false, "");
        let mut w = World::new(false);
        w.set_allowed_mob_spawns(false, false);
        d.set_difficulty(&mut w, 1);
        assert_eq!(flags(&w), (1, false, false));
    }

    #[test]
    fn the_registry_of_an_integrated_server_has_publish_and_none_of_the_dedicated_commands() {
        let mut dedicated = net(false, "");
        let names = dedicated.command_names();
        assert!(names.contains(&"stop".to_string()) && names.contains(&"op".to_string()) && !names.contains(&"publish".to_string()));
        let mut integrated = net(true, "Steve");
        integrated.dedicated = false;
        let names = integrated.command_names();
        assert!(names.contains(&"publish".to_string()) && names.contains(&"seed".to_string()));
        assert!(!names.contains(&"stop".to_string()) && !names.contains(&"op".to_string()) && !names.contains(&"kick".to_string()));
    }

    #[test]
    fn the_generator_type_is_the_levels_key() {
        let mut n = net(true, "Steve");
        assert_eq!(n.generator_type(), GEN_DEFAULT);
        n.generator_key = "largeBiomes".into();
        assert_eq!(n.generator_type(), GEN_LARGE_BIOMES);
        n.generator_key = "flat".into();
        assert_eq!(n.generator_type(), mc_net::packets::GEN_FLAT);
        n.generator_key = "nonsense".into();
        assert_eq!(n.generator_type(), GEN_DEFAULT, "`byKey` of an unknown key gives the default");
    }
}
