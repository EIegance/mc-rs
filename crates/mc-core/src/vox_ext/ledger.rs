//! The Ledger's rules (plan sections 6 and 6.1, user rounds 12 and 14): who is a stranger, a member or a King of a village, and the permission check of
//! every edit the Ledger UI sends. Pure functions over [`VoxWorld`]; the server (`mc-server/src/vox_net.rs`) decodes a `VillageEdit`, calls
//! [`apply_edit`] and answers with a fresh `VillageInfo`.
//!
//! - Anyone views. **Kings** edit: rename, add and remove Kings and members, the invite-only switch, the village's kingdom.
//! - Anyone joins at the Ledger (as a member), unless a King set the village invite-only; the first player to claim the Ledger becomes its first King.
//! - A village with no Ledger treats everyone as a stranger (and nobody can join it).
//! - A player leaves any time, except the last King (he adds another King first, or the village keeps him).
//! - Strangers pay the stranger fee (`price.stranger-fee`, +50 %).

use super::types::{Kingdom, KingdomId, VoxVillage};
use super::{VoxConfig, VoxWorld};

/// The floor cells (3-high cells plus half the 2-high ones) of the room a Ledger must stand in (plan section 6). There is no bell or banner rule since 2026-11-15.
pub const LEDGER_ROOM_MIN: i32 = 40;

/// How the room around a Ledger stands in the setup check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupRoom {
    /// Enclosed and big enough.
    Ok,
    /// Enclosed, under [`LEDGER_ROOM_MIN`] floor cells.
    TooSmall,
    /// Open, uncovered or too big to be a room.
    Open,
    /// A cell of the room is in an unloaded chunk.
    Unknown,
    /// No free cell beside the block to stand in.
    NoSpace,
}

/// Who is to claim a Ledger that is not set up yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupConsul {
    /// A villager has claimed it (it becomes the Consul at its next work step).
    Claimed,
    /// Nobody has claimed it yet, but unemployed villagers are near.
    Free,
    /// No unemployed villager near.
    None,
}

/// The setup status of a Ledger block that belongs to no village yet (the `MCRS|Vox` SetupStatus message is made from it).
#[derive(Clone, Debug, PartialEq)]
pub struct LedgerSetup {
    /// Inside a village (the rule a claim needs).
    pub inside: bool,
    /// The VOX record of that village (-1: none yet).
    pub village_id: i32,
    pub village_name: String,
    /// Blocks to the nearest village's centre (-1: the world has no village) and that village's radius.
    pub distance: i32,
    pub radius: i32,
    pub room: SetupRoom,
    /// The room's floor size, rounded down.
    pub floor: i32,
    pub consul: SetupConsul,
    /// Unemployed villagers that could claim it.
    pub free: i32,
}

/// The longest village, kingdom and player name (characters; the wire limit is 64 bytes).
pub const MAX_NAME_CHARS: usize = 24;

/// What a player is to a village.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Stranger,
    Member,
    King,
}

/// One edit of the Ledger UI (the decoded `VillageEdit`; the text is already trimmed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    Rename(String),
    AddKing(String),
    RemoveKing(String),
    AddMember(String),
    RemoveMember(String),
    /// The sender becomes a member (or the first King).
    Join,
    /// The sender stops being a member.
    Leave,
    /// The village joins the kingdom of this name (made when new); an empty name leaves its kingdom.
    SetKingdom(String),
    InviteOnly(bool),
}

/// Why an edit was refused (the server sends the text as a chat line; nothing changes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditError {
    /// Only a King edits.
    NotKing,
    /// The village has no valid Ledger, so nobody can join it.
    NoLedger,
    /// A King set the village invite-only.
    InviteOnly,
    /// The text is empty, too long, or has control characters.
    BadName,
    /// A King removed himself or the last King.
    LastKing,
    /// Already what was asked (a King of the village, a member).
    Already,
    /// The player is not in the list.
    NotListed,
    /// The kingdom exists and the sender is not one of its Kings.
    NotKingdomKing,
    /// The player is too far from the Ledger (checked by the server before the edit).
    TooFar,
    /// `server-hardening`: the list (or the number of kingdoms) is full ([`MAX_KINGDOMS`], [`MAX_LISTED`]).
    Full,
}

/// `server-hardening` (audit 1115 #5): the most kingdoms a world keeps, and the most Kings and members one village lists. Each kingdom and name was kept for good and
/// saved with the world, and the edits scan the lists, so a King's edits cost more with every one.
pub const MAX_KINGDOMS: usize = 256;
pub const MAX_LISTED: usize = 64;

