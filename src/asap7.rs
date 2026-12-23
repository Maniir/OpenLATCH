//! Gate-level latch memories for ASAP7 7.5-track RVT.
//!
//! The SKY130 layout uses tri-state bit lines. Here each port instead has
//! shared one-hot selects and a balanced read tree for every data bit.
//! Placement, buffering, clock distribution and routing belong to the host.
//!
//! Source for names, signal pins and site counts: OpenROAD-flow-scripts,
//! flow/platforms/asap7/lef/asap7sc7p5t_28_R_1x_220121a.lef.

use crate::{Spec, index_bits, verilog};
use std::fmt::Write as _;

pub const SITE: &str = "asap7sc7p5t";
pub const SITE_WIDTH_NM: u32 = 54;
pub const ROW_HEIGHT_NM: u32 = 270;

/// One output per cell. N fixes the arity at every instantiation.
#[derive(Clone, Copy)]
struct Cell<const N: usize> {
    name: &'static str,
    sites: u32,
    inputs: [&'static str; N],
    output: &'static str,
}

const LATCH: Cell<2> = Cell { name: "DHLx1_ASAP7_75t_R", sites: 15, inputs: ["CLK", "D"], output: "Q" };
const GATE: Cell<3> = Cell { name: "ICGx1_ASAP7_75t_R", sites: 18, inputs: ["CLK", "ENA", "SE"], output: "GCLK" };
// The smaller DFFHQN variants expose the inverted output.
const FF: Cell<2> = Cell { name: "DFFHQx4_ASAP7_75t_R", sites: 25, inputs: ["CLK", "D"], output: "Q" };
const TIE: Cell<0> = Cell { name: "TIELOx1_ASAP7_75t_R", sites: 3, inputs: [], output: "L" };
const AND: Cell<2> = Cell { name: "AND2x2_ASAP7_75t_R", sites: 6, inputs: ["A", "B"], output: "Y" };
const OR: Cell<2> = Cell { name: "OR2x2_ASAP7_75t_R", sites: 6, inputs: ["A", "B"], output: "Y" };
const INV: Cell<1> = Cell { name: "INVx2_ASAP7_75t_R", sites: 4, inputs: ["A"], output: "Y" };

/// A mapped logical view, without any physical macro or timing claims.
#[derive(Debug)]
pub struct Mapped {
    /// Complete unpowered structural Verilog module.
    pub verilog: String,
    pub instances: usize,
    sites: u64,
    body: std::ops::Range<usize>,
}

impl Mapped {
    /// Cell instances, local wires and assignments for embedding under
    /// the same ports in a host-generated module. One-bit ports may also
    /// be declared as scalars in the host.
    pub fn body(&self) -> &str {
        &self.verilog[self.body.clone()]
    }

    /// Sum of the 1x LEF footprints. Excludes routing space, taps and fillers.
    pub fn cell_area_um2(&self) -> f64 {
        self.sites as f64 * f64::from(SITE_WIDTH_NM * ROW_HEIGHT_NM) / 1_000_000.0
    }

    fn place<const N: usize>(&mut self, cell: Cell<N>, signals: [&str; N]) -> String {
        let id = self.instances;
        self.instances += 1;
        self.sites += u64::from(cell.sites);
        let wire = format!("ol_n{id}");
        write!(self.verilog, "  wire {wire};\n  {} ol_u{id} (", cell.name).unwrap();
        for (pin, signal) in cell.inputs.iter().zip(signals) {
            write!(self.verilog, ".{pin}({signal}), ").unwrap();
        }
        writeln!(self.verilog, ".{}({wire}));", cell.output).unwrap();
        wire
    }

    fn tree(&mut self, cell: Cell<2>, signals: &[String]) -> String {
        if let [one] = signals {
            return one.clone();
        }
        let (left, right) = signals.split_at(signals.len() / 2);
        let a = self.tree(cell, left);
        let b = self.tree(cell, right);
        self.place(cell, [&a, &b])
    }

