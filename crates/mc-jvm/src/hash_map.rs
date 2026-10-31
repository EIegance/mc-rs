//! `java.util.HashMap<K, V>` (JDK 8) with Java's exact iteration order and lookup behaviour.
//!
//! The game writes `NbtCompound` children in `HashMap.values()` order, so byte-identical saves require the
//! same bucket layout as Java:
//! - `hash = h ^ (h >>> 16)` of `String.hashCode()`, power-of-two tables starting at 16, resize when
//!   size > 0.75 * capacity; resizes split each chain into lo/hi preserving order;
//! - re-putting an existing key keeps its position; `clear()` keeps the capacity;
//! - a bucket whose chain reaches 9 nodes is converted to a red-black "tree bin" (or the table is resized
//!   instead while capacity < 64). Tree bins keep a `next` chain that defines iteration order: the root is
//!   moved to the front, new nodes are linked right after their tree parent, removals unlink, and small bins
//!   revert to plain chains. All of this is ported from JDK 8 `HashMap.TreeNode` (DECISIONS D17).
//! - lookups in tree bins follow JDK 8 `TreeNode.find` / `putTreeVal` exactly, including their shortcuts. Keys whose
//!   `compareTo` disagrees with `equals` (e.g. `ScheduledTick`) can then be missed, as in Java (DECISIONS D28).

use crate::jstring::JString;
use std::cmp::Ordering;

/// A key type with Java semantics: `hashCode()`, `equals()` and `comparableClassFor` + `compareTo`.
pub trait JavaKey: Clone {
    fn hash_code(&self) -> i32;
    /// `this.equals(other)` (the map calls it as `query.equals(stored)`).
    fn java_equals(&self, other: &Self) -> bool;
    /// `compareComparables(comparableClassFor(this), this, other)` when the class is `Comparable<itself>`; `None`
    /// when it is not (Java then uses `tieBreakOrder`).
    fn compare_to(&self, other: &Self) -> Option<Ordering>;
    /// `System.identityHashCode(this)`, for keys that reach `tieBreakOrder` (not comparable, equal hashes). None:
    /// unknown - reaching the tie break then panics.
    fn identity_hash(&self) -> Option<i32> {
        None
    }
}

impl JavaKey for JString {
    fn hash_code(&self) -> i32 {
        JString::hash_code(self)
    }
    fn java_equals(&self, other: &Self) -> bool {
        self == other
    }
    fn compare_to(&self, other: &Self) -> Option<Ordering> {
        Some(self.0.cmp(&other.0))
    }
}

