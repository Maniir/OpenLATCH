//! The HTML datasheet.

use crate::array::{Built, Spec};
use crate::index_bits;
use crate::options::{Corner, Options};
use crate::verify::Results;

fn table(title: &str, head: &[&str], rows: &[Vec<String>]) -> String {
    let cells = |tag: &str, r: &[String]| r.iter().map(|c| format!("<{tag}>{}</{tag}>", c.replace('&', "&amp;").replace('<', "&lt;"))).collect::<String>();
    let head: Vec<String> = head.iter().map(|s| s.to_string()).collect();
    format!("<h2>{title}</h2>\n<table>\n<tr>{}</tr>\n{}</table>\n", cells("th", &head), rows.iter().map(|r| format!("<tr>{}</tr>\n", cells("td", r))).collect::<String>())
}

pub fn html(opts: &Options, spec: &Spec, b: &Built, corners: &[Corner], r: &Results) -> String {
    let row = |a: &str, b: String| vec![a.to_string(), b];
    let (w, h) = b.die_um();
    let bits = f64::from(spec.width) * f64::from(spec.depth);
    let n = b.counts();
    let count = |v: Option<u64>| v.map_or("not checked".to_string(), |v| if v == 0 { "clean".into() } else { format!("{v} errors") });
    let slack = |v: Option<f64>| v.map_or("not measured".to_string(), |v| format!("{v:.3} ns"));
    let mut facts = vec![
        row("Words", spec.depth.to_string()),
        row("Word size", format!("{} bits", spec.width)),
        row("Write ports", spec.mask().map_or("1".into(), |m| format!("1, an enable per {m} bits"))),
        row("Read ports", format!("{} ({})", spec.reads.len(), if spec.sync_read { "registered: data one cycle after the address" } else { "combinational" })),
        row("Width x height", format!("{w:.2} x {h:.2} µm")),
        row("Area", format!("{:.0} µm² ({:.1} µm² per bit)", w * h, w * h / bits)),
        row("Rows", format!("{}, {} words per row{}", b.rows, b.k, if spec.fold > 1 { format!(", {} rows per word", spec.fold) } else { String::new() })),
        row("Cells", format!("{} latches, {} clock gates, {} flops, {} others", n.latches, n.clock_gates, n.flops, n.other)),
    ];
    if opts.pin_edge != "none" {
        facts.push(row("Pins", format!("all on the {} edge", opts.pin_edge)));
    } else if spec.turn != 0 {
        facts.push(row("Rotation", opts.rotate.clone()));
    }
    let checks = [row("DRC (Magic)", count(r.drc)), row("LVS (Netgen)", count(r.lvs)), row(&format!("Worst setup slack inside, at {} ns", opts.clock_period), slack(r.setup)), row("Worst hold slack inside", slack(r.hold))];
    // Edges the pins are on, as the macro is laid out (one edge: all south),
    // mirrored and turned.
    let edge = |e: usize| {
        let e = if spec.one_edge { 3 } else { e };
        let e = if spec.flip && e % 2 == 1 { 4 - e } else { e };
        ["west", "north", "east", "south"][(e + usize::from(spec.turn)) % 4]
    };
    let abits = index_bits(spec.depth);
    let pin = |n: &str, d: &str, bits: u32, e: usize, what: &str| vec![n.to_string(), d.into(), bits.to_string(), edge(e).into(), what.into()];
    let mut pins = vec![
        pin("clk", "in", 1, 0, "Clock, rising edge"),
        pin("write_enable", "in", 1, 0, "Write the word at write_addr in this cycle, active high"),
        pin("write_addr", "in", abits, 0, ""),
        pin("write_data", "in", spec.width, 3, ""),
    ];
    if let Some(m) = spec.mask() {
        pins.push(pin("byte_enable", "in", spec.write_enables(), 3, &format!("Bit i lets a write change bits {m}i to {m}i + {} of the word", m - 1)));
    }
    for (a, d) in &spec.reads {
        pins.push(pin(a, "in", abits, 0, ""));
        pins.push(pin(d, "out", spec.width, 1, ""));
    }
    for (p, what) in [("VPWR", "Power, met4"), ("VGND", "Ground, met4")] {
        pins.push(vec![p.into(), "inout".into(), "1".into(), "straps".into(), what.into()]);
    }
    let corner_rows: Vec<Vec<String>> = corners
        .iter()
        .map(|c| vec![c.process.into(), format!("{} V", c.volt), format!("{} °C", c.temp), format!("{}_{}.lib", spec.name, c.suffix()), if r.characterized { "characterized (OpenROAD, extracted parasitics)" } else { "analytical estimate" }.into()])
        .collect();
    format!(
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<title>{n}</title>\n<style>\nbody {{ font-family: sans-serif; max-width: 60em; margin: 2em auto; padding: 0 1em; color: #222; background: #fff; }}\ntable {{ border-collapse: collapse; }}\nth, td {{ border: 1px solid #bbb; padding: 0.3em 0.8em; text-align: left; }}\nth {{ background: #eee; }}\n</style>\n</head>\n<body>\n<h1>{n}</h1>\n<p>Latch array compiled by OpenLATCH {v} for {tech} (sky130_fd_sc_hd).</p>\n{}{}{}{}</body>\n</html>\n",
        table("Memory", &["", ""], &facts),
        table("Checks", &["", ""], &checks),
        table("Pins", &["Pin", "Direction", "Bits", "Edge", ""], &pins),
        table("Timing models", &["Process", "Voltage", "Temperature", "File", "Source"], &corner_rows),
        n = spec.name,
        v = crate::compiler::VERSION,
        tech = opts.tech_name,
    )
}
