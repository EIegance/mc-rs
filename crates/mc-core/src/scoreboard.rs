//! The scoreboard (D22x): `Scoreboard` with `ServerScoreboard`'s packets (the server is the only user, so the two are
//! one), `ScoreboardObjective`, `ScoreboardScore`, `Team`, the five criteria and `SavedScoreboardData` (the `scoreboard.dat`
//! NBT), bug-for-bug. Every `HashMap` / `HashSet` of vanilla is a [`JavaHashMap`], so the order of lists, packets and the
//! saved file is Java's. `Map<ScoreboardObjective, ScoreboardScore>` is keyed by the objective's identity hash code
//! (`ScoreboardObjective` has no `hashCode`): the oracle records those hashes, a live server makes them up.
//!
//! What the server tells the players is queued in [`Scoreboard::out`] as [`SbPacket`]s (`PlayerManager.sendPacket(packet)`:
//! every player); the world turns them into entity events (`World::sb_flush`).

use crate::nbt::{Nbt, NbtCompound, NbtList};
use mc_jvm::{JString, JavaHashMap};

/// An objective: an index into the scoreboard's arena (a removed objective keeps its slot).
pub type ObjId = usize;
/// A team: an index into the scoreboard's arena (a removed team keeps its slot).
pub type TeamId = usize;

/// `ScoreboardCriterion`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Criterion {
    Dummy,
    DeathCount,
    PlayerKillCount,
    TotalKillCount,
    Health,
}

impl Criterion {
    pub const ALL: [Criterion; 5] = [Criterion::Dummy, Criterion::DeathCount, Criterion::PlayerKillCount, Criterion::TotalKillCount, Criterion::Health];

    pub fn name(self) -> &'static str {
        match self {
            Criterion::Dummy => "dummy",
            Criterion::DeathCount => "deathCount",
            Criterion::PlayerKillCount => "playerKillCount",
            Criterion::TotalKillCount => "totalKillCount",
            Criterion::Health => "health",
        }
    }

    /// `ScoreboardCriterion.BY_NAME.get(name)`.
    pub fn by_name(name: &str) -> Option<Criterion> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }

    /// `BY_NAME.keySet()`: a `HashMap`'s order.
    pub fn names_in_order() -> Vec<String> {
        let mut m: JavaHashMap<()> = JavaHashMap::new();
        for c in Self::ALL {
            m.insert(JString::from(c.name()), ());
        }
        m.keys().map(|k| k.to_string_lossy()).collect()
    }

    /// `isReadOnly()`: only `health`.
    pub fn read_only(self) -> bool {
        self == Criterion::Health
    }
}

/// `HealthCriterion.countScore([player])`.
pub fn health_score(health: f32, absorption: f32) -> i32 {
    let mut total = 0.0f32;
    total += health + absorption;
    // (one owner: `var2 /= owners.size()` divides by 1.0F)
    total /= 1.0f32;
    crate::math_helper::ceil_f(total)
}

/// What `ServerScoreboard` sends to every player.
#[derive(Clone, Debug, PartialEq)]
pub enum SbPacket {
    /// 206 `ScoreboardObjectivePacket(objective, action)`: 0 create, 1 remove, 2 update.
    Objective { name: JString, display_name: JString, action: i32 },
    /// 207 `ScoreboardScorePacket`: mode 0 sets a score, mode 1 (`owner` only) removes the owner's scores.
    Score { owner: JString, objective: JString, score: i32, mode: i32 },
    /// 208 `ScoreboardDisplayPacket(slot, objective)` (`""`: none).
    Display { slot: i32, objective: JString },
    /// 209 `TeamPacket`.
    Team { name: JString, display_name: JString, prefix: JString, suffix: JString, members: Vec<JString>, action: i32, flags: i32 },
}

#[derive(Clone, Debug)]
pub struct Objective {
    pub name: JString,
    pub criterion: Criterion,
    pub display_name: JString,
    /// `System.identityHashCode` (the key of the objective in a player's score map).
    pub hash: i32,
    pub alive: bool,
}

