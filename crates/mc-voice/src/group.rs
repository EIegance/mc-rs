//! Voice groups (PLAN section 11, slice V4): the server's table of groups. Pure data, no sockets and no game types: connections are plain `u32`.
//!
//! A group has a name (unique without regard to case), a kind ([`GroupKind::Normal`]: its members hear each other at any distance and still hear and are
//! heard by the players near them; [`GroupKind::Isolated`]: they hear only each other and nobody outside hears them), an optional password and the
//! members. A player is in at most one group; creating or joining another leaves the first. A group lives until its last member leaves. Wrong passwords
//! are rate limited per connection, so a password cannot be guessed at the speed of the connection.

use crate::control::{GroupKind, Notice, MAX_GROUP_TEXT};
use std::collections::HashMap;

/// Groups the server holds at most.
pub const MAX_GROUPS: usize = 256;
/// Wrong tries (wrong password or unknown name) before a connection is locked out, and for how long.
pub const LOCK_AFTER: u32 = 5;
pub const LOCK_MS: u64 = 30_000;

#[derive(Clone, Debug)]
pub struct Group {
    pub id: u32,
    pub name: String,
    pub kind: GroupKind,
    password: String,
    /// The connections, in the order they joined.
    pub members: Vec<u32>,
}

/// What a request changed, for the server to tell the players: the groups whose member list changed (they still exist) and the connections that are in
/// no group any more.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub groups: Vec<u32>,
    pub ungrouped: Vec<u32>,
}

#[derive(Default)]
pub struct Groups {
    groups: Vec<Group>,
    by_conn: HashMap<u32, u32>,
    next_id: u32,
    /// Per connection: wrong tries in a row and the time of the last one.
    fails: HashMap<u32, (u32, u64)>,
}

/// A group name or password as the server accepts it: trimmed, at most [`MAX_GROUP_TEXT`] characters, no control characters. The name needs a character.
pub fn clean(text: &str, need_one: bool) -> Option<String> {
    let t = text.trim();
    if t.chars().count() > MAX_GROUP_TEXT || t.chars().any(|c| c.is_control() || c == '\u{a7}') || (need_one && t.is_empty()) {
        return None;
    }
    Some(t.to_string())
}

impl Groups {
    pub fn new() -> Groups {
        Groups { next_id: 1, ..Groups::default() }
    }

    pub fn len(&self) -> usize {
        self.groups.len()
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty()
    }

    pub fn get(&self, id: u32) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// The group a connection is in.
    pub fn of(&self, conn: u32) -> Option<&Group> {
        self.get(*self.by_conn.get(&conn)?)
    }

    /// The id of the connection's group, 0 for none.
    pub fn id_of(&self, conn: u32) -> u32 {
        self.by_conn.get(&conn).copied().unwrap_or(0)
    }

    pub fn is_isolated(&self, conn: u32) -> bool {
        self.of(conn).is_some_and(|g| g.kind == GroupKind::Isolated)
    }

    fn find(&self, name: &str) -> Option<usize> {
        let lower = name.to_lowercase();
        self.groups.iter().position(|g| g.name.to_lowercase() == lower)
    }

    /// Takes the connection out of its group; the group goes with its last member.
    fn remove(&mut self, conn: u32, change: &mut Change) {
        let Some(id) = self.by_conn.remove(&conn) else { return };
        let Some(at) = self.groups.iter().position(|g| g.id == id) else { return };
        self.groups[at].members.retain(|&m| m != conn);
        if self.groups[at].members.is_empty() {
            self.groups.remove(at);
        } else if !change.groups.contains(&id) {
            change.groups.push(id);
        }
        if !change.ungrouped.contains(&conn) {
            change.ungrouped.push(conn);
        }
    }

    fn locked(&self, conn: u32, now_ms: u64) -> bool {
        self.fails.get(&conn).is_some_and(|&(n, at)| n >= LOCK_AFTER && now_ms.saturating_sub(at) < LOCK_MS)
    }

    fn fail(&mut self, conn: u32, now_ms: u64) {
        let e = self.fails.entry(conn).or_insert((0, now_ms));
        // (an old streak that expired starts again)
        if e.0 >= LOCK_AFTER && now_ms.saturating_sub(e.1) >= LOCK_MS {
            e.0 = 0;
        }
        e.0 += 1;
        e.1 = now_ms;
    }

    /// `conn` makes a new group and is its first member (leaving its old group).
    pub fn create(&mut self, conn: u32, kind: GroupKind, name: &str, password: &str) -> Result<Change, Notice> {
        let (Some(name), Some(password)) = (clean(name, true), clean(password, false)) else { return Err(Notice::BadName) };
        if self.find(&name).is_some() {
            return Err(Notice::NameTaken);
        }
        if self.groups.len() >= MAX_GROUPS {
            return Err(Notice::TooManyGroups);
        }
        let mut change = Change::default();
        self.remove(conn, &mut change);
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.groups.push(Group { id, name, kind, password, members: vec![conn] });
        self.by_conn.insert(conn, id);
        change.ungrouped.retain(|&c| c != conn);
        change.groups.push(id);
        Ok(change)
    }

