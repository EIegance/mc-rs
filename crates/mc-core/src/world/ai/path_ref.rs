//! PATH-PERF: the pathfinder as it was before the speed-ups (a `std` HashMap node map, a heap of node indices that reads each
//! weight from the node, `getValidNode` evaluated on every ask, no memo), kept for the differential test only.
use super::*;
use std::collections::HashMap;

struct RNode {
    x: i32,
    y: i32,
    z: i32,
    hash: i32,
    heap_index: i32,
    from_start: f32,
    to_target: f32,
    weight: f32,
    prev: Option<usize>,
    visited: bool,
}

pub(super) struct RefSearch {
    nodes: Vec<RNode>,
    by_hash: HashMap<i32, usize>,
    heap: Vec<usize>,
    can_float: bool,
    can_open_doors: bool,
    can_walk_through_doors: bool,
    /// the popped nodes, in order
    pub trace: Vec<(i32, i32, i32)>,
}

fn dist(a: &RNode, b: &RNode) -> f32 {
    let dx = (b.x - a.x) as f32;
    let dy = (b.y - a.y) as f32;
    let dz = (b.z - a.z) as f32;
    dx * dx + dy * dy + dz * dz
}

impl RefSearch {
    fn node(&mut self, x: i32, y: i32, z: i32) -> usize {
        let h = node_hash(x, y, z);
        if let Some(&i) = self.by_hash.get(&h) {
            return i;
        }
        self.nodes.push(RNode { x, y, z, hash: h, heap_index: -1, from_start: 0.0, to_target: 0.0, weight: 0.0, prev: None, visited: false });
        let i = self.nodes.len() - 1;
        self.by_hash.insert(h, i);
        i
    }

    fn insert(&mut self, n: usize) {
        assert!(self.nodes[n].heap_index < 0, "OW KNOWS!");
        self.heap.push(n);
        let i = self.heap.len() - 1;
        self.nodes[n].heap_index = i as i32;
        self.up_heap(i);
    }

    fn pop(&mut self) -> usize {
        let top = self.heap[0];
        let last = self.heap.pop().expect("not empty");
        if !self.heap.is_empty() {
            self.heap[0] = last;
            self.shift_down(0);
        }
        self.nodes[top].heap_index = -1;
        top
    }

    fn set_weight(&mut self, n: usize, w: f32) {
        let old = self.nodes[n].weight;
        self.nodes[n].weight = w;
        let i = self.nodes[n].heap_index as usize;
        if w < old {
            self.up_heap(i);
        } else {
            self.shift_down(i);
        }
    }

    fn up_heap(&mut self, mut i: usize) {
        let n = self.heap[i];
        let w = self.nodes[n].weight;
        while i > 0 {
            let p = (i - 1) >> 1;
            let pn = self.heap[p];
            if !(w < self.nodes[pn].weight) {
                break;
            }
            self.heap[i] = pn;
            self.nodes[pn].heap_index = i as i32;
            i = p;
        }
        self.heap[i] = n;
        self.nodes[n].heap_index = i as i32;
    }

    fn shift_down(&mut self, mut i: usize) {
        let n = self.heap[i];
        let w = self.nodes[n].weight;
        let size = self.heap.len();
        loop {
            let l = 1 + (i << 1);
            let r = l + 1;
            if l >= size {
                break;
            }
            let ln = self.heap[l];
            let lw = self.nodes[ln].weight;
            let (rn, rw) = if r >= size { (usize::MAX, f32::INFINITY) } else { (self.heap[r], self.nodes[self.heap[r]].weight) };
            if lw < rw {
                if !(lw < w) {
                    break;
                }
                self.heap[i] = ln;
                self.nodes[ln].heap_index = i as i32;
                i = l;
            } else {
                if !(rw < w) {
                    break;
                }
                self.heap[i] = rn;
                self.nodes[rn].heap_index = i as i32;
                i = r;
            }
        }
        self.heap[i] = n;
        self.nodes[n].heap_index = i as i32;
    }
}

impl World {
    #[allow(clippy::too_many_arguments)]
    fn ref_valid_node(&mut self, e: &EntityBase, s: &mut RefSearch, x: i32, mut y: i32, z: i32, bounds: (i32, i32, i32), up: i32, safe_fall: i32) -> Option<usize> {
        let flags = (s.can_float, s.can_open_doors, s.can_walk_through_doors, false);
        let mut n = None;
        let t = self.blocking_type_raw(e, flags, x, y, z, bounds, &mut false);
        if t == 2 {
            return Some(s.node(x, y, z));
        }
        if t == 1 {
            n = Some(s.node(x, y, z));
        }
        if n.is_none() && up > 0 && t != -3 && t != -4 && self.blocking_type_raw(e, flags, x, y + up, z, bounds, &mut false) == 1 {
            n = Some(s.node(x, y + up, z));
            y += up;
        }
        if n.is_some() {
            let mut fallen = 0;
            let mut below = 0;
            while y > 0 {
                below = self.blocking_type_raw(e, flags, x, y - 1, z, bounds, &mut false);
                if s.can_float && below == -1 {
                    return None;
                }
                if below != 1 {
                    break;
                }
                let f = fallen;
                fallen += 1;
                if f >= safe_fall {
                    return None;
                }
                y -= 1;
                if y > 0 {
                    n = Some(s.node(x, y, z));
                }
            }
            if below == -2 {
                return None;
            }
        }
        n
    }