/// `java.lang.Integer`: `hashCode() = value`, `Comparable<Integer>`.
impl JavaKey for i32 {
    fn hash_code(&self) -> i32 {
        *self
    }
    fn java_equals(&self, other: &Self) -> bool {
        self == other
    }
    fn compare_to(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// `java.lang.Long`: `hashCode() = (int)(v ^ (v >>> 32))`, `Comparable<Long>` (tree bins order by value).
impl JavaKey for i64 {
    fn hash_code(&self) -> i32 {
        (*self ^ ((*self as u64) >> 32) as i64) as i32
    }
    fn java_equals(&self, other: &Self) -> bool {
        self == other
    }
    fn compare_to(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// `tieBreakOrder(a, b)`: the class names (one key class here), then `identityHashCode(a) <= identityHashCode(b) ? -1 :
/// 1`. Identity hashes are not reproducible in general: keys must supply them, else this panics.
fn tie_break<K: JavaKey>(a: &K, b: &K) -> Ordering {
    match (a.identity_hash(), b.identity_hash()) {
        (Some(x), Some(y)) => {
            if x <= y {
                Ordering::Less
            } else {
                Ordering::Greater
            }
        }
        _ => panic!("HashMap.tieBreakOrder (identity hash codes) is not reproducible"),
    }
}

/// `dir` as JDK 8 computes it for equal hashes and unequal keys: `compareComparables`, or `tieBreakOrder` when the
/// key is not comparable or compares equal.
fn dir_of<K: JavaKey>(k: &K, pk: &K) -> Ordering {
    match k.compare_to(pk) {
        Some(Ordering::Equal) | None => tie_break(k, pk),
        Some(o) => o,
    }
}

const DEFAULT_CAPACITY: usize = 16;
const TREEIFY_THRESHOLD: usize = 8;
const UNTREEIFY_THRESHOLD: usize = 6;
const MIN_TREEIFY_CAPACITY: usize = 64;

/// A node as the tree bins take and give them (`treeify`, `untreeify`, `split`).
#[derive(Clone)]
struct Node<K, V> {
    hash: i32,
    key: K,
    value: V,
}

/// A list node in the map's node arena: `next` is the arena index of the next node of its bucket's chain (`NIL`: none).
#[derive(Clone)]
struct SNode<K, V> {
    hash: i32,
    next: u32,
    key: K,
    value: V,
}

/// What `TreeBin::split` hands back for one half: a plain chain (possibly empty) or a tree.
enum Bin<K, V> {
    List(Vec<Node<K, V>>),
    Tree(TreeBin<K, V>),
}

impl<K, V> Bin<K, V> {
    fn empty() -> Self {
        Bin::List(Vec::new())
    }
}

/// A table slot: `NIL`, the arena index of a list bucket's first node, or `TREE | i` for `trees[i]`.
const NIL: u32 = u32::MAX;
const TREE: u32 = 1 << 31;

#[derive(Clone, Copy)]
enum Head {
    Empty,
    List(u32),
    Tree(usize),
}

fn head_of(slot: u32) -> Head {
    if slot == NIL {
        Head::Empty
    } else if slot & TREE != 0 {
        Head::Tree((slot & !TREE) as usize)
    } else {
        Head::List(slot)
    }
}

/// Java's `HashMap`: the table, the bucket chains and the tree bins with JDK 8's rules, in a node arena (PERF.md 10.3):
/// the list nodes of every bucket live in one `Vec` and are chained by index, as Java chains `Node.next`, so a map costs
/// three allocations however many buckets it fills (it was one `Vec` per bucket, and new ones at every resize). The
/// buckets, the chain order, the resize split and so the iteration order are Java's; where a node sits in the arena
/// is not observable.
///
/// The map itself is one pointer (`None` until the first insert, as Java allocates its table lazily), so a value that
/// holds maps (`Nbt`, entities) stays small on the stack.
#[derive(Clone)]
pub struct JavaHashMap<V, K: JavaKey = JString> {
    m: Option<Box<Inner<V, K>>>,
}

#[derive(Clone)]
struct Inner<V, K: JavaKey> {
    table: Vec<u32>,
    nodes: Vec<SNode<K, V>>,
    trees: Vec<TreeBin<K, V>>,
    size: usize,
    threshold: usize,
}

impl<V, K: JavaKey> Default for JavaHashMap<V, K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V, K: JavaKey> JavaHashMap<V, K> {
    pub fn new() -> Self {
        Self { m: None }
    }

    /// An empty map whose table already has `cap` buckets (a power of two): what a map that has grown and been emptied
    /// again looks like (the table never shrinks; the threshold is 3/4 of it).
    pub fn with_table_size(cap: usize) -> Self {
        Self { m: Some(Box::new(Inner::with_table_size(cap))) }
    }

    /// An empty map for about `n` entries: the table size incremental inserts of `n` distinct keys reach (16, doubled while
    /// `n` exceeds 3/4 of it), and the node arena allocated once. The iteration order is that of a map grown one insert at a
    /// time unless a bucket reaches 9 nodes below 64 buckets (the treeify resize): do not use for key sets that can.
    pub fn with_expected_len(n: usize) -> Self {
        let mut cap = DEFAULT_CAPACITY;
        while n > cap * 3 / 4 {
            cap *= 2;
        }
        let mut inner = Inner::with_table_size(cap);
        inner.nodes.reserve_exact(n);
        Self { m: Some(Box::new(inner)) }
    }

    fn inner_mut(&mut self) -> &mut Inner<V, K> {
        self.m.get_or_insert_with(|| Box::new(Inner::new()))
    }

    pub fn len(&self) -> usize {
        self.m.as_ref().map_or(0, |m| m.size)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn capacity(&self) -> usize {
        self.m.as_ref().map_or(0, |m| m.table.len())
    }

    /// True while any bucket is a red-black tree bin (diagnostics/tests).
    pub fn has_tree_bins(&self) -> bool {
        self.m.as_ref().is_some_and(|m| !m.trees.is_empty())
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        self.m.as_ref()?.get(key)
    }

    /// `get` for a key that is not built yet: `hash_code` is the key's `hashCode()` and `eq(stored)` its `equals`.
    /// A list bin is searched with these alone; a tree bin (which compares keys) builds the key with `make`. The same
    /// node is found as `get(&make())` finds (PERF.md 10.3: NBT lookups by `&str` without allocating a `JString`).
    pub fn get_hashed(&self, hash_code: i32, eq: impl Fn(&K) -> bool, make: impl FnOnce() -> K) -> Option<&V> {
        self.m.as_ref()?.get_hashed(hash_code, eq, make)
    }

    /// `get_mut` as [`Self::get_hashed`] does `get`.
    pub fn get_mut_hashed(&mut self, hash_code: i32, eq: impl Fn(&K) -> bool, make: impl FnOnce() -> K) -> Option<&mut V> {
        self.m.as_mut()?.get_mut_hashed(hash_code, eq, make)
    }

    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        self.m.as_mut()?.get_mut(key)
    }

    pub fn contains_key(&self, key: &K) -> bool {
        self.get(key).is_some()
    }

    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        self.inner_mut().insert::<false>(key, value)
    }

    /// `insert` of a key the caller knows is NOT in the map (so the result is always `None`): the same buckets, chain order, tree
    /// shape and iteration order as `insert`, without the `equals` checks along the chain and the tree bin's one-time search of
    /// both subtrees for an equal key (that search finds nothing; it was the cost of building a set of non-comparable keys with
    /// many equal hash codes, e.g. the ticking chunks). `debug_assert`ed in checked builds.
    pub fn insert_absent(&mut self, key: K, value: V) {
        debug_assert!(!self.contains_key(&key), "insert_absent: the key is in the map");
        self.inner_mut().insert::<true>(key, value);
    }

    /// `remove` (`removeNode` with `movable = true`).
    pub fn remove(&mut self, key: &K) -> Option<V> {
        self.m.as_mut()?.remove(key)
    }

    /// `clear()`: empties every bucket but keeps the table (and so the capacity), like Java.
    pub fn clear(&mut self) {
        if let Some(m) = self.m.as_mut() {
            m.clear();
        }
    }

    /// Iteration in Java order: buckets ascending; within a bucket its `next` chain.
    pub fn iter(&self) -> Iter<'_, K, V> {
        match &self.m {
            Some(m) => m.iter(),
            None => Iter { map_nodes: &[], trees: &[], slots: [].iter(), list: NIL, tree: None },
        }
    }

    pub fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(k, _)| k)
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.iter().map(|(_, v)| v)
    }

    /// Keys in iteration order (owned), for callers that then mutate the map.
    pub fn key_list(&self) -> Vec<K> {
        self.keys().cloned().collect()
    }
}

/// `HashMap.hash(key)`.
pub fn spread<K: JavaKey>(key: &K) -> i32 {
    let h = key.hash_code();
    h ^ ((h as u32) >> 16) as i32
}

/// Appends `list` to the (empty) bucket `i` of `table`, in order.
fn link_into<K, V>(nodes: &mut Vec<SNode<K, V>>, table: &mut [u32], i: usize, list: Vec<Node<K, V>>) {
    let mut tail = NIL;
    for n in list {
        let idx = nodes.len() as u32;
        nodes.push(SNode { hash: n.hash, next: NIL, key: n.key, value: n.value });
        if tail == NIL {
            table[i] = idx;
        } else {
            nodes[tail as usize].next = idx;
        }
        tail = idx;
    }
}

impl<V, K: JavaKey> Inner<V, K> {
    fn new() -> Self {
        Self { table: Vec::new(), nodes: Vec::new(), trees: Vec::new(), size: 0, threshold: 0 }
    }

