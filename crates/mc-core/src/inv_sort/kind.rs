//! Item kinds: what vanilla merges (design 3.1).

use crate::item::ItemStack;
use crate::nbt::{Nbt, NbtCompound};

/// `(id, metadata, tag)`. Two stacks are of one kind exactly when `id` and `metadata` are equal and
/// `ItemStack.matchesNbt` holds (both tags absent, or equal). The tag is held as its canonical bytes (the keys of every
/// compound sorted, the name included, floats by bits), so that `==` is vanilla's tag equality and the bytes can order
/// kinds.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Kind {
    pub id: i32,
    pub meta: i32,
    /// `None`: the stack has no tag (`Some(empty)` is a different kind, as in vanilla).
    pub tag: Option<Vec<u8>>,
}

impl Kind {
    pub fn of(stack: &ItemStack) -> Kind {
        Kind { id: stack.id, meta: stack.metadata, tag: stack.nbt.as_ref().map(canonical_bytes) }
    }
}

/// The stack size limit of an item: `getMaxStackSize()` capped at the slot maximum 64 (`PlayerInventory.getMaxStackSize`).
/// Panics for an unregistered id, like `ItemStack.getMaxSize` (NullPointerException).
pub fn max_stack(id: i32) -> i32 {
    crate::item::by_id(id).expect("NullPointerException: unregistered item").max_stack_size.min(64)
}

/// The canonical bytes of a tag (see [`Kind`]).
pub fn canonical_bytes(tag: &NbtCompound) -> Vec<u8> {
    let mut out = Vec::new();
    compound(tag, &mut out);
    out
}

fn put_jstring(s: &mc_jvm::JString, out: &mut Vec<u8>) {
    out.extend_from_slice(&(s.0.len() as u32).to_be_bytes());
    for u in &s.0 {
        out.extend_from_slice(&u.to_be_bytes());
    }
}

fn compound(c: &NbtCompound, out: &mut Vec<u8>) {
    put_jstring(&c.name, out);
    out.extend_from_slice(&(c.len() as u32).to_be_bytes());
    let mut entries: Vec<_> = c.iter().collect();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    for (k, v) in entries {
        put_jstring(k, out);
        value(v, out);
    }
}

fn value(v: &Nbt, out: &mut Vec<u8>) {
    out.push(v.type_id());
    match v {
        Nbt::End => {}
        Nbt::Byte(x) => out.push(*x as u8),
        Nbt::Short(x) => out.extend_from_slice(&x.to_be_bytes()),
        Nbt::Int(x) => out.extend_from_slice(&x.to_be_bytes()),
        Nbt::Long(x) => out.extend_from_slice(&x.to_be_bytes()),
        Nbt::Float(x) => out.extend_from_slice(&x.to_bits().to_be_bytes()),
        Nbt::Double(x) => out.extend_from_slice(&x.to_bits().to_be_bytes()),
        Nbt::ByteArray(x) => {
            out.extend_from_slice(&(x.len() as u32).to_be_bytes());
            out.extend_from_slice(x);
        }
        Nbt::String(s) => put_jstring(s, out),
        Nbt::List(l) => {
            out.extend_from_slice(&(l.elements.len() as u32).to_be_bytes());
            for e in &l.elements {
                value(e, out);
            }
        }
        Nbt::Compound(c) => compound(c, out),
        Nbt::IntArray(x) => {
            out.extend_from_slice(&(x.len() as u32).to_be_bytes());
            for i in x {
                out.extend_from_slice(&i.to_be_bytes());
            }
        }
    }
}

/// The merge result of `stacks` (design 7.2 phase A): per kind, in order of first appearance, the full stacks and one
/// remainder (`ceil(total / max)` stacks). A kind with `max_stack` 1 stays as it is. Empty and zero-size stacks are
/// ignored. The total of every kind is kept.
pub fn merged_multiset(stacks: &[ItemStack]) -> Vec<ItemStack> {
    let mut kinds: Vec<(Kind, ItemStack, i64)> = Vec::new();
    for s in stacks.iter().filter(|s| s.size > 0) {
        let k = Kind::of(s);
        match kinds.iter_mut().find(|e| e.0 == k) {
            Some(e) => e.2 += i64::from(s.size),
            None => kinds.push((k, s.copy(), i64::from(s.size))),
        }
    }
    let mut out = Vec::new();
    for (_, proto, total) in kinds {
        let max = i64::from(max_stack(proto.id).max(1));
        let mut left = total;
        while left > 0 {
            let n = left.min(max);
            let mut s = proto.copy();
            s.size = n as i32;
            out.push(s);
            left -= n;
        }
    }
    out
}