impl EditError {
    pub fn text(self) -> &'static str {
        match self {
            EditError::NotKing => "Only a King of the village can do that.",
            EditError::NoLedger => "This village has no Ledger, so it cannot be joined.",
            EditError::InviteOnly => "This village is invite-only: a King has to add you.",
            EditError::BadName => "That name is not allowed (1 to 24 characters).",
            EditError::LastKing => "A village needs a King: add another King first.",
            EditError::Already => "Nothing to change.",
            EditError::NotListed => "That player is not on the list.",
            EditError::NotKingdomKing => "Only a King of that kingdom can add a village to it.",
            EditError::TooFar => "You are too far from the Ledger.",
            EditError::Full => "That list is full.",
        }
    }
}

fn same(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn listed(list: &[String], name: &str) -> bool {
    list.iter().any(|n| same(n, name))
}

/// What `player` is to `v`: a King, a member, or a stranger (always a stranger when the village has no Ledger).
pub fn role_of(v: &VoxVillage, player: &str) -> Role {
    if v.ledger.is_none() {
        return Role::Stranger;
    }
    if listed(&v.kings, player) {
        Role::King
    } else if listed(&v.members, player) {
        Role::Member
    } else {
        Role::Stranger
    }
}

/// Whether the player may edit the village (a King of it).
pub fn can_edit(v: &VoxVillage, player: &str) -> bool {
    role_of(v, player) == Role::King
}

/// The surcharge a player pays at this village on top of the size curve (plan 6.1): the stranger fee for a stranger, nothing for a member or a King.
pub fn stranger_surcharge(cfg: &VoxConfig, v: Option<&VoxVillage>, player: &str) -> f64 {
    match v {
        Some(v) if role_of(v, player) != Role::Stranger => 0.0,
        _ => cfg.price_stranger_fee,
    }
}

/// A name as stored: trimmed, 1 to [`MAX_NAME_CHARS`] characters, no control characters.
pub fn clean_name(text: &str) -> Result<String, EditError> {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > MAX_NAME_CHARS || t.chars().any(char::is_control) {
        return Err(EditError::BadName);
    }
    Ok(t.to_string())
}

fn remove_name(list: &mut Vec<String>, name: &str) -> bool {
    let n = list.len();
    list.retain(|x| !same(x, name));
    list.len() != n
}

fn kingdom_index(w: &VoxWorld, name: &str) -> Option<usize> {
    w.kingdoms.iter().position(|k| same(&k.name, name))
}

/// The kingdom's name of a village, or an empty string.
pub fn kingdom_name(w: &VoxWorld, v: &VoxVillage) -> String {
    v.kingdom.and_then(|id| w.kingdoms.iter().find(|k| k.id == id)).map(|k| k.name.clone()).unwrap_or_default()
}

/// Applies the edit of `player` to village number `vi` (an index of `w.villages`), checking the permission first. On an error nothing changed.
pub fn apply_edit(w: &mut VoxWorld, vi: usize, player: &str, edit: &Edit) -> Result<(), EditError> {
    apply_edit_with(w, vi, player, edit, false)
}

/// [`apply_edit`]; with `limits` (`server-hardening`) the kingdoms and the lists of Kings and members are capped.
pub fn apply_edit_with(w: &mut VoxWorld, vi: usize, player: &str, edit: &Edit, limits: bool) -> Result<(), EditError> {
    if vi >= w.villages.len() {
        return Err(EditError::NotListed);
    }
    let role = role_of(&w.villages[vi], player);
    let king = role == Role::King;
    match edit {
        Edit::Join => {
            let v = &mut w.villages[vi];
            if v.ledger.is_none() {
                return Err(EditError::NoLedger);
            }
            if role != Role::Stranger {
                return Err(EditError::Already);
            }
            let name = clean_name(player)?;
            if v.kings.is_empty() {
                // the first claimer of the Ledger
                v.kings.push(name);
            } else if v.invite_only {
                return Err(EditError::InviteOnly);
            } else {
                if limits && v.members.len() >= MAX_LISTED {
                    return Err(EditError::Full);
                }
                v.members.push(name);
            }
            Ok(())
        }
        Edit::Leave => {
            let v = &mut w.villages[vi];
            if role == Role::Stranger {
                return Err(EditError::NotListed);
            }
            if king && v.kings.len() == 1 {
                return Err(EditError::LastKing);
            }
            remove_name(&mut v.kings, player);
            remove_name(&mut v.members, player);
            Ok(())
        }
        _ if !king => Err(EditError::NotKing),
        Edit::Rename(name) => {
            w.villages[vi].name = clean_name(name)?;
            Ok(())
        }
        Edit::AddKing(name) => {
            let name = clean_name(name)?;
            let v = &mut w.villages[vi];
            if listed(&v.kings, &name) {
                return Err(EditError::Already);
            }
            if limits && v.kings.len() >= MAX_LISTED {
                return Err(EditError::Full);
            }
            remove_name(&mut v.members, &name);
            v.kings.push(name);
            Ok(())
        }
        Edit::RemoveKing(name) => {
            let v = &mut w.villages[vi];
            if !listed(&v.kings, name) {
                return Err(EditError::NotListed);
            }
            if v.kings.len() == 1 {
                return Err(EditError::LastKing);
            }
            remove_name(&mut v.kings, name);
            Ok(())
        }
        Edit::AddMember(name) => {
            let name = clean_name(name)?;
            let v = &mut w.villages[vi];
            if listed(&v.kings, &name) || listed(&v.members, &name) {
                return Err(EditError::Already);
            }
            if limits && v.members.len() >= MAX_LISTED {
                return Err(EditError::Full);
            }
            v.members.push(name);
            Ok(())
        }
        Edit::RemoveMember(name) => {
            if remove_name(&mut w.villages[vi].members, name) {
                Ok(())
            } else {
                Err(EditError::NotListed)
            }
        }
        Edit::InviteOnly(on) => {
            w.villages[vi].invite_only = *on;
            Ok(())
        }
        Edit::SetKingdom(name) => {
            if name.trim().is_empty() {
                w.villages[vi].kingdom = None;
                return Ok(());
            }
            let name = clean_name(name)?;
            let id: KingdomId = match kingdom_index(w, &name) {
                Some(k) => {
                    // joining an existing kingdom takes a King of that kingdom (the Kings of the village are not enough)
                    if !listed(&w.kingdoms[k].kings, player) {
                        return Err(EditError::NotKingdomKing);
                    }
                    w.kingdoms[k].id
                }
                None => {
                    if limits && w.kingdoms.len() >= MAX_KINGDOMS {
                        // a kingdom no village points to is dropped to make room
                        let used: std::collections::HashSet<KingdomId> = w.villages.iter().filter_map(|v| v.kingdom).collect();
                        w.kingdoms.retain(|k| used.contains(&k.id));
                        if w.kingdoms.len() >= MAX_KINGDOMS {
                            return Err(EditError::Full);
                        }
                    }
                    let id = w.kingdoms.iter().map(|k| k.id).max().map_or(1, |m| m + 1);
                    w.kingdoms.push(Kingdom { id, name, kings: vec![player.to_string()] });
                    id
                }
            };
            w.villages[vi].kingdom = Some(id);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chunk::BlockPos;
    use std::sync::Arc;

    fn world() -> VoxWorld {
        let mut w = VoxWorld::new(Arc::new(VoxConfig::default()));
        w.villages.push(VoxVillage { id: 1, ledger: Some(BlockPos { x: 10, y: 64, z: 10 }), ..Default::default() });
        w.villages.push(VoxVillage { id: 2, ..Default::default() });
        w
    }

    fn do_edit(w: &mut VoxWorld, who: &str, e: Edit) -> Result<(), EditError> {
        apply_edit(w, 0, who, &e)
    }

    #[test]
    fn the_first_claimer_is_king_and_later_players_are_members() {
        let mut w = world();
        assert_eq!(role_of(&w.villages[0], "Steve"), Role::Stranger);
        do_edit(&mut w, "Steve", Edit::Join).unwrap();
        do_edit(&mut w, "Alex", Edit::Join).unwrap();
        assert_eq!((role_of(&w.villages[0], "steve"), role_of(&w.villages[0], "ALEX")), (Role::King, Role::Member));
        assert_eq!(do_edit(&mut w, "Alex", Edit::Join), Err(EditError::Already));
    }

    #[test]
    fn a_village_without_a_ledger_cannot_be_joined_and_everyone_is_a_stranger() {
        let mut w = world();
        assert_eq!(apply_edit(&mut w, 1, "Steve", &Edit::Join), Err(EditError::NoLedger));
        w.villages[1].kings.push("Steve".into());
        assert_eq!(role_of(&w.villages[1], "Steve"), Role::Stranger);
        let cfg = VoxConfig::default();
        assert_eq!(stranger_surcharge(&cfg, Some(&w.villages[1]), "Steve"), cfg.price_stranger_fee);
        assert_eq!(stranger_surcharge(&cfg, None, "Steve"), 0.5);
    }

    #[test]
    fn only_kings_edit() {
        let mut w = world();
        do_edit(&mut w, "Steve", Edit::Join).unwrap();
        do_edit(&mut w, "Alex", Edit::Join).unwrap();
        for e in [
            Edit::Rename("Mine".into()),
            Edit::AddKing("Alex".into()),
            Edit::RemoveKing("Steve".into()),
            Edit::AddMember("Sam".into()),
            Edit::RemoveMember("Alex".into()),
            Edit::SetKingdom("Realm".into()),
            Edit::InviteOnly(true),
        ] {
            assert_eq!(do_edit(&mut w, "Alex", e.clone()), Err(EditError::NotKing), "member: {e:?}");
            assert_eq!(do_edit(&mut w, "Zed", e.clone()), Err(EditError::NotKing), "stranger: {e:?}");
        }
        assert_eq!(w.villages[0].name, "");
        do_edit(&mut w, "Steve", Edit::Rename("  Oakvale ".into())).unwrap();
        assert_eq!(w.villages[0].name, "Oakvale");
    }

    #[test]
    fn invite_only_blocks_joining_but_not_a_kings_add() {
        let mut w = world();
        do_edit(&mut w, "Steve", Edit::Join).unwrap();
        do_edit(&mut w, "Steve", Edit::InviteOnly(true)).unwrap();
        assert_eq!(do_edit(&mut w, "Alex", Edit::Join), Err(EditError::InviteOnly));
        do_edit(&mut w, "Steve", Edit::AddMember("Alex".into())).unwrap();
        assert_eq!(role_of(&w.villages[0], "Alex"), Role::Member);
        do_edit(&mut w, "Steve", Edit::InviteOnly(false)).unwrap();
        do_edit(&mut w, "Sam", Edit::Join).unwrap();
    }

    #[test]
    fn kings_manage_kings_but_never_empty_the_throne() {
        let mut w = world();
        do_edit(&mut w, "Steve", Edit::Join).unwrap();
        do_edit(&mut w, "Alex", Edit::Join).unwrap();
        do_edit(&mut w, "Steve", Edit::AddKing("Alex".into())).unwrap();
        assert_eq!(w.villages[0].members, Vec::<String>::new(), "a King is no longer listed as a member");
        assert_eq!(do_edit(&mut w, "Steve", Edit::AddKing("alex".into())), Err(EditError::Already));
        do_edit(&mut w, "Alex", Edit::RemoveKing("Steve".into())).unwrap();
        assert_eq!(do_edit(&mut w, "Alex", Edit::RemoveKing("Alex".into())), Err(EditError::LastKing));
        assert_eq!(do_edit(&mut w, "Alex", Edit::Leave), Err(EditError::LastKing));
        assert_eq!(do_edit(&mut w, "Steve", Edit::Leave), Err(EditError::NotListed));
    }

    #[test]
    fn members_leave_and_kings_remove_members() {
        let mut w = world();
        do_edit(&mut w, "Steve", Edit::Join).unwrap();
        do_edit(&mut w, "Alex", Edit::Join).unwrap();
        do_edit(&mut w, "Sam", Edit::Join).unwrap();
        do_edit(&mut w, "Alex", Edit::Leave).unwrap();
        do_edit(&mut w, "Steve", Edit::RemoveMember("Sam".into())).unwrap();
        assert_eq!(do_edit(&mut w, "Steve", Edit::RemoveMember("Sam".into())), Err(EditError::NotListed));
        assert!(w.villages[0].members.is_empty());
    }

    #[test]
    fn names_are_checked() {
        assert_eq!(clean_name("   "), Err(EditError::BadName));
        assert_eq!(clean_name(&"x".repeat(MAX_NAME_CHARS + 1)), Err(EditError::BadName));
        assert_eq!(clean_name("a\nb"), Err(EditError::BadName));
        assert_eq!(clean_name(&"x".repeat(MAX_NAME_CHARS)).unwrap().len(), MAX_NAME_CHARS);
        let mut w = world();
        do_edit(&mut w, "Steve", Edit::Join).unwrap();
        assert_eq!(do_edit(&mut w, "Steve", Edit::Rename(String::new())), Err(EditError::BadName));
    }

    #[test]
    fn kingdoms_are_made_and_joined_by_name() {
        let mut w = world();
        // village 2 gets a Ledger and a King of its own
        w.villages[1].ledger = Some(BlockPos { x: 500, y: 64, z: 0 });
        do_edit(&mut w, "Steve", Edit::Join).unwrap();
        apply_edit(&mut w, 1, "Zed", &Edit::Join).unwrap();
        do_edit(&mut w, "Steve", Edit::SetKingdom("Westmark".into())).unwrap();
        assert_eq!(kingdom_name(&w, &w.villages[0]), "Westmark");
        assert_eq!(w.kingdoms[0].kings, vec!["Steve".to_string()]);
        // another village's King cannot walk in by name
        assert_eq!(apply_edit(&mut w, 1, "Zed", &Edit::SetKingdom("westmark".into())), Err(EditError::NotKingdomKing));
        // a King of the kingdom can bring his own village in (he must also be a King there)
        apply_edit(&mut w, 1, "Zed", &Edit::AddKing("Steve".into())).unwrap();
        apply_edit(&mut w, 1, "Steve", &Edit::SetKingdom("WESTMARK".into())).unwrap();
        assert_eq!(w.villages[1].kingdom, w.villages[0].kingdom);
        assert_eq!(w.kingdoms.len(), 1);
        // leaving
        do_edit(&mut w, "Steve", Edit::SetKingdom(String::new())).unwrap();
        assert_eq!(kingdom_name(&w, &w.villages[0]), "");
    }

    #[test]
    fn an_unknown_village_is_refused_not_a_crash() {
        let mut w = world();
        assert_eq!(apply_edit(&mut w, 9, "Steve", &Edit::Join), Err(EditError::NotListed));
    }
}

#[cfg(test)]
mod audit1115_tests {
    use super::*;
    use std::sync::Arc;

    fn world_with_king() -> VoxWorld {
        let mut w = VoxWorld::new(Arc::new(super::super::VoxConfig::default()));
        w.villages.push(VoxVillage { id: 1, ledger: Some(crate::chunk::BlockPos { x: 1, y: 64, z: 1 }), kings: vec!["King".into()], ..Default::default() });
        w
    }

    /// Audit 1115 #5: with the limits on the 257th kingdom and the 65th member are refused; off, they are not.
    #[test]
    fn kingdoms_and_member_lists_are_capped_with_the_limits_on() {
        for limits in [true, false] {
            let mut w = world_with_king();
            let mut refused_at = None;
            for i in 0..(MAX_KINGDOMS + 5) {
                if apply_edit_with(&mut w, 0, "King", &Edit::SetKingdom(format!("K{i}")), limits) == Err(EditError::Full) {
                    refused_at = Some(w.kingdoms.len());
                    break;
                }
            }
            // (the village points to the newest kingdom only, so the older ones are dropped to make room)
            assert_eq!(refused_at, None, "limits {limits}: kingdoms nobody points to are pruned, not refused");
            assert!(w.kingdoms.len() <= if limits { MAX_KINGDOMS } else { MAX_KINGDOMS + 5 }, "limits {limits}: {}", w.kingdoms.len());
            let mut full = false;
            for i in 0..(MAX_LISTED + 5) {
                full |= apply_edit_with(&mut w, 0, "King", &Edit::AddMember(format!("M{i}")), limits) == Err(EditError::Full);
            }
            assert_eq!((full, w.villages[0].members.len()), if limits { (true, MAX_LISTED) } else { (false, MAX_LISTED + 5) });
        }
    }

    /// With every village pointing at its own kingdom the cap itself refuses.
    #[test]
    fn a_world_full_of_used_kingdoms_refuses_a_new_one() {
        let mut w = world_with_king();
        for i in 0..MAX_KINGDOMS as i32 {
            w.kingdoms.push(Kingdom { id: i + 1, name: format!("K{i}"), kings: vec!["King".into()] });
            w.villages.push(VoxVillage { id: 100 + i, kingdom: Some(i + 1), ..Default::default() });
        }
        assert_eq!(apply_edit_with(&mut w, 0, "King", &Edit::SetKingdom("One more".into()), true), Err(EditError::Full));
        assert_eq!(w.kingdoms.len(), MAX_KINGDOMS);
        assert!(apply_edit_with(&mut w, 0, "King", &Edit::SetKingdom("One more".into()), false).is_ok());
    }
}
