//! A small grid router for the wiring the tiler does not draw by
//! construction. Three layers: met2 vertical and met3 horizontal on every
//! track, met4 vertical on every other met2 track. Nets connect pins (a met2
//! pad from [`crate::layout::Layout::pin_access`]) and fixed points (ends of lines
//! drawn elsewhere). Negotiated congestion (PathFinder): every round reroutes
//! every net with nodes used by others costing more, and nodes that stay
//! shared get dearer, until no node is shared.
//!
//! Spacing comes from the grid: wires on neighbouring tracks always clear
//! each other and their via pads. Two rules need more: on met3 two nets on
//! one track keep a free node between them (via pads are wider than the gap),
//! and a met3 or met4 run is at least one step long (minimum area), so vias
//! never stack straight from met2 to met4.

use crate::layout::{Layer, Shape, M3_PITCH, M3_Y0, SITE, TRACK_X0};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

const LAYERS: [Layer; 3] = [Layer::Met2, Layer::Met3, Layer::Met4];
const BLOCKED: i32 = -2;
const VIA_COST: i64 = 1600;

/// Where a net may attach.
#[derive(Clone, Debug)]
pub enum Term {
    /// A met2 pad at (track x, y) off the met3 grid: joined by a short met2
    /// stub to the nearest grid node above or below.
    Pad(i64, i64),
    /// A grid node, given by layer and coordinates on the grid.
    Node(Layer, i64, i64),
}

pub struct RouteNet {
    pub name: String,
    pub terms: Vec<Term>,
}

/// Search state per (node, entered by via), reused between searches: only
/// the entries a search touched are reset.
#[derive(Default)]
struct Scratch {
    dist: Vec<i64>,
    prev: Vec<u32>,
    tag: Vec<usize>,
    touched: Vec<usize>,
}

impl Scratch {
    fn reset(&mut self, n: usize) {
        if self.dist.len() != n {
            self.dist = vec![i64::MAX; n];
            self.prev = vec![u32::MAX; n];
            self.tag = vec![usize::MAX; n];
            self.touched.clear();
            return;
        }
        for &s in &self.touched {
            self.dist[s] = i64::MAX;
            self.prev[s] = u32::MAX;
            self.tag[s] = usize::MAX;
        }
        self.touched.clear();
    }
    fn set(&mut self, s: usize, d: i64, p: u32, t: usize) {
        if self.dist[s] == i64::MAX {
            self.touched.push(s);
        }
        self.dist[s] = d;
        self.prev[s] = p;
        self.tag[s] = t;
    }
}

thread_local! {
    static SCRATCH: std::cell::RefCell<Scratch> = std::cell::RefCell::new(Scratch::default());
}

pub struct Router {
    nx: usize,
    ny: usize,
    /// Per node: BLOCKED, -1 free, or the net that owns it outright (pin stubs).
    fixed: Vec<i32>,
    history: Vec<i64>,
    /// Nets currently using a node.
    users: Vec<Vec<u32>>,
    /// Give up (an error, never a hang) once this passes.
    pub deadline: Option<std::time::Instant>,
}

#[derive(Debug)]
pub struct Failure {
    pub net: String,
    pub reason: String,
}

impl Router {
    pub fn new(die: (i64, i64)) -> Router {
        let nx = ((die.0 - TRACK_X0) / SITE + 1).max(1) as usize;
        let ny = ((die.1 - M3_Y0) / M3_PITCH + 1).max(1) as usize;
        let n = nx * ny * 3;
        Router { nx, ny, fixed: vec![-1; n], history: vec![0; n], users: vec![Vec::new(); n], deadline: None }
    }

    fn idx(&self, l: usize, i: usize, j: usize) -> usize {
        (l * self.ny + j) * self.nx + i
    }

    fn coords(&self, n: usize) -> (usize, usize, usize) {
        let per = self.nx * self.ny;
        let l = n / per;
        let r = n % per;
        (l, r % self.nx, r / self.nx)
    }

