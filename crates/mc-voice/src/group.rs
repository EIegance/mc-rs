//! Voice groups (PLAN section 11, slice V4): the server's table of groups. Pure data, no sockets and no game types: connections are plain `u32`.
//!
//! A group has a name (unique without regard to case), a kind ([`GroupKind::Normal`]: its members hear each other at any distance and still hear and are
//! heard by the players near them; [`GroupKind::Isolated`]: they hear only each other and nobody outside hears them), an optional password and the
//! members. A player is in at most one group; creating or joining another leaves the first. A group lives until its last member leaves. Wrong passwords
//! are rate limited per remote address and group (voice audit 2026-11-25 S1): the count survives a reconnect and a name change, and every wrong try
//! after the lock doubles the next lock, so a password cannot be guessed by reconnecting.

use crate::control::{GroupKind, Notice, MAX_GROUP_TEXT};
use std::collections::HashMap;

/// Groups the server holds at most.
pub const MAX_GROUPS: usize = 256;
/// Wrong tries (wrong password or unknown name) in a row before an address is locked out of a group, and for how long the first lock lasts. Each
/// further wrong try doubles the lock (up to [`MAX_LOCK_DOUBLINGS`] times).
pub const LOCK_AFTER: u32 = 5;
pub const LOCK_MS: u64 = 30_000;
/// The lock stops growing after this many doublings (30 s << 7 = 64 min).
pub const MAX_LOCK_DOUBLINGS: u32 = 7;
/// A streak is forgotten this long after its lock ended (or, below the limit, after its last try).
pub const FORGET_MS: u64 = 10 * 60_000;
/// Streaks the server remembers at most (the quietest are dropped past it).
pub const MAX_STREAKS: usize = 4096;
/// The key of the tries at names no group has (names cannot be probed freely either).
const UNKNOWN: &str = "";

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
    /// Per (remote address, lowercase group name; [`UNKNOWN`] for names no group has): wrong tries in a row and the time of the last one. Not cleared
    /// when the connection ends.
    fails: HashMap<(String, String), (u32, u64)>,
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

    /// How long a streak of `n` wrong tries locks: nothing below [`LOCK_AFTER`], then [`LOCK_MS`], doubled by every further try.
    fn lock_ms(n: u32) -> u64 {
        if n < LOCK_AFTER {
            0
        } else {
            LOCK_MS << (n - LOCK_AFTER).min(MAX_LOCK_DOUBLINGS)
        }
    }

    /// The key wrong tries are counted under: an IPv4 address as it is, an IPv6 address by its /64 (one holder of a /64 has 2^64 addresses; an
    /// IPv4-mapped one counts as the IPv4 address), anything else (`local`, `conn7`) as it is. Brackets and a zone id are ignored.
    fn ip_key(ip: &str) -> String {
        let bare = ip.trim().trim_start_matches('[').trim_end_matches(']');
        let bare = bare.split('%').next().unwrap_or(bare);
        match bare.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(a)) => a.to_string(),
            Ok(std::net::IpAddr::V6(a)) => match a.to_ipv4_mapped() {
                Some(v4) => v4.to_string(),
                None => {
                    let s = a.segments();
                    format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
                }
            },
            Err(_) => ip.to_string(),
        }
    }

    fn locked_key(&self, ip: &str, group: &str, now_ms: u64) -> bool {
        self.fails.get(&(ip.to_string(), group.to_string())).is_some_and(|&(n, at)| now_ms.saturating_sub(at) < Self::lock_ms(n))
    }

    fn fail(&mut self, ip: &str, group: &str, now_ms: u64) {
        let key = (ip.to_string(), group.to_string());
        if !self.fails.contains_key(&key) && self.fails.len() >= MAX_STREAKS {
            self.forget_old(now_ms);
            if self.fails.len() >= MAX_STREAKS {
                // (still full: the streak that has been quiet the longest goes)
                if let Some(oldest) = self.fails.iter().min_by_key(|(_, &(_, at))| at).map(|(k, _)| k.clone()) {
                    self.fails.remove(&oldest);
                }
            }
        }
        let e = self.fails.entry(key).or_insert((0, now_ms));
        // (a streak that has been quiet since its lock ended starts again)
        if now_ms.saturating_sub(e.1) >= Self::lock_ms(e.0) + FORGET_MS {
            e.0 = 0;
        }
        e.0 = e.0.saturating_add(1);
        e.1 = now_ms;
    }

    fn forget_old(&mut self, now_ms: u64) {
        self.fails.retain(|_, &mut (n, at)| now_ms.saturating_sub(at) < Self::lock_ms(n) + FORGET_MS);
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

    /// [`Groups::join_from`] for a connection with no known address (its tries are counted under its own number; the server always uses `join_from`).
    pub fn join(&mut self, conn: u32, name: &str, password: &str, now_ms: u64) -> Result<Change, Notice> {
        self.join_from(conn, &format!("conn{conn}"), name, password, now_ms)
    }

    /// `conn` (connected from the address `ip`) joins the group called `name` (leaving its old group); joining the group one is in again changes
    /// nothing but reports it. Wrong tries are counted per `ip` and group.
    pub fn join_from(&mut self, conn: u32, ip: &str, name: &str, password: &str, now_ms: u64) -> Result<Change, Notice> {
        let Some(name) = clean(name, true) else { return Err(Notice::BadName) };
        let group = name.to_lowercase();
        let ip = &Self::ip_key(ip);
        if self.locked_key(ip, UNKNOWN, now_ms) || self.locked_key(ip, &group, now_ms) {
            return Err(Notice::TooManyTries);
        }
        let Some(at) = self.find(&name) else {
            self.fail(ip, UNKNOWN, now_ms);
            return Err(Notice::NoSuchGroup);
        };
        let id = self.groups[at].id;
        if self.by_conn.get(&conn) == Some(&id) {
            return Ok(Change { groups: vec![id], ungrouped: vec![] });
        }
        if self.groups[at].password != password.trim() {
            self.fail(ip, &group, now_ms);
            return Err(Notice::WrongPassword);
        }
        self.fails.remove(&(ip.to_string(), group));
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

    /// The connection ended (its address keeps its wrong tries: reconnecting does not start again).
    pub fn disconnect(&mut self, conn: u32) -> Change {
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
    fn a_disconnect_clears_the_member_but_not_the_wrong_tries_of_its_address() {
        let mut g = Groups::new();
        g.create(1, GroupKind::Normal, "A", "pw").unwrap();
        g.join(2, "A", "pw", 0).unwrap();
        let c = g.disconnect(2);
        assert_eq!((c.groups, c.ungrouped), (vec![1], vec![2]));
        assert_eq!(g.disconnect(77), Change::default());
        // (a connection that gets the number of a gone one from another address starts clean)
        for i in 0..LOCK_AFTER as u64 {
            let _ = g.join_from(3, "10.0.0.3", "A", "no", i);
        }
        g.disconnect(3);
        assert_eq!(g.join_from(3, "10.0.0.4", "A", "no", 10), Err(Notice::WrongPassword));
    }

    #[test]
    fn reconnecting_does_not_reset_the_wrong_tries_of_an_address() {
        // audit 2026-11-25 S1: five tries, drop the connection, come back as another connection (and name): still locked out, even with the right password
        let mut g = Groups::new();
        g.create(1, GroupKind::Normal, "A", "pw").unwrap();
        for i in 0..LOCK_AFTER as u64 {
            assert_eq!(g.join_from(2, "10.0.0.9", "A", "no", i), Err(Notice::WrongPassword));
        }
        g.disconnect(2);
        assert_eq!(g.join_from(3, "10.0.0.9", "A", "pw", 100), Err(Notice::TooManyTries), "a new connection from the same address");
        assert_eq!(g.join_from(4, "10.0.0.9", "a", "pw", 200), Err(Notice::TooManyTries), "whatever the case of the name");
        // another address is not affected, and neither is the same address at another group
        g.create(5, GroupKind::Normal, "B", "pw").unwrap();
        assert!(g.join_from(6, "10.0.0.10", "A", "pw", 300).is_ok());
        assert!(g.join_from(3, "10.0.0.9", "B", "pw", 300).is_ok());
    }

    #[test]
    fn ipv6_wrong_tries_are_counted_per_64_and_ipv4_per_address() {
        let mut g = Groups::new();
        g.create(1, GroupKind::Normal, "A", "pw").unwrap();
        // five tries, each from another address of one /64 (and one bracketed, as the server hands them over): the /64 is locked
        let spread = ["2001:db8:1:2::1", "2001:db8:1:2::2", "[2001:db8:1:2:aaaa:bbbb:cccc:dddd]", "2001:db8:1:2:ffff::9", "2001:DB8:1:2::7"];
        assert_eq!(spread.len(), LOCK_AFTER as usize);
        for (i, ip) in spread.iter().enumerate() {
            assert_eq!(g.join_from(2, ip, "A", "no", i as u64), Err(Notice::WrongPassword));
        }
        assert_eq!(g.join_from(3, "2001:db8:1:2:1234::1", "A", "pw", 100), Err(Notice::TooManyTries), "a sixth address of the same /64, right password");
        // another /64 is not affected
        assert!(g.join_from(4, "2001:db8:1:3::1", "A", "pw", 100).is_ok());
        // IPv4 stays per address: five tries from .1 do not lock .2
        let mut g = Groups::new();
        g.create(1, GroupKind::Normal, "A", "pw").unwrap();
        for i in 0..LOCK_AFTER as u64 {
            let _ = g.join_from(2, "10.0.0.1", "A", "no", i);
        }
        assert_eq!(g.join_from(3, "10.0.0.1", "A", "pw", 100), Err(Notice::TooManyTries));
        assert!(g.join_from(4, "10.0.0.2", "A", "pw", 100).is_ok());
        // an IPv4-mapped IPv6 address is the IPv4 address
        assert_eq!(g.join_from(5, "::ffff:10.0.0.1", "A", "pw", 100), Err(Notice::TooManyTries));
    }

    #[test]
    fn every_wrong_try_after_a_lock_doubles_the_next_lock() {
        let mut g = Groups::new();
        g.create(1, GroupKind::Normal, "A", "pw").unwrap();
        let ip = "10.0.0.9";
        for i in 0..LOCK_AFTER as u64 {
            let _ = g.join_from(2, ip, "A", "no", i);
        }
        // the first lock ends after LOCK_MS; one more wrong try then locks for twice as long
        let t = LOCK_MS + 10;
        assert_eq!(g.join_from(2, ip, "A", "no", t), Err(Notice::WrongPassword));
        assert_eq!(g.join_from(2, ip, "A", "pw", t + LOCK_MS + 5), Err(Notice::TooManyTries), "still locked after one LOCK_MS");
        assert!(g.join_from(2, ip, "A", "pw", t + 2 * LOCK_MS + 5).is_ok(), "free after two");
    }

    #[test]
    fn the_wrong_tries_table_stays_bounded() {
        let mut g = Groups::new();
        g.create(1, GroupKind::Normal, "A", "pw").unwrap();
        for i in 0..(MAX_STREAKS as u64 + 50) {
            let _ = g.join_from(2, &format!("ip{i}"), "A", "no", i);
        }
        assert!(g.fails.len() <= MAX_STREAKS);
    }
}
