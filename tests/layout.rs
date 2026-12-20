//! The generator's layouts: cells, wiring, pins, over many shapes.
use openlatch::{Built, ROUTE_TIMEOUT, Spec, array::read_names, build};
use std::collections::{BTreeMap, HashMap};

fn cells(b: &Built) -> BTreeMap<&'static str, u32> {
    let mut n = BTreeMap::new();
    for i in &b.layout.insts {
        *n.entry(i.cell.name).or_default() += 1;
    }
    n
}

/// Holds for every shape: cells on the grid without overlaps, every net
/// wired, every pin in the LEF.
fn check(spec: &Spec, b: &Built) {
    let l = &b.layout;
    let turned = spec.turn != 0;
    let mut rows: HashMap<i64, Vec<(i64, i64)>> = HashMap::new();
    for i in &l.insts {
        let (along, row) = if turned { (i.y, i.x) } else { (i.x, i.y) };
        rows.entry(row).or_default().push((along, along + i.cell.width));
    }
    for (row, mut cells) in rows {
        cells.sort_unstable();
        for w in cells.windows(2) {
            assert!(w[0].1 <= w[1].0, "{}: cells overlap in row {row}", spec.name);
        }
    }
    for (name, net) in &l.nets {
        let port = l.ports.iter().any(|p| name == &p.0 || name.starts_with(&format!("{}[", p.0)));
        if net.conns.len() + usize::from(port) > 1 {
            assert!(!net.shapes.is_empty(), "{}: {name} is not wired", spec.name);
        }
    }
    let lef = l.lef(&b.edge_free);
    let mut pins = vec!["clk".to_string(), "write_enable".into(), "VPWR".into(), "VGND".into()];
    pins.extend((0..spec.width).map(|i| format!("write_data[{i}]")));
    for (a, d) in &spec.reads {
        pins.extend((0..spec.width).map(|i| format!("{d}[{i}]")));
        pins.extend((0..openlatch::index_bits(spec.depth)).map(|i| format!("{a}[{i}]")));
    }
    for p in pins {
        assert!(lef.contains(&format!("  PIN {p}\n")), "{}: no pin {p}", spec.name);
    }
    let n = b.counts();
    assert_eq!(n.flops, spec.width * (1 + if spec.sync_read { spec.reads.len() as u32 } else { 0 }));
    assert_eq!(n.clock_gates, spec.depth.next_multiple_of(b.k) * spec.fold, "{}: one clock gate per word and slice", spec.name);
    assert!(n.latches >= spec.width * spec.depth);
}

fn made(spec: Spec) -> Built {
    let b = build(&spec, ROUTE_TIMEOUT).unwrap_or_else(|e| panic!("{e}"));
    check(&spec, &b);
    b
}

#[test]
fn many_shapes_build() {
    let specs: Vec<Spec> = [(1, 2), (2, 3), (3, 5), (8, 16), (9, 33), (32, 24), (64, 8), (100, 12), (16, 100)].map(|(w, d)| Spec::new(format!("s{w}x{d}"), w, d)).to_vec();
    std::thread::scope(|s| {
        for spec in specs {
            s.spawn(move || made(spec));
        }
    });
}

#[test]
fn one_latch_and_one_read_inverter_per_bit_and_port() {
    let b = made(Spec { reads: read_names(2), sync_read: true, words_per_row: Some(2), ..Spec::new("two", 16, 32) });
    let n = cells(&b);
    assert_eq!((n["dlxtp_1"], n["einvn_0"]), (16 * 32, 2 * 16 * 32));
}

#[test]
fn folding_a_word_makes_the_macro_narrower_and_taller() {
    let flat = made(Spec::new("flat", 32, 16));
    let folded = made(Spec { fold: 2, ..Spec::new("folded", 32, 16) });
    let ((w1, h1), (w2, h2)) = (flat.die_um(), folded.die_um());
    assert!(w2 < 0.7 * w1 && h2 > 1.4 * h1, "{w1}x{h1} vs {w2}x{h2}");
}

#[test]
fn deep_arrays_cut_their_bit_lines_into_segments() {
    let n = cells(&made(Spec { words_per_row: Some(1), ..Spec::new("deep", 8, 128) }));
    // Two segments, each with a row that drives its idle bit lines.
    assert_eq!((n["dlxtp_1"], n["mux2_1"]), (8 * 130, 8));
}

#[test]
fn turning_swaps_the_sides() {
    let flat = made(Spec::new("flat", 16, 16));
    for (turn, orient) in [(1, ") FE ;"), (3, ") FW ;")] {
        let t = made(Spec { turn, ..Spec::new("turned", 16, 16) });
        assert_eq!((t.layout.die.1, t.layout.die.0), flat.layout.die);
        assert!(t.layout.def().contains(orient));
    }
}

/// Every pin on one edge: no bigger than the usual layout, pins at the
/// edge asked for, north mirrored from south and west/east turned.
#[test]
fn every_pin_can_be_on_one_edge() {
    let base = Spec { reads: read_names(2), sync_read: true, ..Spec::new("edge", 12, 24) };
    let flat = made(base.clone());
    for (turn, flip, edge) in [(0, false, "south"), (0, true, "north"), (1, false, "west"), (3, false, "east")] {
        let b = made(Spec { one_edge: true, turn, flip, ..base.clone() });
        let (w, h) = b.layout.die;
        let (across, up) = if turn == 0 { (w, h) } else { (h, w) };
        assert!(across == flat.layout.die.0 && up <= flat.layout.die.1, "{edge}: {:?} against {:?}", b.layout.die, flat.layout.die);
        for p in b.layout.pins.iter().filter(|p| p.power.is_none()) {
            let (x0, y0, x1, y1) = p.rect;
            let on = match edge {
                "south" => y0 == 0,
                "north" => y1 == h,
                "west" => x0 == 0,
                _ => x1 == w,
            };
            assert!(on, "{edge}: {} at {:?}", p.name, p.rect);
        }
    }
}

#[test]
fn layouts_do_not_change_from_run_to_run() {
    let spec = Spec::new("same", 12, 20);
    assert_eq!(made(spec.clone()).layout.def(), made(spec).layout.def());
}

#[test]
fn shapes_that_do_not_fit_are_errors() {
    for (spec, want) in [
        (Spec { reads: read_names(6), ..Spec::new("ports", 8, 64) }, "do not fit the tiler"),
        (Spec::new("deep", 8, 5000), "do not fit the tiler"),
        (Spec { words_per_row: Some(3), ..Spec::new("three", 8, 12) }, "1, 2, 4 or 8"),
        (Spec { fold: 2, words_per_row: Some(2), ..Spec::new("both", 8, 16) }, "do not go together"),
        (Spec { fold: 4, ..Spec::new("narrow", 2, 16) }, "at most the word size"),
        (Spec::new("empty", 0, 16), "nothing to build"),
    ] {
        let e = build(&spec, ROUTE_TIMEOUT).unwrap_err();
        assert!(e.contains(want), "{e}");
    }
}
