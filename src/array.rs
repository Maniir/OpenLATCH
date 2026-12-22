//! The latch-array macro, placed and wired by construction.
//!
//! Core: one tile per bit of each word, `dlxtp_1` (storage) followed by one
//! `einvn_0` per read port (Z = !Q when the word's read select is low). Tiles
//! of a word share a row; the same bit of every word shares a column, whose
//! tristate inverters drive one bit line per read port (a vertical met2 line).
//! Each row has a gated clock per word and a read select per port, on met3
//! (and met1 when a row needs more than four lines). Words side by side in a
//! row (`k`) interleave by bit, so bit `c` of every word in a row sits in
//! adjacent columns and the north edge picks one with a mux on the low read
//! address bits. When the row count is not a power of two an extra row,
//! never written, drives the bit lines for out-of-range read addresses so no
//! bit line floats.
//!
//! Periphery (routed by [`crate::router`]): a west strip with each row's
//! write decode gate, clock gate and read select drivers; a south strip with
//! the write data flops under their columns, the address predecoders and the
//! clock buffers; a north strip with the read muxes, output inverters and the
//! optional read flops. With every pin on one edge (`one_edge`), the read
//! logic joins the south strip and the bit lines run down to it, and the
//! controls and addresses come in on the south edge too. Power: met1 rails, met2 stripes in the tap columns,
//! met3 buses in an empty row on each side of the core, met4 straps that are
//! the macro's power pins.

use crate::router::{RouteNet, Router, Term};
use crate::{cells, index_bits, layout::{self, Dir, Inst, Layer, Layout, Pin, Shape, M3_PITCH, M3_Y0, ROW, SITE}};
use std::collections::{BTreeMap, BTreeSet};

/// The memory to build.
#[derive(Clone, Debug)]
pub struct Spec {
    pub name: String,
    pub width: u32,
    pub depth: u32,
    /// Read ports: address and data port names.
    pub reads: Vec<(String, String)>,
    pub sync_read: bool,
    pub words_per_row: Option<u32>,
    /// Rows per word (1, 2 or 4): a word folded into that many slices, each
    /// in its own bank of rows stacked over the one before.
    pub fold: u32,
    /// Turn the finished macro a quarter: 0 none, 1 clockwise, 3
    /// counterclockwise.
    pub turn: u8,
    /// Every pin on the south edge: the read logic moves south beside the
    /// write flops, and the controls and addresses come in there too.
    pub one_edge: bool,
    /// Mirror the macro top to bottom (before turning it): south pins go
    /// north.
    pub flip: bool,
    /// Bits per write enable (`byte_enable`), dividing the width; `None` or
    /// the whole width writes whole words.
    pub write_size: Option<u32>,
    /// Look for the smallest routable strips around the core instead of
    /// taking the first that route.
    pub dense: bool,
    /// The LEF obstructs met4 only where the macro has met4 (always the
    /// whole macro otherwise), so the level above can route over the rest.
    pub open_met4: bool,
}

impl Spec {
    /// One combinational read port, with the words per row picked for the
    /// squarest macro.
    pub fn new(name: impl Into<String>, width: u32, depth: u32) -> Spec {
        Spec { name: name.into(), width, depth, reads: read_names(1), sync_read: false, words_per_row: None, fold: 1, turn: 0, one_edge: false, flip: false, write_size: None, dense: false, open_met4: false }
    }

    /// Bits per write enable, when the words are written in parts.
    pub fn mask(&self) -> Option<u32> {
        self.write_size.filter(|&m| m != self.width)
    }

    /// Bits of the `byte_enable` port (0: there is none).
    pub fn write_enables(&self) -> u32 {
        self.mask().map_or(0, |m| self.width / m.max(1))
    }
}

/// Names of `n` read ports (address, data): `read_addr`, `read_data` for
/// one, numbered from 0 for more.
pub fn read_names(n: u32) -> Vec<(String, String)> {
    if n == 1 {
        vec![("read_addr".into(), "read_data".into())]
    } else {
        (0..n).map(|k| (format!("read_addr{k}"), format!("read_data{k}"))).collect()
    }
}

/// A finished macro.
#[derive(Debug)]
pub struct Built {
    pub layout: Layout,
    /// Edge strips of the LEF left unobstructed around the pins.
    pub edge_free: Vec<(Layer, (i64, i64, i64, i64))>,
    pub k: u32,
    pub rows: u32,
    pub extra_row: bool,
    pub cell_area_um2: f64,
}

/// How many cells of each sort a macro holds (fills and taps left out).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub latches: u32,
    pub clock_gates: u32,
    pub flops: u32,
    pub other: u32,
}

impl Built {
    /// Width and height, µm.
    pub fn die_um(&self) -> (f64, f64) {
        (self.layout.die.0 as f64 / 1000.0, self.layout.die.1 as f64 / 1000.0)
    }

    pub fn counts(&self) -> Counts {
        let mut c = Counts::default();
        for i in &self.layout.insts {
            match i.cell.name {
                "dlxtp_1" => c.latches += 1,
                n if n.starts_with("dlclkp") => c.clock_gates += 1,
                "dfxtp_1" => c.flops += 1,
                n if n.starts_with("fill") || n.starts_with("tap") => {}
                _ => c.other += 1,
            }
        }
        c
    }
}

/// Most rows one bit line spans (one segment, a bank of rows).
pub const SEG_ROWS: u32 = 64;
const SEG_BITS: u32 = 6;
/// Most rows: eight segments.
pub const MAX_ROWS: u32 = 8 * SEG_ROWS;
/// Lines a row can carry: four met3 tracks and two met1 tracks.
const ROW_LINES: u32 = 6;
const LATCH_SITES: i64 = 12;
const EINV_SITES: i64 = 4;
/// Sites between the west strip's cells and the core, left to fill: the row
/// lines and their router terminals live there.
const GAP_SITES: i64 = 8;
/// West margin: the pin strip (3.18 µm) and the pins' router terminals.
const MARGIN_SITES: i64 = 10;
/// East margin: nothing but the last tap column's power stripe.
const EAST_MARGIN_SITES: i64 = 6;
/// Top and bottom margin: the met2 pin strips (1.5 µm) and the pins' router
/// terminals, below the first cell row.
const MARGIN_ROWS: i64 = 1;
/// How far the met4 power straps (the macro's power pins) stop short of the
/// top and bottom edges, µm.
pub const POWER_INSET_UM: f64 = (MARGIN_ROWS * ROW) as f64 / 1000.0;
const WEST_TAP_SITES: i64 = 28;
/// Empty rows between two banks of a folded array: room for the column
/// lines' ends and the met4 routes over the banks.
const IF_ROWS: usize = 1;

fn log2(n: u32) -> u32 {
    31 - n.max(1).leading_zeros()
}

/// Words per row: the user's, or the one giving the squarest core.
pub fn shape(spec: &Spec) -> Result<u32, String> {
    let ports = spec.reads.len() as u32;
    let f = spec.fold.max(1);
    let masked = spec.mask().is_some();
    if let Some(m) = spec.mask() {
        if m == 0 || spec.width % m != 0 {
            return Err(format!("{}: write_size={m} does not divide the word size ({})", spec.name, spec.width));
        }
        if f > 1 && spec.width.div_ceil(f) % m != 0 {
            return Err(format!("{}: with rows_per_word={f} each row holds {} bits, which write_size={m} does not divide", spec.name, spec.width.div_ceil(f)));
        }
    }
    // Lines along a row: a clock per word (with write enables also one per
    // word that each group of bits has its own piece of) and a read select
    // per port.
    let row_lines = |k: u32| k * (1 + u32::from(masked)) + ports;
    if f > 1 {
        if ![2, 4].contains(&f) || spec.width < f {
            return Err(format!("{}: rows_per_word is 2 or 4, and at most the word size", spec.name));
        }
        if (f - 1) * spec.width.div_ceil(f) >= spec.width {
            return Err(format!("{}: rows_per_word={f} leaves a row of a word empty at {} bits", spec.name, spec.width));
        }
        if spec.words_per_row.is_some_and(|k| k > 1) {
            return Err(format!("{}: rows_per_word and words_per_row do not go together", spec.name));
        }
        if !(2..=SEG_ROWS).contains(&spec.depth) || row_lines(1) > ROW_LINES {
            return Err(format!("{}: rows_per_word={f} needs 2..{SEG_ROWS} words ({} here)", spec.name, spec.depth));
        }
        return Ok(1);
    }
    let fits = |k: u32| {
        let rows = spec.depth.div_ceil(k);
        row_lines(k) <= ROW_LINES && rows >= 2 && rows <= MAX_ROWS
    };
    if let Some(k) = spec.words_per_row {
        if ![1, 2, 4, 8].contains(&k) {
            return Err(format!("{}: words_per_row is 1, 2, 4 or 8, not {k}", spec.name));
        }
        if !fits(k) {
            return Err(format!(
                "{}: words_per_row={k} does not fit the tiler ({} rows, {} read ports; rows 2..{MAX_ROWS}, {} + read ports <= {ROW_LINES})",
                spec.name,
                spec.depth.div_ceil(k),
                ports,
                if masked { "2 x words per row" } else { "words per row" }
            ));
        }
        return Ok(k);
    }
    let tw = (LATCH_SITES + EINV_SITES * i64::from(ports)) as f64 * SITE as f64;
    let mut best: Option<(f64, u32)> = None;
    for k in [1u32, 2, 4, 8] {
        if !fits(k) {
            continue;
        }
        let w = f64::from(spec.width * k) * tw;
        let rows = spec.depth.div_ceil(k);
        let banks = segments(rows);
        let h = f64::from(rows + if banks > 1 { 2 * banks } else { 0 }) * ROW as f64;
        // Five or more lines per row crowd the west strip's met3: only when
        // nothing else fits.
        let score = (w / h).ln().abs() + if row_lines(k) > 4 { 2.0 } else { 0.0 };
        if best.is_none_or(|(s, _)| score < s - 1e-9) {
            best = Some((score, k));
        }
    }
    best.map(|b| b.1).ok_or_else(|| {
        format!(
            "{}: {} words x {} read ports do not fit the tiler (rows 2..{MAX_ROWS} at 1, 2, 4 or 8 words per row, {} + read ports <= {ROW_LINES})",
            spec.name, spec.depth, ports, if masked { "2 x words per row" } else { "words per row" }
        )
    })
}

