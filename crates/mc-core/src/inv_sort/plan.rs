//! The click planner (EXT-SORT-2; design `docs/extensions/inventory-sorting-design.md` section 7).
//!
//! `plan` turns "this container (and inventory) now, this layout wanted" into a list of ordinary window clicks (what a
//! 102 packet carries: slot, button, mode). It does not send anything. The plan is computed and checked **on clones** of
//! the client's [`PlayerInventory`] and [`PlayerMenu`], by running [`Menu::click`], the code that predicts a hand click
//! (verified against the original server by the container audit): every click of the plan has really been applied to the
//! clone, so a plan that comes back `Ok` has been simulated to the target, with an empty cursor and nothing outside the
//! section changed.
//!
//! Primitives (vanilla click modes): `L(s)` a left click (mode 0, button 0), `X(s, h)` a hotbar swap (mode 2, button
//! `h`), `G(s)` a double-click collect (mode 6, button 0). Never: shift-click, drop, drag, the right button.
//!
//! Phases: the cursor pre-step; A, merge (7.2); B, a permutation of whole stacks matched by kind, cycles joined by
//! union of kinds, hotbar swaps for components that touch the hotbar of the player part (7.4, 7.5); C, the partial
//! stack last (7.6).

use std::collections::HashMap;

use super::kind::Kind;
use crate::inventory::PlayerInventory;
use crate::item::ItemStack;
use crate::menu::{slot_of, Menu, MenuEvent, PlayerMenu};

/// Mode 0 (`PICKUP`).
pub const MODE_CLICK: i32 = 0;
/// Mode 2 (`SWAP`, the number keys).
pub const MODE_SWAP: i32 = 2;
/// Mode 6 (`PICKUP_ALL`, the double-click collect).
pub const MODE_COLLECT: i32 = 6;

/// What the planner may use.
#[derive(Clone, Debug)]
pub struct PlanOpts {
    /// The `G` variant of the merge phase (a double-click collect), used only when the simulation shows it takes nothing
    /// from outside the section and is cheaper.
    pub use_collect: bool,
    /// `X` hotbar swaps on the player part (needs the section to contain player slots).
    pub use_hotbar_swap: bool,
    /// A plan longer than this is refused ([`PlanError::TooLong`]); the design's limit is 1000.
    pub max_clicks: usize,
}

impl Default for PlanOpts {
    fn default() -> Self {
        PlanOpts { use_collect: true, use_hotbar_swap: true, max_clicks: 1000 }
    }
}

/// One click of a plan, as a 102 packet carries it, and what the simulation saw just before it (the executor compares
/// the server's slot with it).
#[derive(Clone, Debug)]
pub struct Step {
    /// The window slot id.
    pub slot: usize,
    /// The button (`clickData`): 0 for a left click or a collect, the hotbar index for a swap.
    pub click_data: i32,
    /// The mode (`action`): [`MODE_CLICK`], [`MODE_SWAP`] or [`MODE_COLLECT`].
    pub action: i32,
    /// The clicked slot's stack before the click.
    pub pre_slot: Option<ItemStack>,
    /// The cursor stack before the click.
    pub pre_cursor: Option<ItemStack>,
}

/// One component of the permutation phase.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompStat {
    /// Slots in the component (a path counts its empty end).
    pub nodes: usize,
    /// Slots that start empty: none for a cycle, one for a path (more are several paths done together).
    pub empties: usize,
    /// Done with hotbar swaps (`nodes - 1` clicks) rather than with the cursor (`nodes` clicks, one more for a cycle).
    pub hot: bool,
    /// Slots that were right already and are in the component as the pivot of a hotbar swap (counted in `nodes`).
    pub pivots: usize,
}

impl CompStat {
    /// The clicks of the component (design 7.4 and 7.5).
    pub fn cost(&self) -> usize {
        if self.hot {
            self.nodes - 1
        } else if self.pivots > 0 {
            // a pivot only works inside a hotbar-swap cycle: not a plan (the search never ends there)
            1000
        } else {
            self.nodes + usize::from(self.empties == 0)
        }
    }

    /// A cursor cycle (no empty slot, no hotbar swaps).
    pub fn is_cursor_cycle(&self) -> bool {
        !self.hot && self.empties == 0
    }
}

