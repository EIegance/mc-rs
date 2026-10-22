//! SP11: `SyncedData`'s direct slots against a copy of the implementation they replaced (entries in a
//! `JavaHashMap<Entry, Integer>` read through the map): random operations, ids 0..40, must give the same results,
//! the same entry order in `get_all` / `collect_dirty` / `serialize`, and the same panics.

use mc_jvm::hash_map::JavaHashMap;
use mc_net::packets::{SyncedData, SyncedEntry, SyncedValue};
use mc_net::{JString, NetError, Out};

#[derive(Clone, Default)]
struct Old {
    entries: JavaHashMap<SyncedEntry, i32>,
    empty: bool,
    dirty: bool,
}

impl Old {
    fn new() -> Self {
        Self { entries: JavaHashMap::new(), empty: true, dirty: false }
    }
    fn register(&mut self, id: i32, value: SyncedValue) -> Result<(), NetError> {
        let t = match &value {
            SyncedValue::Byte(_) => 0,
            SyncedValue::Short(_) => 1,
            SyncedValue::Int(_) => 2,
            SyncedValue::Float(_) => 3,
            SyncedValue::Str(_) => 4,
            SyncedValue::Item(_) => 5,
            SyncedValue::Vec3i(..) => 6,
        };
        if id > 31 || self.entries.contains_key(&id) {
            return Err(NetError::Other("IllegalArgumentException"));
        }
        self.entries.insert(id, SyncedEntry { type_: t, id, value: Some(value), dirty: true });
        self.empty = false;
        Ok(())
    }
    fn add(&mut self, id: i32, type_: i32) {
        self.entries.insert(id, SyncedEntry { type_, id, value: None, dirty: true });
        self.empty = false;
    }
    fn update(&mut self, id: i32, value: SyncedValue, item_changed: bool) {
        let e = self.entries.get_mut(&id).expect("a registered entry");
        let same = match (&e.value, &value) {
            (Some(SyncedValue::Byte(a)), SyncedValue::Byte(b)) => a == b,
            (Some(SyncedValue::Short(a)), SyncedValue::Short(b)) => a == b,
            (Some(SyncedValue::Int(a)), SyncedValue::Int(b)) => a == b,
            (Some(SyncedValue::Float(a)), SyncedValue::Float(b)) => a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()),
            (Some(SyncedValue::Str(a)), SyncedValue::Str(b)) => a == b,
            (Some(SyncedValue::Item(_)), SyncedValue::Item(_)) => !item_changed,
            _ => false,
        };
        if !same {
            e.value = Some(value);
            e.dirty = true;
            self.dirty = true;
        }
    }
    fn set_silent(&mut self, id: i32, value: SyncedValue) {
        self.entries.get_mut(&id).expect("a registered entry").value = Some(value);
    }
    fn mark_dirty(&mut self, id: i32) {
        self.entries.get_mut(&id).expect("a registered entry").dirty = true;
        self.dirty = true;
    }
    fn value(&self, id: i32) -> Option<&SyncedValue> {
        self.entries.get(&id).and_then(|e| e.value.as_ref())
    }
    fn collect_dirty(&mut self) -> Option<Vec<Option<SyncedEntry>>> {
        let mut out: Option<Vec<Option<SyncedEntry>>> = None;
        if self.dirty {
            let keys = self.entries.key_list();
            for k in keys {
                let e = self.entries.get_mut(&k).unwrap();
                if e.dirty {
                    e.dirty = false;
                    out.get_or_insert_with(Vec::new).push(Some(e.clone()));
                }
            }
        }
        self.dirty = false;
        out
    }
    fn get_all(&self) -> Option<Vec<Option<SyncedEntry>>> {
        let v: Vec<_> = self.entries.values().cloned().map(Some).collect();
        if v.is_empty() {
            None
        } else {
            Some(v)
        }
    }
}

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: u32) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as u32) % n
    }
}

fn value(r: &mut Rng) -> SyncedValue {
    match r.next(7) {
        0 => SyncedValue::Byte(r.next(3) as i8),
        1 => SyncedValue::Short(r.next(3) as i16),
        2 => SyncedValue::Int(r.next(3) as i32),
        3 => SyncedValue::Float([0.0, -0.0, 1.5, f32::NAN][r.next(4) as usize]),
        4 => SyncedValue::Str(JString(vec![r.next(2) as u16 + 97])),
        5 => SyncedValue::Item(None),
        _ => SyncedValue::Vec3i(r.next(2) as i32, 0, 1),
    }
}

fn dbg<T: std::fmt::Debug>(t: &T) -> String {
    format!("{t:?}")
}

#[test]
fn direct_slots_equal_the_map_implementation() {
    let mut r = Rng(0x5eed);
    for round in 0..400 {
        let (mut n, mut o) = (SyncedData::new(), Old::new());
        for step in 0..120 {
            let id = r.next(40) as i32;
            // an operation on an unregistered id panics in both
            let known = o.entries.contains_key(&id);
            match r.next(9) {
                0 | 1 => {
                    let v = value(&mut r);
                    let (a, b) = (n.register(id, v.clone()), o.register(id, v));
                    assert_eq!(dbg(&a), dbg(&b), "register round {round} step {step}");
                }
                2 => {
                    if id <= 31 {
                        let t = r.next(8) as i32;
                        n.add(id, t);
                        o.add(id, t);
                    }
                }
                3 if known => {
                    let (v, ch) = (value(&mut r), r.next(2) == 0);
                    n.update(id, v.clone(), ch);
                    o.update(id, v, ch);
                }
                4 if known => {
                    let v = value(&mut r);
                    n.set_silent(id, v.clone());
                    o.set_silent(id, v);
                }
                5 if known => {
                    n.mark_dirty(id);
                    o.mark_dirty(id);
                }
                6 => {
                    assert_eq!(dbg(&n.collect_dirty()), dbg(&o.collect_dirty()), "collect_dirty round {round} step {step}");
                }
                7 => {
                    assert_eq!(dbg(&n.get_all()), dbg(&o.get_all()), "get_all round {round} step {step}");
                    let (mut w, mut x) = (Out::new(), Out::new());
                    let new_ok = n.serialize(&mut w).is_ok();
                    let old_ok = mc_net::packets::synced_serialize_list(&mut x, &o.get_all()).is_ok();
                    assert_eq!(new_ok, old_ok, "serialize result round {round} step {step}");
                    if new_ok {
                        assert_eq!(w.buf, x.buf, "serialize round {round} step {step}");
                    }
                }
                _ => {}
            }
            assert_eq!(n.has(id), o.entries.contains_key(&id));
            assert_eq!(dbg(&n.value(id)), dbg(&o.value(id)));
            assert_eq!((n.is_empty(), n.is_dirty()), (o.empty, o.dirty));
        }
    }
}

#[test]
fn unregistered_ids_still_panic() {
    let mut d = SyncedData::new();
    d.register(3, SyncedValue::Byte(0)).unwrap();
    assert!(std::panic::catch_unwind(move || {
        let mut d = d;
        d.update(4, SyncedValue::Byte(1), false);
    })
    .is_err());
    assert!(matches!(SyncedData::new().register(32, SyncedValue::Byte(0)), Err(NetError::Other("IllegalArgumentException"))));
}