/// Banks of up to [`SEG_ROWS`] rows a bit line is cut into (a power of two).
fn segments(rows: u32) -> u32 {
    if rows <= SEG_ROWS {
        1
    } else {
        1 << (index_bits(rows) - SEG_BITS)
    }
}

/// A bank of the core: a slice of the bits (folded words) or of the rows
/// (bit-line segments), with its own rows and west-strip cells.
struct Bank {
    /// First bit and bit count.
    c0: u32,
    bits: u32,
    /// First word row and row count (0 for a bank past the last word).
    r0: u32,
    nrows: u32,
    /// An extra row, never written, driving the bit lines when no row of
    /// the bank is read.
    extra: bool,
    /// Suffix of the bank's row nets (folded: the rows repeat per bank),
    /// of its extra-row nets and of its bit lines.
    rsfx: String,
    xsfx: String,
    blsfx: String,
}

/// Address bits split into predecode groups of at most three bits.
fn groups(bits: u32) -> Vec<u32> {
    match bits {
        0 => vec![],
        1..=3 => vec![bits],
        4 => vec![2, 2],
        n => {
            let mut v = vec![3; (n / 3) as usize];
            if n % 3 != 0 {
                v.push(n % 3);
            }
            v
        }
    }
}

/// Smallest strength of `base` (from `sizes`) for a fanout.
fn sized(base: &str, sizes: &[u32], fanout: usize) -> String {
    let want = match fanout {
        0..=8 => 1,
        9..=24 => 2,
        25..=64 => 4,
        65..=128 => 8,
        _ => 16,
    };
    let s = sizes.iter().copied().find(|&s| s >= want).unwrap_or(*sizes.last().unwrap());
    format!("{base}_{s}")
}

/// Free placement sites per row.
struct Placer {
    occ: Vec<Vec<(i64, i64)>>,
    lo: i64,
    hi: i64,
}

impl Placer {
    fn free(&self, row: usize, x: i64, w: i64) -> bool {
        x >= self.lo && x + w <= self.hi && self.occ[row].iter().all(|&(a, b)| x + w <= a || x >= b)
    }
    fn take(&mut self, row: usize, x: i64, w: i64) {
        self.occ[row].push((x, x + w));
    }
    /// Nearest free spot to `target` (x of the cell's centre) in `rows`.
    fn find(&self, rows: &[usize], w: i64, target: i64, lo: i64, hi: i64, row_cost: i64) -> Option<(usize, i64)> {
        let mut best: Option<(i64, usize, i64)> = None;
        for (ri, &r) in rows.iter().enumerate() {
            let t = ((target - w / 2) / SITE) * SITE;
            for step in 0..((hi - lo) / SITE + 2) {
                for x in [t + step * SITE, t - step * SITE] {
                    if x < lo || x + w > hi || !self.free(r, x, w) {
                        continue;
                    }
                    let cost = (x + w / 2 - target).abs() + ri as i64 * row_cost;
                    if best.is_none_or(|b| cost < b.0) {
                        best = Some((cost, r, x));
                    }
                }
                if best.is_some_and(|b| b.0 < step * SITE) {
                    break;
                }
            }
        }
        best.map(|b| (b.1, b.2))
    }
}

struct Ctx {
    l: Layout,
    p: Placer,
    y0: i64,
    /// What a row further from the wanted one costs a cell, in nm sideways.
    row_cost: i64,
    nets: BTreeMap<String, Vec<Term>>,
}

impl Ctx {
    fn put(&mut self, name: String, cell: &str, row: usize, x: i64) -> usize {
        let c = cells::cell(cell);
        self.p.take(row, x, c.width);
        self.l.place(name, cell, x, row as i64, self.y0)
    }
    fn put_near(&mut self, name: String, cell: &str, rows: &[usize], target: i64, lo: i64, hi: i64) -> Result<usize, String> {
        let w = cells::cell(cell).width;
        let (r, x) = self.p.find(rows, w, target, lo, hi, self.row_cost).ok_or_else(|| format!("no room for {name} ({cell})"))?;
        Ok(self.put(name, cell, r, x))
    }
    /// A pin to be routed: via up to met2, terminal for the router.
    fn pin(&mut self, inst: usize, pin: &'static str, net: &str) {
        let (x, y) = self.l.pin_access(inst, pin, net);
        self.nets.entry(net.to_owned()).or_default().push(Term::Pad(x, y));
    }
    fn term(&mut self, net: &str, t: Term) {
        self.nets.entry(net.to_owned()).or_default().push(t);
    }
}

/// Lays the macro out. `timeout` bounds the router's time over every try.
pub fn build(spec: &Spec, timeout: std::time::Duration) -> Result<Built, String> {
    let mut last = String::new();
    // One time budget for every try.
    let deadline = std::time::Instant::now() + timeout;
    // First with the strips one row shorter each (their cells also fill the
    // power bus rows), then with the full strips, growing if routing fails.
    // More than 4 lines per row (words per row plus read ports) is already
    // crowded: no tight try for it.
    let crowded = shape(spec).map_or(false, |k| (k * (1 + u32::from(spec.mask().is_some()))) as usize + spec.reads.len() > 4);
    if spec.dense {
        if let Some(b) = pack(spec, deadline)? {
            return Ok(b);
        }
    }
    for (grow, tight) in [(0, true), (0, false), (1, false), (2, false), (3, false)] {
        if tight && crowded {
            continue;
        }
        if std::time::Instant::now() > deadline && !last.is_empty() {
            break;
        }
        match build_with(spec, &Room { grow, tight, pack: None }, deadline) {
            Ok(b) => return Ok(b),
            Err(e) => last = e,
        }
    }
    // Turned, nothing crosses the power rows on met4: with every pin on
    // one edge, a crowded west strip has nowhere to go.
    if spec.one_edge && spec.turn != 0 && crowded && last.contains("routing failed") {
        last += "; with every pin on the west or east edge, fewer words per row (or the south or north edge) leave the routing more room";
    }
    Err(last)
}

/// How much room a try gives the strips around the core.
struct Room {
    /// Steps of 12 µm west and a row south and north on top of the estimate.
    grow: i64,
    /// One row less south and north.
    tight: bool,
    /// Set by [`pack`] instead of the two above.
    pack: Option<Packed>,
}

#[derive(Clone, Copy)]
struct Packed {
    /// Sites of the west strip beyond a row's cells.
    wiring: i64,
    /// Rows south and north beyond what their cells fill.
    south: usize,
    north: usize,
}

/// The smallest macro found: as few rows as route around the core, and then
/// the narrowest west strip. `None` when nothing no larger than the usual
/// layout routes. The tries are the same on every run (a time limit that
/// runs out is an error, not a larger macro), so the layout stays a function
/// of the spec.
fn pack(spec: &Spec, deadline: std::time::Instant) -> Result<Option<Built>, String> {
    let attempt = |wiring: i64, south: usize, north: usize| -> Result<Option<Built>, String> {
        let r = build_with(spec, &Room { grow: 0, tight: true, pack: Some(Packed { wiring, south, north }) }, deadline);
        if std::time::Instant::now() > deadline {
            return Err(format!("{}: ran out of time looking for a denser layout; allow the router more time, or build without dense", spec.name));
        }
        Ok(r.ok())
    };
    let usual = usual_wiring(spec)? / SITE;
    // One edge has no rows north.
    let rows: &[(usize, usize)] = if spec.one_edge { &[(0, 0), (1, 0)] } else { &[(0, 0), (0, 1), (1, 0)] };
    for &(south, north) in rows {
        for start in [usual / 2, usual] {
            let Some(mut best) = attempt(start, south, north)? else { continue };
            let (mut lo, mut hi) = (if start == usual { usual / 2 } else { 0 }, start);
            while hi - lo > 3 {
                let mid = (lo + hi) / 2;
                match attempt(mid, south, north)? {
                    Some(b) => (best, hi) = (b, mid),
                    None => lo = mid,
                }
            }
            return Ok(Some(best));
        }
    }
    Ok(None)
}

/// Width given to the west strip's vertical wiring, nm.
fn usual_wiring(spec: &Spec) -> Result<i64, String> {
    let k = shape(spec)?;
    let lines: u32 = groups(index_bits(spec.depth) - log2(k)).iter().map(|g| 1 << g).sum();
    Ok((i64::from(lines) * (1 + spec.reads.len() as i64) + i64::from(k) + 6) * 690 + 4_000)
}