/// How the clicks split over the phases, and the shape of the permutation (for the bounds of design 7.4 and 7.7).
#[derive(Clone, Debug, Default)]
pub struct PlanStats {
    /// Clicks of the cursor pre-step.
    pub pre: usize,
    /// Clicks of phase A (merge).
    pub merge: usize,
    /// Clicks of phase B (permutation).
    pub permute: usize,
    /// Clicks of phase C (partial stack last).
    pub fixup: usize,
    /// `|R|`: slots that change kind in phase B.
    pub moving: usize,
    /// The components of phase B after joining.
    pub comps: Vec<CompStat>,
    /// Kinds that needed phase C.
    pub fixed_kinds: usize,
    /// Kinds merged with the collect variant.
    pub collects: usize,
}

impl PlanStats {
    /// The cycles done with the cursor (each costs one click over its size).
    pub fn cursor_cycles(&self) -> usize {
        self.comps.iter().filter(|c| c.is_cursor_cycle()).count()
    }
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub steps: Vec<Step>,
    pub stats: PlanStats,
}

impl Plan {
    pub fn clicks(&self) -> usize {
        self.steps.len()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlanError {
    /// The arguments do not fit together (a slot twice, a slot outside the window, a target of the wrong length).
    BadInput(String),
    /// The cursor holds a stack that cannot be put down inside the section.
    CursorStuck,
    /// A stack bigger than its item's stack limit (only left clicks are used, they cannot split it).
    Oversized,
    /// The target is not the merged multiset of the section (and the cursor): the caller computed it wrongly.
    TargetMismatch,
    /// A click would have dropped an item.
    Dropped,
    /// The plan is longer than `max_clicks`.
    TooLong(usize),
    /// The simulated end state is not the target: a planner bug (the message says where).
    Verify(String),
}

impl std::fmt::Display for PlanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PlanError::BadInput(s) => write!(f, "bad planner input: {s}"),
            PlanError::CursorStuck => write!(f, "the cursor stack cannot be put down in the section"),
            PlanError::Oversized => write!(f, "a stack is bigger than its item's stack limit"),
            PlanError::TargetMismatch => write!(f, "the target is not the merged contents of the section"),
            PlanError::Dropped => write!(f, "a click would drop an item"),
            PlanError::TooLong(n) => write!(f, "the plan is {n} clicks, too long"),
            PlanError::Verify(s) => write!(f, "planner bug: {s}"),
        }
    }
}

impl std::error::Error for PlanError {}

/// Every non-empty stack of the section, then the cursor stack: the input of `merged_multiset` / `layout` for the target
/// of [`plan`] (the cursor is put down inside the section first, so its items belong to the layout).
pub fn section_stacks(inv: &PlayerInventory, menu: &PlayerMenu, section: &[usize]) -> Vec<ItemStack> {
    let mut out: Vec<ItemStack> = section.iter().filter_map(|&s| slot_of(inv, menu, s)).filter(|s| s.size > 0).map(ItemStack::copy).collect();
    out.extend(inv.cursor.iter().filter(|s| s.size > 0).map(ItemStack::copy));
    out
}

/// The window clicks that turn the contents of `section` (window slot ids) into `target` (`target[i]` for
/// `section[i]`), the cursor empty at the end. The target must be the merged multiset of the section's stacks and the
/// cursor stack (`merged_multiset(section_stacks(..))`), placed anywhere. See the module comment.
pub fn plan(inv: &PlayerInventory, menu: &PlayerMenu, section: &[usize], target: &[Option<ItemStack>], opts: &PlanOpts) -> Result<Plan, PlanError> {
    Planner::new(inv, menu, section, opts)?.run(target)
}

/// Same stack in both (id, count, damage and tag).
fn same_stack(a: Option<&ItemStack>, b: Option<&ItemStack>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.id == b.id && a.size == b.size && a.metadata == b.metadata && Kind::of(a) == Kind::of(b),
        _ => false,
    }
}

type Cell = Option<(usize, i32)>;

/// Random restarts of the permutation search when hotbar swaps are possible.
const RESTARTS: usize = 8;

