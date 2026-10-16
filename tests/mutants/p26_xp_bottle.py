"""Mutants for P26 (the experience bottle's impact: world event 2002 and the orbs), hand-picked from the impact function
xp_bottle_impact in projectiles.rs (the commit adds no production code). Test: mc-server/oracle_xpbottle."""
MUTS = [
    ('crates/mc-core/src/world/projectiles.rs', '        self.do_event(None, 2002, super::potions::round_int(t.base.x), super::potions::round_int(t.base.y), super::potions::round_int(t.base.z), 0);', '        self.do_event(None, 2001, super::potions::round_int(t.base.x), super::potions::round_int(t.base.y), super::potions::round_int(t.base.z), 0);'),
    ('crates/mc-core/src/world/projectiles.rs', '        self.do_event(None, 2002, super::potions::round_int(t.base.x), super::potions::round_int(t.base.y), super::potions::round_int(t.base.z), 0);', '        self.do_event(None, 2002, super::potions::round_int(t.base.x), super::potions::round_int(t.base.y), super::potions::round_int(t.base.z), 1);'),
    ('crates/mc-core/src/world/projectiles.rs', '        let mut n = 3 + self.random.next_int_bounded(5) + self.random.next_int_bounded(5);', '        let mut n = 2 + self.random.next_int_bounded(5) + self.random.next_int_bounded(5);'),
    ('crates/mc-core/src/world/projectiles.rs', '        let mut n = 3 + self.random.next_int_bounded(5) + self.random.next_int_bounded(5);', '        let mut n = 3 + self.random.next_int_bounded(5) + self.random.next_int_bounded(4);'),
    ('crates/mc-core/src/world/projectiles.rs', '            let r = crate::entity::XpOrbEntity::round_size(n);', '            let r = 1;'),
    ('crates/mc-core/src/world/projectiles.rs', '            let o = crate::entity::XpOrbEntity::new(t.base.x, t.base.y, t.base.z, r, self.entity_randoms);', '            let o = crate::entity::XpOrbEntity::new(t.base.x, t.base.y, t.base.z, r, self.entity_randoms.wrapping_add(1));'),
    ('crates/mc-core/src/world/projectiles.rs', '            let o = crate::entity::XpOrbEntity::new(t.base.x, t.base.y, t.base.z, r, self.entity_randoms);', '            let o = crate::entity::XpOrbEntity::new(t.base.x, t.base.y + 0.5, t.base.z, r, self.entity_randoms);'),
    ('crates/mc-core/src/world/projectiles.rs', '                ThrownKind::XpBottle => self.xp_bottle_impact(t),', '                ThrownKind::XpBottle => {}'),
]
