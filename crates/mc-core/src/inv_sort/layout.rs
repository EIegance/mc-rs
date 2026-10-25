//! Container layouts (design 6.2): where the sorted stacks go on a grid of `w` columns x `h` rows.
//!
//! Slot `i` of the grid is column `i % w`, row `i / w` (the order of a chest's slots). Rows is the compact layout: the
//! stacks in sorted order, left to right and top to bottom, the empty slots at the end. The others are Columns, Groups
//! (each group of the groups table a contiguous region) and Group Columns (Groups transposed).
//!
//! Groups degrade when space is tight (design 6.2 plus the user decision "small chests merge groups when space is
//! tight", 2026-10-25): the levels L0, L1, L2 are tried in turn on the groups; when none fits, the two neighbouring
//! regions with the fewest stacks together are merged (the first such pair), and the levels are tried again; with one
//! region left the layout is plain Rows (L3).

use std::ops::Range;

use super::key::sort_key;
use crate::item::ItemStack;

/// The cells of a layout: a `w` x `h` grid, optionally with unusable cells (the masked grid of a player inventory or a
/// remembered chest).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    pub w: usize,
    pub h: usize,
    /// `mask[i]` true: the cell may hold a stack. `None`: all cells.
    pub mask: Option<Vec<bool>>,
}

impl Grid {
    pub fn new(w: usize, h: usize) -> Grid {
        Grid { w, h, mask: None }
    }

    pub fn masked(w: usize, h: usize, mask: Vec<bool>) -> Grid {
        assert_eq!(mask.len(), w * h, "a mask has one entry per cell");
        Grid { w, h, mask: Some(mask) }
    }

    /// A chest of `rows` rows of nine (27 slots: 3, 54 slots: 6).
    pub fn chest(rows: usize) -> Grid {
        Grid::new(9, rows)
    }

    /// The grid of a sortable window with `n` container slots (design 6.1): chest 27 (9x3), large chest 54 (9x6),
    /// dispenser and dropper 9 (3x3), hopper 5 (5x1), donkey or mule chest 15 (5x3). `None` for any other size.
    pub fn for_slots(n: usize) -> Option<Grid> {
        match n {
            27 => Some(Grid::new(9, 3)),
            54 => Some(Grid::new(9, 6)),
            9 => Some(Grid::new(3, 3)),
            5 => Some(Grid::new(5, 1)),
            15 => Some(Grid::new(5, 3)),
            _ => None,
        }
    }

    pub fn len(&self) -> usize {
        self.w * self.h
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn usable(&self, i: usize) -> bool {
        self.mask.as_ref().is_none_or(|m| m[i])
    }

    /// The number of usable cells.
    pub fn cells(&self) -> usize {
        (0..self.len()).filter(|&i| self.usable(i)).count()
    }

    /// The usable cells row by row (`by_column` false) or column by column, each line in reading order.
    fn lines(&self, by_column: bool) -> Vec<Vec<usize>> {
        if by_column {
            (0..self.w).map(|x| (0..self.h).map(|y| y * self.w + x).filter(|&i| self.usable(i)).collect()).collect()
        } else {
            (0..self.h).map(|y| (0..self.w).map(|x| y * self.w + x).filter(|&i| self.usable(i)).collect()).collect()
        }
    }
}

/// The four chest orders (design 6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Order {
    /// Reading order (the compact layout).
    Rows,
    Columns,
    Groups,
    GroupColumns,
}

/// How far the Groups layout had to degrade (design 6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GroupLevel {
    /// Every group starts a new line.
    L0,
    /// A group starts a new line, or continues the current one after one empty cell if it fits in the rest of it.
    L1,
    /// Like L1 without the empty cell.
    L2,
    /// Plain Rows (Columns for Group Columns), no breaks.
    L3,
}

/// The result of the Groups search: the level reached and how many times two neighbouring regions were merged first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fit {
    pub level: GroupLevel,
    pub merges: usize,
}

/// Where each stack goes. `moves` lists `(from, to)` slot pairs in sorted order, one for each non-empty input slot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Targets {
    pub moves: Vec<(usize, usize)>,
    /// `Some` for Groups and Group Columns.
    pub fit: Option<Fit>,
}