struct Planner<'a> {
    inv: PlayerInventory,
    menu: PlayerMenu,
    section: &'a [usize],
    opts: &'a PlanOpts,
    steps: Vec<Step>,
    kmap: HashMap<Kind, usize>,
    /// `max_stack` of each interned kind.
    kmax: Vec<i32>,
    /// The window as it was (to see that nothing outside the section changed).
    orig_inv: PlayerInventory,
    orig_menu: PlayerMenu,
    stats: PlanStats,
    /// Slots of the permutation phase that are already right and sit in the hotbar: a hotbar swap can take them into a
    /// cycle as its pivot (same kind and count, so the stack that arrives is the one the target has).
    pivot: Vec<bool>,
}

impl<'a> Planner<'a> {
    fn new(inv: &PlayerInventory, menu: &PlayerMenu, section: &'a [usize], opts: &'a PlanOpts) -> Result<Self, PlanError> {
        let slots = menu.slots();
        let mut seen = vec![false; slots];
        for &s in section {
            if s >= slots {
                return Err(PlanError::BadInput(format!("slot {s} is not in the window ({slots} slots)")));
            }
            if std::mem::replace(&mut seen[s], true) {
                return Err(PlanError::BadInput(format!("slot {s} is in the section twice")));
            }
            if menu.has_result() && s == 0 {
                return Err(PlanError::BadInput("the result slot is not sortable".into()));
            }
        }
        Ok(Planner {
            inv: inv.clone(),
            menu: menu.clone(),
            section,
            opts,
            steps: Vec::new(),
            kmap: HashMap::new(),
            kmax: Vec::new(),
            orig_inv: inv.clone(),
            orig_menu: menu.clone(),
            stats: PlanStats::default(),
            pivot: Vec::new(),
        })
    }

    fn kid(&mut self, s: &ItemStack) -> usize {
        let k = Kind::of(s);
        if let Some(&i) = self.kmap.get(&k) {
            return i;
        }
        let i = self.kmax.len();
        self.kmax.push(super::kind::max_stack(s.id));
        self.kmap.insert(k, i);
        i
    }

    fn cell(&mut self, s: Option<&ItemStack>) -> Cell {
        s.filter(|s| s.size > 0).map(|s| (self.kid(s), s.size))
    }

    /// The section as kind ids and counts.
    fn read(&mut self) -> Vec<Cell> {
        let stacks: Vec<Option<ItemStack>> = self.section.iter().map(|&s| slot_of(&self.inv, &self.menu, s).cloned()).collect();
        stacks.iter().map(|s| self.cell(s.as_ref())).collect()
    }

    /// One click on the clone, recorded with the state before it.
    fn click(&mut self, slot: usize, click_data: i32, action: i32) -> Result<(), PlanError> {
        if self.steps.len() >= self.opts.max_clicks {
            return Err(PlanError::TooLong(self.steps.len() + 1));
        }
        let pre_slot = slot_of(&self.inv, &self.menu, slot).cloned();
        let pre_cursor = self.inv.cursor.clone();
        let mut m = Menu { inv: &mut self.inv, menu: &mut self.menu, creative: false, events: Vec::new(), world: None };
        m.click(slot as i32, click_data, action);
        let dropped = m.events.iter().any(|e| matches!(e, MenuEvent::Drop(_)));
        self.steps.push(Step { slot, click_data, action, pre_slot, pre_cursor });
        if dropped {
            return Err(PlanError::Dropped);
        }
        Ok(())
    }

    fn left(&mut self, idx: usize) -> Result<(), PlanError> {
        self.click(self.section[idx], 0, MODE_CLICK)
    }

    fn main_start(&self) -> usize {
        self.menu.main_start()
    }

    /// `slot.inventory == playerInventory` for a main or hotbar slot: the slots where a hotbar swap is a pure swap.
    fn swap_ok(&self, idx: usize) -> bool {
        let s = self.section[idx];
        s >= self.main_start() && s < self.main_start() + 36
    }

    fn hotbar_button(&self, idx: usize) -> Option<i32> {
        let s = self.section[idx];
        let h = self.main_start() + 27;
        (s >= h && s < h + 9).then(|| (s - h) as i32)
    }