    pub fn x_of(i: usize) -> i64 {
        TRACK_X0 + i as i64 * SITE
    }

    pub fn y_of(j: usize) -> i64 {
        M3_Y0 + j as i64 * M3_PITCH
    }

    pub fn i_of(x: i64) -> usize {
        ((x - TRACK_X0) / SITE).max(0) as usize
    }

    pub fn j_of(y: i64) -> usize {
        ((y - M3_Y0 + M3_PITCH / 2).div_euclid(M3_PITCH)).max(0) as usize
    }

    fn layer_index(l: Layer) -> usize {
        LAYERS.iter().position(|&x| x == l).expect("router layer")
    }

    /// Nodes on `layer` that a shape covering `rect` (nm) would collide with.
    pub fn block(&mut self, layer: Layer, rect: (i64, i64, i64, i64)) {
        // Node footprint (half size of the via pad or wire) plus spacing.
        let (mx, my) = match layer {
            Layer::Met2 => (140 + 140, 185 + 140),
            Layer::Met3 => (190 + 300, 165 + 300),
            Layer::Met4 => (165 + 300, 165 + 300),
            _ => return,
        };
        let l = Self::layer_index(layer);
        for j in 0..self.ny {
            let y = Self::y_of(j);
            if y + my <= rect.1 || y - my >= rect.3 {
                continue;
            }
            for i in 0..self.nx {
                let x = Self::x_of(i);
                if x + mx <= rect.0 || x - mx >= rect.2 {
                    continue;
                }
                let n = self.idx(l, i, j);
                self.fixed[n] = BLOCKED;
            }
        }
    }

