//! A placed-and-routed layout and its file views: DEF, LEF, structural
//! Verilog and SPICE. Coordinates are integer nanometres on the sky130 grids
//! (sites 460 nm, rows 2720 nm, met2 tracks every 460 nm, met3 every 680 nm).
//! The DEF carries the routing, for Magic to turn into GDS and check.

use crate::cells;
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub const SITE: i64 = 460;
pub const ROW: i64 = 2720;
/// met2 (and met4) tracks: x = TRACK_X0 + i * SITE.
pub const TRACK_X0: i64 = 230;
/// met3 tracks: y = M3_Y0 + j * M3_PITCH.
pub const M3_Y0: i64 = 340;
pub const M3_PITCH: i64 = 680;
pub const LIB: &str = "sky130_fd_sc_hd__";
/// How far past a DRC stripe's band its DEF reaches: further than any rule
/// (n-well spacing 1.27 µm, wide-metal spacing), so errors inside the band
/// are exactly those of the whole layout.
pub const DRC_HALO: i64 = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    Li1,
    Met1,
    Met2,
    Met3,
    Met4,
}

impl Layer {
    pub fn name(self) -> &'static str {
        match self {
            Layer::Li1 => "li1",
            Layer::Met1 => "met1",
            Layer::Met2 => "met2",
            Layer::Met3 => "met3",
            Layer::Met4 => "met4",
        }
    }
}