    /// Nothing outside the section differs from the window as it was handed in.
    fn outside_unchanged(&self) -> bool {
        let (other_inv, other_menu) = (&self.orig_inv, &self.orig_menu);
        let n = self.menu.slots();
        for s in 0..n {
            if self.section.contains(&s) {
                continue;
            }
            if !same_stack(slot_of(&self.inv, &self.menu, s), slot_of(other_inv, other_menu, s)) {
                return false;
            }
        }
        (0..4).all(|i| same_stack(self.inv.armor[i].as_ref(), other_inv.armor[i].as_ref()))
    }

    fn run(mut self, target: &[Option<ItemStack>]) -> Result<Plan, PlanError> {
        let n = self.section.len();
        if target.len() != n {
            return Err(PlanError::BadInput(format!("target has {} entries for a section of {n}", target.len())));
        }
        // stacks beyond their limit cannot be handled with left clicks
        let mut all: Vec<ItemStack> = self.section.iter().filter_map(|&s| slot_of(&self.inv, &self.menu, s)).cloned().collect();
        all.extend(self.inv.cursor.clone());
        if all.iter().any(|s| s.size > super::kind::max_stack(s.id)) {
            return Err(PlanError::Oversized);
        }

        self.pre_step()?;
        self.stats.pre = self.steps.len();

        let before_a = self.steps.len();
        self.merge_phase()?;
        self.stats.merge = self.steps.len() - before_a;

        // the target in kinds and counts; it must be what phase A left
        let cur = self.read();
        let tgt: Vec<Cell> = target.iter().map(|t| self.cell(t.as_ref())).collect();
        {
            let mut a: Vec<(usize, i32)> = cur.iter().flatten().copied().collect();
            let mut b: Vec<(usize, i32)> = tgt.iter().flatten().copied().collect();
            a.sort();
            b.sort();
            if a != b {
                return Err(PlanError::TargetMismatch);
            }
        }

        let before_b = self.steps.len();
        self.permute_phase(&cur, &tgt)?;
        self.stats.permute = self.steps.len() - before_b;

        let before_c = self.steps.len();
        self.fixup_phase(&tgt)?;
        self.stats.fixup = self.steps.len() - before_c;

        // the verification: the clone is the target, the cursor is empty, nothing outside the section moved
        if self.inv.cursor.is_some() {
            return Err(PlanError::Verify("the cursor is not empty at the end".into()));
        }
        let end = self.read();
        if let Some(i) = (0..n).find(|&i| end[i] != tgt[i]) {
            return Err(PlanError::Verify(format!("section index {i} (slot {}) ends as {:?}, wanted {:?}", self.section[i], end[i], tgt[i])));
        }
        if !self.outside_unchanged() {
            return Err(PlanError::Verify("a slot outside the section changed".into()));
        }
        Ok(Plan { steps: self.steps, stats: self.stats })
    }

    /// The cursor stack goes into a non-full stack of its kind inside the section (the fullest first), or the first
    /// empty slot; otherwise the sort does nothing.
    fn pre_step(&mut self) -> Result<(), PlanError> {
        let mut guard = 0;
        while let Some(c) = self.inv.cursor.clone() {
            guard += 1;
            if guard > self.section.len() + 2 {
                return Err(PlanError::CursorStuck);
            }
            let k = self.kid(&c);
            let max = self.kmax[k];
            let cur = self.read();
            let mut best: Option<usize> = None;
            for (i, cell) in cur.iter().enumerate() {
                if let Some((kk, cnt)) = cell {
                    if *kk == k && *cnt < max && best.is_none_or(|b| cur[b].unwrap().1 < *cnt) {
                        best = Some(i);
                    }
                }
            }
            let at = best.or_else(|| cur.iter().position(|c| c.is_none()));
            match at {
                Some(i) => self.left(i)?,
                None => return Err(PlanError::CursorStuck),
            }
        }
        Ok(())
    }

    // ---- phase A ----

    fn merge_phase(&mut self) -> Result<(), PlanError> {
        let cur = self.read();
        // the non-full stacks of each kind, kinds in order of first appearance
        let mut order: Vec<usize> = Vec::new();
        let mut nonfull: HashMap<usize, Vec<(usize, i32)>> = HashMap::new();
        for (i, c) in cur.iter().enumerate() {
            if let Some((k, cnt)) = *c {
                if cnt < self.kmax[k] {
                    if !nonfull.contains_key(&k) {
                        order.push(k);
                    }
                    nonfull.entry(k).or_default().push((i, cnt));
                }
            }
        }
        for k in order {
            let nf = &nonfull[&k];
            if nf.len() < 2 {
                continue;
            }
            let max = self.kmax[k];
            let total: i32 = nf.iter().map(|x| x.1).sum();
            let seq = merge_sequence(nf, max);
            if self.opts.use_collect && nf.len() >= 3 && total <= max && seq.len() > 3 && self.try_collect(nf, k, total)? {
                self.stats.collects += 1;
                continue;
            }
            for i in seq {
                self.left(i)?;
            }
        }
        Ok(())
    }