    /// Give the nodes under a drawn wire (and, on met3, one node past each
    /// end) to net `k`: other nets keep clear, the net itself may use them.
    pub fn claim(&mut self, k: usize, layer: Layer, a: (i64, i64), b: (i64, i64)) {
        let l = Self::layer_index(layer);
        let (x0, x1, y0, y1) = (a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1));
        let ext = if layer == Layer::Met3 { SITE } else { 0 };
        for j in 0..self.ny {
            let y = Self::y_of(j);
            if y < y0 - 10 || y > y1 + 10 {
                continue;
            }
            for i in 0..self.nx {
                let x = Self::x_of(i);
                if x < x0 - ext - 10 || x > x1 + ext + 10 {
                    continue;
                }
                if (x1 - x0 > 0 && (y - y0).abs() <= 10) || (y1 - y0 > 0 && (x - x0).abs() <= 10) || (x1 == x0 && y1 == y0) {
                    let n = self.idx(l, i, j);
                    self.fixed[n] = k as i32;
                }
            }
        }
    }

    fn usable(&self, l: usize, i: usize) -> bool {
        l != 2 || i % 2 == 0
    }

    /// Candidate start nodes of a terminal with the stub shapes that join them.
    fn term_nodes(&self, t: &Term) -> Vec<(usize, Vec<Shape>)> {
        match *t {
            Term::Node(layer, x, y) => {
                let (i, j) = (Self::i_of(x), Self::j_of(y));
                vec![(self.idx(Self::layer_index(layer), i, j), Vec::new())]
            }
            Term::Pad(x, y) => {
                let i = Self::i_of(x);
                let below = ((y - M3_Y0).div_euclid(M3_PITCH)).max(0) as usize;
                let mut out = Vec::new();
                for j in [below, below + 1] {
                    if j < self.ny {
                        let yj = Self::y_of(j);
                        let stub = if yj == y { Vec::new() } else { vec![Shape::Rect(Layer::Met2, (x - 130, y.min(yj), x + 130, y.max(yj)))] };
                        out.push((self.idx(0, i, j), stub));
                    }
                }
                out
            }
        }
    }

    /// Route every net; shapes per net on success.
    pub fn route(&mut self, nets: &[RouteNet], rounds: usize) -> Result<Vec<Vec<Shape>>, Failure> {
        // Pin pads own the met2 nodes within reach of their pad.
        for (k, net) in nets.iter().enumerate() {
            for t in &net.terms {
                if let Term::Pad(x, y) = *t {
                    let i = Self::i_of(x);
                    for j in 0..self.ny {
                        if (Self::y_of(j) - y).abs() < 600 {
                            let n = self.idx(0, i, j);
                            if self.fixed[n] == -1 || self.fixed[n] == k as i32 {
                                self.fixed[n] = k as i32;
                            } else if self.fixed[n] >= 0 {
                                return Err(Failure { net: net.name.clone(), reason: format!("pin pad at ({x}, {y}) nm collides with net {}", nets[self.fixed[n] as usize].name) });
                            }
                        }
                    }
                }
            }
        }
        let mut paths: Vec<Vec<usize>> = vec![Vec::new(); nets.len()];
        let mut stubs: Vec<Vec<Shape>> = vec![Vec::new(); nets.len()];
        let mut present = 1i64;
        let mut dirty = vec![true; nets.len()];
        for round in 0..rounds.max(1) {
            for k in 0..nets.len() {
                // After the first round only the nets in a conflict move
                // (rip-up and reroute); the others keep their paths.
                if round > 0 && !dirty[k] {
                    continue;
                }
                if self.deadline.is_some_and(|d| std::time::Instant::now() > d) {
                    return Err(Failure { net: nets[k].name.clone(), reason: format!("gave up after {} rounds: the router ran out of time (the shape is too congested; try another words_per_row or rows_per_word)", round + 1) });
                }
                for &n in &paths[k] {
                    self.users[n].retain(|&u| u != k as u32);
                }
                let (p, s) = self.route_net(k, &nets[k], present)?;
                for &n in &p {
                    self.users[n].push(k as u32);
                }
                paths[k] = p;
                stubs[k] = s;
            }
            let conflicts = self.conflicts();
            if conflicts.is_empty() {
                return Ok((0..nets.len()).map(|k| self.shapes(&paths[k], &stubs[k])).collect());
            }
            dirty.iter_mut().for_each(|d| *d = false);
            for n in conflicts {
                self.history[n] += 1;
                for &u in &self.users[n] {
                    dirty[u as usize] = true;
                }
                // Every net close by may move too, so a conflict in a
                // crowded spot can be settled by its neighbours.
                let (_, i, j) = self.coords(n);
                for ll in 0..3 {
                    for jj in j.saturating_sub(2)..(j + 3).min(self.ny) {
                        for ii in i.saturating_sub(4)..(i + 5).min(self.nx) {
                            for &u in &self.users[self.idx(ll, ii, jj)] {
                                dirty[u as usize] = true;
                            }
                        }
                    }
                }
            }
            present = (present * 2 + 1).min(1 << 12);
            if round + 1 == rounds {
                let n = self.conflicts()[0];
                let (l, i, j) = self.coords(n);
                let who: Vec<&str> = self.users[n].iter().map(|&u| nets[u as usize].name.as_str()).collect();
                return Err(Failure {
                    net: who.first().map_or(String::new(), |s| s.to_string()),
                    reason: format!("congestion on {} at ({}, {}) nm between {}", LAYERS[l].name(), Self::x_of(i), Self::y_of(j), who.join(", ")),
                });
            }
        }
        unreachable!()
    }

    /// Nodes used by more than one net (met3: also by a net on either side).
    fn conflicts(&self) -> Vec<usize> {
        let mut out = Vec::new();
        for n in 0..self.users.len() {
            if self.users[n].is_empty() {
                continue;
            }
            if self.users[n].len() > 1 {
                out.push(n);
                continue;
            }
            let (l, i, j) = self.coords(n);
            if l == 1 {
                let me = self.users[n][0];
                for ii in [i.wrapping_sub(1), i + 1] {
                    if ii < self.nx && self.users[self.idx(1, ii, j)].iter().any(|&u| u != me) {
                        out.push(n);
                        break;
                    }
                }
            }
        }
        out
    }

    fn cost_of(&self, k: u32, n: usize, present: i64) -> Option<i64> {
        let f = self.fixed[n];
        if f == BLOCKED || (f >= 0 && f != k as i32) {
            return None;
        }
        let (l, i, j) = self.coords(n);
        let mut others = self.users[n].iter().filter(|&&u| u != k).count() as i64;
        if l == 1 {
            for ii in [i.wrapping_sub(1), i + 1] {
                if ii < self.nx {
                    others += self.users[self.idx(1, ii, j)].iter().filter(|&&u| u != k).count() as i64;
                }
            }
        }
        Some((1 + self.history[n] * 4) * (1 + others * present * 8))
    }

    fn route_net(&self, k: usize, net: &RouteNet, present: i64) -> Result<(Vec<usize>, Vec<Shape>), Failure> {
        let ku = k as u32;
        let mut groups: Vec<Vec<(usize, Vec<Shape>)>> = net.terms.iter().map(|t| self.term_nodes(t)).collect();
        for (t, g) in net.terms.iter().zip(&groups) {
            if g.is_empty() {
                return Err(Failure { net: net.name.clone(), reason: format!("terminal {t:?} is off the grid") });
            }
        }
        let mut tree: Vec<usize> = Vec::new();
        let mut in_tree: std::collections::HashSet<usize> = std::collections::HashSet::new();
        let mut stubs: Vec<Shape> = Vec::new();
        // Terminal 0 starts the tree with all its nodes as sources.
        let first = groups.remove(0);
        let mut sources: Vec<(usize, usize)> = first.iter().enumerate().map(|(c, (n, _))| (*n, c)).collect();
        let mut first_chosen: Option<usize> = None;
        let mut tree_sources = false;
        while !groups.is_empty() {
            let targets: HashMap<usize, (usize, usize)> = groups.iter().enumerate().flat_map(|(g, c)| c.iter().enumerate().map(move |(ci, (n, _))| (*n, (g, ci)))).collect();
            let (path, src_tag) = self
                .astar(ku, &sources, &targets, present)
                .ok_or_else(|| {
                    let mut why = String::new();
                    for g in &groups {
                        for (n, _) in g {
                            let (l, i, j) = self.coords(*n);
                            why += &format!(" [{} ({}, {}) fixed {} up {:?} down {:?}]", LAYERS[l].name(), Self::x_of(i), Self::y_of(j), self.fixed[*n],
                                (j + 1 < self.ny).then(|| self.fixed[self.idx(l, i, j + 1)]), (j > 0).then(|| self.fixed[self.idx(l, i, j - 1)]));
                        }
                    }
                    for &(n, _) in sources.iter().take(4) {
                        let (l, i, j) = self.coords(n);
                        why += &format!(" src [{} ({}, {}) fixed {} up {:?} down {:?}]", LAYERS[l].name(), Self::x_of(i), Self::y_of(j), self.fixed[n],
                            (j + 1 < self.ny).then(|| self.fixed[self.idx(l, i, j + 1)]), (j > 0).then(|| self.fixed[self.idx(l, i, j - 1)]));
                    }
                    Failure { net: net.name.clone(), reason: format!("no path to its {} remaining terminal(s):{why}", groups.len()) }
                })?;
            let end = *path.last().unwrap();
            let (g, ci) = targets[&end];
            if first_chosen.is_none() {
                if let Some(c) = src_tag {
                    first_chosen = Some(c);
                    stubs.extend(first[c].1.clone());
                    if in_tree.insert(first[c].0) {
                        tree.push(first[c].0);
                    }
                }
            }
            stubs.extend(groups[g][ci].1.clone());
            let mut added = Vec::new();
            for &n in &path {
                if in_tree.insert(n) {
                    tree.push(n);
                    added.push(n);
                }
            }
            groups.remove(g);
            // The tree only grows: after the first path, add each new path.
            if tree_sources {
                sources.extend(added.into_iter().map(|n| (n, usize::MAX)));
            } else {
                sources = tree.iter().map(|&n| (n, usize::MAX)).collect();
                tree_sources = true;
            }
        }
        if first_chosen.is_none() {
            // Single terminal: nothing to route.
            if let Some((n, s)) = first.into_iter().next() {
                tree.push(n);
                stubs.extend(s);
            }
        }
        Ok((tree, stubs))
    }

    /// Shortest path from any source to any target. State: node and whether
    /// it was entered by a via (then no second via straight away on met3/met4).
    fn astar(&self, k: u32, sources: &[(usize, usize)], targets: &HashMap<usize, (usize, usize)>, present: i64) -> Option<(Vec<usize>, Option<usize>)> {
        let n_nodes = self.users.len();
        SCRATCH.with(|sc| {
            let mut sc = sc.borrow_mut();
            sc.reset(2 * n_nodes);
            self.astar_in(&mut sc, k, sources, targets, present)
        })
    }

    fn astar_in(&self, sc: &mut Scratch, k: u32, sources: &[(usize, usize)], targets: &HashMap<usize, (usize, usize)>, present: i64) -> Option<(Vec<usize>, Option<usize>)> {
        let n_nodes = self.users.len();
        let st = |n: usize, via: bool| 2 * n + usize::from(via);
        let mut heap = BinaryHeap::new();
        let tcoords: Vec<(i64, i64)> = targets.keys().map(|&n| {
            let (_, i, j) = self.coords(n);
            (Self::x_of(i), Self::y_of(j))
        }).collect();
        // Manhattan distance to the nearest target (a lower bound).
        let h = |n: usize| -> i64 {
            let (_, i, j) = self.coords(n);
            let (x, y) = (Self::x_of(i), Self::y_of(j));
            tcoords.iter().map(|(tx, ty)| (tx - x).abs() + (ty - y).abs()).min().unwrap_or(0)
        };
        for &(s, t) in sources {
            if self.cost_of(k, s, present).is_none() && self.fixed[s] != k as i32 {
                continue;
            }
            sc.set(st(s, false), 0, u32::MAX, t);
            heap.push(Reverse((h(s), 0i64, s, false)));
        }
        while let Some(Reverse((_, d, n, via))) = heap.pop() {
            if sc.dist[st(n, via)] < d {
                continue;
            }
            if targets.contains_key(&n) {
                let mut path = vec![n];
                let mut cur = st(n, via);
                while sc.prev[cur] != u32::MAX {
                    cur = sc.prev[cur] as usize;
                    path.push(cur / 2);
                }
                path.reverse();
                path.dedup();
                let t = Some(sc.tag[cur]).filter(|&t| t != usize::MAX);
                return Some((path, t));
            }
            let (l, i, j) = self.coords(n);
            let mut next: Vec<(usize, bool, i64)> = Vec::with_capacity(6);
            match l {
                0 | 2 => {
                    let step = if l == 0 { M3_PITCH } else { M3_PITCH + 200 };
                    if j > 0 {
                        next.push((self.idx(l, i, j - 1), false, step));
                    }
                    if j + 1 < self.ny {
                        next.push((self.idx(l, i, j + 1), false, step));
                    }
                }
                _ => {
                    if i > 0 {
                        next.push((self.idx(1, i - 1, j), false, SITE));
                    }
                    if i + 1 < self.nx {
                        next.push((self.idx(1, i + 1, j), false, SITE));
                    }
                }
            }
            let may_via = !(via && l != 0);
            if may_via {
                if l == 0 || l == 2 {
                    next.push((self.idx(1, i, j), true, VIA_COST));
                } else {
                    next.push((self.idx(0, i, j), true, VIA_COST));
                    if self.usable(2, i) {
                        next.push((self.idx(2, i, j), true, VIA_COST));
                    }
                }
            }
            for (m, v, step) in next {
                debug_assert!(m < n_nodes);
                // Leaving met3/met4 right after arriving by via breaks the minimum run.
                if v && via && l != 0 {
                    continue;
                }
                let Some(c) = self.cost_of(k, m, present) else { continue };
                // A via down to met2 from a one-node met3/met4 run is also too short.
                if v && l != 0 && via {
                    continue;
                }
                let nd = d + step * c;
                let key = st(m, v);
                if nd < sc.dist[key] {
                    let t = sc.tag[st(n, via)];
                    sc.set(key, nd, st(n, via) as u32, t);
                    heap.push(Reverse((nd + h(m), nd, m, v)));
                }
            }
        }
        None
    }

    /// Wires and vias for a set of tree nodes (neighbouring nodes of the net
    /// are joined; a node on two layers gets a via).
    fn shapes(&self, nodes: &[usize], stubs: &[Shape]) -> Vec<Shape> {
        let set: std::collections::HashSet<usize> = nodes.iter().copied().collect();
        let mut out: Vec<Shape> = stubs.to_vec();
        for &n in nodes {
            let (l, i, j) = self.coords(n);
            let p = (Self::x_of(i), Self::y_of(j));
            match l {
                0 | 2 => {
                    if j + 1 < self.ny && set.contains(&self.idx(l, i, j + 1)) {
                        out.push(Shape::Wire(LAYERS[l], p, (p.0, Self::y_of(j + 1))));
                    }
                }
                _ => {
                    if i + 1 < self.nx && set.contains(&self.idx(1, i + 1, j)) {
                        out.push(Shape::Wire(Layer::Met3, p, (Self::x_of(i + 1), p.1)));
                    }
                }
            }
            if l == 1 {
                if set.contains(&self.idx(0, i, j)) {
                    out.push(Shape::Via(Layer::Met2, "M2M3_PR", p));
                }
                if self.usable(2, i) && set.contains(&self.idx(2, i, j)) {
                    out.push(Shape::Via(Layer::Met3, "M3M4_PR", p));
                }
            }
        }
        // met3 runs as rectangles as tall as the via pads, so no notch
        // opens between two pads of one run.
        merge(out)
            .into_iter()
            .map(|s| match s {
                Shape::Wire(Layer::Met3, a, b) => Shape::Rect(Layer::Met3, (a.0.min(b.0) - 190, a.1 - 165, a.0.max(b.0) + 190, a.1 + 165)),
                s => s,
            })
            .collect()
    }
}