fn build_with(spec: &Spec, room: &Room, deadline: std::time::Instant) -> Result<Built, String> {
    let Room { grow, tight, .. } = *room;
    let w = spec.width;
    let d = spec.depth;
    let ports = spec.reads.len();
    if w == 0 || d < 2 || ports == 0 {
        return Err(format!("{}: nothing to build", spec.name));
    }
    let k = shape(spec)?;
    let kb = log2(k);
    let abits = index_bits(d);
    let rbits = abits - kb;
    let rows = d.div_ceil(k);
    let extra = rows < (1 << rbits);
    let tile_sites = LATCH_SITES + EINV_SITES * ports as i64;
    let tw = tile_sites * SITE;
    // Folded words: bank b holds bits b*wb.. of every word, each bank its
    // own rows (stacked, an empty routing row between two) and row lines.
    let f = spec.fold.max(1);
    let wb = w.div_ceil(f);
    // Bit-line segments: banks of SEG_ROWS rows, picked by the row
    // address's high bits.
    let nseg = segments(rows);
    let sb = log2(nseg);
    let banks: Vec<Bank> = if f > 1 {
        (0..f)
            .map(|b| Bank { c0: b * wb, bits: wb.min(w - b * wb), r0: 0, nrows: rows, extra, rsfx: format!("_s{b}"), xsfx: format!("_s{b}"), blsfx: String::new() })
            .collect()
    } else if nseg > 1 {
        (0..nseg)
            .map(|b| {
                let r0 = b * SEG_ROWS;
                Bank { c0: 0, bits: w, r0, nrows: rows.saturating_sub(r0).min(SEG_ROWS), extra: true, rsfx: String::new(), xsfx: format!("_b{b}"), blsfx: format!("_b{b}") }
            })
            .collect()
    } else {
        vec![Bank { c0: 0, bits: w, r0: 0, nrows: rows, extra, rsfx: String::new(), xsfx: String::new(), blsfx: String::new() }]
    };
    let nb = banks.len() as u32;
    let bank_core = |b: u32| banks[b as usize].nrows + u32::from(banks[b as usize].extra);
    // One global out-of-range row only without segments.
    let extra = extra && nseg == 1;
    let cols = wb * k;
    // Write enables: the bits of one enable are neighbours, and at their
    // west end each word has a second clock gate, which passes the word's
    // clock on to those bits when they are written.
    let mask = spec.mask();
    let group_of = |c: u32| mask.map_or(0, |m| c / m);
    let bit_gate = sized("dlclkp", &[1, 2, 4], mask.unwrap_or(1) as usize);
    let gate_w = mask.map_or(0, |_| cells::cell(&bit_gate).width);
    let group_cols = mask.map_or(u32::MAX, |m| m * k);
    let group_w = i64::from(k) * gate_w;
    let pair_taps = 2 * tw + SITE + if group_cols == 1 { 2 } else { 1 } * group_w <= 28_000;
    let tap_after = |col: u32| if pair_taps { col % 2 == 1 } else { true };
    let col_x = |col: u32| -> i64 {
        let taps = if pair_taps { col / 2 } else { col };
        i64::from(col) * tw + i64::from(taps) * SITE + i64::from(col / group_cols + u32::from(mask.is_some())) * group_w
    };
    let core_w = col_x(cols - 1) + tw + if tap_after(cols - 1) { SITE } else { 0 };

    // Decode structure.
    let wgroups = groups(rbits);
    let ng = wgroups.len();

    // West strip width: the row's cells, plus room for vertical wiring.
    let wen_cell = format!("and{}", ng + 1);
    let wen_cell = if ng + 1 == 1 { "buf_1".to_string() } else { sized(&wen_cell, &[1, 2, 4], 1) };
    // With write enables it drives a second gate per group, not the latches.
    let cg_cell = sized("dlclkp", &[1, 2, 4], mask.map_or(wb, |m| 9 + wb / m) as usize);
    let sel_load = (k * wb) as usize;
    let sel_cell = if ng == 1 { sized("inv", &[2, 4, 8, 16], sel_load) } else { sized(&format!("nand{ng}"), &[1, 2, 4], sel_load) };
    let row_cells = i64::from(k) * (cells::cell(&wen_cell).width + cells::cell(&cg_cell).width) + ports as i64 * cells::cell(&sel_cell).width;
    let ws = match room.pack {
        Some(p) => row_cells + (p.wiring + GAP_SITES) * SITE,
        None => ((row_cells + usual_wiring(spec)? + grow * 12_000) / SITE + GAP_SITES) * SITE,
    };

    // Rows: margin, south strip, band, core, band, north strip, margin.
    // A write enable has a latch and a buffer (at most 12 sites) there.
    let n_en = spec.write_enables();
    let south_sites = w as usize * 16 + n_en as usize * 26;
    let south_rows = match room.pack {
        Some(p) => p.south + (south_sites * SITE as usize).div_ceil(core_w as usize),
        None => (if tight { 2 } else { 3 }) + grow as usize + (south_sites * SITE as usize).div_ceil(core_w as usize).saturating_sub(1),
    };
    let mux_in = i64::from(k * nseg);
    let mux_cells_per_bit: i64 = if mux_in == 1 { 3 } else { (mux_in - 1) * 9 + 3 };
    let per_bit = (mux_cells_per_bit + if spec.sync_read { 16 } else { 0 }) * ports as i64;
    let north_rows = room.pack.map_or(usize::from(!tight), |p| p.north) + ((per_bit * SITE * i64::from(w) + core_w - 1) / core_w) as usize + grow as usize;
    // One edge: the read logic is in the south strip too.
    let (south_rows, north_rows) = if spec.one_edge { (south_rows + north_rows, 0) } else { (south_rows, north_rows) };
    let band_s = south_rows;
    // A turned macro's power straps run along the bus rows on met4, so
    // nothing crosses those rows on met4: lines between banks get a free
    // row next to each bus row to come down to met2.
    let edge_if = usize::from(spec.turn != 0 && nb > 1) * IF_ROWS;
    let core_lo = south_rows + 1;
    let core0 = core_lo + edge_if;
    let bank_starts: Vec<usize> = (0..nb).scan(core0, |r, b| {
        let s = *r;
        *r += bank_core(b) as usize + IF_ROWS;
        Some(s)
    }).collect();
    let bank0 = |b: u32| bank_starts[b as usize];
    let band_n = bank0(nb - 1) + bank_core(nb - 1) as usize + edge_if;
    // Rows of the core region: banks and the routing rows between them.
    let in_core = |r: usize| (core_lo..band_n).contains(&r);
    let is_iface = |r: usize| in_core(r) && !(0..nb).any(|b| (bank0(b)..bank0(b) + bank_core(b) as usize).contains(&r));
    let north0 = band_n + 1;
    let n_rows = north0 + north_rows;
    let y0 = MARGIN_ROWS * ROW;
    let x_w0 = MARGIN_SITES * SITE;
    let core_x0 = x_w0 + ws;
    let core_x1 = core_x0 + core_w;
    let die = (core_x1 + EAST_MARGIN_SITES * SITE, y0 + n_rows as i64 * ROW + MARGIN_ROWS * ROW);
    let bank_y0 = |b: u32| y0 + bank0(b) as i64 * ROW;
    let bank_y1 = |b: u32| bank_y0(b) + i64::from(bank_core(b)) * ROW;
    let core_y1 = bank_y1(nb - 1);
    let row_y = |r: usize| y0 + r as i64 * ROW;

    let mut cx = Ctx {
        l: Layout { name: spec.name.clone(), die, ..Default::default() },
        p: Placer { occ: vec![Vec::new(); n_rows], lo: x_w0, hi: core_x1 },
        y0,
        row_cost: if room.pack.is_some() { 300 } else { 4 * ROW },
        nets: BTreeMap::new(),
    };
    // Ports.
    let wa = |i: u32| format!("write_addr[{i}]");
    cx.l.ports = vec![
        ("clk".into(), Dir::Input, 0),
        ("write_enable".into(), Dir::Input, 0),
        ("write_addr".into(), Dir::Input, abits),
        ("write_data".into(), Dir::Input, w),
    ];
    if n_en > 0 {
        cx.l.ports.push(("byte_enable".into(), Dir::Input, n_en));
    }
    for (a, dt) in &spec.reads {
        cx.l.ports.push((a.clone(), Dir::Input, abits));
        cx.l.ports.push((dt.clone(), Dir::Output, w));
    }

    // Taps: core gaps (also used in the south and north strips), west columns.
    let mut tap_xs: Vec<i64> = (0..cols).filter(|&c| tap_after(c)).map(|c| core_x0 + col_x(c) + tw).collect();
    let mut west = Vec::new();
    let mut x = core_x0 - SITE;
    while x >= x_w0 {
        west.push(x);
        x -= WEST_TAP_SITES * SITE;
    }
    tap_xs.extend(west);
    tap_xs.sort();
    for r in 0..n_rows {
        if in_core(r) {
            cx.p.take(r, core_x0 - GAP_SITES * SITE, core_w + GAP_SITES * SITE);
        }
        for &tx in &tap_xs {
            if in_core(r) && tx >= core_x0 {
                if is_iface(r) {
                    // A routing row between banks: taps only.
                    cx.l.place(format!("tap_{r}_{tx}"), "tapvpwrvgnd_1", tx, r as i64, y0);
                }
                continue;
            }
            if in_core(r) && tx == core_x0 - SITE {
                // In the gap (kept free of logic): the core's west tap.
                cx.l.place(format!("tap_{r}_{tx}"), "tapvpwrvgnd_1", tx, r as i64, y0);
                continue;
            }
            if cx.p.free(r, tx, SITE) {
                cx.put(format!("tap_{r}_{tx}"), "tapvpwrvgnd_1", r, tx);
            }
        }
    }

    // ---- Core tiles ----
    let mut cell_area = 0i64;
    // Row lines: cell-relative y and layer, in assignment order.
    for (b, lr) in (0..nb).flat_map(|b| (0..bank_core(b)).map(move |lr| (b, lr))) {
        let bk = &banks[b as usize];
        let r = bank0(b) + lr as usize;
        let ry = row_y(r);
        let real = lr < bk.nrows;
        let rc = bk.r0 + lr;
        let (sx, xs) = (&bk.rsfx, &bk.xsfx);
        let rl = if real { rc.to_string() } else { format!("x{b}") };
        let mut line_nets: Vec<String> = if real { (0..k).map(|g| format!("gclk_{rc}_{g}{sx}")).collect() } else { vec![format!("nc_lo{xs}")] };
        let sel_name = |p: usize| if real { format!("selb_{p}_{rc}{sx}") } else { format!("selbx_{p}{xs}") };
        // Written in parts: one more line per word, cut into a piece per
        // group of bits (a net each; `bits_line` is its place in the list).
        let bits_line = line_nets.len();
        if real && mask.is_some() {
            line_nets.extend((0..k).map(|g| format!("gclk_{rc}_{g}_bits{sx}")));
        }
        line_nets.extend((0..ports).map(sel_name));
        let bits_net = |g: u32, e: u32| format!("gclk_{rc}_{g}_e{e}{sx}");
        let n_lines = line_nets.len();
        // (layer, cell-relative y)
        let mut slots: Vec<(Layer, i64)> = Vec::new();
        let met3 = [1700, 1020, 2380, 340];
        let mut m3 = met3.iter();
        for i in 0..n_lines {
            if n_lines > 4 && i == 0 {
                slots.push((Layer::Met1, 2210));
            } else if n_lines > 5 && i == 1 {
                slots.push((Layer::Met1, 510));
            } else {
                slots.push((Layer::Met3, *m3.next().ok_or("too many row lines")?));
            }
        }
        let orient_y = |cy: i64| if r % 2 == 0 { ry + cy } else { ry + ROW - cy };
        let slot_of = |net: &str| -> (Layer, i64) {
            let i = line_nets.iter().position(|n| n == net).unwrap();
            (slots[i].0, orient_y(slots[i].1))
        };
        // A piece of a group's clock line: from its gate to its last latch.
        let mut pieces: BTreeMap<String, (i64, i64, usize)> = BTreeMap::new();
        for col in (0..cols).filter(|c| real && mask.is_some() && c % group_cols == 0) {
            let e = group_of(col / k + bk.c0);
            if col / k >= bk.bits {
                continue;
            }
            for g in 0..k {
                let gx = core_x0 + col_x(col) - group_w + i64::from(g) * gate_w;
                let gate = cx.l.place(format!("cge_{rc}_{g}_{e}{sx}"), &bit_gate, gx, r as i64, y0);
                cell_area += gate_w;
                let word = &line_nets[g as usize];
                let (px, py) = cx.l.pin_access(gate, "CLK", word);
                cx.l.to_line(word, (px, py), slot_of(word));
                // On the enable's column line.
                cx.l.pin_access(gate, "GATE", &format!("nc_be_{e}"));
                let out = bits_net(g, e);
                let line = bits_line + g as usize;
                let (px, py) = cx.l.pin_access(gate, "GCLK", &out);
                cx.l.to_line(&out, (px, py), (slots[line].0, orient_y(slots[line].1)));
                pieces.insert(out, (px, px, line));
            }
        }
        for col in 0..cols {
            let (c, g) = (col / k + bk.c0, col % k);
            if c >= bk.c0 + bk.bits {
                continue;
            }
            let x = core_x0 + col_x(col);
            let lat = cx.l.place(format!("lat_{rl}_{c}_{g}"), "dlxtp_1", x, r as i64, y0);
            cell_area += cells::cell("dlxtp_1").width;
            let di = format!("nc_di_{c}");
            let split = real && mask.is_some();
            let gclk = if split { bits_net(g, group_of(c)) } else { line_nets[g.min(line_nets.len() as u32 - 1 - ports as u32) as usize].clone() };
            // D: on the column's write data line.
            cx.l.pin_access(lat, "D", &di);
            // GATE: up to its row line.
            let (gx, gy) = cx.l.pin_access(lat, "GATE", &gclk);
            let slot = if split {
                let piece = pieces.get_mut(&gclk).ok_or("a latch without its group's clock gate")?;
                piece.1 = gx;
                (slots[piece.2].0, orient_y(slots[piece.2].1))
            } else {
                slot_of(&gclk)
            };
            cx.l.to_line(&gclk, (gx, gy), slot);
            // Q to every read inverter's A, on met1.
            let q = format!("nc_q_{rl}_{c}_{g}");
            cx.l.connect(lat, "Q", &q);
            let qy = orient_y(1800);
            cx.l.add(&q, Shape::Via(Layer::Li1, "L1M1_PR", (x + 5290, qy)));
            let mut qx_end = x + 5290;
            for p in 0..ports {
                let ex = x + LATCH_SITES * SITE + p as i64 * EINV_SITES * SITE;
                let inv = cx.l.place(format!("rd_{p}_{rl}_{c}_{g}"), "einvn_0", ex, r as i64, y0);
                cell_area += cells::cell("einvn_0").width;
                cx.l.connect(inv, "A", &q);
                cx.l.add(&q, Shape::Via(Layer::Li1, "L1M1_PR", (ex + 1625, qy)));
                qx_end = ex + 1625;
                let sel = sel_name(p);
                cx.l.connect(inv, "TE_B", &sel);
                let (tx, ty) = (ex + 230, orient_y(1150));
                let via = cx.l.access_via(0);
                cx.l.add(&sel, Shape::Via(Layer::Li1, via, (tx, ty)));
                let (sl, sy) = slot_of(&sel);
                match sl {
                    Layer::Met3 => {
                        cx.l.add(&sel, Shape::Rect(Layer::Met2, (tx - 130, ty.min(sy), tx + 130, ty.max(sy))));
                        cx.l.add(&sel, Shape::Via(Layer::Met2, "M2M3_PR", (tx, sy)));
                    }
                    _ => cx.l.wire(&sel, Layer::Met1, (tx, ty), (tx, sy)),
                }
                let bl = format!("nc_bl_{p}_{c}_{g}{}", bk.blsfx);
                cx.l.connect(inv, "Z", &bl);
                let via = cx.l.access_via(95);
                cx.l.add(&bl, Shape::Via(Layer::Li1, via, (ex + 1150, orient_y(1000))));
            }
            cx.l.wire(&q, Layer::Met1, (x + 5290, qy), (qx_end, qy));
        }
        for (net, (x0, x1, line)) in &pieces {
            let (layer, y) = (slots[*line].0, orient_y(slots[*line].1));
            cx.l.wire(net, layer, (*x0, y), (*x1, y));
        }
        // Row lines across the core, out to a router terminal in the gap.
        let term_x = core_x0 - 3 * SITE + layout::TRACK_X0;
        let line_end = core_x0 + col_x(cols - 1) + tw;
        for (_, net) in line_nets.iter().enumerate().filter(|(i, _)| !(real && mask.is_some() && (bits_line..bits_line + k as usize).contains(i))) {
            let (layer, y) = slot_of(net);
            match layer {
                Layer::Met3 => {
                    cx.l.wire(net, layer, (term_x, y), (line_end, y));
                    cx.term(net, Term::Node(Layer::Met3, term_x, y));
                }
                _ => {
                    // A met1 line ends further west, in the gap: at term_x its
                    // via would sit under the met3 lines' ends, every met3
                    // track of the row being taken from there on.
                    let tx = term_x - 3 * SITE;
                    cx.l.wire(net, layer, (tx, y), (line_end, y));
                    cx.l.add(net, Shape::Via(Layer::Met1, "M1M2_PR", (tx, y)));
                    cx.term(net, Term::Pad(tx, y));
                }
            }
        }
        // Taps in the core row.
        for col in 0..cols {
            if tap_after(col) {
                let x = core_x0 + col_x(col) + tw;
                cx.l.place(format!("tap_{r}_{x}"), "tapvpwrvgnd_1", x, r as i64, y0);
            }
        }
    }
    // Column lines: write data (down to the south band) and bit lines (up).
    for (b, col) in (0..nb).flat_map(|b| (0..cols).map(move |col| (b, col))) {
        let bk = &banks[b as usize];
        let (c, g) = (col / k + bk.c0, col % k);
        if c >= bk.c0 + bk.bits {
            continue;
        }
        let (core_y0, core_y1) = (bank_y0(b), bank_y1(b));
        let j_below = (core_y0 - M3_Y0 - M3_PITCH / 2) / M3_PITCH; // first grid row below the bank
        let y_below = M3_Y0 + j_below * M3_PITCH;
        let y_above = y_below + (i64::from(bank_core(b)) * ROW / M3_PITCH + 1) * M3_PITCH;
        let x = core_x0 + col_x(col);
        let di = format!("nc_di_{c}");
        if nseg == 1 {
            cx.l.wire(&di, Layer::Met2, (x + 1610, y_below), (x + 1610, core_y1 - 400));
            cx.term(&di, Term::Node(Layer::Met2, x + 1610, y_below));
        } else if b == 0 {
            // Segments share the write data: one line up through every bank.
            cx.l.wire(&di, Layer::Met2, (x + 1610, y_below), (x + 1610, bank_y1(nb - 1) - 400));
            cx.term(&di, Term::Node(Layer::Met2, x + 1610, y_below));
        }
        for p in 0..ports {
            let bx = x + LATCH_SITES * SITE + p as i64 * EINV_SITES * SITE + 1150;
            let bl = format!("nc_bl_{p}_{c}_{g}{}", bk.blsfx);
            if spec.one_edge {
                // Down to the read logic, south.
                cx.l.wire(&bl, Layer::Met2, (bx, y_below), (bx, core_y1 - 400));
                cx.term(&bl, Term::Node(Layer::Met2, bx, y_below));
            } else {
                cx.l.wire(&bl, Layer::Met2, (bx, core_y0 + 400), (bx, y_above));
                cx.term(&bl, Term::Node(Layer::Met2, bx, y_above));
            }
        }
    }

    // Write enables: a column line per group and word, like write data's.
    if mask.is_some() {
        let dx = cells::cell(&bit_gate).pins.iter().find(|p| p.0 == "GATE").map(|p| p.1).ok_or("a clock gate without GATE")?;
        for (b, col) in (0..nb).flat_map(|b| (0..cols).map(move |col| (b, col))) {
            let bk = &banks[b as usize];
            if col % group_cols != 0 || col / k >= bk.bits || (nseg > 1 && b > 0) {
                continue;
            }
            let j_below = (bank_y0(b) - M3_Y0 - M3_PITCH / 2) / M3_PITCH;
            let y_below = M3_Y0 + j_below * M3_PITCH;
            let top = if nseg > 1 { bank_y1(nb - 1) } else { bank_y1(b) };
            let net = format!("nc_be_{}", group_of(col / k + bk.c0));
            for g in 0..k {
                let x = core_x0 + col_x(col) - group_w + i64::from(g) * gate_w + dx;
                cx.l.wire(&net, Layer::Met2, (x, y_below), (x, top - 400));
                cx.term(&net, Term::Node(Layer::Met2, x, y_below));
            }
        }
    }

    // ---- West strip: per row write decode, clock gate, read select drivers ----
    let strip_hi = core_x0 - GAP_SITES * SITE;
    let wline = |gi: usize, v: u32| format!("nc_wpd_{gi}_{v}");
    let rline = |p: usize, gi: usize, v: u32| format!("nc_rpd{p}_{gi}_{v}");
    // Row bits of row r for group gi: value v.
    let group_val = |r: u32, gi: usize| -> u32 {
        let lo: u32 = wgroups[..gi].iter().sum();
        (r >> lo) & ((1 << wgroups[gi]) - 1)
    };
    let mut cg_insts: Vec<usize> = Vec::new();
    let mut wline_loads: BTreeMap<String, usize> = BTreeMap::new();
    let literal = |addr: &str, bit: u32, val: bool| if val { format!("{addr}[{bit}]") } else { format!("nc_{addr}_n{bit}") };
    for (b, lr) in (0..nb).flat_map(|b| (0..bank_core(b)).map(move |lr| (b, lr))) {
        let bk = &banks[b as usize];
        let r = bank0(b) + lr as usize;
        let rc = bk.r0 + lr;
        let (sx, xs) = (bk.rsfx.clone(), bk.xsfx.clone());
        let mut xr = strip_hi;
        let mut put_left = |cx: &mut Ctx, name: String, cell: &str| -> Result<usize, String> {
            let w = cells::cell(cell).width;
            let mut x = xr - w;
            while !cx.p.free(r, x, w) {
                x -= SITE;
                if x < x_w0 {
                    return Err(format!("west strip too narrow for {name}"));
                }
            }
            xr = x;
            Ok(cx.put(name, cell, r, x))
        };
        if lr < bk.nrows {
            for p in 0..ports {
                let drv = put_left(&mut cx, format!("rsel_{p}_{rc}{sx}"), &sel_cell)?;
                cell_area += cells::cell(&sel_cell).width;
                cx.pin(drv, "Y", &format!("selb_{p}_{rc}{sx}"));
                let ins: &[&'static str] = if ng == 1 { &["A"] } else { &["A", "B", "C", "D"][..ng] };
                for (gi, pin) in ins.iter().enumerate() {
                    cx.pin(drv, pin, &rline(p, gi, group_val(rc, gi)));
                }
            }
            for g in 0..k {
                let cg = put_left(&mut cx, format!("cg_{rc}_{g}{sx}"), &cg_cell)?;
                cell_area += cells::cell(&cg_cell).width;
                cg_insts.push(cg);
                cx.pin(cg, "GCLK", &format!("gclk_{rc}_{g}{sx}"));
                let wen = format!("nc_wen_{rc}_{g}{sx}");
                cx.pin(cg, "GATE", &wen);
                let gate = put_left(&mut cx, format!("wen_{rc}_{g}{sx}"), &wen_cell)?;
                cell_area += cells::cell(&wen_cell).width;
                cx.pin(gate, "X", &wen);
                let ins = ["A", "B", "C", "D"];
                for gi in 0..ng {
                    let n = wline(gi, group_val(rc, gi));
                    *wline_loads.entry(n.clone()).or_default() += 1;
                    cx.pin(gate, ins[gi], &n);
                }
                cx.pin(gate, ins[ng], &format!("nc_wcol_{g}"));
            }
        } else if nseg == 1 {
            for p in 0..ports {
                let inv = put_left(&mut cx, format!("rselx_{p}{xs}"), &sized("inv", &[2, 4, 8, 16], sel_load))?;
                cx.pin(inv, "Y", &format!("selbx_{p}{xs}"));
                cx.pin(inv, "A", &format!("nc_ge_{p}"));
            }
            let lo = put_left(&mut cx, format!("tie_lo{xs}"), "conb_1")?;
            cx.pin(lo, "LO", &format!("nc_lo{xs}"));
        } else {
            // A segment's extra row drives its bit lines unless the read
            // address is a row of this segment: select (active low) = the
            // segment is addressed (and, for a short last segment, the row
            // is one it has).
            for (p, (a, _)) in spec.reads.iter().enumerate() {
                let net = format!("selbx_{p}{xs}");
                let ins: Vec<String> = (0..sb).map(|j| literal(a, kb + SEG_BITS + j, (b >> j) & 1 == 1)).chain((bk.nrows > 0 && bk.nrows < SEG_ROWS).then(|| format!("nc_lt_{p}{xs}"))).collect();
                if bk.nrows == 0 {
                    let t = put_left(&mut cx, format!("tiex_{p}{xs}"), "conb_1")?;
                    cx.pin(t, "LO", &net);
                    continue;
                }
                let cell = if ins.len() == 1 { sized("buf", &[1, 2, 4, 8], sel_load) } else { sized(&format!("and{}", ins.len()), &[1, 2, 4], sel_load) };
                let gate = put_left(&mut cx, format!("rselx_{p}{xs}"), &cell)?;
                cell_area += cells::cell(&cell).width;
                cx.pin(gate, "X", &net);
                for (pin, n) in ["A", "B", "C", "D"].iter().zip(&ins) {
                    cx.pin(gate, pin, n);
                }
            }
            let lo = put_left(&mut cx, format!("tie_lo{xs}"), "conb_1")?;
            cx.pin(lo, "LO", &format!("nc_lo{xs}"));
        }
    }

    // ---- South strip: write data flops under their columns ----
    let south: Vec<usize> = (0..south_rows).rev().collect();
    let mut flops = Vec::new();
    // Middle of bit c's column(s).
    let col_mid = |c: u32| {
        let c = c % wb;
        core_x0 + (col_x(c * k) + col_x(c * k + k - 1) + tw) / 2
    };
    for c in 0..w {
        let mid = col_mid(c);
        let f = cx.put_near(format!("wdff_{c}"), "dfxtp_1", &south, mid, core_x0, core_x1)?;
        cell_area += cells::cell("dfxtp_1").width;
        cx.pin(f, "D", &format!("write_data[{c}]"));
        cx.pin(f, "Q", &format!("nc_di_{c}"));
        flops.push(f);
    }
    // Write enables: a latch that is open while clk is low, so the enable
    // is still while a word's clock is high, and a buffer for its column.
    let mut en_invs = Vec::new();
    for e in 0..n_en {
        let m = mask.unwrap_or(1);
        let mid = col_mid(e * m);
        if e % 4 == 0 {
            let inv = cx.put_near(format!("beinv_{}", e / 4), "inv_2", &south, mid, core_x0, core_x1)?;
            cell_area += cells::cell("inv_2").width;
            cx.pin(inv, "Y", &format!("nc_ckn_{}", e / 4));
            en_invs.push(inv);
        }
        let lat = cx.put_near(format!("belat_{e}"), "dlxtp_1", &south, mid, core_x0, core_x1)?;
        cx.pin(lat, "D", &format!("byte_enable[{e}]"));
        cx.pin(lat, "GATE", &format!("nc_ckn_{}", e / 4));
        cx.pin(lat, "Q", &format!("nc_bel_{e}"));
        let cell = sized("buf", &[2, 4, 8], (rows * k) as usize);
        let buf = cx.put_near(format!("bebuf_{e}"), &cell, &south, mid, core_x0, core_x1)?;
        cx.pin(buf, "A", &format!("nc_bel_{e}"));
        cx.pin(buf, "X", &format!("nc_be_{e}"));
        cell_area += cells::cell("dlxtp_1").width + cells::cell(&cell).width;
    }
    // Predecoders and column enables, south-west.
    let sw_target = x_w0 + (core_x0 - x_w0) / 2;
    // The power bus rows hold cells too (the buses are met3, over them).
    let all_rows: Vec<usize> = (0..n_rows).collect();
    let near_south: Vec<usize> = {
        // Not the bus rows: a west-strip cell there has its met3 covered
        // by the bus and cannot get its outputs out.
        let mut v: Vec<usize> = all_rows.iter().copied().filter(|&r| r != band_s && r != band_n).collect();
        // Packed, the decoders spread up the strip from a quarter of the way
        // up, where the address pins are, instead of crowding one corner.
        let from = band_s as i64 + if room.pack.is_some() { (band_n - band_s) as i64 / 4 } else { 0 };
        v.sort_by_key(|&r| (r as i64 - from).abs());
        v
    };
    let make_predecode = |cx: &mut Ctx, addr: &str, lines: &dyn Fn(usize, u32) -> String, loads: usize, tag: &str| -> Result<i64, String> {
        let mut area = 0;
        for b in kb..abits {
            let inv = cx.put_near(format!("ninv_{tag}_{b}"), "inv_2", &near_south, sw_target, x_w0, core_x0)?;
            area += cells::cell("inv_2").width;
            cx.pin(inv, "A", &format!("{addr}[{b}]"));
            cx.pin(inv, "Y", &literal(addr, b, false));
        }
        let mut lo = kb;
        for (gi, &gb) in wgroups.iter().enumerate() {
            for v in 0..(1u32 << gb) {
                let cell = if gb == 1 { sized("buf", &[1, 2, 4, 8], loads) } else { sized(&format!("and{gb}"), &[1, 2, 4], loads) };
                let gate = cx.put_near(format!("pd_{tag}_{gi}_{v}"), &cell, &near_south, sw_target, x_w0, core_x0)?;
                area += cells::cell(&cell).width;
                cx.pin(gate, "X", &lines(gi, v));
                let ins = ["A", "B", "C"];
                for t in 0..gb {
                    cx.pin(gate, ins[t as usize], &literal(addr, lo + t, (v >> t) & 1 == 1));
                }
            }
            lo += gb;
        }
        Ok(area)
    };
    let wl = |gi: usize, v: u32| format!("nc_wpd_{gi}_{v}");
    let wloads = wline_loads.values().copied().max().unwrap_or(1);
    cell_area += make_predecode(&mut cx, "write_addr", &wl, wloads, "w")?;
    for (p, (a, _)) in spec.reads.iter().enumerate() {
        let rl = move |gi: usize, v: u32| format!("nc_rpd{p}_{gi}_{v}");
        cell_area += make_predecode(&mut cx, a, &rl, (rows * f) as usize >> wgroups.first().copied().unwrap_or(0).min(4), &format!("r{p}"))?;
    }
    // Column write enables: write_enable and the low address bits.
    for b in 0..kb {
        let inv = cx.put_near(format!("ninv_wc_{b}"), "inv_2", &near_south, sw_target, x_w0, core_x0)?;
        cx.pin(inv, "A", &wa(b));
        cx.pin(inv, "Y", &literal("write_addr", b, false));
    }
    for g in 0..k {
        let cell = if kb == 0 { sized("buf", &[1, 2, 4, 8], (rows * f) as usize) } else { sized(&format!("and{}", kb + 1), &[1, 2, 4], (rows * f) as usize) };
        let gate = cx.put_near(format!("wcol_{g}"), &cell, &near_south, sw_target, x_w0, core_x0)?;
        cell_area += cells::cell(&cell).width;
        cx.pin(gate, "X", &format!("nc_wcol_{g}"));
        cx.pin(gate, "A", "write_enable");
        let ins = ["B", "C", "D"];
        for t in 0..kb {
            cx.pin(gate, ins[t as usize], &literal("write_addr", t, (g >> t) & 1 == 1));
        }
    }
    // Out-of-range detector for the extra row: row address >= rows; for a
    // short last segment, its row bits < its rows.
    let short = banks.iter().enumerate().find(|(_, bk)| nseg > 1 && bk.nrows > 0 && bk.nrows < SEG_ROWS).map(|(b, bk)| (b, bk.nrows));
    if extra || short.is_some() {
        let (nbits, limit, tag) = match short {
            Some((b, n)) => (SEG_BITS, n, banks[b].xsfx.clone()),
            None => (rbits, rows, String::new()),
        };
        for (p, (a, _)) in spec.reads.iter().enumerate() {
            let mut f: Option<String> = None;
            for i in 0..nbits {
                let bit = format!("{a}[{}]", kb + i);
                if (limit >> i) & 1 == 1 {
                    f = Some(match f {
                        None => bit,
                        Some(prev) => {
                            let n = format!("nc_ge_{p}_{i}");
                            let gate = cx.put_near(format!("ge_{p}_{i}"), "and2_1", &near_south, sw_target, x_w0, core_x0)?;
                            cx.pin(gate, "A", &bit);
                            cx.pin(gate, "B", &prev);
                            cx.pin(gate, "X", &n);
                            n
                        }
                    });
                } else if let Some(prev) = f.take() {
                    let n = format!("nc_ge_{p}_{i}");
                    let gate = cx.put_near(format!("ge_{p}_{i}"), "or2_1", &near_south, sw_target, x_w0, core_x0)?;
                    cx.pin(gate, "A", &bit);
                    cx.pin(gate, "B", &prev);
                    cx.pin(gate, "X", &n);
                    f = Some(n);
                }
            }
            let f = f.ok_or("extra row without a comparator")?;
            if short.is_some() {
                let b = cx.put_near(format!("lt_{p}"), "inv_1", &near_south, sw_target, x_w0, core_x0)?;
                cx.pin(b, "A", &f);
                cx.pin(b, "Y", &format!("nc_lt_{p}{tag}"));
            } else {
                let b = cx.put_near(format!("ge_{p}"), "buf_1", &near_south, sw_target, x_w0, core_x0)?;
                cx.pin(b, "A", &f);
                cx.pin(b, "X", &format!("nc_ge_{p}"));
            }
        }
    }

    // ---- North strip: read muxes, output inverters, read flops ----
    let north: Vec<usize> = if spec.one_edge { south.clone() } else { (north0..n_rows).collect() };
    let mut read_flops = Vec::new();
    for (p, (a, data)) in spec.reads.iter().enumerate() {
        // Select bits buffered once per port.
        // Mux levels: the low bits pick a word of the row, then the row
        // address's high bits pick a segment.
        let nin = k * nseg;
        let sel_bits: Vec<u32> = (0..kb).chain((0..sb).map(|j| kb + SEG_BITS + j)).collect();
        let sels: Vec<String> = (0..sel_bits.len()).map(|l| format!("nc_rs{p}_{l}")).collect();
        for (l, &bit) in sel_bits.iter().enumerate() {
            let cell = sized("buf", &[1, 2, 4, 8], (w * (nin >> (l + 1))) as usize);
            let buf = cx.put_near(format!("rsbuf_{p}_{l}"), &cell, &north, x_w0 + (core_x0 - x_w0) / 2, x_w0, core_x1)?;
            cx.pin(buf, "A", &format!("{a}[{bit}]"));
            cx.pin(buf, "X", &sels[l]);
        }
        for c in 0..w {
            let mid = col_mid(c);
            let lo = core_x0 + col_x(c % wb * k) - 8 * SITE;
            let hi = core_x0 + col_x(c % wb * k + k - 1) + tw + 8 * SITE;
            let mut level: Vec<String> = banks.iter().filter(|bk| (bk.c0..bk.c0 + bk.bits).contains(&c)).flat_map(|bk| (0..k).map(move |g| format!("nc_bl_{p}_{c}_{g}{}", bk.blsfx))).collect();
            let mut lv = 0;
            while level.len() > 1 {
                let mut next = Vec::new();
                for (m, pair) in level.chunks(2).enumerate() {
                    let out = format!("nc_rm_{p}_{c}_{lv}_{m}");
                    let mux = cx.put_near(format!("rmux_{p}_{c}_{lv}_{m}"), "mux2_1", &north, mid, lo.max(x_w0), hi.min(core_x1))?;
                    cell_area += cells::cell("mux2_1").width;
                    cx.pin(mux, "A0", &pair[0]);
                    cx.pin(mux, "A1", &pair[1]);
                    cx.pin(mux, "S", &sels[lv]);
                    cx.pin(mux, "X", &out);
                    next.push(out);
                }
                level = next;
                lv += 1;
            }
            let out = if spec.sync_read { format!("nc_rd_{p}_{c}") } else { format!("{data}[{c}]") };
            let inv = cx.put_near(format!("rinv_{p}_{c}"), "inv_2", &north, mid, lo.max(x_w0), hi.min(core_x1))?;
            cell_area += cells::cell("inv_2").width;
            cx.pin(inv, "A", &level[0]);
            cx.pin(inv, "Y", &out);
            if spec.sync_read {
                let f = cx.put_near(format!("rdff_{p}_{c}"), "dfxtp_1", &north, mid, lo.max(x_w0), hi.min(core_x1))?;
                cell_area += cells::cell("dfxtp_1").width;
                cx.pin(f, "D", &out);
                cx.pin(f, "Q", &format!("{data}[{c}]"));
                read_flops.push(f);
            }
        }
    }

    // ---- Clock tree: a buffer per cluster of up to 16 sinks, one root ----
    let mut sinks: Vec<usize> = cg_insts.clone();
    sinks.extend(&flops);
    sinks.extend(&read_flops);
    sinks.extend(&en_invs);
    let mut clusters: Vec<Vec<usize>> = Vec::new();
    {
        // Group sinks by position: clock gates by row, flops by x.
        let mut by_key: Vec<(i64, i64, usize)> = sinks.iter().map(|&s| (cx.l.insts[s].y, cx.l.insts[s].x, s)).collect();
        by_key.sort();
        for chunk in by_key.chunks(16) {
            clusters.push(chunk.iter().map(|t| t.2).collect());
        }
    }
    let mut cl_bufs = Vec::new();
    for (ci, cl) in clusters.iter().enumerate() {
        let n = cl.len() as i64;
        let tx = cl.iter().map(|&s| cx.l.insts[s].x).sum::<i64>() / n;
        let ty = cl.iter().map(|&s| cx.l.insts[s].y).sum::<i64>() / n;
        let row_t = ((ty - y0) / ROW).clamp(0, n_rows as i64 - 1);
        // Not the bus rows: met3 there is the bus, and a pin's met2 pad
        // could close the end of a bit line or column below it.
        let mut rows_sorted: Vec<usize> = all_rows.iter().copied().filter(|&r| r != band_s && r != band_n).collect();
        rows_sorted.sort_by_key(|&r| (r as i64 - row_t).abs());
        let b = cx.put_near(format!("ckbuf_{ci}"), "clkbuf_4", &rows_sorted[..rows_sorted.len().min(if room.pack.is_some() { 32 } else { 6 })], tx, x_w0, core_x1)?;
        cell_area += cells::cell("clkbuf_4").width;
        let net = format!("nc_ck_{ci}");
        cx.pin(b, "X", &net);
        cx.pin(b, "A", "nc_ckroot");
        for &s in cl {
            cx.pin(s, if en_invs.contains(&s) { "A" } else { "CLK" }, &net);
        }
        cl_bufs.push(b);
    }
    let root_cell = sized("clkbuf", &[4, 8, 16], cl_bufs.len() * 4);
    let root = cx.put_near("ckroot".into(), &root_cell, &near_south, sw_target, x_w0, core_x0)?;
    cx.pin(root, "A", "clk");
    cx.pin(root, "X", "nc_ckroot");

    // ---- Pins ----
    let mut control_pins: Vec<String> = vec!["clk".into(), "write_enable".into()];
    control_pins.extend((0..abits).map(wa));
    for (a, _) in &spec.reads {
        control_pins.extend((0..abits).map(|b| format!("{a}[{b}]")));
    }
    // With every pin south, the controls are placed with the data pins.
    let west_pins: Vec<String> = if spec.one_edge { Vec::new() } else { control_pins.clone() };
    // A west pin is the whole stub across the edge strip, and the strip is
    // free of everything else on met3 and met4 (LEF and router), at least
    // 0.5 µm past the pin end: a parent wire or via lands on it without
    // meeting the wide-metal spacing of the macro's obstruction.
    let x_pin = layout::TRACK_X0 + 5 * SITE;
    let x_strip = x_pin + 150 + 500;
    let x_in = layout::TRACK_X0 + 8 * SITE;
    // Spread west pins over the lower half, every second met3 track.
    let j0 = (y0 - M3_Y0) / M3_PITCH + 2;
    let jmax = (core_y1 - M3_Y0) / M3_PITCH;
    let step = ((jmax - j0) / west_pins.len().max(1) as i64).clamp(2, 4);
    // Not beside the power bus rows: their met3 buses start at the west
    // strip, so a pin there could not reach the router.
    let in_band = |y: i64| [band_s, band_n].iter().any(|&b| y > row_y(b) - 700 && y < row_y(b) + ROW + 700);
    let mut pin_ys = Vec::new();
    let mut j = j0;
    while pin_ys.len() < west_pins.len() {
        let y = M3_Y0 + j * M3_PITCH;
        if y > die.1 - ROW {
            return Err("too many west pins for the macro height".into());
        }
        if in_band(y) {
            j += 1;
            continue;
        }
        pin_ys.push(y);
        j += step;
    }
    for (n, &y) in west_pins.iter().zip(&pin_ys) {
        if y > die.1 - ROW {
            return Err("too many west pins for the macro height".into());
        }
        cx.l.pins.push(Pin { name: n.clone(), dir: Dir::Input, layer: Layer::Met3, rect: (0, y - 150, x_pin + 150, y + 150), power: None });
        // The stub crosses the edge strip and the router picks it up at the
        // first free track beyond it.
        cx.l.wire(n, Layer::Met3, (0 + 150, y), (x_in, y));
        cx.term(n, Term::Node(Layer::Met3, x_in, y));
    }
    // South pins: write data, at the column centre. North: read data.
    const PIN_LEN: i64 = 1000;
    // Router terminals 1.7 µm in: just past the edge strips, and clear of
    // the power stripes' end vias at the first and last row boundary.
    let y_s = M3_Y0 + 2 * M3_PITCH;
    let y_n = M3_Y0 + ((die.1 - M3_Y0) / M3_PITCH - 2) * M3_PITCH;
    let snap_track = |x: i64| layout::TRACK_X0 + ((x - layout::TRACK_X0) / SITE) * SITE;
    // A pin never shares a track with a power stripe (its end vias sit at
    // the first and last row boundary) or with another pin of its edge.
    let stripe_xs: Vec<i64> = tap_xs.iter().map(|&x| x + layout::TRACK_X0).collect();
    let free_track = |want: i64, used: &mut BTreeSet<i64>| -> Result<i64, String> {
        let x = (0..tile_sites.max(8)).flat_map(|d| [want + d * SITE, want - d * SITE]).find(|x| !stripe_xs.contains(x) && !used.contains(x) && *x > x_strip && *x < die.0 - SITE).ok_or("no free track for a pin")?;
        used.insert(x);
        Ok(x)
    };
    let (mut used_s, mut used_n) = (BTreeSet::new(), BTreeSet::new());
    let nf = i64::from(f);
    for c in 0..w {
        let mid = col_mid(c);
        // The banks' bits of one column side by side, two tracks apart.
        let bank = i64::from(c / wb);
        let xs = free_track(snap_track(mid) + (2 * bank - nf + 1) * SITE, &mut used_s)?;
        let n = format!("write_data[{c}]");
        // The pin stays 0.5 µm inside the edge strip (free on met2 and met3);
        // its stub reaches the router two tracks past the strip.
        cx.l.pins.push(Pin { name: n.clone(), dir: Dir::Input, layer: Layer::Met2, rect: (xs - 140, 0, xs + 140, PIN_LEN), power: None });
        cx.l.wire(&n, Layer::Met2, (xs, 70), (xs, y_s));
        cx.term(&n, Term::Node(Layer::Met2, xs, y_s));
        for (p, (_, data)) in spec.reads.iter().enumerate() {
            let i = bank * ports as i64 + p as i64;
            let n = format!("{data}[{c}]");
            if spec.one_edge {
                // Beside the write data pin, every second track.
                let xn = free_track(xs + (2 * i + 2) * SITE, &mut used_s)?;
                cx.l.pins.push(Pin { name: n.clone(), dir: Dir::Output, layer: Layer::Met2, rect: (xn - 140, 0, xn + 140, PIN_LEN), power: None });
                cx.l.wire(&n, Layer::Met2, (xn, 70), (xn, y_s));
                cx.term(&n, Term::Node(Layer::Met2, xn, y_s));
                continue;
            }
            let xn = free_track(snap_track(mid) + (i * 2 - nf * ports as i64 + 1) * SITE, &mut used_n)?;
            cx.l.pins.push(Pin { name: n.clone(), dir: Dir::Output, layer: Layer::Met2, rect: (xn - 140, die.1 - PIN_LEN, xn + 140, die.1), power: None });
            cx.l.wire(&n, Layer::Met2, (xn, y_n), (xn, die.1 - 70));
            cx.term(&n, Term::Node(Layer::Met2, xn, y_n));
        }
    }

    // Write enables come in south too, near their bits.
    for e in 0..n_en {
        let n = format!("byte_enable[{e}]");
        let x = free_track(snap_track(col_mid(e * mask.unwrap_or(1))) - 3 * SITE, &mut used_s)?;
        cx.l.pins.push(Pin { name: n.clone(), dir: Dir::Input, layer: Layer::Met2, rect: (x - 140, 0, x + 140, PIN_LEN), power: None });
        cx.l.wire(&n, Layer::Met2, (x, 70), (x, y_s));
        cx.term(&n, Term::Node(Layer::Met2, x, y_s));
    }

    if spec.one_edge {
        // The controls from the west end, on tracks with a free track
        // either side, between the data pins where the west strip is full.
        let mut x = snap_track(x_strip) + SITE;
        for n in &control_pins {
            while stripe_xs.contains(&x) || (-1..=1).any(|d| used_s.contains(&(x + d * SITE))) {
                x += SITE;
            }
            if x >= die.0 - SITE {
                return Err("too many pins for the south edge".into());
            }
            used_s.insert(x);
            cx.l.pins.push(Pin { name: n.clone(), dir: Dir::Input, layer: Layer::Met2, rect: (x - 140, 0, x + 140, PIN_LEN), power: None });
            cx.l.wire(n, Layer::Met2, (x, 70), (x, y_s));
            cx.term(n, Term::Node(Layer::Met2, x, y_s));
            x += 2 * SITE;
        }
    }

    // ---- Power ----
    let rows_y0 = y0;
    let rows_y1 = y0 + n_rows as i64 * ROW;
    let cell_row = |r: i64| r >= 0 && (r as usize) < n_rows;
    let mut power: BTreeMap<&'static str, Vec<Shape>> = BTreeMap::new();
    for (si, &sx) in stripe_xs.iter().enumerate() {
        let net = if si % 2 == 0 { "VPWR" } else { "VGND" };
        let e = power.entry(net).or_default();
        e.push(Shape::Wire(Layer::Met2, (sx, rows_y0), (sx, rows_y1)));
        for b in 0..=n_rows as i64 {
            let rail_net = if b % 2 == 0 { "VGND" } else { "VPWR" };
            if rail_net == net && (cell_row(b - 1) || cell_row(b)) {
                e.push(Shape::Via(Layer::Met1, "M1M2_PR", (sx, y0 + b * ROW)));
            }
        }
    }
    // Buses in the two empty rows, and met4 straps (the power pins).
    let strap_w = 1600;
    let mut strap_xs: Vec<(i64, &'static str)> = Vec::new();
    // A macro to be turned gets its straps along the bus rows instead: they
    // run north-south once turned, so the parent's met5 crosses them.
    let turned = spec.turn != 0;
    let turned_net = |band: usize| if band == band_s { "VGND" } else { "VPWR" };
    if !turned {
        let mut x = x_w0 + 4 * 920;
        let mut i = 0;
        while x < core_x1 - 3_000 || i < 2 {
            strap_xs.push(((x - x % 920 + 230).min(core_x1 - 3_000 - (core_x1 - 3_000) % 920 + 230), if i % 2 == 0 { "VPWR" } else { "VGND" }));
            i += 1;
            x += 40_000;
        }
        strap_xs.dedup_by_key(|s| s.0);
    }
    for band in [band_s, band_n] {
        let by = row_y(band);
        for (net, cy) in [("VGND", 800i64), ("VPWR", 1920)] {
            let e = power.entry(net).or_default();
            e.push(Shape::Rect(Layer::Met3, (x_w0, by + cy - 400, core_x1, by + cy + 400)));
            for (si, &sx) in stripe_xs.iter().enumerate() {
                let sn = if si % 2 == 0 { "VPWR" } else { "VGND" };
                if sn == net {
                    e.push(Shape::Via(Layer::Met2, "M2M3_PR", (sx, by + cy)));
                }
            }
            for &(x, sn) in &strap_xs {
                if sn == net {
                    for dx in [-500i64, 0, 500] {
                        e.push(Shape::Via(Layer::Met3, "M3M4_PR", (x + dx, by + cy)));
                    }
                }
            }
            // One net per bus row, on a strap as wide as the unturned ones
            // (the met3 buses are 0.8 um: too narrow for the parent's
            // met4-met5 via, which needs 1.18 um of met4, so a strap drawn
            // over the bus was never connected by the parent's grid).
            if turned && net == turned_net(band) {
                let mid = by + ROW / 2;
                let r = (x_w0, mid - strap_w / 2, core_x1, mid + strap_w / 2);
                e.push(Shape::Rect(Layer::Met4, r));
                let mut x = x_w0 + 600;
                while x < core_x1 - 600 {
                    e.push(Shape::Via(Layer::Met3, "M3M4_PR", (x, by + cy)));
                    x += 1_000;
                }
                cx.l.pins.push(Pin { name: net.into(), dir: Dir::Inout, layer: Layer::Met4, rect: r, power: Some(if net == "VGND" { "GROUND" } else { "POWER" }) });
            }
        }
    }
    for &(x, net) in &strap_xs {
        power.entry(net).or_default().push(Shape::Rect(Layer::Met4, (x - strap_w / 2, rows_y0, x + strap_w / 2, rows_y1)));
        cx.l.pins.push(Pin {
            name: net.into(),
            dir: Dir::Inout,
            layer: Layer::Met4,
            rect: (x - strap_w / 2, rows_y0, x + strap_w / 2, rows_y1),
            power: Some(if net == "VGND" { "GROUND" } else { "POWER" }),
        });
    }

    // ---- Route ----
    let mut router = Router::new(die);
    router.deadline = Some(deadline);
    // The core is drawn: nothing routes through it on met2/met3.
    for b in 0..nb {
        router.block(Layer::Met2, (core_x0, bank_y0(b), core_x1, bank_y1(b)));
        router.block(Layer::Met3, (core_x0, bank_y0(b), core_x1, bank_y1(b)));
    }
    for band in [band_s, band_n] {
        for cy in [800i64, 1920] {
            // Past the bus ends too: a via landing there must keep its spacing.
            router.block(Layer::Met3, (x_w0 - 700, row_y(band) + cy - 400, core_x1 + 700, row_y(band) + cy + 400));
        }
    }
    for &sx in &stripe_xs {
        // Clear of the stripe and the via landings at its ends.
        router.block(Layer::Met2, (sx - 150, rows_y0 - 500, sx + 150, rows_y1 + 500));
    }
    for &(x, _) in &strap_xs {
        router.block(Layer::Met4, (x - strap_w / 2, 0, x + strap_w / 2, die.1));
    }
    if turned {
        for band in [band_s, band_n] {
            router.block(Layer::Met4, (x_w0 - 700, row_y(band) - 300, core_x1 + 700, row_y(band) + ROW + 300));
        }
    }
    // Edge strips with pins stay free of other wiring on the pins' layer.
    let edge = 1500;
    let edge_free = if spec.one_edge {
        vec![(Layer::Met2, (0, 0, die.0, edge)), (Layer::Met3, (0, 0, die.0, edge))]
    } else {
        vec![
        (Layer::Met2, (0, 0, die.0, edge)),
        (Layer::Met2, (0, die.1 - edge, die.0, die.1)),
        (Layer::Met3, (0, 0, x_strip, die.1)),
        (Layer::Met4, (0, 0, x_strip, die.1)),
        // Above the south and north met2 pins: room for a via2.
        (Layer::Met3, (0, 0, die.0, edge)),
        (Layer::Met3, (0, die.1 - edge, die.0, die.1)),
    ]
    };
    for (l, r) in &edge_free {
        router.block(*l, *r);
    }
    // Drawn lines outside the core (row line ends, column ends, pin stubs)
    // belong to their nets.
    let nets: Vec<RouteNet> = cx.nets.iter().map(|(n, t)| RouteNet { name: n.clone(), terms: t.clone() }).collect();
    for (k, n) in nets.iter().enumerate() {
        for s in &cx.l.nets[&n.name].shapes {
            if let Shape::Wire(l @ (Layer::Met2 | Layer::Met3), a, b) = s {
                router.claim(k, *l, *a, *b);
            }
        }
    }
    let routed = router.route(&nets, if tight { 12 } else { 40 }).map_err(|f| format!("{}: routing failed on {}: {}", spec.name, f.net, f.reason))?;
    for (n, shapes) in nets.iter().zip(routed) {
        for s in shapes {
            cx.l.add(&n.name, s);
        }
    }
    cx.l.fill_met2_notches();
    cx.l.power = power;
    cx.l.open_met4 = spec.open_met4;

    // ---- Fill every cell row end to end ----
    for r in 0..n_rows {
        let mut occ: Vec<(i64, i64)> = cx.l.insts.iter().filter(|i| i.y == row_y(r)).map(|i: &Inst| (i.x, i.x + i.cell.width)).collect();
        occ.sort();
        let mut x = x_w0;
        let mut fills = Vec::new();
        for (a, b) in occ.into_iter().chain(std::iter::once((core_x1, core_x1))) {
            while x < a {
                let gap = a - x;
                let (cell, wdt) = [("fill_8", 3680), ("fill_4", 1840), ("fill_2", 920), ("fill_1", 460)].into_iter().find(|c| c.1 <= gap).unwrap();
                fills.push((x, cell));
                x += wdt;
            }
            x = x.max(b);
        }
        for (fx, cell) in fills {
            cx.l.place(format!("fill_{r}_{fx}"), cell, fx, r as i64, y0);
        }
    }

    let mut edge_free = edge_free;
    if spec.flip {
        edge_free = edge_free.into_iter().map(|(l, r)| (l, Layout::flipped_rect(cx.l.die, r))).collect();
        cx.l.flip();
    }
    if turned {
        let cw = spec.turn == 1;
        edge_free = edge_free.into_iter().map(|(l, r)| (l, Layout::turned_rect(cx.l.die, cw, r))).collect();
        cx.l.turn(cw);
    }
    Ok(Built { layout: cx.l, edge_free, k, rows, extra_row: extra, cell_area_um2: cell_area as f64 * ROW as f64 / 1e6 })
}