    /// `L(d); G(d); L(d)` on a fork; kept only when nothing outside the section changed and the kind ended up in `d`.
    fn try_collect(&mut self, nf: &[(usize, i32)], k: usize, total: i32) -> Result<bool, PlanError> {
        // the survivor: the fullest, the lowest slot on a tie
        let d = nf.iter().min_by_key(|&&(i, c)| (-c, i)).unwrap().0;
        let before = self.read();
        let saved = (self.inv.clone(), self.menu.clone(), self.steps.len());
        let slot = self.section[d];
        let tried = self.click(slot, 0, MODE_CLICK).and_then(|_| self.click(slot, 0, MODE_COLLECT)).and_then(|_| self.click(slot, 0, MODE_CLICK));
        let mut ok = tried.is_ok() && self.inv.cursor.is_none();
        if ok {
            let after = self.read();
            ok = (0..before.len()).all(|i| {
                if i == d {
                    after[i] == Some((k, total))
                } else if matches!(before[i], Some((kk, _)) if kk == k) {
                    after[i].is_none()
                } else {
                    after[i] == before[i]
                }
            });
        }
        if ok {
            // (earlier phases only touched the section, so the window as it was handed in is the reference)
            ok = self.outside_unchanged();
        }
        if !ok {
            self.inv = saved.0;
            self.menu = saved.1;
            self.steps.truncate(saved.2);
        }
        Ok(ok)
    }

    // ---- phase B ----

    fn permute_phase(&mut self, cur: &[Cell], tgt: &[Cell]) -> Result<(), PlanError> {
        let n = cur.len();
        let fixed: Vec<bool> = (0..n)
            .map(|i| match (cur[i], tgt[i]) {
                (None, None) => true,
                (Some(a), Some(b)) => a.0 == b.0,
                _ => false,
            })
            .collect();
        let real = (0..n).filter(|&i| !fixed[i]).count();
        self.stats.moving = real;
        if real == 0 {
            return Ok(());
        }
        self.pivot = (0..n).map(|i| fixed[i] && self.opts.use_hotbar_swap && self.hotbar_button(i).is_some() && cur[i].is_some() && cur[i] == tgt[i]).collect();
        let moving: Vec<usize> = (0..n).filter(|&i| !fixed[i] || self.pivot[i]).collect();
        // The move graph is a permutation of the moving slots: `src[s]` is the slot whose stack goes to `s`, of the kind
        // `s` wants. Empty counts as a kind (the empty end of a path is the empty start of the next one), so a cycle of
        // the permutation that holds an empty slot is a set of paths for the cursor.
        let mut kinds: Vec<Option<usize>> = vec![None];
        for &i in &moving {
            for c in [cur[i], tgt[i]].into_iter().flatten() {
                if !kinds.contains(&Some(c.0)) {
                    kinds.push(Some(c.0));
                }
            }
        }
        let (mut src, pinned) = self.matching(cur, tgt, &moving, &kinds, None)?;
        self.improve(cur, tgt, &moving, &mut src, &pinned);
        // The descent can get stuck where a hotbar cycle would have to be joined before it can be split: with hotbar
        // slots in play it also starts from a few seeded random matchings and keeps the cheapest result.
        if moving.iter().any(|&i| self.hotbar_button(i).is_some()) && self.opts.use_hotbar_swap {
            let mut best = self.total_cost(cur, &moving, &src);
            let mut rng = 0x9E37_79B9_7F4A_7C15u64 ^ (moving.len() as u64).wrapping_mul(0x2545_F491_4F6C_DD1D);
            for _ in 0..RESTARTS {
                let (mut s2, p2) = self.matching(cur, tgt, &moving, &kinds, Some(&mut rng))?;
                self.improve(cur, tgt, &moving, &mut s2, &p2);
                let c = self.total_cost(cur, &moving, &s2);
                if c < best {
                    best = c;
                    src = s2;
                }
            }
        }
        // execute the cycles
        for cyc in self.cycles(&moving, &src, n) {
            if cyc.len() == 1 {
                continue; // a pivot that stayed where it was
            }
            let stat = self.cyc_stat(cur, &cyc);
            self.stats.comps.push(stat.clone());
            if stat.hot {
                let h = (0..cyc.len()).find(|&i| self.hotbar_button(cyc[i]).is_some()).unwrap();
                let k = cyc.len();
                let button = self.hotbar_button(cyc[h]).unwrap();
                for step in 1..k {
                    self.click(self.section[cyc[(h + step) % k]], button, MODE_SWAP)?;
                }
            } else if stat.empties == 0 {
                for &i in &cyc {
                    self.left(i)?;
                }
                self.left(cyc[0])?;
            } else {
                // cut after every slot that starts empty: each piece is a path (pick up, swap on, place on the empty end)
                let k = cyc.len();
                let last = (0..k).find(|&i| cur[cyc[i]].is_none()).unwrap();
                for step in 1..=k {
                    let node = cyc[(last + step) % k];
                    self.left(node)?;
                }
            }
        }
        Ok(())
    }