/// Join collinear touching wires so the DEF stays short.
fn merge(shapes: Vec<Shape>) -> Vec<Shape> {
    let mut wires: HashMap<(Layer, bool, i64), Vec<(i64, i64)>> = HashMap::new();
    let mut rest = Vec::new();
    for s in shapes {
        match s {
            Shape::Wire(l, a, b) if a.0 == b.0 => wires.entry((l, true, a.0)).or_default().push((a.1.min(b.1), a.1.max(b.1))),
            Shape::Wire(l, a, b) if a.1 == b.1 => wires.entry((l, false, a.1)).or_default().push((a.0.min(b.0), a.0.max(b.0))),
            other => rest.push(other),
        }
    }
    let mut keys: Vec<_> = wires.keys().copied().collect();
    keys.sort();
    let mut out = Vec::new();
    for key in keys {
        let mut segs = wires.remove(&key).unwrap();
        segs.sort();
        let mut cur = segs[0];
        for s in segs.into_iter().skip(1) {
            if s.0 <= cur.1 {
                cur.1 = cur.1.max(s.1);
            } else {
                out.push(seg(key, cur));
                cur = s;
            }
        }
        out.push(seg(key, cur));
    }
    out.extend(rest);
    out
}

fn seg((l, vertical, c): (Layer, bool, i64), (a, b): (i64, i64)) -> Shape {
    if vertical { Shape::Wire(l, (c, a), (c, b)) } else { Shape::Wire(l, (a, c), (b, c)) }
}