/// The target slot of every stack in `stacks` (indexed by current slot; `None` and empty stacks are empty slots).
/// Panics when there are more stacks than usable cells: the stacks came out of the cells, so that cannot happen.
pub fn layout_targets(stacks: &[Option<ItemStack>], grid: &Grid, order: Order) -> Targets {
    let mut sorted: Vec<(super::SortKey, usize)> = stacks
        .iter()
        .enumerate()
        .filter_map(|(slot, s)| s.as_ref().filter(|s| s.size > 0).map(|s| (sort_key(s, slot), slot)))
        .collect();
    sorted.sort();
    let cells = grid.cells();
    assert!(sorted.len() <= cells, "{} stacks do not fit in {} cells", sorted.len(), cells);

    let (cell_of, fit): (Vec<usize>, Option<Fit>) = match order {
        Order::Rows => (flat(&grid.lines(false), sorted.len()), None),
        Order::Columns => (flat(&grid.lines(true), sorted.len()), None),
        Order::Groups | Order::GroupColumns => {
            let by_column = order == Order::GroupColumns;
            let lines = grid.lines(by_column);
            let mut regions: Vec<Range<usize>> = Vec::new();
            for (i, (key, _)) in sorted.iter().enumerate() {
                match regions.last_mut() {
                    Some(r) if sorted[r.start].0.group == key.group => r.end = i + 1,
                    _ => regions.push(i..i + 1),
                }
            }
            let (cells, fit) = place_groups(&lines, regions, sorted.len());
            (cells, Some(fit))
        }
    };
    Targets { moves: sorted.iter().zip(cell_of).map(|((_, from), to)| (*from, to)).collect(), fit }
}

/// The sorted stacks laid out on `grid`: slot `i` of the result is the stack that belongs in slot `i`. The result is a
/// permutation of the input's stacks (`w * h` slots long).
pub fn layout(stacks: &[Option<ItemStack>], grid: &Grid, order: Order) -> Vec<Option<ItemStack>> {
    let t = layout_targets(stacks, grid, order);
    let mut out: Vec<Option<ItemStack>> = vec![None; grid.len()];
    for (from, to) in t.moves {
        out[to] = stacks[from].as_ref().map(ItemStack::copy);
    }
    out
}

/// The first `n` cells of the lines in order.
fn flat(lines: &[Vec<usize>], n: usize) -> Vec<usize> {
    lines.iter().flatten().copied().take(n).collect()
}

/// A cursor over the lines: `(line, offset)`.
struct Cursor<'a> {
    lines: &'a [Vec<usize>],
    line: usize,
    off: usize,
}

impl Cursor<'_> {
    /// Moves past the end of lines (and over lines without cells) to the next cell.
    fn normalise(&mut self) {
        while self.line < self.lines.len() && self.off >= self.lines[self.line].len() {
            self.line += 1;
            self.off = 0;
        }
    }

    fn rest(&self) -> usize {
        self.lines.get(self.line).map_or(0, |l| l.len() - self.off)
    }

    fn new_line(&mut self) {
        self.line += 1;
        self.off = 0;
        self.normalise();
    }

    /// Takes the next `n` cells (flowing over line ends); `None` when the lines run out.
    fn take(&mut self, n: usize, out: &mut Vec<usize>) -> Option<()> {
        for _ in 0..n {
            self.normalise();
            let cell = *self.lines.get(self.line)?.get(self.off)?;
            out.push(cell);
            self.off += 1;
        }
        Some(())
    }
}

/// One pass of the Groups placement at `level` (L0..L2); `None` when the regions do not fit.
fn try_level(lines: &[Vec<usize>], sizes: &[usize], level: GroupLevel) -> Option<Vec<usize>> {
    let mut cur = Cursor { lines, line: 0, off: 0 };
    let mut out = Vec::new();
    cur.normalise();
    for &n in sizes {
        cur.normalise();
        if cur.off > 0 {
            let fits_after_gap = 1 + n <= cur.rest();
            let fits = n <= cur.rest();
            match level {
                GroupLevel::L0 => cur.new_line(),
                GroupLevel::L1 if fits_after_gap => cur.off += 1,
                GroupLevel::L2 if fits => {}
                _ => cur.new_line(),
            }
        }
        cur.take(n, &mut out)?;
    }
    Some(out)
}

/// The cell of every sorted stack, and the fit (see the module comment).
fn place_groups(lines: &[Vec<usize>], mut regions: Vec<Range<usize>>, total: usize) -> (Vec<usize>, Fit) {
    let mut merges = 0;
    loop {
        if regions.len() == 1 && merges > 0 {
            // everything merged into one region: plain lines, no breaks
            return (flat(lines, total), Fit { level: GroupLevel::L3, merges });
        }
        let sizes: Vec<usize> = regions.iter().map(|r| r.len()).collect();
        for level in [GroupLevel::L0, GroupLevel::L1, GroupLevel::L2] {
            if let Some(cells) = try_level(lines, &sizes, level) {
                return (cells, Fit { level, merges });
            }
        }
        if regions.len() <= 1 {
            // one group that does not fit: more stacks than cells, which `layout_targets` rules out
            unreachable!("a single region always fits when the stacks fit the cells");
        }
        // merge the neighbouring pair with the fewest stacks together (the first one on a tie)
        let mut best = 0;
        for i in 1..regions.len() - 1 {
            if sizes[i] + sizes[i + 1] < sizes[best] + sizes[best + 1] {
                best = i;
            }
        }
        let next = regions.remove(best + 1);
        regions[best].end = next.end;
        merges += 1;
    }
}