    /// A matching of sources to destinations of each kind: partial stack to partial target first, then in slot order, or
    /// (with `rng`) shuffled. `src[s]` is the slot whose stack goes to `s`; `pinned` marks the partial-to-partial pairs.
    fn matching(&self, cur: &[Cell], tgt: &[Cell], moving: &[usize], kinds: &[Option<usize>], mut rng: Option<&mut u64>) -> Result<(Vec<usize>, Vec<bool>), PlanError> {
        let n = cur.len();
        let mut src: Vec<usize> = vec![usize::MAX; n];
        let mut pinned = vec![false; n];
        for &k in kinds {
            let mut srcs: Vec<usize> = moving.iter().copied().filter(|&i| cur[i].map(|c| c.0) == k).collect();
            let mut dsts: Vec<usize> = moving.iter().copied().filter(|&i| tgt[i].map(|c| c.0) == k).collect();
            if srcs.len() != dsts.len() {
                return Err(PlanError::Verify("sources and destinations of a kind differ".into()));
            }
            if let Some(k) = k {
                let max = self.kmax[k];
                let ps = srcs.iter().position(|&i| cur[i].unwrap().1 < max);
                let pd = dsts.iter().position(|&i| tgt[i].unwrap().1 < max);
                if let (Some(a), Some(b)) = (ps, pd) {
                    // the partial stack goes to the partial target: no phase C for this kind
                    let (u, s) = (srcs.remove(a), dsts.remove(b));
                    src[s] = u;
                    pinned[s] = true;
                }
            }
            // a pivot starts as a loop of its own (it costs nothing until a cycle takes it in)
            for f in srcs.clone().into_iter().filter(|&f| self.pivot[f]) {
                if let (Some(a), Some(b)) = (srcs.iter().position(|&x| x == f), dsts.iter().position(|&x| x == f)) {
                    srcs.remove(a);
                    dsts.remove(b);
                    src[f] = f;
                }
            }
            if let Some(r) = rng.as_deref_mut() {
                for i in (1..dsts.len()).rev() {
                    *r ^= *r << 13;
                    *r ^= *r >> 7;
                    *r ^= *r << 17;
                    dsts.swap(i, (*r % (i as u64 + 1)) as usize);
                }
            }
            for (u, s) in srcs.into_iter().zip(dsts) {
                src[s] = u;
            }
        }
        Ok((src, pinned))
    }

    /// The clicks of all cycles of a matching.
    fn total_cost(&self, cur: &[Cell], moving: &[usize], src: &[usize]) -> usize {
        self.cycles(moving, src, cur.len()).iter().map(|c| self.cyc_stat(cur, c).cost()).sum()
    }

    fn cyc_stat(&self, cur: &[Cell], cyc: &[usize]) -> CompStat {
        CompStat {
            nodes: cyc.len(),
            empties: cyc.iter().filter(|&&i| cur[i].is_none()).count(),
            hot: self.hot_ok(cyc.iter().copied()),
            pivots: cyc.iter().filter(|&&i| self.pivot[i]).count(),
        }
    }