#[derive(Clone, Debug)]
pub struct Team {
    pub name: JString,
    pub display_name: JString,
    pub prefix: JString,
    pub suffix: JString,
    /// `HashSet<String>`.
    pub members: JavaHashMap<()>,
    pub allow_friendly_fire: bool,
    pub show_friendly_invisibles: bool,
}

impl Team {
    /// `packFriendlyFlags()`.
    pub fn pack_friendly_flags(&self) -> i32 {
        let mut f = 0;
        if self.allow_friendly_fire {
            f |= 1;
        }
        if self.show_friendly_invisibles {
            f |= 2;
        }
        f
    }

    /// `Team.getMemberDisplayName(member)`.
    pub fn member_display_name(&self, member: &str) -> String {
        format!("{}{}{}", self.prefix.to_string_lossy(), member, self.suffix.to_string_lossy())
    }
}

/// A `ScoreboardScore` in an owner's map.
#[derive(Clone, Debug)]
pub struct Sc {
    pub obj: ObjId,
    pub score: i32,
}

#[derive(Clone, Debug)]
pub struct Scoreboard {
    objectives: Vec<Objective>,
    by_name: JavaHashMap<ObjId>,
    by_criterion: [Vec<ObjId>; 5],
    /// `scores`: owner -> (objective identity hash -> score).
    scores: JavaHashMap<JavaHashMap<Sc, i32>>,
    display: [Option<ObjId>; 3],
    teams: Vec<Team>,
    teams_by_name: JavaHashMap<TeamId>,
    teams_by_member: JavaHashMap<TeamId>,
    /// `ServerScoreboard.displayedObjectives`.
    displayed: Vec<ObjId>,
    /// `SavedScoreboardData.isDirty`.
    pub dirty: bool,
    /// The packets for every player, in order.
    pub out: Vec<SbPacket>,
    /// The identity hashes the oracle recorded, by objective name (taken in order as objectives are created).
    pub hash_hints: std::collections::HashMap<String, std::collections::VecDeque<i32>>,
    hash_state: u64,
}

impl Default for Scoreboard {
    fn default() -> Self {
        Self::new()
    }
}

fn crit_index(c: Criterion) -> usize {
    c as usize
}

impl Scoreboard {
    pub fn new() -> Self {
        Self {
            objectives: Vec::new(),
            by_name: JavaHashMap::new(),
            by_criterion: Default::default(),
            scores: JavaHashMap::new(),
            display: [None; 3],
            teams: Vec::new(),
            teams_by_name: JavaHashMap::new(),
            teams_by_member: JavaHashMap::new(),
            displayed: Vec::new(),
            dirty: false,
            out: Vec::new(),
            hash_hints: Default::default(),
            hash_state: 0x2545_F491_4F6C_DD1D,
        }
    }

    fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    /// An identity hash code for a new object (31 bits, as HotSpot's).
    fn next_identity_hash(&mut self) -> i32 {
        loop {
            // xorshift64*
            let mut x = self.hash_state;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.hash_state = x;
            let v = (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as i32 & 0x7fff_ffff;
            if v != 0 {
                return v;
            }
        }
    }

    pub fn objective(&self, id: ObjId) -> &Objective {
        &self.objectives[id]
    }

    // ---- objectives

    /// `getObjective(name)`.
    pub fn get_objective(&self, name: &JString) -> Option<ObjId> {
        self.by_name.get(name).copied()
    }

    /// `createObjective(name, criterion)` (the caller has checked that the name is free).
    pub fn create_objective(&mut self, name: &JString, criterion: Criterion) -> ObjId {
        assert!(self.get_objective(name).is_none(), "An objective with the name '{name}' already exists!");
        let hash = match self.hash_hints.get_mut(&name.to_string_lossy()).and_then(|q| q.pop_front()) {
            Some(h) => h,
            None => self.next_identity_hash(),
        };
        let id = self.objectives.len();
        self.objectives.push(Objective { name: name.clone(), criterion, display_name: name.clone(), hash, alive: true });
        self.by_criterion[crit_index(criterion)].push(id);
        self.by_name.insert(name.clone(), id);
        // onObjectiveCreated
        self.mark_dirty();
        id
    }

    /// `getObjectives(criterion)`: a copy of the list, in creation order.
    pub fn objectives_of(&self, criterion: Criterion) -> Vec<ObjId> {
        self.by_criterion[crit_index(criterion)].clone()
    }

    /// `getObjectives()`: `objectivesByName.values()`.
    pub fn objectives(&self) -> Vec<ObjId> {
        self.by_name.values().copied().collect()
    }

    /// `ScoreboardObjective.setDisplayName(name)`.
    pub fn set_objective_display_name(&mut self, id: ObjId, display_name: &JString) {
        self.objectives[id].display_name = display_name.clone();
        // onObjectiveUpdated
        if self.displayed.contains(&id) {
            self.out.push(self.objective_packet(id, 2));
        }
        self.mark_dirty();
    }

    fn objective_packet(&self, id: ObjId, action: i32) -> SbPacket {
        let o = &self.objectives[id];
        SbPacket::Objective { name: o.name.clone(), display_name: o.display_name.clone(), action }
    }

    /// `removeObjective(objective)`.
    pub fn remove_objective(&mut self, id: ObjId) {
        let name = self.objectives[id].name.clone();
        self.by_name.remove(&name);
        for slot in 0..3 {
            if self.display[slot] == Some(id) {
                // (the virtual call: ServerScoreboard.setDisplayObjective)
                self.set_display_objective(slot, None);
            }
        }
        let c = crit_index(self.objectives[id].criterion);
        self.by_criterion[c].retain(|&o| o != id);
        let hash = self.objectives[id].hash;
        let owners: Vec<JString> = self.scores.keys().cloned().collect();
        for o in owners {
            if let Some(m) = self.scores.get_mut(&o) {
                m.remove(&hash);
            }
        }
        self.objectives[id].alive = false;
        // onObjectiveRemoved
        if self.displayed.contains(&id) {
            self.stop_displaying_objective(id);
        }
        self.mark_dirty();
    }

    // ---- scores

    /// `getScore(owner, objective)`: makes the entry (a score of 0) when there is none; the value.
    pub fn get_score(&mut self, owner: &JString, obj: ObjId) -> i32 {
        let hash = self.objectives[obj].hash;
        if self.scores.get(owner).is_none() {
            self.scores.insert(owner.clone(), JavaHashMap::new());
        }
        let m = self.scores.get_mut(owner).expect("the owner's map");
        if m.get(&hash).is_none() {
            m.insert(hash, Sc { obj, score: 0 });
        }
        m.get(&hash).expect("the score").score
    }

    /// `ScoreboardScore.set(score)`.
    pub fn set_score(&mut self, owner: &JString, obj: ObjId, value: i32) {
        let old = self.get_score(owner, obj);
        let hash = self.objectives[obj].hash;
        self.scores.get_mut(owner).and_then(|m| m.get_mut(&hash)).expect("the score").score = value;
        if old != value {
            self.on_score_updated(owner, obj);
        }
    }

    fn on_score_updated(&mut self, owner: &JString, obj: ObjId) {
        if self.displayed.contains(&obj) {
            let score = self.get_score(owner, obj);
            let p = SbPacket::Score { owner: owner.clone(), objective: self.objectives[obj].name.clone(), score, mode: 0 };
            self.out.push(p);
        }
        self.mark_dirty();
    }

    /// `ScoreboardScore.increase(amount)` (a read-only score throws: vanilla never gets there).
    pub fn increase_score(&mut self, owner: &JString, obj: ObjId, amount: i32) {
        assert!(!self.objectives[obj].criterion.read_only(), "Cannot modify read-only score");
        let v = self.get_score(owner, obj);
        self.set_score(owner, obj, v.wrapping_add(amount));
    }

    /// `ScoreboardScore.decrease(amount)`.
    pub fn decrease_score(&mut self, owner: &JString, obj: ObjId, amount: i32) {
        assert!(!self.objectives[obj].criterion.read_only(), "Cannot modify read-only score");
        let v = self.get_score(owner, obj);
        self.set_score(owner, obj, v.wrapping_sub(amount));
    }

    /// `ScoreboardScore.increment()`.
    pub fn increment_score(&mut self, owner: &JString, obj: ObjId) {
        assert!(!self.objectives[obj].criterion.read_only(), "Cannot modify read-only score");
        self.increase_score(owner, obj, 1);
    }

    /// `getScores(objective)`: the scores of the objective, sorted by value (a stable sort of `scores.values()`).
    pub fn scores_of_objective(&self, obj: ObjId) -> Vec<(JString, i32)> {
        let hash = self.objectives[obj].hash;
        let mut list: Vec<(JString, i32)> = Vec::new();
        for (owner, m) in self.scores.iter() {
            if let Some(s) = m.get(&hash) {
                list.push((owner.clone(), s.score));
            }
        }
        list.sort_by_key(|a| a.1);
        list
    }

    /// `getScoreOwners()`: `scores.keySet()`.
    pub fn score_owners(&self) -> Vec<JString> {
        self.scores.keys().cloned().collect()
    }

    /// `removeScores(owner)`.
    pub fn remove_scores(&mut self, owner: &JString) {
        if self.scores.remove(owner).is_some() {
            // onScoresRemoved
            self.out.push(SbPacket::Score { owner: owner.clone(), objective: JString::new(), score: 0, mode: 1 });
            self.mark_dirty();
        }
    }

    /// `getScores()`: all the scores, owner by owner.
    pub fn all_scores(&self) -> Vec<(JString, ObjId, i32)> {
        let mut out = Vec::new();
        for (owner, m) in self.scores.iter() {
            for s in m.values() {
                out.push((owner.clone(), s.obj, s.score));
            }
        }
        out
    }

    /// `getScores(owner)`: the owner's scores (a map that is not stored when there is none).
    pub fn scores_of_owner(&self, owner: &JString) -> Vec<(ObjId, i32)> {
        match self.scores.get(owner) {
            Some(m) => m.values().map(|s| (s.obj, s.score)).collect(),
            None => Vec::new(),
        }
    }

    // ---- display slots

    pub fn get_display_objective(&self, slot: usize) -> Option<ObjId> {
        self.display[slot]
    }

    /// `ServerScoreboard.setDisplayObjective(slot, objective)`.
    pub fn set_display_objective(&mut self, slot: usize, objective: Option<ObjId>) {
        let old = self.display[slot];
        self.display[slot] = objective;
        if old != objective {
            if let Some(o) = old {
                if self.display_slot_count(o) > 0 {
                    let p = self.display_packet(slot, objective);
                    self.out.push(p);
                } else {
                    self.stop_displaying_objective(o);
                }
            }
        }
        if let Some(o) = objective {
            if self.displayed.contains(&o) {
                let p = self.display_packet(slot, objective);
                self.out.push(p);
            } else {
                self.start_displaying_objective(o);
            }
        }
        self.mark_dirty();
    }

    fn display_packet(&self, slot: usize, objective: Option<ObjId>) -> SbPacket {
        SbPacket::Display { slot: slot as i32, objective: objective.map_or_else(JString::new, |o| self.objectives[o].name.clone()) }
    }

    /// `getDisplaySlot(objective)`: in how many slots it is shown.
    pub fn display_slot_count(&self, obj: ObjId) -> i32 {
        self.display.iter().filter(|&&d| d == Some(obj)).count() as i32
    }

    /// `createStartDisplayingObjectivePackets(objective)`.
    pub fn start_displaying_packets(&self, obj: ObjId) -> Vec<SbPacket> {
        let mut list = vec![self.objective_packet(obj, 0)];
        for slot in 0..3 {
            if self.display[slot] == Some(obj) {
                list.push(self.display_packet(slot, Some(obj)));
            }
        }
        for (owner, score) in self.scores_of_objective(obj) {
            list.push(SbPacket::Score { owner, objective: self.objectives[obj].name.clone(), score, mode: 0 });
        }
        list
    }

    fn start_displaying_objective(&mut self, obj: ObjId) {
        let list = self.start_displaying_packets(obj);
        self.out.extend(list);
        self.displayed.push(obj);
    }

    /// `createStopDisplayingObjectivePackets(objective)`.
    fn stop_displaying_packets(&self, obj: ObjId) -> Vec<SbPacket> {
        let mut list = vec![self.objective_packet(obj, 1)];
        for slot in 0..3 {
            if self.display[slot] == Some(obj) {
                list.push(self.display_packet(slot, Some(obj)));
            }
        }
        list
    }

    fn stop_displaying_objective(&mut self, obj: ObjId) {
        let list = self.stop_displaying_packets(obj);
        self.out.extend(list);
        self.displayed.retain(|&o| o != obj);
    }

    /// `PlayerManager.updateScoreboard(scoreboard, player)`: what a joining player is sent.
    pub fn join_packets(&self) -> Vec<SbPacket> {
        let mut out = Vec::new();
        for (_, &t) in self.teams_by_name.iter() {
            out.push(self.team_packet(t, 0));
        }
        let mut done: Vec<ObjId> = Vec::new();
        for slot in 0..3 {
            if let Some(o) = self.display[slot] {
                if !done.contains(&o) {
                    out.extend(self.start_displaying_packets(o));
                    done.push(o);
                }
            }
        }
        out
    }

    // ---- teams

    pub fn team(&self, id: TeamId) -> &Team {
        &self.teams[id]
    }

    /// Whether any team exists.
    pub fn has_teams(&self) -> bool {
        !self.teams_by_name.is_empty()
    }

    /// `getTeam(name)`.
    pub fn get_team(&self, name: &JString) -> Option<TeamId> {
        self.teams_by_name.get(name).copied()
    }

    /// `getTeams()`: `teamsByName.values()`.
    pub fn teams(&self) -> Vec<TeamId> {
        self.teams_by_name.values().copied().collect()
    }

    /// `getTeamNames()`.
    pub fn team_names(&self) -> Vec<JString> {
        self.teams_by_name.keys().cloned().collect()
    }

    /// `getTeamOfMember(name)`.
    pub fn team_of_member(&self, member: &JString) -> Option<TeamId> {
        self.teams_by_member.get(member).copied()
    }

    /// `new TeamPacket(team, action)`.
    fn team_packet(&self, t: TeamId, action: i32) -> SbPacket {
        let team = &self.teams[t];
        let mut p = SbPacket::Team {
            name: team.name.clone(),
            display_name: JString::new(),
            prefix: JString::new(),
            suffix: JString::new(),
            members: Vec::new(),
            action,
            flags: 0,
        };
        if let SbPacket::Team { display_name, prefix, suffix, members, flags, .. } = &mut p {
            if action == 0 || action == 2 {
                *display_name = team.display_name.clone();
                *prefix = team.prefix.clone();
                *suffix = team.suffix.clone();
                *flags = team.pack_friendly_flags();
            }
            if action == 0 {
                members.extend(team.members.keys().cloned());
            }
        }
        p
    }

    /// `addTeam(name)` (the caller has checked that the name is free).
    pub fn add_team(&mut self, name: &JString) -> TeamId {
        assert!(self.get_team(name).is_none(), "An objective with the name '{name}' already exists!");
        let id = self.teams.len();
        self.teams.push(Team {
            name: name.clone(),
            display_name: name.clone(),
            prefix: JString::new(),
            suffix: JString::new(),
            members: JavaHashMap::new(),
            allow_friendly_fire: true,
            show_friendly_invisibles: true,
        });
        self.teams_by_name.insert(name.clone(), id);
        // onTeamAdded
        let p = self.team_packet(id, 0);
        self.out.push(p);
        self.mark_dirty();
        id
    }

    fn on_team_updated(&mut self, t: TeamId) {
        let p = self.team_packet(t, 2);
        self.out.push(p);
        self.mark_dirty();
    }

    pub fn set_team_display_name(&mut self, t: TeamId, v: &JString) {
        self.teams[t].display_name = v.clone();
        self.on_team_updated(t);
    }

    pub fn set_team_prefix(&mut self, t: TeamId, v: &JString) {
        self.teams[t].prefix = v.clone();
        self.on_team_updated(t);
    }

    pub fn set_team_suffix(&mut self, t: TeamId, v: &JString) {
        self.teams[t].suffix = v.clone();
        self.on_team_updated(t);
    }

    pub fn set_allow_friendly_fire(&mut self, t: TeamId, v: bool) {
        self.teams[t].allow_friendly_fire = v;
        self.on_team_updated(t);
    }

    pub fn set_show_friendly_invisibles(&mut self, t: TeamId, v: bool) {
        self.teams[t].show_friendly_invisibles = v;
        self.on_team_updated(t);
    }

    /// `removeTeam(team)`.
    pub fn remove_team(&mut self, t: TeamId) {
        let name = self.teams[t].name.clone();
        self.teams_by_name.remove(&name);
        let members: Vec<JString> = self.teams[t].members.keys().cloned().collect();
        for m in members {
            self.teams_by_member.remove(&m);
        }
        // onTeamRemoved
        let p = self.team_packet(t, 1);
        self.out.push(p);
        self.mark_dirty();
    }

    /// `ServerScoreboard.addMemberToTeam(member, team)`.
    pub fn add_member_to_team(&mut self, member: &JString, t: TeamId) {
        if self.team_of_member(member).is_some() {
            self.remove_member_from_any_team(member);
        }
        self.teams_by_member.insert(member.clone(), t);
        self.teams[t].members.insert(member.clone(), ());
        let p = self.member_packet(t, member, 3);
        self.out.push(p);
        self.mark_dirty();
    }

    fn member_packet(&self, t: TeamId, member: &JString, action: i32) -> SbPacket {
        SbPacket::Team {
            name: self.teams[t].name.clone(),
            display_name: JString::new(),
            prefix: JString::new(),
            suffix: JString::new(),
            members: vec![member.clone()],
            action,
            flags: 0,
        }
    }

    /// `removeMemberFromTeam(member)`: whether the member was on a team.
    pub fn remove_member_from_any_team(&mut self, member: &JString) -> bool {
        match self.team_of_member(member) {
            Some(t) => {
                self.remove_member_from_team(member, t);
                true
            }
            None => false,
        }
    }

    /// `ServerScoreboard.removeMemberFromTeam(member, team)`.
    pub fn remove_member_from_team(&mut self, member: &JString, t: TeamId) {
        assert!(self.team_of_member(member) == Some(t), "Player is either on another team or not on any team. Cannot remove from team '{}'.", self.teams[t].name);
        self.teams_by_member.remove(member);
        self.teams[t].members.remove(member);
        let p = self.member_packet(t, member, 4);
        self.out.push(p);
        self.mark_dirty();
    }

    // ---- SavedScoreboardData

    /// `SavedScoreboardData.writeNbt(nbt)` (the `data` compound of `scoreboard.dat`).
    pub fn to_nbt(&self) -> NbtCompound {
        let js = |s: &JString| Nbt::String(s.clone());
        let mut root = NbtCompound::new();
        // objectivesToNbt
        let mut objectives = NbtList::new();
        for id in self.objectives() {
            let o = &self.objectives[id];
            let mut c = NbtCompound::new();
            c.put("Name", js(&o.name));
            c.put("CriteriaName", Nbt::String(JString::from(o.criterion.name())));
            c.put("DisplayName", js(&o.display_name));
            objectives.add(Nbt::Compound(c));
        }
        root.put("Objectives", Nbt::List(objectives));
        // scoresToNbt
        let mut scores = NbtList::new();
        for (owner, obj, score) in self.all_scores() {
            let mut c = NbtCompound::new();
            c.put("Name", js(&owner));
            c.put("Objective", js(&self.objectives[obj].name));
            c.put("Score", Nbt::Int(score));
            scores.add(Nbt::Compound(c));
        }
        root.put("PlayerScores", Nbt::List(scores));
        // teamsToNbt
        let mut teams = NbtList::new();
        for id in self.teams() {
            let t = &self.teams[id];
            let mut c = NbtCompound::new();
            c.put("Name", js(&t.name));
            c.put("DisplayName", js(&t.display_name));
            c.put("Prefix", js(&t.prefix));
            c.put("Suffix", js(&t.suffix));
            c.put("AllowFriendlyFire", Nbt::Byte(t.allow_friendly_fire as i8));
            c.put("SeeFriendlyInvisibles", Nbt::Byte(t.show_friendly_invisibles as i8));
            let mut players = NbtList::new();
            for m in t.members.keys() {
                players.add(Nbt::String(m.clone()));
            }
            c.put("Players", Nbt::List(players));
            teams.add(Nbt::Compound(c));
        }
        root.put("Teams", Nbt::List(teams));
        // writeDisplaySlots
        let mut slots = NbtCompound::new();
        let mut any = false;
        for slot in 0..3 {
            if let Some(o) = self.display[slot] {
                slots.put(format!("slot_{slot}").as_str(), js(&self.objectives[o].name));
                any = true;
            }
        }
        if any {
            root.put("DisplaySlots", Nbt::Compound(slots));
        }
        root
    }

    /// `SavedScoreboardData.readNbt(nbt)` on a fresh scoreboard: the same calls vanilla makes (before the saved data is
    /// attached, so nothing is marked dirty and the packets go to nobody).
    pub fn read_nbt(&mut self, nbt: &NbtCompound) {
        let get_s = |c: &NbtCompound, k: &str| c.get_string(k).cloned().unwrap_or_default();
        let get_i = |c: &NbtCompound, k: &str| match c.get(k) {
            Some(Nbt::Int(v)) => *v,
            _ => 0,
        };
        let get_b = |c: &NbtCompound, k: &str| match c.get(k) {
            Some(Nbt::Byte(v)) => *v != 0,
            _ => false,
        };
        let empty = NbtList::new();
        let list = |c: &NbtCompound, k: &str| -> NbtList { c.get_list(k).cloned().unwrap_or_else(|| empty.clone()) };
        let compound_of = |n: &Nbt| match n {
            Nbt::Compound(c) => c.clone(),
            _ => panic!("a scoreboard list entry that is no compound is not ported"),
        };
        // readObjectivesFromNbt
        for e in &list(nbt, "Objectives").elements {
            let c = compound_of(e);
            let crit = Criterion::by_name(&get_s(&c, "CriteriaName").to_string_lossy()).expect("an unknown criterion in scoreboard.dat is not ported");
            let id = self.create_objective(&get_s(&c, "Name"), crit);
            self.set_objective_display_name(id, &get_s(&c, "DisplayName"));
        }
        // readScoresFromNbt
        for e in &list(nbt, "PlayerScores").elements {
            let c = compound_of(e);
            let obj = self.get_objective(&get_s(&c, "Objective")).expect("a score of an unknown objective in scoreboard.dat is not ported");
            self.set_score(&get_s(&c, "Name"), obj, get_i(&c, "Score"));
        }
        // readDisplaySlotsFromNbt
        if nbt.contains("DisplaySlots") {
            let slots = nbt.get_compound("DisplaySlots").cloned().unwrap_or_default();
            for slot in 0..3usize {
                let key = format!("slot_{slot}");
                if slots.contains(&key) {
                    let o = self.get_objective(&get_s(&slots, &key));
                    self.set_display_objective(slot, o);
                }
            }
        }
        // readTeamsFromNbt
        if nbt.contains("Teams") {
            for e in &list(nbt, "Teams").elements {
                let c = compound_of(e);
                let t = self.add_team(&get_s(&c, "Name"));
                self.set_team_display_name(t, &get_s(&c, "DisplayName"));
                self.set_team_prefix(t, &get_s(&c, "Prefix"));
                self.set_team_suffix(t, &get_s(&c, "Suffix"));
                if c.contains("AllowFriendlyFire") {
                    self.set_allow_friendly_fire(t, get_b(&c, "AllowFriendlyFire"));
                }
                if c.contains("SeeFriendlyInvisibles") {
                    self.set_show_friendly_invisibles(t, get_b(&c, "SeeFriendlyInvisibles"));
                }
                for m in &list(&c, "Players").elements {
                    match m {
                        Nbt::String(s) => self.add_member_to_team(s, t),
                        _ => panic!("a team member that is no string is not ported"),
                    }
                }
            }
        }
        self.out.clear();
        self.dirty = false;
    }
}
