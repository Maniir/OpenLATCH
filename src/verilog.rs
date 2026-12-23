//! Verilog views that do not come from the layout: the behavioural model and
//! the black box.

use crate::array::Spec;
use crate::index_bits;
use std::fmt::Write as _;

/// Black-box module for synthesis of the levels above.
pub fn blackbox(spec: &Spec, generator: &str) -> String {
    format!("// {n}: latch-array macro laid out by {generator} (black box).\n(* blackbox *)\n{}endmodule\n", declaration(spec), n = spec.name)
}

/// The signal ports shared by a structural netlist and its black box.
pub(crate) fn declaration(spec: &Spec) -> String {
    let abits = index_bits(spec.depth);
    let mut ports = vec!["clk".to_string(), "write_enable".into(), "write_addr".into(), "write_data".into()];
    let mut decl = format!("  input clk;\n  input write_enable;\n  input [{}:0] write_addr;\n  input [{}:0] write_data;\n", abits - 1, spec.width - 1);
    if spec.mask().is_some() {
        ports.push("byte_enable".into());
        decl += &format!("  input [{}:0] byte_enable;\n", spec.write_enables() - 1);
    }
    for (a, d) in &spec.reads {
        ports.push(a.clone());
        ports.push(d.clone());
        decl += &format!("  input [{}:0] {a};\n  output [{}:0] {d};\n", abits - 1, spec.width - 1);
    }
    format!("module {n} ({});\n{decl}", ports.join(", "), n = spec.name)
}

/// The array's behaviour as module items, for ports `clk`, `write_enable`,
/// `write_addr`, `write_data` and the read ports. `msb` and `last` are the
/// highest bit and word (numbers or constant expressions), `abits` the
/// address width. `always_latch` picks SystemVerilog latches over
/// `always @*`.
pub fn behaviour(msb: &str, last: &str, abits: u32, reads: &[(String, String)], sync_read: bool, always_latch: bool) -> String {
    behaviour_masked(msb, last, abits, reads, sync_read, always_latch, None)
}

/// The same with a `byte_enable` port of a bit per `mask` bits of the word.
pub fn behaviour_masked(msb: &str, last: &str, abits: u32, reads: &[(String, String)], sync_read: bool, always_latch: bool, mask: Option<u32>) -> String {
    let latch = |cond: &str| if always_latch { format!("always_latch if ({cond})") } else { format!("always @* if ({cond})") };
    let amsb = abits - 1;
    let mut t = format!(
        "// Latch array: one latch per bit. A write is issued like a flop RAM's\n\
         // (write_enable, write_addr and write_data in one cycle) and the word reads\n\
         // back from the next cycle on: write_data is held in a row of flops while\n\
         // the word's clock gate opens its latches for the high half of that cycle.\n\
         `ifndef VERILATOR\n\
         reg [{msb}:0] nc_wdata;\n\
         always @(posedge clk) nc_wdata <= write_data;\n\
         `endif\n\
         wire [{msb}:0] nc_word [0:{last}];\n\
         // Latches use non-blocking assignments so flops sampling a read at the\n\
         // clock edge that opens a word see the old word, as in hardware.\n\
         genvar nc_r;\n\
         for (nc_r = 0; nc_r <= {last}; nc_r = nc_r + 1) begin : nc_row\n\
         \x20   localparam [{amsb}:0] NC_ADDR = nc_r;\n\
         \x20   reg [{msb}:0] nc_q;\n\
         `ifdef VERILATOR\n\
         \x20   // Under Verilator the clock gate settles before the flops that sample at\n\
         \x20   // the same edge, so each word is simulated as flops (same cycles).\n\
         \x20   always @(posedge clk) if (write_enable && write_addr == NC_ADDR) nc_q <= write_data;\n\
         `else\n\
         \x20   // Clock gate: the write enable is latched while clk is low.\n\
         \x20   reg nc_en;\n\
         \x20   {} nc_en <= write_enable && write_addr == NC_ADDR;\n\
         \x20   wire nc_gclk = clk && nc_en;\n\
         \x20   {} nc_q <= nc_wdata;\n\
         `endif\n\
         \x20   assign nc_word[nc_r] = nc_q;\n\
         end\n",
        latch("!clk"),
        latch("nc_gclk")
    );
    if let Some(m) = mask {
        // Each group of bits has a clock gate of its own.
        let top = m - 1;
        let groups = format!("(({msb}) + 1) / {m}");
        for (from, to) in [
            (
                "    always @(posedge clk) if (write_enable && write_addr == NC_ADDR) nc_q <= write_data;\n".to_string(),
                format!("    integer nc_e;\n    always @(posedge clk) if (write_enable && write_addr == NC_ADDR)\n        for (nc_e = 0; nc_e < {groups}; nc_e = nc_e + 1)\n            if (byte_enable[nc_e]) nc_q[nc_e*{m} +: {m}] <= write_data[nc_e*{m} +: {m}];\n"),
            ),
            (
                format!("    reg nc_en;\n    {} nc_en <= write_enable && write_addr == NC_ADDR;\n    wire nc_gclk = clk && nc_en;\n    {} nc_q <= nc_wdata;\n", latch("!clk"), latch("nc_gclk")),
                format!(
                    "    genvar nc_e;\n    for (nc_e = 0; nc_e < {groups}; nc_e = nc_e + 1) begin : nc_part\n        reg nc_en;\n        {} nc_en <= write_enable && write_addr == NC_ADDR && byte_enable[nc_e];\n        wire nc_gclk = clk && nc_en;\n        {} nc_q[nc_e*{m} + {top}:nc_e*{m}] <= nc_wdata[nc_e*{m} + {top}:nc_e*{m}];\n    end\n",
                    latch("!clk"),
                    latch("nc_gclk")
                ),
            ),
        ] {
            assert!(t.contains(&from), "the write part of the model");
            t = t.replace(&from, &to);
        }
    }
    for (k, (addr, data)) in reads.iter().enumerate() {
        if sync_read {
            let _ = writeln!(t, "reg [{msb}:0] nc_rd{k};\nalways @(posedge clk) nc_rd{k} <= nc_word[{addr}];\nassign {data} = nc_rd{k};");
        } else {
            let _ = writeln!(t, "assign {data} = nc_word[{addr}];");
        }
    }
    t
}