    /// The nodes can all be reached with a hotbar swap, and one of them is a hotbar slot.
    fn hot_ok(&self, nodes: impl Iterator<Item = usize> + Clone) -> bool {
        self.opts.use_hotbar_swap && nodes.clone().all(|i| self.swap_ok(i)) && nodes.clone().any(|i| self.hotbar_button(i).is_some())
    }

    /// The cycles of the permutation, each in move order (`x0 -> x1 -> ...`, the last back to `x0`).
    fn cycles(&self, moving: &[usize], src: &[usize], n: usize) -> Vec<Vec<usize>> {
        let mut dst = vec![usize::MAX; n];
        for &s in moving {
            dst[src[s]] = s;
        }
        let mut seen = vec![false; n];
        let mut out = Vec::new();
        for &i in moving {
            if seen[i] {
                continue;
            }
            let mut c = Vec::new();
            let mut p = i;
            while !seen[p] {
                seen[p] = true;
                c.push(p);
                p = dst[p];
            }
            out.push(c);
        }
        out
    }

    /// Steepest descent over exchanges of the sources of two slots that want the same kind (empty is a kind): an
    /// exchange between two cycles joins them, inside one cycle it splits it. The cost is the click count of design
    /// 7.4 / 7.5: hotbar swaps `nodes - 1`; the cursor `nodes`, one more for a cycle without an empty slot. Joining
    /// pays whenever a cursor cycle without an empty slot is absorbed; splitting pays when both halves reach the hotbar.
    fn improve(&self, cur: &[Cell], tgt: &[Cell], moving: &[usize], src: &mut [usize], pinned: &[bool]) {
        let n = cur.len();
        let mut by_kind: Vec<(Option<usize>, Vec<usize>)> = Vec::new();
        for &s in moving {
            if pinned[s] {
                continue;
            }
            let k = tgt[s].map(|c| c.0);
            match by_kind.iter_mut().find(|e| e.0 == k) {
                Some(e) => e.1.push(s),
                None => by_kind.push((k, vec![s])),
            }
        }
        by_kind.retain(|e| e.1.len() >= 2);
        if by_kind.is_empty() {
            return;
        }
        loop {
            let cycles = self.cycles(moving, src, n);
            // per cycle: prefix counts of empty-content slots, slots a hotbar swap cannot reach, hotbar slots
            let infos: Vec<CycInfo> = cycles
                .iter()
                .map(|c| {
                    let mut pe = vec![0usize];
                    let mut pb = vec![0usize];
                    let mut ph = vec![0usize];
                    let mut pp = vec![0usize];
                    for &x in c {
                        pe.push(pe.last().unwrap() + usize::from(cur[x].is_none()));
                        pb.push(pb.last().unwrap() + usize::from(!self.swap_ok(x)));
                        ph.push(ph.last().unwrap() + usize::from(self.hotbar_button(x).is_some()));
                        pp.push(pp.last().unwrap() + usize::from(self.pivot[x]));
                    }
                    CycInfo { pe, pb, ph, pp }
                })
                .collect();
            let mut where_: Vec<(usize, usize)> = vec![(usize::MAX, 0); n];
            for (ci, c) in cycles.iter().enumerate() {
                for (pi, &x) in c.iter().enumerate() {
                    where_[x] = (ci, pi);
                }
            }
            let cost = |nodes: usize, e: usize, bad: usize, hot: usize, pv: usize| -> isize {
                if self.opts.use_hotbar_swap && bad == 0 && hot > 0 {
                    nodes as isize - 1
                } else if pv > 0 {
                    // a pivot only works inside a hotbar-swap cycle
                    1000
                } else {
                    (nodes + usize::from(e == 0)) as isize
                }
            };
            let whole = |ci: usize| -> isize {
                let (c, i) = (cycles[ci].len(), &infos[ci]);
                cost(c, i.pe[c], i.pb[c], i.ph[c], i.pp[c])
            };
            let mut best: Option<(isize, usize, usize)> = None;
            for (_, group) in &by_kind {
                for a in 0..group.len() {
                    for b in a + 1..group.len() {
                        let (s1, s2) = (group[a], group[b]);
                        let ((c1, p1), (c2, p2)) = (where_[s1], where_[s2]);
                        let delta = if c1 != c2 {
                            let (i1, i2) = (&infos[c1], &infos[c2]);
                            let (m1, m2) = (cycles[c1].len(), cycles[c2].len());
                            cost(m1 + m2, i1.pe[m1] + i2.pe[m2], i1.pb[m1] + i2.pb[m2], i1.ph[m1] + i2.ph[m2], i1.pp[m1] + i2.pp[m2]) - whole(c1) - whole(c2)
                        } else {
                            // inside one cycle: the arc x_i..x_(j-1) closes on its own, the rest is the other cycle
                            let (i, j) = (p1.min(p2), p1.max(p2));
                            let (m, inf) = (cycles[c1].len(), &infos[c1]);
                            let part = |lo: usize, hi: usize| (hi - lo, inf.pe[hi] - inf.pe[lo], inf.pb[hi] - inf.pb[lo], inf.ph[hi] - inf.ph[lo], inf.pp[hi] - inf.pp[lo]);
                            let (n1, e1, b1, h1, p1_) = part(i, j);
                            let (n2, e2, b2, h2, p2_) = (m - n1, inf.pe[m] - e1, inf.pb[m] - b1, inf.ph[m] - h1, inf.pp[m] - p1_);
                            cost(n1, e1, b1, h1, p1_) + cost(n2, e2, b2, h2, p2_) - whole(c1)
                        };
                        if delta < 0 && best.is_none_or(|x| delta < x.0) {
                            best = Some((delta, s1, s2));
                        }
                    }
                }
            }
            match best {
                Some((_, s1, s2)) => src.swap(s1, s2),
                None => break,
            }
        }
    }