    /// `conn` joins the group called `name` (leaving its old group); joining the group one is in again changes nothing but reports it.
    pub fn join(&mut self, conn: u32, name: &str, password: &str, now_ms: u64) -> Result<Change, Notice> {
        let Some(name) = clean(name, true) else { return Err(Notice::BadName) };
        if self.locked(conn, now_ms) {
            return Err(Notice::TooManyTries);
        }
        let Some(at) = self.find(&name) else {
            self.fail(conn, now_ms);
            return Err(Notice::NoSuchGroup);
        };
        let id = self.groups[at].id;
        if self.by_conn.get(&conn) == Some(&id) {
            return Ok(Change { groups: vec![id], ungrouped: vec![] });
        }
        if self.groups[at].password != password.trim() {
            self.fail(conn, now_ms);
            return Err(Notice::WrongPassword);
        }
        self.fails.remove(&conn);
        let mut change = Change::default();
        self.remove(conn, &mut change);
        // (the old group's removal may have shifted the index)
        let at = self.groups.iter().position(|g| g.id == id).expect("the group is still there");
        self.groups[at].members.push(conn);
        self.by_conn.insert(conn, id);
        change.ungrouped.retain(|&c| c != conn);
        if !change.groups.contains(&id) {
            change.groups.push(id);
        }
        Ok(change)
    }

    pub fn leave(&mut self, conn: u32) -> Change {
        let mut change = Change::default();
        self.remove(conn, &mut change);
        change
    }