/// Simulation model of the macro (Verilog-2001).
pub fn model(spec: &Spec, generator: &str) -> String {
    model_with_supplies(spec, generator, "VPWR", "VGND")
}

pub(crate) fn model_with_supplies(spec: &Spec, generator: &str, power: &str, ground: &str) -> String {
    let abits = index_bits(spec.depth);
    let mut names = vec!["clk".to_string(), "write_enable".into(), "write_addr".into(), "write_data".into()];
    let mut decl = format!("  input clk;\n  input write_enable;\n  input [{}:0] write_addr;\n  input [{}:0] write_data;\n", abits - 1, spec.width - 1);
    if spec.mask().is_some() {
        names.push("byte_enable".into());
        decl += &format!("  input [{}:0] byte_enable;\n", spec.write_enables() - 1);
    }
    for (a, d) in &spec.reads {
        names.extend([a.clone(), d.clone()]);
        decl += &format!("  input [{}:0] {a};\n  output [{}:0] {d};\n", abits - 1, spec.width - 1);
    }
    let ports = names.iter().map(|n| format!("    {n}")).collect::<Vec<_>>().join(",\n");
    let body = behaviour_masked(&(spec.width - 1).to_string(), &(spec.depth - 1).to_string(), abits, &spec.reads, spec.sync_read, false, spec.mask());
    // Compiler directives stay at the left margin.
    let body: String = body.lines().map(|l| if l.starts_with('`') { format!("{l}\n") } else { format!("  {l}\n") }).collect();
    let body = body.replace("  for (nc_r", "  generate for (nc_r").replace("\n  end\n", "\n  end endgenerate\n");
    format!(
        "// {n}: {generator} latch-array model\n// Words: {}\n// Word size: {}\n// Read ports: {}{}\n{}\nmodule {n} (\n`ifdef USE_POWER_PINS\n    {power},\n    {ground},\n`endif\n{ports}\n);\n`ifdef USE_POWER_PINS\n  inout {power};\n  inout {ground};\n`endif\n{decl}\n{body}endmodule\n",
        spec.depth,
        spec.width,
        spec.reads.len(),
        if spec.sync_read { " (registered)" } else { "" },
        spec.mask().map_or(String::new(), |m| format!("// Bits per write enable: {m}\n")),
        n = spec.name
    )
}