    /// An empty map whose table already has `cap` buckets (a power of two): what a map that has grown and been emptied
    /// again looks like (the table never shrinks; the threshold is 3/4 of it).
    fn with_table_size(cap: usize) -> Self {
        assert!(cap.is_power_of_two());
        Self { table: vec![NIL; cap], nodes: Vec::new(), trees: Vec::new(), size: 0, threshold: cap * 3 / 4 }
    }

    fn index(&self, hash: i32) -> usize {
        (self.table.len() - 1) & hash as u32 as usize
    }

    /// The arena index of the node of chain `head` with this hash for which `eq(key)` holds.
    fn chain_find(&self, mut n: u32, hash: i32, eq: impl Fn(&K) -> bool) -> Option<usize> {
        while n != NIL {
            let node = &self.nodes[n as usize];
            if node.hash == hash && eq(&node.key) {
                return Some(n as usize);
            }
            n = node.next;
        }
        None
    }

    fn get(&self, key: &K) -> Option<&V> {
        if self.table.is_empty() {
            return None;
        }
        let hash = spread(key);
        match head_of(self.table[self.index(hash)]) {
            Head::Empty => None,
            Head::List(h) => self.chain_find(h, hash, |k| key.java_equals(k)).map(|i| &self.nodes[i].value),
            Head::Tree(t) => {
                let t = &self.trees[t];
                t.find(hash, key).and_then(|i| t.nodes[i].value.as_ref())
            }
        }
    }

    /// `get` for a key that is not built yet: `hash_code` is the key's `hashCode()` and `eq(stored)` its `equals`.
    /// A list bin is searched with these alone; a tree bin (which compares keys) builds the key with `make`. The same
    /// node is found as `get(&make())` finds (PERF.md 10.3: NBT lookups by `&str` without allocating a `JString`).
    fn get_hashed(&self, hash_code: i32, eq: impl Fn(&K) -> bool, make: impl FnOnce() -> K) -> Option<&V> {
        if self.table.is_empty() {
            return None;
        }
        let hash = hash_code ^ ((hash_code as u32) >> 16) as i32;
        match head_of(self.table[self.index(hash)]) {
            Head::Empty => None,
            Head::List(h) => self.chain_find(h, hash, eq).map(|i| &self.nodes[i].value),
            Head::Tree(t) => {
                let t = &self.trees[t];
                t.find(hash, &make()).and_then(|i| t.nodes[i].value.as_ref())
            }
        }
    }

    /// `get_mut` as [`Self::get_hashed`] does `get`.
    fn get_mut_hashed(&mut self, hash_code: i32, eq: impl Fn(&K) -> bool, make: impl FnOnce() -> K) -> Option<&mut V> {
        if self.table.is_empty() {
            return None;
        }
        let hash = hash_code ^ ((hash_code as u32) >> 16) as i32;
        match head_of(self.table[self.index(hash)]) {
            Head::Empty => None,
            Head::List(h) => self.chain_find(h, hash, eq).map(|i| &mut self.nodes[i].value),
            Head::Tree(t) => {
                let t = &mut self.trees[t];
                t.find(hash, &make()).and_then(|i| t.nodes[i].value.as_mut())
            }
        }
    }

    fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        if self.table.is_empty() {
            return None;
        }
        let hash = spread(key);
        match head_of(self.table[self.index(hash)]) {
            Head::Empty => None,
            Head::List(h) => self.chain_find(h, hash, |k| key.java_equals(k)).map(|i| &mut self.nodes[i].value),
            Head::Tree(t) => {
                let t = &mut self.trees[t];
                t.find(hash, key).and_then(|i| t.nodes[i].value.as_mut())
            }
        }
    }

    /// `UNIQUE`: the key is known to be absent (see [`JavaHashMap::insert_absent`]); no equality check is made.
    fn insert<const UNIQUE: bool>(&mut self, key: K, value: V) -> Option<V> {
        if self.table.is_empty() {
            self.resize();
        }
        let hash = spread(&key);
        let i = self.index(hash);
        match head_of(self.table[i]) {
            Head::Tree(t) => {
                if let Some(old) = self.trees[t].put::<UNIQUE>(hash, key, value) {
                    return Some(old);
                }
            }
            Head::Empty => {
                self.table[i] = self.nodes.len() as u32;
                self.nodes.push(SNode { hash, next: NIL, key, value });
            }
            Head::List(h) => {
                let (mut n, mut last, mut chain_before) = (h, NIL, 0usize);
                while n != NIL {
                    let node = &mut self.nodes[n as usize];
                    if !UNIQUE && node.hash == hash && key.java_equals(&node.key) {
                        return Some(std::mem::replace(&mut node.value, value));
                    }
                    chain_before += 1;
                    last = n;
                    n = node.next;
                }
                let idx = self.nodes.len() as u32;
                self.nodes.push(SNode { hash, next: NIL, key, value });
                self.nodes[last as usize].next = idx;
                // `if (binCount >= TREEIFY_THRESHOLD - 1) treeifyBin(tab, hash)`: the chain had 8+ nodes.
                if chain_before >= TREEIFY_THRESHOLD {
                    if self.table.len() < MIN_TREEIFY_CAPACITY {
                        self.resize();
                    } else {
                        let list = self.take_chain(i);
                        self.table[i] = TREE | self.trees.len() as u32;
                        self.trees.push(TreeBin::treeify(list));
                    }
                }
            }
        }
        self.size += 1;
        if self.size > self.threshold {
            self.resize();
        }
        None
    }

    /// Moves the arena's last node into the hole at `idx` (the node there was unlinked already) and re-points the link
    /// that led to it.
    fn take_node(&mut self, idx: usize) -> SNode<K, V> {
        let last = self.nodes.len() - 1;
        let node = self.nodes.swap_remove(idx);
        if idx != last {
            let b = self.index(self.nodes[idx].hash);
            if self.table[b] == last as u32 {
                self.table[b] = idx as u32;
            } else {
                let mut p = self.table[b];
                while self.nodes[p as usize].next != last as u32 {
                    p = self.nodes[p as usize].next;
                }
                self.nodes[p as usize].next = idx as u32;
            }
        }
        node
    }

    /// Unlinks list bucket `i`'s chain from the arena, in order (the bucket is left empty).
    fn take_chain(&mut self, i: usize) -> Vec<Node<K, V>> {
        let mut out = Vec::new();
        while let Head::List(h) = head_of(self.table[i]) {
            self.table[i] = self.nodes[h as usize].next;
            let n = self.take_node(h as usize);
            out.push(Node { hash: n.hash, key: n.key, value: n.value });
        }
        self.table[i] = NIL;
        out
    }

    /// Removes tree `t` (moving the last tree into its place and re-pointing its table slot).
    fn take_tree(&mut self, t: usize) -> TreeBin<K, V> {
        let last = self.trees.len() - 1;
        let tree = self.trees.swap_remove(t);
        if t != last {
            let slot = self.table.iter_mut().find(|s| **s == TREE | last as u32).expect("the moved tree's slot");
            *slot = TREE | t as u32;
        }
        tree
    }

    /// `remove` (`removeNode` with `movable = true`).
    fn remove(&mut self, key: &K) -> Option<V> {
        if self.table.is_empty() {
            return None;
        }
        let hash = spread(key);
        let i = self.index(hash);
        let removed = match head_of(self.table[i]) {
            Head::Empty => return None,
            Head::List(h) => {
                let (mut prev, mut n) = (NIL, h);
                loop {
                    if n == NIL {
                        return None;
                    }
                    let node = &self.nodes[n as usize];
                    if node.hash == hash && key.java_equals(&node.key) {
                        break;
                    }
                    prev = n;
                    n = node.next;
                }
                let next = self.nodes[n as usize].next;
                if prev == NIL {
                    self.table[i] = next;
                } else {
                    self.nodes[prev as usize].next = next;
                }
                self.take_node(n as usize).value
            }
            Head::Tree(t) => {
                let p = self.trees[t].find(hash, key)?;
                let (value, untreeify) = self.trees[t].remove_tree_node(p);
                if untreeify {
                    let tree = self.take_tree(t);
                    self.table[i] = NIL;
                    link_into(&mut self.nodes, &mut self.table, i, tree.into_chain());
                }
                value
            }
        };
        self.size -= 1;
        Some(removed)
    }

    /// `clear()`: empties every bucket but keeps the table (and so the capacity), like Java.
    fn clear(&mut self) {
        self.table.fill(NIL);
        self.nodes.clear();
        self.trees.clear();
        self.size = 0;
    }

    fn resize(&mut self) {
        let old_cap = self.table.len();
        let (new_cap, new_thr) = if old_cap == 0 {
            (DEFAULT_CAPACITY, DEFAULT_CAPACITY * 3 / 4)
        } else {
            (old_cap * 2, self.threshold * 2)
        };
        let old_table = std::mem::replace(&mut self.table, vec![NIL; new_cap]);
        let mut old_trees: Vec<Option<TreeBin<K, V>>> = std::mem::take(&mut self.trees).into_iter().map(Some).collect();
        for (j, &slot) in old_table.iter().enumerate() {
            match head_of(slot) {
                Head::Empty => {}
                Head::List(h) => {
                    // the chain splits into lo (index j) and hi (j + old_cap), each in chain order
                    let (mut lo_tail, mut hi_tail) = (NIL, NIL);
                    let mut n = h;
                    while n != NIL {
                        let next = self.nodes[n as usize].next;
                        self.nodes[n as usize].next = NIL;
                        let hi = (self.nodes[n as usize].hash as u32 as usize) & old_cap != 0;
                        let (tail, b) = if hi { (&mut hi_tail, j + old_cap) } else { (&mut lo_tail, j) };
                        if *tail == NIL {
                            self.table[b] = n;
                        } else {
                            self.nodes[*tail as usize].next = n;
                        }
                        *tail = n;
                        n = next;
                    }
                }
                Head::Tree(t) => {
                    let (lo, hi) = old_trees[t].take().expect("one slot per tree").split(old_cap);
                    for (b, bin) in [(j, lo), (j + old_cap, hi)] {
                        match bin {
                            Bin::List(l) => link_into(&mut self.nodes, &mut self.table, b, l),
                            Bin::Tree(tb) => {
                                self.table[b] = TREE | self.trees.len() as u32;
                                self.trees.push(tb);
                            }
                        }
                    }
                }
            }
        }
        self.threshold = new_thr;
    }

    fn iter(&self) -> Iter<'_, K, V> {
        Iter { map_nodes: &self.nodes, trees: &self.trees, slots: self.table.iter(), list: NIL, tree: None }
    }
}

/// [`JavaHashMap::iter`]: the buckets ascending; a list bucket along its chain, a tree bucket along its `next` chain
/// (from `first`). Allocation-free (an empty bucket costs a check).
pub struct Iter<'a, K, V> {
    map_nodes: &'a [SNode<K, V>],
    trees: &'a [TreeBin<K, V>],
    slots: std::slice::Iter<'a, u32>,
    /// The next node of the current list bucket (`NIL`: none).
    list: u32,
    /// The current tree bucket and its next node.
    tree: Option<(&'a TreeBin<K, V>, Link)>,
}

