//! sky130_fd_sc_hd cells the tiler places: width and, per signal pin, where an
//! M1M2 via lands: met2 track x, li1 contact x (a met1 strap joins them when
//! they differ), y, and whether the pin is on met1 (no li1 contact). Computed
//! from the library LEF by checking every pad against the cell's own metal1 and
//! the other pins (spacing 0.14 µm, 0.17 to obstructions) and verified in Magic
//! with neighbours abutting in N and FS rows.

#[derive(Debug)]
pub struct Cell {
    pub name: &'static str,
    /// Width, nm.
    pub width: i64,
    /// Signal pins: name, met2 track x, contact x, y (nm, N orientation), met1 pin.
    pub pins: &'static [(&'static str, i64, i64, i64, bool)],
}

pub static CELLS: &[Cell] = &[
    Cell { name: "dlxtp_1", width: 5520, pins: &[("D", 1610, 1610, 1160, false), ("GATE", 230, 230, 1220, false), ("Q", 5290, 5290, 1760, false)] },
    Cell { name: "einvn_0", width: 1840, pins: &[("A", 1150, 1590, 1360, false), ("TE_B", 230, 230, 1360, false), ("Z", 1610, 1610, 510, false)] },
    Cell { name: "dfxtp_1", width: 7360, pins: &[("CLK", 230, 230, 1360, false), ("D", 1610, 1560, 1160, false), ("Q", 7130, 7130, 1660, false)] },
    Cell { name: "dlclkp_1", width: 6440, pins: &[("CLK", 230, 230, 1360, true), ("GATE", 1610, 1610, 1530, false), ("GCLK", 6210, 6210, 1580, false)] },
    Cell { name: "dlclkp_2", width: 6900, pins: &[("CLK", 230, 230, 1360, true), ("GATE", 2070, 2070, 1530, false), ("GCLK", 6210, 6210, 1580, false)] },
    Cell { name: "dlclkp_4", width: 7820, pins: &[("CLK", 230, 230, 1360, true), ("GATE", 1610, 1620, 850, false), ("GCLK", 7130, 7130, 1360, false)] },
    Cell { name: "inv_1", width: 1380, pins: &[("A", 690, 560, 1230, false), ("Y", 1150, 960, 1630, false)] },
    Cell { name: "inv_2", width: 1380, pins: &[("A", 230, 230, 1240, false), ("Y", 690, 690, 1360, false)] },
    Cell { name: "inv_4", width: 2300, pins: &[("A", 230, 230, 1240, false), ("Y", 2070, 2070, 1360, false)] },
    Cell { name: "inv_8", width: 4140, pins: &[("A", 1150, 1150, 1240, false), ("Y", 230, 230, 1360, false)] },
    Cell { name: "inv_16", width: 7360, pins: &[("A", 230, 230, 1230, false), ("Y", 6670, 6670, 1360, false)] },
    Cell { name: "buf_1", width: 1380, pins: &[("A", 230, 230, 1270, false), ("X", 1150, 1150, 1650, false)] },
    Cell { name: "buf_2", width: 1840, pins: &[("A", 230, 230, 1270, false), ("X", 1150, 1150, 1650, false)] },
    Cell { name: "buf_4", width: 2760, pins: &[("A", 230, 230, 1230, false), ("X", 1150, 1150, 1530, false)] },
    Cell { name: "buf_8", width: 5520, pins: &[("A", 230, 230, 1190, false), ("X", 2070, 2070, 1530, false)] },
    Cell { name: "buf_16", width: 10120, pins: &[("A", 230, 230, 1190, false), ("X", 9890, 9890, 1360, false)] },
    Cell { name: "clkbuf_1", width: 1380, pins: &[("A", 1150, 1150, 1270, false), ("X", 230, 230, 1650, false)] },
    Cell { name: "clkbuf_2", width: 1840, pins: &[("A", 690, 690, 1240, false), ("X", 1610, 1610, 1360, false)] },
    Cell { name: "clkbuf_4", width: 2760, pins: &[("A", 690, 690, 1240, false), ("X", 2530, 2530, 1330, false)] },
    Cell { name: "clkbuf_8", width: 5060, pins: &[("A", 230, 230, 1240, false), ("X", 3910, 3910, 1360, false)] },
    Cell { name: "clkbuf_16", width: 9200, pins: &[("A", 230, 230, 1240, false), ("X", 8050, 8050, 1360, false)] },
    Cell { name: "nand2_1", width: 1380, pins: &[("A", 1150, 1150, 1240, false), ("B", 230, 230, 1240, false), ("Y", 690, 690, 1570, false)] },
    Cell { name: "nand2_2", width: 2300, pins: &[("A", 1150, 1150, 1240, false), ("B", 230, 230, 1240, false), ("Y", 2070, 2070, 1360, false)] },
    Cell { name: "nand2_4", width: 4140, pins: &[("A", 2990, 2990, 1240, false), ("B", 230, 230, 1240, false), ("Y", 2070, 2070, 1360, false)] },
    Cell { name: "nand3_1", width: 1840, pins: &[("A", 1610, 1610, 1240, false), ("B", 1150, 1150, 1240, false), ("C", 230, 230, 1240, false), ("Y", 690, 690, 1580, false)] },
    Cell { name: "nand3_2", width: 3680, pins: &[("A", 230, 230, 1240, false), ("B", 1610, 1610, 1190, false), ("C", 2990, 2990, 1190, false), ("Y", 690, 690, 1360, false)] },
    Cell { name: "nand3_4", width: 6440, pins: &[("A", 4370, 4370, 1190, false), ("B", 2530, 2530, 1190, false), ("C", 230, 230, 1190, false), ("Y", 6210, 6210, 1360, false)] },
    Cell { name: "nand4_1", width: 2300, pins: &[("A", 2070, 2070, 1360, false), ("B", 1150, 1150, 740, false), ("C", 690, 690, 1240, false), ("D", 230, 230, 1240, false), ("Y", 1610, 1610, 1580, false)] },
    Cell { name: "nand4_2", width: 4600, pins: &[("A", 4370, 4370, 1190, false), ("B", 2530, 2530, 1190, false), ("C", 1610, 1610, 1190, false), ("D", 230, 230, 1190, false), ("Y", 690, 690, 1530, false)] },
    Cell { name: "nand4_4", width: 7820, pins: &[("A", 6670, 6670, 1190, false), ("B", 4370, 4370, 1190, false), ("C", 2530, 2530, 1190, false), ("D", 230, 230, 1190, false), ("Y", 690, 690, 1530, false)] },
    Cell { name: "and2_1", width: 2300, pins: &[("A", 230, 230, 1410, false), ("B", 1150, 1150, 1240, false), ("X", 2070, 2070, 1360, false)] },
    Cell { name: "and2_2", width: 2760, pins: &[("A", 230, 230, 1410, false), ("B", 1150, 1150, 1240, false), ("X", 2070, 2070, 1360, false)] },
    Cell { name: "and2_4", width: 3220, pins: &[("A", 230, 230, 1360, false), ("B", 690, 690, 1240, false), ("X", 2990, 2990, 1360, false)] },
    Cell { name: "and3_1", width: 2300, pins: &[("A", 230, 230, 930, false), ("B", 1150, 1150, 2210, false), ("C", 1610, 1390, 1130, false), ("X", 2070, 2070, 1850, false)] },
    Cell { name: "and3_2", width: 2760, pins: &[("A", 230, 230, 1160, false), ("B", 1150, 1150, 2210, false), ("C", 1610, 1390, 1160, false), ("X", 2530, 2530, 1360, false)] },
    Cell { name: "and3_4", width: 4140, pins: &[("A", 230, 230, 1430, false), ("B", 1150, 1150, 1250, false), ("C", 1610, 1610, 1240, false), ("X", 3910, 3910, 1360, false)] },
    Cell { name: "and4_1", width: 3220, pins: &[("A", 230, 230, 1360, false), ("B", 1150, 1150, 1240, false), ("C", 1610, 1610, 1240, false), ("D", 2070, 2070, 1240, false), ("X", 2990, 2990, 1360, false)] },
    Cell { name: "and4_2", width: 3680, pins: &[("A", 230, 230, 1360, false), ("B", 1150, 1150, 1240, false), ("C", 1610, 1610, 1220, false), ("D", 2070, 2070, 1240, false), ("X", 2990, 2980, 1360, false)] },
    Cell { name: "and4_4", width: 4140, pins: &[("A", 230, 230, 1360, false), ("B", 1150, 1150, 1240, false), ("C", 1610, 1610, 1240, false), ("D", 2070, 2070, 850, false), ("X", 3910, 3910, 1360, false)] },
    Cell { name: "mux2_1", width: 4140, pins: &[("A0", 2070, 2080, 1330, false), ("A1", 2530, 2530, 1360, false), ("S", 2990, 2990, 1530, false), ("X", 230, 230, 1580, false)] },
    Cell { name: "mux2_2", width: 4140, pins: &[("A0", 2530, 2530, 1400, false), ("A1", 2990, 2990, 940, false), ("S", 3450, 3450, 1360, false), ("X", 690, 690, 1680, false)] },
    Cell { name: "mux2i_1", width: 3680, pins: &[("A0", 230, 230, 1200, false), ("A1", 1150, 1150, 1530, false), ("S", 3450, 3450, 1360, false), ("Y", 690, 690, 1360, false)] },
    Cell { name: "conb_1", width: 1380, pins: &[("HI", 230, 230, 1360, false), ("LO", 1150, 1150, 1360, false)] },
    Cell { name: "or2_1", width: 2300, pins: &[("A", 1150, 1150, 1240, false), ("B", 230, 230, 1240, false), ("X", 2070, 2070, 1360, false)] },
    Cell { name: "or2_2", width: 2300, pins: &[("A", 1150, 1150, 1240, false), ("B", 230, 240, 1240, false), ("X", 2070, 2070, 1360, false)] },
    Cell { name: "fill_1", width: 460, pins: &[] },
    Cell { name: "fill_2", width: 920, pins: &[] },
    Cell { name: "fill_4", width: 1840, pins: &[] },
    Cell { name: "fill_8", width: 3680, pins: &[] },
    Cell { name: "tapvpwrvgnd_1", width: 460, pins: &[] },
    Cell { name: "decap_3", width: 1380, pins: &[] },
    Cell { name: "decap_4", width: 1840, pins: &[] },
    Cell { name: "decap_6", width: 2760, pins: &[] },
    Cell { name: "decap_8", width: 3680, pins: &[] },
    Cell { name: "decap_12", width: 5520, pins: &[] },
];

pub fn cell(name: &str) -> &'static Cell {
    CELLS.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("tiler has no cell {name}"))
}