    /// `find_path_to` / `find_path_to_entity` of the old code: `r` is the region radius, `range` the search range.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ref_find_path(
        &mut self,
        e: &EntityBase,
        in_water: bool,
        nav: &Navigation,
        target: (f64, f64, f64),
        r: i32,
        range: f32,
        safe_fall: i32,
    ) -> (Option<Path>, Vec<(i32, i32, i32)>) {
        let (ex, ez) = (floor_d(e.x), floor_d(e.z));
        for cx in (ex - r) >> 4..=(ex + r) >> 4 {
            for cz in (ez - r) >> 4..=(ez + r) >> 4 {
                if !self.is_chunk_loaded_at(cx, cz) {
                    self.chunk_at(cx, cz);
                }
            }
        }
        let (tx, ty, tz) = target;
        let mut s = RefSearch {
            nodes: Vec::new(),
            by_hash: HashMap::new(),
            heap: Vec::new(),
            can_float: nav.can_float,
            can_open_doors: nav.can_open_doors,
            can_walk_through_doors: nav.can_walk_through_doors,
            trace: Vec::new(),
        };
        let start_y = if nav.can_swim && in_water {
            let mut y = e.shape.min_y as i32;
            let mut id = self.get_block(floor_d(e.x), y, floor_d(e.z));
            while id == 8 || id == 9 {
                y += 1;
                id = self.get_block(floor_d(e.x), y, floor_d(e.z));
            }
            s.can_float = false;
            y
        } else {
            floor_d(e.shape.min_y + 0.5)
        };
        let start = s.node(floor_d(e.shape.min_x), start_y, floor_d(e.shape.min_z));
        let half = (e.width / 2.0f32) as f64;
        let target = s.node(floor_d(tx - half), floor_d(ty), floor_d(tz - half));
        let bounds = (
            crate::math_helper::floor_f(e.width + 1.0f32),
            crate::math_helper::floor_f(e.height + 1.0f32),
            crate::math_helper::floor_f(e.width + 1.0f32),
        );
        let path = self.ref_build_path(e, &mut s, start, target, bounds, range, safe_fall);
        (path, s.trace)
    }

    #[allow(clippy::too_many_arguments)]
    fn ref_build_path(&mut self, e: &EntityBase, s: &mut RefSearch, start: usize, target: usize, bounds: (i32, i32, i32), range: f32, safe_fall: i32) -> Option<Path> {
        s.nodes[start].from_start = 0.0;
        let d = dist(&s.nodes[start], &s.nodes[target]);
        s.nodes[start].to_target = d;
        s.nodes[start].weight = d;
        s.heap.clear();
        s.insert(start);
        let mut closest = start;
        while !s.heap.is_empty() {
            let cur = s.pop();
            s.trace.push((s.nodes[cur].x, s.nodes[cur].y, s.nodes[cur].z));
            {
                let (a, b) = (&s.nodes[cur], &s.nodes[target]);
                if a.hash == b.hash && a.x == b.x && a.y == b.y && a.z == b.z {
                    return Some(Self::ref_path_from(s, target));
                }
            }
            if dist(&s.nodes[cur], &s.nodes[target]) < dist(&s.nodes[closest], &s.nodes[target]) {
                closest = cur;
            }
            s.nodes[cur].visited = true;
            // getNeighbors: +z, -x, +x, -z
            let (x, y, z) = (s.nodes[cur].x, s.nodes[cur].y, s.nodes[cur].z);
            let flags = (s.can_float, s.can_open_doors, s.can_walk_through_doors, false);
            let up = if self.blocking_type_raw(e, flags, x, y + 1, z, bounds, &mut false) == 1 { 1 } else { 0 };
            let cands = [
                self.ref_valid_node(e, s, x, y, z + 1, bounds, up, safe_fall),
                self.ref_valid_node(e, s, x - 1, y, z, bounds, up, safe_fall),
                self.ref_valid_node(e, s, x + 1, y, z, bounds, up, safe_fall),
                self.ref_valid_node(e, s, x, y, z - 1, bounds, up, safe_fall),
            ];
            let mut neighbors = Vec::new();
            for m in cands.into_iter().flatten() {
                let (mn, tn) = (&s.nodes[m], &s.nodes[target]);
                if !mn.visited && sqrt_f(dist(mn, tn)) < range {
                    neighbors.push(m);
                }
            }
            for n in neighbors {
                let g = s.nodes[cur].from_start + dist(&s.nodes[cur], &s.nodes[n]);
                if !(s.nodes[n].heap_index >= 0) || g < s.nodes[n].from_start {
                    s.nodes[n].prev = Some(cur);
                    s.nodes[n].from_start = g;
                    let h = dist(&s.nodes[n], &s.nodes[target]);
                    s.nodes[n].to_target = h;
                    if s.nodes[n].heap_index >= 0 {
                        let w = s.nodes[n].from_start + s.nodes[n].to_target;
                        s.set_weight(n, w);
                    } else {
                        s.nodes[n].weight = s.nodes[n].from_start + s.nodes[n].to_target;
                        s.insert(n);
                    }
                }
            }
        }
        if closest == start {
            None
        } else {
            Some(Self::ref_path_from(s, closest))
        }
    }

    fn ref_path_from(s: &RefSearch, end: usize) -> Path {
        let mut nodes = Vec::new();
        let mut n = Some(end);
        while let Some(i) = n {
            nodes.push((s.nodes[i].x, s.nodes[i].y, s.nodes[i].z));
            n = s.nodes[i].prev;
        }
        nodes.reverse();
        let length = nodes.len() as i32;
        Path { nodes, current: 0, length }
    }
}
