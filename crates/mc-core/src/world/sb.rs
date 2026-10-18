//! The scoreboard in the world (D226): `World.getScoreboard()`, the packets `ServerScoreboard` sends, the criteria
//! (`deathCount`, `playerKillCount`, `totalKillCount`, `health`), the teams (`canAttack`, `getDisplayName`, `isInSameTeam`).

use super::*;
use crate::entity::Entity;
use crate::scoreboard::{Criterion, ObjId, TeamId};
use mc_jvm::JString;

impl World {
    /// Hands what the scoreboard queued for the players to the server (`PlayerManager.sendPacket(packet)`).
    pub fn sb_flush(&mut self) {
        let out = std::mem::take(&mut self.scoreboard.out);
        if !self.log_changes {
            return;
        }
        for p in out {
            self.scoreboard_packets.push_back(p);
            self.entity_notify(EntityEvent::Scoreboard);
        }
    }

    /// `PlayerEntity.getScoreboardTeam()`: the team the player's name is a member of.
    pub fn sb_team_of(&self, name: &str) -> Option<TeamId> {
        self.scoreboard.team_of_member(&JString::from(name))
    }

    /// `PlayerEntity.getDisplayName()`: the name between the team's prefix and suffix.
    pub fn player_display_name(&self, name: &str) -> String {
        match self.sb_team_of(name) {
            Some(t) => self.scoreboard.team(t).member_display_name(name),
            None => name.to_string(),
        }
    }

    /// `ServerPlayerEntity.canAttack(other)` of the player `this`: `PlayerEntity.canAttack` (the team of `this` decides
    /// whether its members may be hurt by their own: `allowFriendlyFire`) after the pvp setting.
    pub fn player_can_attack(&self, this: &str, other: &str) -> bool {
        if !self.pvp {
            return false;
        }
        let Some(mine) = self.sb_team_of(this) else { return true };
        // AbstractTeam.isAlliedTo: the same team object
        if self.sb_team_of(other) == Some(mine) {
            self.scoreboard.team(mine).allow_friendly_fire
        } else {
            true
        }
    }

    /// `getScoreboardTeam()` of an entity: a player's team; a tamed pet whose owner is online has the owner's.
    fn entity_team(&self, id: u64) -> Option<TeamId> {
        match self.entity_map.get(&id) {
            Some(Entity::Player(p)) => self.sb_team_of(&p.name),
            Some(Entity::PathMob(m)) if m.tame.tamed => {
                let owner = self.tame_owner(&m.tame)?;
                match self.entity_map.get(&owner) {
                    Some(Entity::Player(p)) => self.sb_team_of(&p.name),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// `TameableEntity.isInSameTeam(entity)` of the pet with state `t`: the owner itself, or the owner on the same team
    /// as `other` (`LivingEntity.isInSameTeam`: `isAlliedTo`, the very same team); an untamed one is on no team.
    pub fn pet_in_same_team(&self, t: &crate::entity::TameState, other: u64) -> bool {
        if !t.tamed {
            return false;
        }
        let Some(owner) = self.tame_owner(t) else { return false };
        if owner == other {
            return true;
        }
        match (self.entity_team(owner), self.entity_team(other)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }

    /// The (raw) name of the player that is the attacker of `source` (`source.getAttacker()` is a `PlayerEntity`).
    pub(super) fn attacker_player_name(&self, source: super::mining::PlayerDamage) -> String {
        use super::mining::PlayerDamage;
        if let PlayerDamage::Player { name, .. } = source {
            return name.to_string();
        }
        let id = match source {
            PlayerDamage::Thrown { thrower: Some(t), .. } => t,
            s => s.attacker().expect("a player attacker"),
        };
        // (the attacker is the player object: it keeps its name when it has left the world)
        match self.entity_or_ghost(id) {
            Some(Entity::Player(a)) => a.name.clone(),
            _ => panic!("the attacking player of that damage source is out of the entity map (scoreboard teams are not ported for it)"),
        }
    }

    /// The name of the player `id` (it may be out of the entity map while it acts: `attacker` carries it then).
    fn player_raw_name(&self, id: u64) -> String {
        match self.entity_or_ghost(id) {
            Some(Entity::Player(p)) => p.name.clone(),
            _ => self.acting_player_names.iter().rev().find(|(i, _)| *i == id).map(|(_, n)| n.clone()).unwrap_or_else(|| panic!("the killer {id} is out of the entity map (scoreboard kill counts are not ported for it)")),
        }
    }

    /// `ServerPlayerEntity.die`: the death count of every `deathCount` objective goes up for the player.
    pub fn sb_player_died(&mut self, name: &str) {
        let owner = JString::from(name);
        for obj in self.scoreboard.objectives_of(Criterion::DeathCount) {
            self.scoreboard.increment_score(&owner, obj);
            self.sb_flush();
        }
    }

    /// `PlayerEntity.takeKillScore(victim, score)` without the statistic: the `totalKillCount` objectives (and, for a
    /// player victim, the `playerKillCount` ones) go up for the killer.
    pub fn sb_take_kill_score(&mut self, killer: u64, victim_is_player: bool) {
        let mut objs: Vec<ObjId> = self.scoreboard.objectives_of(Criterion::TotalKillCount);
        if victim_is_player {
            objs.extend(self.scoreboard.objectives_of(Criterion::PlayerKillCount));
        }
        if objs.is_empty() {
            return;
        }
        let owner = JString::from(self.player_raw_name(killer).as_str());
        for obj in objs {
            self.scoreboard.increment_score(&owner, obj);
            self.sb_flush();
        }
    }

    /// `ServerPlayerEntity.tickPlayer`'s `health` criterion: every `health` objective takes the player's health plus
    /// absorption.
    pub fn sb_player_health(&mut self, name: &str, health: f32, absorption: f32) {
        let owner = JString::from(name);
        let v = crate::scoreboard::health_score(health, absorption);
        for obj in self.scoreboard.objectives_of(Criterion::Health) {
            self.scoreboard.set_score(&owner, obj, v);
            self.sb_flush();
        }
    }
}