/// A piece of routing: a wire centre line (default width) or a via.
#[derive(Clone, Debug)]
pub enum Shape {
    Wire(Layer, (i64, i64), (i64, i64)),
    /// Via by name (tech LEF or one of the layout's own), placed at a point.
    /// The layer is the lowest metal it touches (DEF convention).
    Via(Layer, &'static str, (i64, i64)),
    /// A rectangle (x0, y0, x1, y1), for wide metal.
    Rect(Layer, (i64, i64, i64, i64)),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orient {
    N,
    FS,
    /// Turned a quarter: clockwise (E, FE) or counterclockwise (W, FW).
    /// FE is mirrored about the y axis then turned counterclockwise, FW
    /// mirrored about the x axis then turned (OpenDB MYR90, MXR90).
    E,
    FW,
    W,
    FE,
}

impl Orient {
    pub fn of_row(row: i64) -> Orient {
        if row % 2 == 0 { Orient::N } else { Orient::FS }
    }
    pub fn name(self) -> &'static str {
        match self {
            Orient::N => "N",
            Orient::FS => "FS",
            Orient::E => "E",
            Orient::FW => "FW",
            Orient::W => "W",
            Orient::FE => "FE",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Inst {
    pub name: String,
    pub cell: &'static cells::Cell,
    pub x: i64,
    pub y: i64,
    pub orient: Orient,
}

impl Inst {
    /// A cell-relative y in die coordinates.
    pub fn y_of(&self, cy: i64) -> i64 {
        match self.orient {
            Orient::N => self.y + cy,
            Orient::FS => self.y + ROW - cy,
            _ => unreachable!("cell pins are looked up before a layout is turned"),
        }
    }
    /// The pin's via spot: met2 track x, contact x, y, met1 pin.
    pub fn pin(&self, pin: &str) -> (i64, i64, i64, bool) {
        let p = self.cell.pins.iter().find(|p| p.0 == pin).unwrap_or_else(|| panic!("{} has no pin {pin}", self.cell.name));
        (self.x + p.1, self.x + p.2, self.y_of(p.3), p.4)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    Input,
    Output,
    Inout,
}

/// A macro pin: a rectangle on one layer at the die edge.
#[derive(Clone, Debug)]
pub struct Pin {
    pub name: String,
    pub dir: Dir,
    pub layer: Layer,
    pub rect: (i64, i64, i64, i64),
    pub power: Option<&'static str>,
}

#[derive(Default, Clone, Debug)]
pub struct Net {
    pub conns: Vec<(String, &'static str)>,
    pub shapes: Vec<Shape>,
}

/// A custom via: rectangles per layer around its origin.
#[derive(Clone, Debug)]
pub struct ViaDef {
    pub name: &'static str,
    pub rects: Vec<(Layer, &'static str, (i64, i64, i64, i64))>,
}

#[derive(Default, Debug)]
pub struct Layout {
    pub name: String,
    pub die: (i64, i64),
    pub insts: Vec<Inst>,
    pub nets: BTreeMap<String, Net>,
    pub pins: Vec<Pin>,
    /// VPWR and VGND routing.
    pub power: BTreeMap<&'static str, Vec<Shape>>,
    pub vias: BTreeMap<&'static str, ViaDef>,
    /// Netlist ports in order: name, direction, bits (0 = scalar).
    pub ports: Vec<(String, Dir, u32)>,
    /// The LEF obstructs met4 only where there is met4.
    pub open_met4: bool,
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

impl Layout {
    pub fn place(&mut self, name: impl Into<String>, cell: &str, x: i64, row: i64, y0: i64) -> usize {
        self.insts.push(Inst { name: name.into(), cell: cells::cell(cell), x, y: y0 + row * ROW, orient: Orient::of_row(row) });
        self.insts.len() - 1
    }

    pub fn net(&mut self, name: &str) -> &mut Net {
        self.nets.entry(name.to_owned()).or_default()
    }

    pub fn connect(&mut self, inst: usize, pin: &'static str, net: &str) {
        let n = self.insts[inst].name.clone();
        self.net(net).conns.push((n, pin));
    }

    /// Via from a pin's li1 (or met1) up to a met2 pad on its track; the
    /// pad's centre is returned. A met1 strap joins contact and track when
    /// they differ (one custom via per offset, so the pad is one rectangle).
    pub fn pin_access(&mut self, inst: usize, pin: &'static str, net: &str) -> (i64, i64) {
        let (xt, xc, y, met1) = self.insts[inst].pin(pin);
        self.connect(inst, pin, net);
        let via = if met1 { "M1M2_PR" } else { self.access_via(xc - xt) };
        self.net(net).shapes.push(Shape::Via(if met1 { Layer::Met1 } else { Layer::Li1 }, via, (xt, y)));
        (xt, y)
    }

    /// li1 contact at `dx` from a met2 via, with one met1 rectangle under both.
    pub fn access_via(&mut self, dx: i64) -> &'static str {
        let name = leak(format!("NC_PA_{}{}", if dx < 0 { "M" } else { "" }, dx.abs()));
        self.vias.entry(name).or_insert_with(|| ViaDef {
            name,
            rects: vec![
                (Layer::Li1, "li1", (dx - 85, -85, dx + 85, 85)),
                (Layer::Li1, "mcon", (dx - 85, -85, dx + 85, 85)),
                (Layer::Met1, "met1", ((dx - 145).min(-160), -130, (dx + 145).max(160), 130)),
                (Layer::Met1, "via", (-75, -75, 75, 75)),
                (Layer::Met2, "met2", (-130, -160, 130, 160)),
            ],
        });
        name
    }

    /// Adds a shape to a net. A Rect on a signal net is written to the DEF as
    /// special wiring of that net (a flush stripe): OpenROAD refuses a VIA
    /// with fewer than three shapes, and plain routing has no wide segments.
    pub fn add(&mut self, net: &str, shape: Shape) {
        self.net(net).shapes.push(shape);
    }

    /// Closes short gaps between met2 pads of one net (via landings, access
    /// pads, patches): two pads closer than the spacing rule along a wire
    /// leave a notch Magic flags (met2.2). The fill spans the pads' common width.
    pub fn fill_met2_notches(&mut self) {
        // Up to 0.4 µm: no other net fits in a gap that narrow (0.14 wide,
        // 0.14 from each side), and it closes small holes (met2.7).
        self.fill_notches(Layer::Met2, 140, 400);
        self.fill_notches(Layer::Met3, 300, 300);
    }

    /// Same-net pads on `layer` closer than `gap` with a common side of at
    /// least `min_w` get the space between them filled.
    fn fill_notches(&mut self, layer: Layer, min_w: i64, gap: i64) {
        let mname = layer.name();
        for net in self.nets.values_mut() {
            let mut pads: Vec<(i64, i64, i64, i64)> = Vec::new();
            for sh in &net.shapes {
                match *sh {
                    Shape::Rect(l, r) if l == layer => pads.push(r),
                    // Wires: routing width, half a width past each end.
                    Shape::Wire(l, a, b) if l == layer => {
                        // Default routing widths of the tech LEF.
                        let hw = if l == Layer::Met2 || l == Layer::Met1 { 70 } else { 150 };
                        pads.push((a.0.min(b.0) - hw, a.1.min(b.1) - hw, a.0.max(b.0) + hw, a.1.max(b.1) + hw));
                    }
                    Shape::Via(_, name, (x, y)) => {
                        let rel = match self.vias.get(name) {
                            Some(v) => v.rects.iter().find(|(l, m, _)| *l == layer && *m == mname).map(|r| r.2),
                            None => match (name, layer) {
                                ("M1M2_PR", Layer::Met2) => Some((-130, -160, 130, 160)),
                                ("M2M3_PR", Layer::Met2) => Some((-140, -185, 140, 185)),
                                ("M2M3_PR", Layer::Met3) => Some((-165, -165, 165, 165)),
                                ("M3M4_PR", Layer::Met3) => Some((-190, -160, 190, 160)),
                                _ => None,
                            },
                        };
                        if let Some(r) = rel {
                            pads.push((x + r.0, y + r.1, x + r.2, y + r.3));
                        }
                    }
                    _ => {}
                }
            }
            let mut fills = Vec::new();
            for (i, a) in pads.iter().enumerate() {
                for b in &pads[i + 1..] {
                    let (lo, hi) = if a.1 <= b.1 { (a, b) } else { (b, a) };
                    let (ox0, ox1) = (lo.0.max(hi.0), lo.2.min(hi.2));
                    if ox1 - ox0 >= min_w && hi.1 > lo.3 && hi.1 - lo.3 < gap {
                        fills.push((ox0, lo.3, ox1, hi.1));
                    }
                    let (lt, rt) = if a.0 <= b.0 { (a, b) } else { (b, a) };
                    let (oy0, oy1) = (lt.1.max(rt.1), lt.3.min(rt.3));
                    if oy1 - oy0 >= min_w && rt.0 > lt.2 && rt.0 - lt.2 < gap {
                        fills.push((lt.2, oy0, rt.0, oy1));
                    }
                }
            }
            // A fill can leave a notch of its own against another pad, over
            // a narrower overlap; it is filled where a third pad runs flush
            // along the gap's side (a pad half over a wire's end, say), so
            // the filled gap is part of that pad's width.
            let n = pads.len();
            pads.extend(fills.iter().copied());
            // (Not where metal already covers the gap.)
            let flush = |f: (i64, i64, i64, i64)| {
                pads.iter().any(|p| (p.2 == f.0 || p.0 == f.2) && p.1 <= f.1 && p.3 >= f.3 || (p.3 == f.1 || p.1 == f.3) && p.0 <= f.0 && p.2 >= f.2)
                    && !pads.iter().any(|p| p.0 < f.2 && p.2 > f.0 && p.1 < f.3 && p.3 > f.1)
            };
            for (i, a) in pads.iter().enumerate().skip(n) {
                for b in &pads[..i] {
                    let (lo, hi) = if a.1 <= b.1 { (a, b) } else { (b, a) };
                    let (ox0, ox1) = (lo.0.max(hi.0), lo.2.min(hi.2));
                    if ox1 > ox0 && ox1 - ox0 < min_w && hi.1 > lo.3 && hi.1 - lo.3 < min_w && flush((ox0, lo.3, ox1, hi.1)) {
                        fills.push((ox0, lo.3, ox1, hi.1));
                    }
                    let (lt, rt) = if a.0 <= b.0 { (a, b) } else { (b, a) };
                    let (oy0, oy1) = (lt.1.max(rt.1), lt.3.min(rt.3));
                    if oy1 > oy0 && oy1 - oy0 < min_w && rt.0 > lt.2 && rt.0 - lt.2 < min_w && flush((lt.2, oy0, rt.0, oy1)) {
                        fills.push((lt.2, oy0, rt.0, oy1));
                    }
                }
            }
            fills.sort();
            fills.dedup();
            net.shapes.extend(fills.into_iter().map(|r| Shape::Rect(layer, r)));
        }
    }

    /// Turns the finished layout a quarter: clockwise (`cw`) or counter-
    /// clockwise, about the die, which swaps its width and height. Cells
    /// turn with it (DEF orientations E/FE or W/FW), the tech LEF's vias
    /// become their `_R` forms (each is symmetric under a half turn, so one
    /// quarter form serves both ways) and the layout's own vias turn.
    pub fn turn(&mut self, cw: bool) {
        let (w, h) = self.die;
        let pt = |(x, y): (i64, i64)| if cw { (y, w - x) } else { (h - y, x) };
        let rect = |(x0, y0, x1, y1): (i64, i64, i64, i64)| {
            let (a, b) = (pt((x0, y0)), pt((x1, y1)));
            (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
        };
        let vec = |(dx0, dy0, dx1, dy1): (i64, i64, i64, i64)| {
            let (a, b) = if cw { ((dy0, -dx0), (dy1, -dx1)) } else { ((-dy0, dx0), (-dy1, dx1)) };
            (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
        };
        let via = |v: &'static str| -> &'static str {
            match v {
                "L1M1_PR" => "L1M1_PR_R",
                "M1M2_PR" => "M1M2_PR_R",
                "M2M3_PR" => "M2M3_PR_R",
                "M3M4_PR" => "M3M4_PR_R",
                other => other,
            }
        };
        let shape = |sh: &Shape| match *sh {
            Shape::Wire(l, a, b) => Shape::Wire(l, pt(a), pt(b)),
            Shape::Via(l, v, p) => Shape::Via(l, via(v), pt(p)),
            Shape::Rect(l, r) => Shape::Rect(l, rect(r)),
        };
        for i in &mut self.insts {
            let r = rect((i.x, i.y, i.x + i.cell.width, i.y + ROW));
            (i.x, i.y) = (r.0, r.1);
            i.orient = match (i.orient, cw) {
                (Orient::N, true) => Orient::E,
                (Orient::FS, true) => Orient::FE,
                (Orient::N, false) => Orient::W,
                (Orient::FS, false) => Orient::FW,
                (o, _) => panic!("layout turned twice ({o:?})"),
            };
        }
        for n in self.nets.values_mut() {
            n.shapes = n.shapes.iter().map(shape).collect();
        }
        for v in self.power.values_mut() {
            *v = v.iter().map(shape).collect();
        }
        for p in &mut self.pins {
            p.rect = rect(p.rect);
        }
        for v in self.vias.values_mut() {
            for r in &mut v.rects {
                r.2 = vec(r.2);
            }
        }
        self.die = (h, w);
    }

    /// Mirrors the finished layout top to bottom: cells change between N and
    /// FS, and the layout's own vias mirror (the tech LEF's are symmetric).
    /// Before [`Layout::turn`], if both.
    pub fn flip(&mut self) {
        let h = self.die.1;
        let pt = |(x, y): (i64, i64)| (x, h - y);
        let rect = |(x0, y0, x1, y1): (i64, i64, i64, i64)| (x0, h - y1, x1, h - y0);
        let shape = |sh: &Shape| match *sh {
            Shape::Wire(l, a, b) => Shape::Wire(l, pt(a), pt(b)),
            Shape::Via(l, v, p) => Shape::Via(l, v, pt(p)),
            Shape::Rect(l, r) => Shape::Rect(l, rect(r)),
        };
        for i in &mut self.insts {
            i.y = h - i.y - ROW;
            i.orient = match i.orient {
                Orient::N => Orient::FS,
                Orient::FS => Orient::N,
                o => panic!("a turned layout is not flipped ({o:?})"),
            };
        }
        for n in self.nets.values_mut() {
            n.shapes = n.shapes.iter().map(shape).collect();
        }
        for v in self.power.values_mut() {
            *v = v.iter().map(shape).collect();
        }
        for p in &mut self.pins {
            p.rect = rect(p.rect);
        }
        for v in self.vias.values_mut() {
            for r in &mut v.rects {
                r.2 = (r.2.0, -r.2.3, r.2.2, -r.2.1);
            }
        }
    }

    /// A rectangle as [`Layout::flip`] moves it.
    pub fn flipped_rect(die: (i64, i64), (x0, y0, x1, y1): (i64, i64, i64, i64)) -> (i64, i64, i64, i64) {
        (x0, die.1 - y1, x1, die.1 - y0)
    }

    /// A rectangle as [`Layout::turn`] moves it (die before the turn).
    pub fn turned_rect(die: (i64, i64), cw: bool, (x0, y0, x1, y1): (i64, i64, i64, i64)) -> (i64, i64, i64, i64) {
        let (w, h) = die;
        let pt = |(x, y): (i64, i64)| if cw { (y, w - x) } else { (h - y, x) };
        let (a, b) = (pt((x0, y0)), pt((x1, y1)));
        (a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1))
    }

    /// From a pin's met2 pad to a row line: up met2 to one on met3, or along
    /// met1 to one on met1.
    pub fn to_line(&mut self, net: &str, (x, y): (i64, i64), (layer, line_y): (Layer, i64)) {
        match layer {
            Layer::Met3 => {
                self.add(net, Shape::Rect(Layer::Met2, (x - 130, y.min(line_y), x + 130, y.max(line_y))));
                self.add(net, Shape::Via(Layer::Met2, "M2M3_PR", (x, line_y)));
            }
            _ => self.wire(net, Layer::Met1, (x, y), (x, line_y)),
        }
    }

    /// Every piece of signal wiring on met4, as drawn (wires with their
    /// ends, via pads). Power on met4 is all pins.
    pub fn met4_wiring(&self) -> Vec<(i64, i64, i64, i64)> {
        let mut out: Vec<(i64, i64, i64, i64)> = Vec::new();
        for sh in self.nets.values().flat_map(|n| &n.shapes) {
            match *sh {
                Shape::Wire(Layer::Met4, a, b) => out.push((a.0.min(b.0) - 150, a.1.min(b.1) - 150, a.0.max(b.0) + 150, a.1.max(b.1) + 150)),
                Shape::Rect(Layer::Met4, r) => out.push(r),
                Shape::Via(Layer::Met3, _, (x, y)) => out.push((x - 165, y - 165, x + 165, y + 165)),
                _ => {}
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    pub fn wire(&mut self, net: &str, layer: Layer, a: (i64, i64), b: (i64, i64)) {
        if a != b {
            self.add(net, Shape::Wire(layer, a, b));
        }
    }

    pub fn def(&self) -> String {
        self.def_window(None)
    }

    /// The part of the layout touching the horizontal band `y0..y1` (whole
    /// cells and whole wire segments), for checking DRC in stripes: errors
    /// are real only well inside the band (`DRC_HALO` from its edges).
    pub fn def_window(&self, win: Option<(i64, i64)>) -> String {
        let hit = |a: i64, b: i64| win.is_none_or(|(y0, y1)| a.min(b) <= y1 && a.max(b) >= y0);
        let inst_in = |i: &Inst| {
            let h = if matches!(i.orient, Orient::N | Orient::FS) { ROW } else { i.cell.width };
            hit(i.y, i.y + h)
        };
        let shape_in = |sh: &Shape| match *sh {
            Shape::Wire(_, a, b) => hit(a.1, b.1),
            Shape::Via(_, _, p) => hit(p.1 - 500, p.1 + 500),
            Shape::Rect(_, r) => hit(r.1, r.3),
        };
        let kept: std::collections::HashSet<&str> = self.insts.iter().filter(|i| inst_in(i)).map(|i| i.name.as_str()).collect();
        let mut s = String::new();
        let _ = writeln!(s, "VERSION 5.8 ;\nDIVIDERCHAR \"/\" ;\nBUSBITCHARS \"[]\" ;\nDESIGN {} ;\nUNITS DISTANCE MICRONS 1000 ;", self.name);
        let _ = writeln!(s, "DIEAREA ( 0 0 ) ( {} {} ) ;", self.die.0, self.die.1);
        if !self.vias.is_empty() {
            let _ = writeln!(s, "VIAS {} ;", self.vias.len());
            for v in self.vias.values() {
                let rects: Vec<String> = v.rects.iter().map(|(_, l, r)| format!("+ RECT {l} ( {} {} ) ( {} {} )", r.0, r.1, r.2, r.3)).collect();
                let _ = writeln!(s, "  - {} {} ;", v.name, rects.join(" "));
            }
            let _ = writeln!(s, "END VIAS");
        }
        let _ = writeln!(s, "COMPONENTS {} ;", kept.len());
        for i in self.insts.iter().filter(|i| kept.contains(i.name.as_str())) {
            let _ = writeln!(s, "  - {} {LIB}{} + PLACED ( {} {} ) {} ;", i.name, i.cell.name, i.x, i.y, i.orient.name());
        }
        let _ = writeln!(s, "END COMPONENTS");
        let mut by_name: Vec<(&str, Vec<&Pin>)> = Vec::new();
        for p in self.pins.iter().filter(|p| hit(p.rect.1, p.rect.3)) {
            match by_name.iter_mut().find(|(n, _)| *n == p.name) {
                Some((_, v)) => v.push(p),
                None => by_name.push((p.name.as_str(), vec![p])),
            }
        }
        let _ = writeln!(s, "PINS {} ;", by_name.len());
        for (name, ps) in &by_name {
            let p = ps[0];
            let dir = match p.dir {
                Dir::Input => "INPUT",
                Dir::Output => "OUTPUT",
                Dir::Inout => "INOUT",
            };
            let (special, usage) = match p.power {
                Some(u) => (" + SPECIAL", u),
                None => ("", "SIGNAL"),
            };
            let mut line = format!("  - {name} + NET {name}{special} + DIRECTION {dir} + USE {usage}");
            for p in ps {
                let (cx, cy) = ((p.rect.0 + p.rect.2) / 2, (p.rect.1 + p.rect.3) / 2);
                let _ = write!(
                    line,
                    "\n    + PORT + LAYER {} ( {} {} ) ( {} {} ) + FIXED ( {cx} {cy} ) N",
                    p.layer.name(),
                    p.rect.0 - cx,
                    p.rect.1 - cy,
                    p.rect.2 - cx,
                    p.rect.3 - cy
                );
            }
            let _ = writeln!(s, "{line} ;");
        }
        let _ = writeln!(s, "END PINS");
        let shape = |sh: &Shape| match sh {
            Shape::Wire(l, a, b) => {
                let bx = if b.0 == a.0 { "*".to_string() } else { b.0.to_string() };
                let by = if b.1 == a.1 { "*".to_string() } else { b.1.to_string() };
                format!("{} ( {} {} ) ( {bx} {by} )", l.name(), a.0, a.1)
            }
            Shape::Via(l, v, p) => format!("{} ( {} {} ) {v}", l.name(), p.0, p.1),
            Shape::Rect(l, r) => {
                let (cx, cy) = ((r.0 + r.2) / 2, (r.1 + r.3) / 2);
                format!("{} ( {cx} {cy} ) RECT ( {} {} {} {} )", l.name(), r.0 - cx, r.1 - cy, r.2 - cx, r.3 - cy)
            }
        };
        let pinned: std::collections::HashSet<&str> = by_name.iter().map(|(n, _)| *n).collect();
        let nets: Vec<(&String, &Net)> = self
            .nets
            .iter()
            .filter(|(n, net)| win.is_none() || pinned.contains(n.as_str()) || net.conns.iter().any(|(i, _)| kept.contains(i.as_str())) || net.shapes.iter().any(shape_in))
            .collect();
        let _ = writeln!(s, "NETS {} ;", nets.len());
        for (name, net) in nets {
            let mut line = format!("  - {name}");
            if pinned.contains(name.as_str()) {
                let _ = write!(line, " ( PIN {name} )");
            }
            for (i, p) in net.conns.iter().filter(|(i, _)| kept.contains(i.as_str())) {
                let _ = write!(line, " ( {i} {p} )");
            }
            let routes: Vec<String> = net.shapes.iter().filter(|sh| !matches!(sh, Shape::Rect(..)) && shape_in(sh)).map(shape).collect();
            if !routes.is_empty() {
                let _ = write!(line, "\n    + ROUTED {}", routes.join("\n    NEW "));
            }
            let _ = writeln!(s, "{line} ;");
        }
        let _ = writeln!(s, "END NETS");
        // Wide patches of signal nets, as special wiring of the same nets.
        let patches: Vec<(&String, Vec<Shape>)> = self
            .nets
            .iter()
            .map(|(n, net)| (n, net.shapes.iter().filter(|sh| matches!(sh, Shape::Rect(..)) && shape_in(sh)).cloned().collect::<Vec<_>>()))
            .filter(|(_, v)| !v.is_empty())
            .collect();
        let _ = writeln!(s, "SPECIALNETS {} ;", self.power.len() + patches.len());
        let entries = self
            .power
            .iter()
            .map(|(n, v)| (n.to_string(), v.iter().filter(|sh| shape_in(sh)).cloned().collect::<Vec<_>>(), true))
            .chain(patches.into_iter().map(|(n, v)| (n.clone(), v, false)));
        for (name, shapes, is_power) in entries {
            let shapes = &shapes;
            let mut line = if is_power {
                let usage = if name == "VGND" { "GROUND" } else { "POWER" };
                format!("  - {name} ( PIN {name} ) ( * {name} ) + USE {usage}")
            } else {
                format!("  - {name} + USE SIGNAL")
            };
            let routes: Vec<String> = shapes
                .iter()
                .map(|sh| match sh {
                    Shape::Wire(l, a, b) => {
                        let bx = if b.0 == a.0 { "*".to_string() } else { b.0.to_string() };
                        let by = if b.1 == a.1 { "*".to_string() } else { b.1.to_string() };
                        format!("{} {} + SHAPE STRIPE ( {} {} ) ( {bx} {by} )", l.name(), special_width(*l), a.0, a.1)
                    }
                    Shape::Via(l, v, p) => format!("{} 0 ( {} {} ) {v}", l.name(), p.0, p.1),
                    Shape::Rect(l, r) => {
                        let (w, h) = (r.2 - r.0, r.3 - r.1);
                        if w >= h {
                            format!("{} {h} + SHAPE STRIPE ( {} {} ) ( {} * )", l.name(), r.0, (r.1 + r.3) / 2, r.2)
                        } else {
                            format!("{} {w} + SHAPE STRIPE ( {} {} ) ( * {} )", l.name(), (r.0 + r.2) / 2, r.1, r.3)
                        }
                    }
                })
                .collect();
            if !routes.is_empty() {
                let _ = write!(line, "\n    + ROUTED {}", routes.join("\n    NEW "));
            }
            let _ = writeln!(s, "{line} ;");
        }
        let _ = writeln!(s, "END SPECIALNETS\nEND DESIGN");
        s
    }

    /// Structural netlist. With `power`, cells get VPWR/VGND/VPB/VNB pins and
    /// the module power ports (for LVS); taps and fills are listed only then.
    pub fn verilog(&self, power: bool, generator: &str) -> String {
        let mut s = String::new();
        let mut names: Vec<String> = self.ports.iter().map(|p| p.0.clone()).collect();
        if power {
            names.extend(["VPWR".to_string(), "VGND".to_string()]);
        }
        let _ = writeln!(s, "// {}: placed and routed by {generator}.\nmodule {} ({});", self.name, self.name, names.join(", "));
        if power {
            let _ = writeln!(s, "  inout VPWR;\n  inout VGND;");
        }
        for (n, d, bits) in &self.ports {
            let d = match d {
                Dir::Input => "input",
                Dir::Output => "output",
                Dir::Inout => "inout",
            };
            let range = if *bits > 0 { format!(" [{}:0]", bits - 1) } else { String::new() };
            let _ = writeln!(s, "  {d}{range} {n};");
        }
        let is_port = |n: &str| self.ports.iter().any(|p| p.0 == n || (p.2 > 0 && n.starts_with(&format!("{}[", p.0))));
        let mut pin_nets: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
        for (net, n) in &self.nets {
            if !is_port(net) {
                let _ = writeln!(s, "  wire {};", escape(net));
            }
            for (i, p) in &n.conns {
                pin_nets.entry(i.as_str()).or_default().push((p, net.as_str()));
            }
        }
        for i in &self.insts {
            let mut conns: Vec<String> = pin_nets.get(i.name.as_str()).map(|v| v.iter().map(|(p, n)| format!(".{p}({})", escape(n))).collect()).unwrap_or_default();
            if conns.is_empty() && !power {
                continue;
            }
            if power {
                if i.cell.name.starts_with("fill_") {
                    continue;
                }
                if i.cell.name.starts_with("tap") {
                    conns = vec![".VPWR(VPWR)".into(), ".VGND(VGND)".into()];
                } else {
                    conns.extend([".VPWR(VPWR)".into(), ".VGND(VGND)".into(), ".VPB(VPWR)".into(), ".VNB(VGND)".into()]);
                }
            }
            let _ = writeln!(s, "  {LIB}{} {} ({});", i.cell.name, i.name, conns.join(", "));
        }
        let _ = writeln!(s, "endmodule");
        s
    }

    /// SPICE netlist of the placed cells (fills left out: they hold no
    /// devices). Cells are subcircuits of the PDK's `sky130_fd_sc_hd.spice`,
    /// whose pins go inputs, supplies, outputs, each in name order.
    pub fn spice(&self, generator: &str) -> String {
        const OUTPUTS: [&str; 7] = ["GCLK", "HI", "LO", "Q", "X", "Y", "Z"];
        let mut s = format!("* {}: placed and routed by {generator}.\n* Cells: sky130_fd_sc_hd.spice from the PDK.\n", self.name);
        let mut line = |words: Vec<String>| {
            // Continuation lines keep each under 100 columns.
            let mut len = 0;
            for (i, w) in words.iter().enumerate() {
                if len + w.len() > 98 {
                    s.push_str("\n+");
                    len = 1;
                } else if i == 0 {
                    s.push_str(w);
                    len = w.len();
                    continue;
                }
                s.push(' ');
                s.push_str(w);
                len += w.len() + 1;
            }
            s.push('\n');
        };
        let mut head = vec![".SUBCKT".to_string(), self.name.clone()];
        for (n, _, bits) in &self.ports {
            if *bits == 0 {
                head.push(n.clone());
            } else {
                head.extend((0..*bits).rev().map(|b| format!("{n}[{b}]")));
            }
        }
        head.extend(["VPWR".to_string(), "VGND".to_string()]);
        line(head);
        let mut pin_nets: BTreeMap<(&str, &str), &str> = BTreeMap::new();
        for (net, n) in &self.nets {
            for (i, p) in &n.conns {
                pin_nets.insert((i.as_str(), p), net.as_str());
            }
        }
        let mut open = 0;
        for i in self.insts.iter().filter(|i| !i.cell.name.starts_with("fill")) {
            let mut words = vec![format!("X{}", i.name)];
            if i.cell.name.starts_with("tap") {
                words.extend(["VGND".to_string(), "VPWR".to_string()]);
            } else {
                let (mut outs, mut ins): (Vec<&str>, Vec<&str>) = i.cell.pins.iter().map(|p| p.0).partition(|p| OUTPUTS.contains(p));
                ins.sort_unstable();
                outs.sort_unstable();
                let mut net = |p: &str| match pin_nets.get(&(i.name.as_str(), p)) {
                    Some(n) => n.to_string(),
                    None => {
                        open += 1;
                        format!("unconnected_{open}")
                    }
                };
                words.extend(ins.into_iter().map(&mut net));
                words.extend(["VGND", "VGND", "VPWR", "VPWR"].map(String::from));
                words.extend(outs.into_iter().map(&mut net));
            }
            words.push(format!("{LIB}{}", i.cell.name));
            line(words);
        }
        line(vec![".ENDS".to_string(), self.name.clone()]);
        s
    }
}

impl Layout {
    /// LEF abstract: pins as drawn, every routing layer obstructed except
    /// where its pins reach the edge (`edge_free`: layer and the strips, as
    /// rectangles, kept free around those pins).
    pub fn lef(&self, edge_free: &[(Layer, (i64, i64, i64, i64))]) -> String {
        let um = |v: i64| format!("{:.3}", v as f64 / 1000.0);
        let (w, h) = self.die;
        let mut s = format!(
            "VERSION 5.7 ;\nBUSBITCHARS \"[]\" ;\nDIVIDERCHAR \"/\" ;\nMACRO {n}\n  CLASS BLOCK ;\n  FOREIGN {n} ;\n  ORIGIN 0 0 ;\n  SIZE {} BY {} ;\n  SYMMETRY X Y ;\n",
            um(w),
            um(h),
            n = self.name
        );
        let mut names: Vec<&str> = Vec::new();
        for p in &self.pins {
            if !names.contains(&p.name.as_str()) {
                names.push(&p.name);
            }
        }
        for n in &names {
            let ps: Vec<&Pin> = self.pins.iter().filter(|p| p.name == *n).collect();
            let dir = match ps[0].dir {
                Dir::Input => "INPUT",
                Dir::Output => "OUTPUT",
                Dir::Inout => "INOUT",
            };
            let usage = ps[0].power.map_or("SIGNAL", |u| if u == "GROUND" { "GROUND" } else { "POWER" });
            let _ = writeln!(s, "  PIN {n}\n    DIRECTION {dir} ;\n    USE {usage} ;");
            for p in ps {
                let _ = writeln!(s, "    PORT\n      LAYER {} ;\n        RECT {} {} {} {} ;\n    END", p.layer.name(), um(p.rect.0), um(p.rect.1), um(p.rect.2), um(p.rect.3));
            }
            let _ = writeln!(s, "  END {n}");
        }
        let _ = writeln!(s, "  OBS");
        for l in [Layer::Li1, Layer::Met1, Layer::Met2, Layer::Met3, Layer::Met4] {
            let _ = writeln!(s, "    LAYER {} ;", l.name());
            // Start from the die and cut the free strips. A strip holds
            // nothing but pins, so it stays open whole: the parent can reach
            // a pin from any side and land a via on it, and the obstruction
            // (wide metal, so wide spacing) keeps its distance.
            let mut rects = vec![(0, 0, w, h)];
            if l == Layer::Met4 && self.open_met4 {
                for r in self.met4_wiring() {
                    let _ = writeln!(s, "      RECT {} {} {} {} ;", um(r.0), um(r.1), um(r.2), um(r.3));
                }
                continue;
            }
            for (_, strip) in edge_free.iter().filter(|(fl, _)| *fl == l) {
                rects = rects.into_iter().flat_map(|r| subtract(r, *strip)).collect();
            }
            if l == Layer::Met4 {
                for p in self.pins.iter().filter(|p| p.layer == l) {
                    let hr = expand(p.rect, 300);
                    rects = rects.into_iter().flat_map(|r| subtract(r, hr)).collect();
                }
            }
            for r in rects {
                if r.2 > r.0 && r.3 > r.1 {
                    let _ = writeln!(s, "      RECT {} {} {} {} ;", um(r.0), um(r.1), um(r.2), um(r.3));
                }
            }
        }
        let _ = writeln!(s, "  END\nEND {}\nEND LIBRARY", self.name);
        s
    }
}

fn expand(r: (i64, i64, i64, i64), m: i64) -> (i64, i64, i64, i64) {
    (r.0 - m, r.1 - m, r.2 + m, r.3 + m)
}

fn overlaps(a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)) -> bool {
    a.0 < b.2 && b.0 < a.2 && a.1 < b.3 && b.1 < a.3
}

/// `a` minus `b`, as up to four rectangles.
fn subtract(a: (i64, i64, i64, i64), b: (i64, i64, i64, i64)) -> Vec<(i64, i64, i64, i64)> {
    if !overlaps(a, b) {
        return vec![a];
    }
    let mut out = Vec::new();
    if b.1 > a.1 {
        out.push((a.0, a.1, a.2, b.1));
    }
    if b.3 < a.3 {
        out.push((a.0, b.3, a.2, a.3));
    }
    let (y0, y1) = (a.1.max(b.1), a.3.min(b.3));
    if b.0 > a.0 {
        out.push((a.0, y0, b.0, y1));
    }
    if b.2 < a.2 {
        out.push((b.2, y0, a.2, y1));
    }
    out
}

fn special_width(l: Layer) -> i64 {
    match l {
        Layer::Met4 => 1600,
        Layer::Met3 => 800,
        Layer::Met2 => 300,
        _ => 480,
    }
}

/// Bus bits keep their brackets; other names are plain identifiers.
fn escape(n: &str) -> String {
    n.to_owned()
}