    // ---- phase C ----

    /// A kind whose partial stack sits in a slot whose target is full (and the other way round): `L(z); L(p); L(z)`.
    fn fixup_phase(&mut self, tgt: &[Cell]) -> Result<(), PlanError> {
        let cur = self.read();
        let mut kinds: Vec<usize> = Vec::new();
        for i in 0..cur.len() {
            if let (Some(c), Some(t)) = (cur[i], tgt[i]) {
                if c != t && !kinds.contains(&c.0) {
                    kinds.push(c.0);
                }
            }
        }
        for k in kinds {
            let p = (0..cur.len()).find(|&i| matches!((cur[i], tgt[i]), (Some(c), Some(t)) if c.0 == k && c.1 < t.1));
            let z = (0..cur.len()).find(|&i| matches!((cur[i], tgt[i]), (Some(c), Some(t)) if c.0 == k && c.1 > t.1));
            let (Some(p), Some(z)) = (p, z) else {
                return Err(PlanError::Verify("a kind ends with the wrong counts and no partial to fix".into()));
            };
            self.left(z)?;
            self.left(p)?;
            self.left(z)?;
            self.stats.fixed_kinds += 1;
        }
        Ok(())
    }
}

struct CycInfo {
    pe: Vec<usize>,
    pb: Vec<usize>,
    ph: Vec<usize>,
    pp: Vec<usize>,
}

/// Phase A for one kind (design 7.2): the slot indexes to left-click, in order. `nf` are the non-full stacks
/// (`index`, count). The smallest stack is picked up (the higher slot on a tie) and put into the fullest others (the
/// lower slot on a tie) until the cursor is empty; what is left goes back where it came from.
pub fn merge_sequence(nf: &[(usize, i32)], max: i32) -> Vec<usize> {
    let mut n: Vec<(usize, i32)> = nf.to_vec();
    let mut out = Vec::new();
    while n.len() >= 2 {
        let di = (0..n.len()).min_by_key(|&i| (n[i].1, std::cmp::Reverse(n[i].0))).unwrap();
        let (d, mut cursor) = n.remove(di);
        out.push(d);
        let mut order: Vec<usize> = (0..n.len()).collect();
        order.sort_by_key(|&i| (std::cmp::Reverse(n[i].1), n[i].0));
        for r in order {
            if cursor == 0 {
                break;
            }
            out.push(n[r].0);
            let moved = cursor.min(max - n[r].1);
            n[r].1 += moved;
            cursor -= moved;
        }
        n.retain(|x| x.1 < max);
        if cursor > 0 {
            out.push(d);
            n.push((d, cursor));
        }
    }
    out
}