    fn decode(&mut self, addr: &str, words: u32) -> Vec<String> {
        let bits: Vec<_> = (0..index_bits(words)).map(|i| port_bit(addr, i, index_bits(words))).collect();
        let inverted: Vec<_> = bits.iter().map(|b| self.place(INV, [b])).collect();
        (0..words).map(|row| {
            let terms: Vec<_> = bits.iter().enumerate().map(|(i, b)| {
                if row & (1 << i) == 0 { inverted[i].clone() } else { b.clone() }
            }).collect();
            self.tree(AND, &terms)
        }).collect()
    }
}

fn port_bit(name: &str, index: u32, width: u32) -> String {
    if width == 1 { name.to_owned() } else { format!("{name}[{index}]") }
}

/// Map a memory to ASAP7 cells. Physical preferences must be left unset.
/// Addresses outside the specified depth are invalid, as in the RTL model.
///
/// ```
/// let mut spec = openlatch::Spec::new("tags", 16, 32);
/// spec.write_size = Some(8);
/// let gates = openlatch::asap7::map(&spec).unwrap();
/// assert_eq!(gates.verilog.matches("DHLx1_ASAP7_75t_R").count(), 512);
/// ```
pub fn map(spec: &Spec) -> Result<Mapped, String> {
    if spec.width == 0 || spec.depth < 2 || spec.reads.is_empty() {
        return Err("ASAP7 latch arrays need at least 1 bit, 2 words and 1 read port".into());
    }
    let group = spec.write_size.unwrap_or(spec.width);
    if group == 0 || spec.width % group != 0 {
        return Err(format!("write_size={group} must divide the word size ({})", spec.width));
    }
    if spec.words_per_row.is_some() || spec.fold != 1 || spec.turn != 0 || spec.one_edge || spec.flip || spec.dense || spec.open_met4 {
        return Err("ASAP7 netlists have no layout. Omit the physical shape options.".into());
    }

    let mut net = Mapped {
        verilog: format!("// OpenLATCH ASAP7 7.5t RVT, structural netlist\n{}", verilog::declaration(spec)),
        instances: 0,
        sites: 0,
        body: 0..0,
    };
    net.body.start = net.verilog.len();
    let data: Vec<_> = (0..spec.width).map(|b| net.place(FF, ["clk", &port_bit("write_data", b, spec.width)])).collect();
    let mut rows = Vec::new();
    for select in net.decode("write_addr", spec.depth) {
        let writing = net.place(AND, ["write_enable", &select]);
        let mut bits = Vec::new();
        for (lane, slice) in data.chunks(group as usize).enumerate() {
            let enable = if spec.mask().is_some() {
                net.place(AND, [&writing, &format!("byte_enable[{lane}]")])
            } else {
                writing.clone()
            };
            let scan_off = net.place(TIE, []);
            let word_clk = net.place(GATE, ["clk", &enable, &scan_off]);
            bits.extend(slice.iter().map(|d| net.place(LATCH, [&word_clk, d])));
        }
        rows.push(bits);
    }
    for (addr, output) in &spec.reads {
        let read = net.decode(addr, spec.depth);
        for bit in 0..spec.width as usize {
            let terms: Vec<_> = rows.iter().zip(&read).map(|(row, sel)| net.place(AND, [&row[bit], sel])).collect();
            let mut value = net.tree(OR, &terms);
            if spec.sync_read {
                value = net.place(FF, ["clk", &value]);
            }
            let target = port_bit(output, bit as u32, spec.width);
            writeln!(net.verilog, "  assign {target} = {value};").unwrap();
        }
    }
    net.body.end = net.verilog.len();
    net.verilog.push_str("endmodule\n");
    Ok(net)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Check against the installed file rather than copying a LEF into the repo.
    #[test]
    #[ignore = "set OPENLATCH_ASAP7_LEF to the ASAP7 1x RVT cell LEF"]
    fn asap7_matches_lef() {
        let path = std::env::var_os("OPENLATCH_ASAP7_LEF").expect("set OPENLATCH_ASAP7_LEF");
        let lef = std::fs::read_to_string(path).unwrap();
        let lines: Vec<&str> = lef.lines().map(str::trim).collect();
        fn block<'a>(lines: &'a [&str], kind: &str, name: &str) -> &'a [&'a str] {
            let begin = format!("{kind} {name}");
            let end = format!("END {name}");
            let start = lines.iter().position(|l| *l == begin).unwrap_or_else(|| panic!("missing {begin}"));
            let length = lines[start..].iter().position(|l| *l == end).unwrap();
            &lines[start..start + length]
        }
        fn size(lines: &[&str], sites: u32) {
            let dim = lines.iter().find_map(|l| l.strip_prefix("SIZE ")).unwrap();
            let mut numbers = dim.split_whitespace().filter_map(|s| s.parse::<f64>().ok());
            for nm in [sites * SITE_WIDTH_NM, ROW_HEIGHT_NM] {
                assert!((numbers.next().unwrap() * 1000.0 - f64::from(nm)).abs() < 1e-6, "{}: {dim}", lines[0]);
            }
        }
        fn check<const N: usize>(lines: &[&str], cell: Cell<N>) {
            let master = block(lines, "MACRO", cell.name);
            size(master, cell.sites);
            assert!(master.contains(&format!("SITE {SITE} ;").as_str()));
            assert_eq!(master.iter().filter(|l| l.starts_with("PIN ")).count(), N + 3);
            for pin in cell.inputs {
                assert!(block(master, "PIN", pin).contains(&"DIRECTION INPUT ;"));
            }
            assert!(block(master, "PIN", cell.output).contains(&"DIRECTION OUTPUT ;"));
            for pin in ["VDD", "VSS"] {
                assert!(block(master, "PIN", pin).contains(&"DIRECTION INOUT ;"));
            }
        }
        size(block(&lines, "SITE", SITE), 1);
        for cell in [LATCH, FF, AND, OR] {
            check(&lines, cell);
        }
        check(&lines, GATE);
        check(&lines, INV);
        check(&lines, TIE);
    }
}