impl<'a, K, V> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.list != NIL {
                let n = &self.map_nodes[self.list as usize];
                self.list = n.next;
                return Some((&n.key, &n.value));
            }
            if let Some((t, Some(i))) = self.tree {
                let node = &t.nodes[i];
                self.tree = Some((t, node.next));
                return Some((&node.key, node.value.as_ref().expect("live node")));
            }
            match head_of(*self.slots.next()?) {
                Head::Empty => {}
                Head::List(h) => {
                    self.list = h;
                    self.tree = None;
                }
                Head::Tree(t) => {
                    let t = &self.trees[t];
                    self.tree = Some((t, t.first));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------- tree bins

type Link = Option<usize>;

#[derive(Clone)]
struct TNode<K, V> {
    hash: i32,
    key: K,
    /// `None` once the node has been removed (arena slots are never reused).
    value: Option<V>,
    parent: Link,
    left: Link,
    right: Link,
    prev: Link,
    next: Link,
    red: bool,
}

/// One JDK 8 tree bin: an arena of `TreeNode`s plus the bin's head (`tab[index]`).
#[derive(Clone)]
struct TreeBin<K, V> {
    nodes: Vec<TNode<K, V>>,
    first: Link,
}

impl<K: JavaKey, V> TreeBin<K, V> {
    fn chain(&self) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(self.first, move |&i| self.nodes[i].next)
    }

    /// `replacementTreeNode` for each list node, linked in order, then `treeify`.
    fn treeify(list: Vec<Node<K, V>>) -> Self {
        let n = list.len();
        let nodes = list
            .into_iter()
            .enumerate()
            .map(|(i, nd)| TNode {
                hash: nd.hash,
                key: nd.key,
                value: Some(nd.value),
                parent: None,
                left: None,
                right: None,
                prev: i.checked_sub(1),
                next: if i + 1 < n { Some(i + 1) } else { None },
                red: false,
            })
            .collect();
        let mut t = TreeBin { nodes, first: if n > 0 { Some(0) } else { None } };
        t.build_tree();
        t
    }

    /// `TreeNode.treeify(tab)`: insert chain nodes in chain order, then `moveRootToFront`.
    fn build_tree(&mut self) {
        let mut root: Link = None;
        let mut x = self.first;
        while let Some(xi) = x {
            let next = self.nodes[xi].next;
            self.nodes[xi].left = None;
            self.nodes[xi].right = None;
            match root {
                None => {
                    self.nodes[xi].parent = None;
                    self.nodes[xi].red = false;
                    root = Some(xi);
                }
                Some(r) => {
                    let (h, mut p) = (self.nodes[xi].hash, r);
                    loop {
                        let ph = self.nodes[p].hash;
                        let dir_le = if ph > h {
                            true
                        } else if ph < h {
                            false
                        } else {
                            dir_of(&self.nodes[xi].key, &self.nodes[p].key).is_le()
                        };
                        let child = if dir_le { self.nodes[p].left } else { self.nodes[p].right };
                        match child {
                            Some(c) => p = c,
                            None => {
                                self.nodes[xi].parent = Some(p);
                                if dir_le {
                                    self.nodes[p].left = Some(xi);
                                } else {
                                    self.nodes[p].right = Some(xi);
                                }
                                root = Some(self.balance_insertion(r_of(root), xi));
                                break;
                            }
                        }
                    }
                }
            }
            x = next;
        }
        self.move_root_to_front(root);

        fn r_of(r: Link) -> usize {
            r.expect("root")
        }
    }

    fn root(&self) -> Link {
        let mut r = self.first?;
        while let Some(p) = self.nodes[r].parent {
            r = p;
        }
        Some(r)
    }

    /// `getTreeNode` = `root().find(h, k, null)`.
    fn find(&self, hash: i32, key: &K) -> Option<usize> {
        self.find_from(self.root(), hash, key)
    }

    /// JDK 8 `TreeNode.find(h, k, kc)` from node `p`, including its shortcuts: an empty left (right) subtree sends
    /// the search right (left) whatever the comparison says, and a non-comparable / equal comparison searches the
    /// right subtree first, then continues left.
    fn find_from(&self, mut p: Link, hash: i32, key: &K) -> Option<usize> {
        while let Some(pi) = p {
            let n = &self.nodes[pi];
            let (pl, pr) = (n.left, n.right);
            if n.hash > hash {
                p = pl;
            } else if n.hash < hash {
                p = pr;
            } else if key.java_equals(&n.key) {
                return Some(pi);
            } else if pl.is_none() {
                p = pr;
            } else if pr.is_none() {
                p = pl;
            } else {
                match key.compare_to(&n.key) {
                    Some(Ordering::Less) => p = pl,
                    Some(Ordering::Greater) => p = pr,
                    _ => {
                        if let Some(q) = self.find_from(pr, hash, key) {
                            return Some(q);
                        }
                        p = pl;
                    }
                }
            }
        }
        None
    }

    /// `putTreeVal`: returns the old value when an equal key is found on the way (or, for keys that are not
    /// comparable / compare equal, in a one-time search of both subtrees), as in JDK 8.
    fn put<const UNIQUE: bool>(&mut self, hash: i32, key: K, value: V) -> Option<V> {
        let root = self.root().expect("tree bin root");
        let mut p = root;
        let mut searched = false;
        loop {
            let ph = self.nodes[p].hash;
            let dir_le = if ph > hash {
                true
            } else if ph < hash {
                false
            } else if !UNIQUE && key.java_equals(&self.nodes[p].key) {
                return self.nodes[p].value.replace(value);
            } else {
                match key.compare_to(&self.nodes[p].key) {
                    Some(Ordering::Less) => true,
                    Some(Ordering::Greater) => false,
                    _ => {
                        if !UNIQUE && !searched {
                            searched = true;
                            let found = self.nodes[p]
                                .left
                                .and_then(|l| self.find_from(Some(l), hash, &key))
                                .or_else(|| self.nodes[p].right.and_then(|r| self.find_from(Some(r), hash, &key)));
                            if let Some(q) = found {
                                return self.nodes[q].value.replace(value);
                            }
                        }
                        tie_break(&key, &self.nodes[p].key).is_le()
                    }
                }
            };
            let xp = p;
            let child = if dir_le { self.nodes[xp].left } else { self.nodes[xp].right };
            match child {
                Some(c) => p = c,
                None => {
                    let xpn = self.nodes[xp].next;
                    let x = self.nodes.len();
                    self.nodes.push(TNode {
                        hash,
                        key,
                        value: Some(value),
                        parent: Some(xp),
                        left: None,
                        right: None,
                        prev: Some(xp),
                        next: xpn,
                        red: false,
                    });
                    if dir_le {
                        self.nodes[xp].left = Some(x);
                    } else {
                        self.nodes[xp].right = Some(x);
                    }
                    self.nodes[xp].next = Some(x);
                    if let Some(n) = xpn {
                        self.nodes[n].prev = Some(x);
                    }
                    let r = self.balance_insertion(root, x);
                    self.move_root_to_front(Some(r));
                    return None;
                }
            }
        }
    }

    /// `moveRootToFront`: unlink the root from the chain and make it the bin head.
    fn move_root_to_front(&mut self, root: Link) {
        let Some(r) = root else { return };
        let first = self.first;
        if Some(r) != first {
            self.first = Some(r);
            let rp = self.nodes[r].prev;
            let rn = self.nodes[r].next;
            if let Some(n) = rn {
                self.nodes[n].prev = rp;
            }
            if let Some(p) = rp {
                self.nodes[p].next = rn;
            }
            if let Some(f) = first {
                self.nodes[f].prev = Some(r);
            }
            self.nodes[r].next = first;
            self.nodes[r].prev = None;
        }
    }

    fn rotate_left(&mut self, mut root: usize, p: usize) -> usize {
        if let Some(r) = self.nodes[p].right {
            let rl = self.nodes[r].left;
            self.nodes[p].right = rl;
            if let Some(rl) = rl {
                self.nodes[rl].parent = Some(p);
            }
            let pp = self.nodes[p].parent;
            self.nodes[r].parent = pp;
            match pp {
                None => {
                    root = r;
                    self.nodes[r].red = false;
                }
                Some(pp) => {
                    if self.nodes[pp].left == Some(p) {
                        self.nodes[pp].left = Some(r);
                    } else {
                        self.nodes[pp].right = Some(r);
                    }
                }
            }
            self.nodes[r].left = Some(p);
            self.nodes[p].parent = Some(r);
        }
        root
    }

    fn rotate_right(&mut self, mut root: usize, p: usize) -> usize {
        if let Some(l) = self.nodes[p].left {
            let lr = self.nodes[l].right;
            self.nodes[p].left = lr;
            if let Some(lr) = lr {
                self.nodes[lr].parent = Some(p);
            }
            let pp = self.nodes[p].parent;
            self.nodes[l].parent = pp;
            match pp {
                None => {
                    root = l;
                    self.nodes[l].red = false;
                }
                Some(pp) => {
                    if self.nodes[pp].right == Some(p) {
                        self.nodes[pp].right = Some(l);
                    } else {
                        self.nodes[pp].left = Some(l);
                    }
                }
            }
            self.nodes[l].right = Some(p);
            self.nodes[p].parent = Some(l);
        }
        root
    }

    fn is_red(&self, n: Link) -> bool {
        n.is_some_and(|i| self.nodes[i].red)
    }

    fn balance_insertion(&mut self, mut root: usize, mut x: usize) -> usize {
        self.nodes[x].red = true;
        loop {
            let Some(mut xp) = self.nodes[x].parent else {
                self.nodes[x].red = false;
                return x;
            };
            if !self.nodes[xp].red {
                return root;
            }
            let Some(mut xpp) = self.nodes[xp].parent else { return root };
            let xppl = self.nodes[xpp].left;
            if Some(xp) == xppl {
                let xppr = self.nodes[xpp].right;
                if self.is_red(xppr) {
                    self.nodes[xppr.unwrap()].red = false;
                    self.nodes[xp].red = false;
                    self.nodes[xpp].red = true;
                    x = xpp;
                } else {
                    let mut xpp_opt = Some(xpp);
                    let mut xp_opt = Some(xp);
                    if Some(x) == self.nodes[xp].right {
                        x = xp;
                        root = self.rotate_left(root, x);
                        xp_opt = self.nodes[x].parent;
                        xpp_opt = xp_opt.and_then(|p| self.nodes[p].parent);
                    }
                    if let Some(p) = xp_opt {
                        xp = p;
                        self.nodes[xp].red = false;
                        if let Some(pp) = xpp_opt {
                            xpp = pp;
                            self.nodes[xpp].red = true;
                            root = self.rotate_right(root, xpp);
                        }
                    }
                }
            } else {
                if self.is_red(xppl) {
                    self.nodes[xppl.unwrap()].red = false;
                    self.nodes[xp].red = false;
                    self.nodes[xpp].red = true;
                    x = xpp;
                } else {
                    let mut xpp_opt = Some(xpp);
                    let mut xp_opt = Some(xp);
                    if Some(x) == self.nodes[xp].left {
                        x = xp;
                        root = self.rotate_right(root, x);
                        xp_opt = self.nodes[x].parent;
                        xpp_opt = xp_opt.and_then(|p| self.nodes[p].parent);
                    }
                    if let Some(p) = xp_opt {
                        xp = p;
                        self.nodes[xp].red = false;
                        if let Some(pp) = xpp_opt {
                            xpp = pp;
                            self.nodes[xpp].red = true;
                            root = self.rotate_left(root, xpp);
                        }
                    }
                }
            }
        }
    }

    fn balance_deletion(&mut self, mut root: usize, mut x: Link) -> usize {
        loop {
            let Some(xi) = x else { return root };
            if xi == root {
                return root;
            }
            let Some(mut xp) = self.nodes[xi].parent else {
                self.nodes[xi].red = false;
                return xi;
            };
            if self.nodes[xi].red {
                self.nodes[xi].red = false;
                return root;
            }
            if self.nodes[xp].left == Some(xi) {
                let mut xpr = self.nodes[xp].right;
                if self.is_red(xpr) {
                    self.nodes[xpr.unwrap()].red = false;
                    self.nodes[xp].red = true;
                    root = self.rotate_left(root, xp);
                    let p = self.nodes[xi].parent;
                    xpr = p.and_then(|p| self.nodes[p].right);
                    if let Some(p) = p {
                        xp = p;
                    }
                }
                match xpr {
                    None => x = Some(xp),
                    Some(mut s) => {
                        let sl = self.nodes[s].left;
                        let sr = self.nodes[s].right;
                        if !self.is_red(sr) && !self.is_red(sl) {
                            self.nodes[s].red = true;
                            x = Some(xp);
                        } else {
                            let mut xp_opt = Some(xp);
                            let mut s_opt = Some(s);
                            if !self.is_red(sr) {
                                if let Some(sl) = sl {
                                    self.nodes[sl].red = false;
                                }
                                self.nodes[s].red = true;
                                root = self.rotate_right(root, s);
                                xp_opt = self.nodes[xi].parent;
                                s_opt = xp_opt.and_then(|p| self.nodes[p].right);
                            }
                            if let Some(si) = s_opt {
                                s = si;
                                self.nodes[s].red = xp_opt.is_some_and(|p| self.nodes[p].red);
                                if let Some(sr) = self.nodes[s].right {
                                    self.nodes[sr].red = false;
                                }
                            }
                            if let Some(p) = xp_opt {
                                self.nodes[p].red = false;
                                root = self.rotate_left(root, p);
                            }
                            x = Some(root);
                        }
                    }
                }
            } else {
                let mut xpl = self.nodes[xp].left;
                if self.is_red(xpl) {
                    self.nodes[xpl.unwrap()].red = false;
                    self.nodes[xp].red = true;
                    root = self.rotate_right(root, xp);
                    let p = self.nodes[xi].parent;
                    xpl = p.and_then(|p| self.nodes[p].left);
                    if let Some(p) = p {
                        xp = p;
                    }
                }
                match xpl {
                    None => x = Some(xp),
                    Some(mut s) => {
                        let sl = self.nodes[s].left;
                        let sr = self.nodes[s].right;
                        if !self.is_red(sl) && !self.is_red(sr) {
                            self.nodes[s].red = true;
                            x = Some(xp);
                        } else {
                            let mut xp_opt = Some(xp);
                            let mut s_opt = Some(s);
                            if !self.is_red(sl) {
                                if let Some(sr) = sr {
                                    self.nodes[sr].red = false;
                                }
                                self.nodes[s].red = true;
                                root = self.rotate_left(root, s);
                                xp_opt = self.nodes[xi].parent;
                                s_opt = xp_opt.and_then(|p| self.nodes[p].left);
                            }
                            if let Some(si) = s_opt {
                                s = si;
                                self.nodes[s].red = xp_opt.is_some_and(|p| self.nodes[p].red);
                                if let Some(sl) = self.nodes[s].left {
                                    self.nodes[sl].red = false;
                                }
                            }
                            if let Some(p) = xp_opt {
                                self.nodes[p].red = false;
                                root = self.rotate_right(root, p);
                            }
                            x = Some(root);
                        }
                    }
                }
            }
        }
    }

    /// `removeTreeNode(map, tab, movable = true)`. Returns the value and whether the bin must be untreeified.
    fn remove_tree_node(&mut self, p: usize) -> (V, bool) {
        let first_before = self.first.expect("non-empty bin");
        let mut root = first_before;
        let succ = self.nodes[p].next;
        let pred = self.nodes[p].prev;
        match pred {
            None => self.first = succ,
            Some(pr) => self.nodes[pr].next = succ,
        }
        if let Some(s) = succ {
            self.nodes[s].prev = pred;
        }
        let value_out = |this: &mut Self| -> V { this.nodes[p].value.take().expect("live node") };
        if self.first.is_none() {
            return (value_out(self), false);
        }
        if self.nodes[root].parent.is_some() {
            while let Some(pp) = self.nodes[root].parent {
                root = pp;
            }
        }
        let rr = self.nodes[root].right;
        let rl = self.nodes[root].left;
        if rr.is_none() || rl.is_none() || rl.is_some_and(|l| self.nodes[l].left.is_none()) {
            // too small: untreeify (chain order, without p)
            return (value_out(self), true);
        }
        let pl = self.nodes[p].left;
        let pr = self.nodes[p].right;
        let replacement;
        if let (Some(pl), Some(pr)) = (pl, pr) {
            let mut s = pr;
            while let Some(sl) = self.nodes[s].left {
                s = sl;
            }
            let c = self.nodes[s].red;
            self.nodes[s].red = self.nodes[p].red;
            self.nodes[p].red = c;
            let sr = self.nodes[s].right;
            let pp = self.nodes[p].parent;
            if s == pr {
                self.nodes[p].parent = Some(s);
                self.nodes[s].right = Some(p);
            } else {
                let sp = self.nodes[s].parent;
                self.nodes[p].parent = sp;
                if let Some(sp) = sp {
                    if self.nodes[sp].left == Some(s) {
                        self.nodes[sp].left = Some(p);
                    } else {
                        self.nodes[sp].right = Some(p);
                    }
                }
                self.nodes[s].right = Some(pr);
                self.nodes[pr].parent = Some(s);
            }
            self.nodes[p].left = None;
            self.nodes[p].right = sr;
            if let Some(sr) = sr {
                self.nodes[sr].parent = Some(p);
            }
            self.nodes[s].left = Some(pl);
            self.nodes[pl].parent = Some(s);
            self.nodes[s].parent = pp;
            match pp {
                None => root = s,
                Some(pp) => {
                    if self.nodes[pp].left == Some(p) {
                        self.nodes[pp].left = Some(s);
                    } else {
                        self.nodes[pp].right = Some(s);
                    }
                }
            }
            replacement = sr.unwrap_or(p);
        } else if let Some(pl) = pl {
            replacement = pl;
        } else if let Some(pr) = pr {
            replacement = pr;
        } else {
            replacement = p;
        }
        if replacement != p {
            let pp = self.nodes[p].parent;
            self.nodes[replacement].parent = pp;
            match pp {
                None => root = replacement,
                Some(pp) => {
                    if self.nodes[pp].left == Some(p) {
                        self.nodes[pp].left = Some(replacement);
                    } else {
                        self.nodes[pp].right = Some(replacement);
                    }
                }
            }
            self.nodes[p].left = None;
            self.nodes[p].right = None;
            self.nodes[p].parent = None;
        }
        let r = if self.nodes[p].red { root } else { self.balance_deletion(root, Some(replacement)) };
        if replacement == p {
            let pp = self.nodes[p].parent;
            self.nodes[p].parent = None;
            if let Some(pp) = pp {
                if self.nodes[pp].left == Some(p) {
                    self.nodes[pp].left = None;
                } else if self.nodes[pp].right == Some(p) {
                    self.nodes[pp].right = None;
                }
            }
        }
        self.move_root_to_front(Some(r));
        (value_out(self), false)
    }

    /// `untreeify`: plain nodes in chain order.
    fn into_chain(self) -> Vec<Node<K, V>> {
        let order: Vec<usize> = self.chain().collect();
        let mut slots: Vec<Option<TNode<K, V>>> = self.nodes.into_iter().map(Some).collect();
        order
            .into_iter()
            .map(|i| {
                let n = slots[i].take().unwrap();
                Node { hash: n.hash, key: n.key, value: n.value.expect("live node") }
            })
            .collect()
    }

    /// `TreeNode.split` during resize: lo keeps index j, hi moves to j + bit.
    fn split(self, bit: usize) -> (Bin<K, V>, Bin<K, V>) {
        let order: Vec<usize> = self.chain().collect();
        let (lo_idx, hi_idx): (Vec<usize>, Vec<usize>) =
            order.iter().partition(|&&i| (self.nodes[i].hash as u32 as usize) & bit == 0);
        if hi_idx.is_empty() {
            // Whole bin stays: the existing tree is kept as-is (tab[index] = loHead, no re-treeify).
            return if lo_idx.len() <= UNTREEIFY_THRESHOLD { (Bin::List(self.into_chain()), Bin::empty()) } else { (Bin::Tree(self), Bin::empty()) };
        }
        if lo_idx.is_empty() {
            return if hi_idx.len() <= UNTREEIFY_THRESHOLD { (Bin::empty(), Bin::List(self.into_chain())) } else { (Bin::empty(), Bin::Tree(self)) };
        }
        let mut slots: Vec<Option<TNode<K, V>>> = self.nodes.into_iter().map(Some).collect();
        let mut take = |idx: &[usize]| -> Vec<Node<K, V>> {
            idx.iter()
                .map(|&i| {
                    let n = slots[i].take().unwrap();
                    Node { hash: n.hash, key: n.key, value: n.value.expect("live node") }
                })
                .collect()
        };
        let lo = take(&lo_idx);
        let hi = take(&hi_idx);
        let to_bin = |l: Vec<Node<K, V>>| if l.len() <= UNTREEIFY_THRESHOLD { Bin::List(l) } else { Bin::Tree(TreeBin::treeify(l)) };
        (to_bin(lo), to_bin(hi))
    }
}

impl<V: std::fmt::Debug, K: JavaKey + std::fmt::Debug> std::fmt::Debug for JavaHashMap<V, K> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

#[cfg(test)]
mod arena_tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The contents next to a plain map, over random insert / remove / get_mut / clear / clone on colliding keys (tree
    /// bins, untreeify, resize splits): every return value, `len`, `get` of every key, and `iter` = the contents. (The
    /// iteration *order* is checked against Java by tests/oracle_hash_map.rs.)
    #[test]
    fn contents_follow_a_plain_map() {
        let mut pool: Vec<JString> = (0..64)
            .map(|i: u32| JString::from((0..6).map(|k| if (i >> k) & 1 == 0 { "Aa" } else { "BB" }).collect::<String>().as_str()))
            .collect();
        pool.extend((0..60).map(|i| JString::from(format!("k{i}").as_str())));
        let mut trees_seen = 0;
        for seed in 0..60i64 {
            let rng = crate::JavaRandom::new(seed);
            let mut m: JavaHashMap<i64> = JavaHashMap::new();
            let mut r: BTreeMap<Vec<u16>, i64> = BTreeMap::new();
            for step in 0..3000i64 {
                let key = pool[rng.next_int_bounded(pool.len() as i32) as usize].clone();
                let k = key.units().to_vec();
                match rng.next_int_bounded(20) {
                    0..=10 => assert_eq!(m.insert(key, step), r.insert(k, step)),
                    11..=16 => assert_eq!(m.remove(&key), r.remove(&k)),
                    17 => {
                        if let Some(v) = m.get_mut(&key) {
                            *v = -step;
                        }
                        if let Some(v) = r.get_mut(&k) {
                            *v = -step;
                        }
                    }
                    18 => m = m.clone(),
                    _ => {
                        if rng.next_int_bounded(30) == 0 {
                            m.clear();
                            r.clear();
                        }
                    }
                }
                trees_seen += m.has_tree_bins() as usize;
                assert_eq!(m.len(), r.len());
                if step % 50 == 0 {
                    for key in &pool {
                        assert_eq!(m.get(key), r.get(key.units()), "seed {seed} step {step}");
                        let h = key.hash_code();
                        assert_eq!(m.get_hashed(h, |s| s == key, || key.clone()), r.get(key.units()));
                    }
                    let mut it: Vec<(Vec<u16>, i64)> = m.iter().map(|(k, v)| (k.units().to_vec(), *v)).collect();
                    it.sort();
                    assert_eq!(it, r.iter().map(|(k, v)| (k.clone(), *v)).collect::<Vec<_>>());
                }
            }
        }
        assert!(trees_seen > 10_000, "tree bins rarely present: {trees_seen}");
    }

    /// `insert_absent` of keys that are not in the map builds the same table, chains, trees and iteration order as `insert`.
    #[test]
    fn insert_absent_equals_insert() {
        let pool: Vec<JString> = (0..64)
            .map(|i: u32| JString::from((0..6).map(|k| if (i >> k) & 1 == 0 { "Aa" } else { "BB" }).collect::<String>().as_str()))
            .chain((0..80).map(|i| JString::from(format!("k{i}").as_str())))
            .collect();
        for seed in 0..40i64 {
            let rng = crate::JavaRandom::new(seed);
            let (mut a, mut b): (JavaHashMap<i64>, JavaHashMap<i64>) = (JavaHashMap::new(), JavaHashMap::new());
            for round in 0..4 {
                for (n, key) in pool.iter().enumerate() {
                    if rng.next_int_bounded(3) == 0 {
                        continue;
                    }
                    assert_eq!(a.insert(key.clone(), n as i64), None);
                    b.insert_absent(key.clone(), n as i64);
                }
                let dump = |m: &JavaHashMap<i64>| m.iter().map(|(k, v)| (k.units().to_vec(), *v)).collect::<Vec<_>>();
                assert_eq!(dump(&a), dump(&b), "seed {seed} round {round}");
                assert_eq!((a.capacity(), a.has_tree_bins()), (b.capacity(), b.has_tree_bins()));
                a.clear();
                b.clear();
            }
        }
    }
}