    /// The connection ended.
    pub fn disconnect(&mut self, conn: u32) -> Change {
        self.fails.remove(&conn);
        self.leave(conn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_player_creates_a_group_and_others_join_with_the_password() {
        let mut g = Groups::new();
        let c = g.create(1, GroupKind::Normal, "Miners", "secret").unwrap();
        assert_eq!(c.groups, [1]);
        assert!(c.ungrouped.is_empty());
        assert_eq!(g.of(1).map(|x| x.name.as_str()), Some("Miners"));
        assert_eq!(g.join(2, "Miners", "wrong", 0), Err(Notice::WrongPassword));
        assert_eq!(g.id_of(2), 0);
        let c = g.join(2, "miners", "secret", 0).unwrap();
        assert_eq!(c.groups, [1]);
        assert_eq!(g.of(2).unwrap().members, [1, 2]);
        assert_eq!(g.id_of(1), g.id_of(2));
    }

    #[test]
    fn a_group_without_a_password_is_open_and_the_name_ignores_case_and_spaces_around() {
        let mut g = Groups::new();
        g.create(1, GroupKind::Isolated, "  Base ", "").unwrap();
        assert_eq!(g.of(1).unwrap().name, "Base");
        assert!(g.is_isolated(1) && !g.is_isolated(2));
        assert!(g.join(2, "BASE", "", 0).is_ok());
        assert_eq!(g.create(3, GroupKind::Normal, "base", ""), Err(Notice::NameTaken));
        assert!(g.join(3, "Base", " ", 0).is_ok(), "a blank password is no password");
    }

    #[test]
    fn leaving_removes_the_member_and_the_last_one_removes_the_group() {
        let mut g = Groups::new();
        g.create(1, GroupKind::Normal, "A", "").unwrap();
        g.join(2, "A", "", 0).unwrap();
        let c = g.leave(1);
        assert_eq!((c.groups.clone(), c.ungrouped.clone()), (vec![1], vec![1]));
        assert_eq!(g.of(2).unwrap().members, [2]);
        assert_eq!(g.id_of(1), 0);
        let c = g.leave(2);
        assert_eq!((c.groups, c.ungrouped), (vec![], vec![2]));
        assert!(g.is_empty());
        // leaving without a group changes nothing
        assert_eq!(g.leave(2), Change::default());
        // the name is free again
        assert!(g.create(5, GroupKind::Normal, "A", "").is_ok());
    }

    #[test]
    fn joining_or_creating_another_group_leaves_the_first() {
        let mut g = Groups::new();
        g.create(1, GroupKind::Normal, "A", "").unwrap();
        g.create(2, GroupKind::Normal, "B", "").unwrap();
        let c = g.join(1, "B", "", 0).unwrap();
        assert_eq!(c.groups, [2], "A is gone with its last member");
        assert!(c.ungrouped.is_empty(), "the player is in a group again");
        assert_eq!(g.len(), 1);
        assert_eq!(g.of(1).unwrap().members, [2, 1]);
        // a member of a bigger group who creates one: the old group keeps the others and is reported
        g.join(3, "B", "", 0).unwrap();
        let c = g.create(3, GroupKind::Isolated, "C", "").unwrap();
        assert_eq!(c.groups, [2, 3]);
        assert!(c.ungrouped.is_empty());
        assert_eq!(g.of(2).unwrap().members, [2, 1]);
        // a failed create does not leave the old group
        assert_eq!(g.create(1, GroupKind::Normal, "c", ""), Err(Notice::NameTaken));
        assert_eq!(g.of(1).unwrap().name, "B");
    }

    #[test]
    fn joining_ones_own_group_again_changes_nothing() {
        let mut g = Groups::new();
        g.create(1, GroupKind::Normal, "A", "pw").unwrap();
        let c = g.join(1, "A", "anything", 0).unwrap();
        assert_eq!((c.groups, c.ungrouped), (vec![1], vec![]));
        assert_eq!(g.of(1).unwrap().members, [1]);
    }

    #[test]
    fn bad_names_and_passwords_are_refused() {
        let mut g = Groups::new();
        assert_eq!(g.create(1, GroupKind::Normal, "", ""), Err(Notice::BadName));
        assert_eq!(g.create(1, GroupKind::Normal, "   ", ""), Err(Notice::BadName));
        assert_eq!(g.create(1, GroupKind::Normal, &"x".repeat(17), ""), Err(Notice::BadName));
        assert_eq!(g.create(1, GroupKind::Normal, "a\nb", ""), Err(Notice::BadName));
        assert_eq!(g.create(1, GroupKind::Normal, "a\u{a7}c", ""), Err(Notice::BadName));
        assert_eq!(g.create(1, GroupKind::Normal, "ok", &"p".repeat(17)), Err(Notice::BadName));
        assert!(g.create(1, GroupKind::Normal, &"x".repeat(16), &"p".repeat(16)).is_ok());
        assert_eq!(g.join(2, "", "", 0), Err(Notice::BadName));
        assert!(g.is_empty() || g.len() == 1);
    }

    #[test]
    fn the_server_holds_a_limited_number_of_groups() {
        let mut g = Groups::new();
        for i in 0..MAX_GROUPS as u32 {
            g.create(i + 1, GroupKind::Normal, &format!("g{i}"), "").unwrap();
        }
        assert_eq!(g.create(9999, GroupKind::Normal, "one more", ""), Err(Notice::TooManyGroups));
        // a member of a one-person group who creates another does not exceed the limit once the first goes... but the check is up front
        g.leave(1);
        assert!(g.create(9999, GroupKind::Normal, "one more", "").is_ok());
    }

    #[test]
    fn wrong_tries_lock_a_connection_out_for_a_while() {
        let mut g = Groups::new();
        g.create(1, GroupKind::Normal, "A", "pw").unwrap();
        for i in 0..LOCK_AFTER as u64 {
            assert_eq!(g.join(2, "A", "no", i), Err(Notice::WrongPassword), "try {i}");
        }
        // locked: even the right password is refused
        assert_eq!(g.join(2, "A", "pw", 1000), Err(Notice::TooManyTries));
        // another connection is not affected
        assert!(g.join(3, "A", "pw", 1000).is_ok());
        // after the lock the password works again, and a success clears the count
        assert!(g.join(2, "A", "pw", LOCK_MS + 10).is_ok());
        g.leave(2);
        for i in 0..LOCK_AFTER as u64 - 1 {
            assert_eq!(g.join(2, "A", "no", LOCK_MS + 100 + i), Err(Notice::WrongPassword));
        }
        assert!(g.join(2, "A", "pw", LOCK_MS + 200).is_ok());
        // unknown names count as tries (names cannot be probed freely)
        for i in 0..LOCK_AFTER as u64 {
            assert_eq!(g.join(4, "nope", "", 5 * LOCK_MS + i), Err(Notice::NoSuchGroup));
        }
        assert_eq!(g.join(4, "A", "pw", 5 * LOCK_MS + 10), Err(Notice::TooManyTries));
    }

    #[test]
    fn a_disconnect_clears_the_member_and_the_lock() {
        let mut g = Groups::new();
        g.create(1, GroupKind::Normal, "A", "pw").unwrap();
        g.join(2, "A", "pw", 0).unwrap();
        for i in 0..LOCK_AFTER as u64 {
            let _ = g.join(3, "A", "no", i);
        }
        let c = g.disconnect(2);
        assert_eq!((c.groups, c.ungrouped), (vec![1], vec![2]));
        g.disconnect(3);
        // (a new connection that got number 3 starts clean)
        assert_eq!(g.join(3, "A", "no", 10), Err(Notice::WrongPassword));
        assert_eq!(g.disconnect(77), Change::default());
    }
}
