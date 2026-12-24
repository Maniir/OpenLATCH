//! Liberty timing models estimated from the array's shape.

use crate::array::{Built, Spec};
use crate::index_bits;
use std::fmt::Write as _;

/// Volts and degrees Celsius of a sky130 library corner such as
/// `ss_n40C_1v60`.
pub fn corner_conditions(corner: &str) -> (f64, f64) {
    let mut parts = corner.split('_').skip(1);
    let temp = parts.next().and_then(|t| t.strip_suffix('C')).and_then(|t| t.replace('n', "-").parse().ok()).unwrap_or(25.0);
    let volt = parts.next().and_then(|v| v.replace('v', ".").parse().ok()).unwrap_or(1.8);
    (volt, temp)
}

/// How much slower than typical the cells are, from extracted arrays timed
/// by OpenROAD at every corner.
fn delay_scale(corner: &str) -> f64 {
    match corner {
        "ss_n40C_1v28" => 8.0,
        "ss_n40C_1v35" => 5.5,
        "ss_n40C_1v40" => 4.5,
        "ss_n40C_1v44" => 4.0,
        "ss_100C_1v40" => 3.0,
        "ss_n40C_1v60" => 2.5,
        "ff_n40C_1v95" => 0.6,
        c if c.starts_with("ss") => 2.0,
        _ => 1.0,
    }
}

/// Timing model used when the checking tools cannot write one: setup and
/// hold of the inputs at the clock's rising edge and the read access time,
/// from the cell counts on each path, scaled per corner. Good for planning
/// only: setup is pessimistic, but hold can be a little short of what
/// extraction finds. OpenROAD's `write_timing_model` replaces it.
pub fn analytical(spec: &Spec, b: &Built, corner: &str, generator: &str) -> String {
    let scale = delay_scale(corner);
    let (volt, temp) = corner_conditions(corner);
    let abits = index_bits(spec.depth);
    let kb = b.k.ilog2();
    let rows = f64::from(b.rows);
    let access = scale * (1.2 + 0.015 * rows + 0.25 * f64::from(kb) + 0.002 * f64::from(b.k * spec.width));
    let wsetup = scale * 0.8;
    let dsetup = scale * 0.3;
    // The clock pin reaches the write flops through the clock tree (about
    // 0.6 ns at ss, measured with parasitics): inputs must be held that long.
    let hold = scale * 0.4;
    let clk_q = scale * 0.85;
    let n = &spec.name;
    let area = b.layout.die.0 as f64 * b.layout.die.1 as f64 / 1e6;
    let mut s = String::new();
    let _ = writeln!(
        s,
        "/* {n}: latch array laid out by {generator}. Fallback timing model ({corner}): estimates, not characterised. */\nlibrary ({n}) {{\n  delay_model : table_lookup;\n  time_unit : \"1ns\";\n  voltage_unit : \"1V\";\n  current_unit : \"1mA\";\n  capacitive_load_unit (1, pf);\n  pulling_resistance_unit : \"1kohm\";\n  leakage_power_unit : \"1nW\";\n  nom_process : 1.0;\n  nom_voltage : {volt};\n  nom_temperature : {temp};\n  default_max_transition : 1.5;\n  operating_conditions ({corner}) {{ process : 1.0; voltage : {volt}; temperature : {temp}; }}\n  default_operating_conditions : {corner};"
    );
    let enables = spec.write_enables();
    for (t, w) in [("nc_data", spec.width), ("nc_addr", abits)].into_iter().chain((enables > 0).then_some(("nc_be", enables))) {
        let _ = writeln!(s, "  type ({t}) {{ base_type : array; data_type : bit; bit_width : {w}; bit_from : {}; bit_to : 0; downto : true; }}", w - 1);
    }
    let _ = writeln!(s, "  cell ({n}) {{\n    area : {area:.3};\n    interface_timing : true;\n    pin (clk) {{ direction : input; clock : true; capacitance : 0.02; }}");
    let check = |setup: f64| {
        format!(
            "      timing () {{ related_pin : \"clk\"; timing_type : setup_rising; rise_constraint (scalar) {{ values (\"{setup:.3}\"); }} fall_constraint (scalar) {{ values (\"{setup:.3}\"); }} }}\n      timing () {{ related_pin : \"clk\"; timing_type : hold_rising; rise_constraint (scalar) {{ values (\"{hold:.3}\"); }} fall_constraint (scalar) {{ values (\"{hold:.3}\"); }} }}"
        )
    };
    let _ = writeln!(s, "    pin (write_enable) {{\n      direction : input; capacitance : 0.005;\n{}\n    }}", check(wsetup));
    let _ = writeln!(s, "    bus (write_addr) {{\n      bus_type : nc_addr; direction : input; capacitance : 0.005;\n{}\n    }}", check(wsetup));
    let _ = writeln!(s, "    bus (write_data) {{\n      bus_type : nc_data; direction : input; capacitance : 0.003;\n{}\n    }}", check(dsetup));
    if enables > 0 {
        let _ = writeln!(s, "    bus (byte_enable) {{\n      bus_type : nc_be; direction : input; capacitance : 0.003;\n{}\n    }}", check(wsetup));
    }
    for (a, d) in &spec.reads {
        if spec.sync_read {
            let _ = writeln!(s, "    bus ({a}) {{\n      bus_type : nc_addr; direction : input; capacitance : 0.005;\n{}\n    }}", check(access + 0.2 * scale));
            let _ = writeln!(
                s,
                "    bus ({d}) {{\n      bus_type : nc_data; direction : output; max_capacitance : 0.2;\n      timing () {{ related_pin : \"clk\"; timing_type : rising_edge; cell_rise (scalar) {{ values (\"{clk_q:.3}\"); }} cell_fall (scalar) {{ values (\"{clk_q:.3}\"); }} rise_transition (scalar) {{ values (\"0.3\"); }} fall_transition (scalar) {{ values (\"0.3\"); }} }}\n    }}"
            );
        } else {
            let _ = writeln!(s, "    bus ({a}) {{ bus_type : nc_addr; direction : input; capacitance : 0.005; }}");
            let _ = writeln!(
                s,
                "    bus ({d}) {{\n      bus_type : nc_data; direction : output; max_capacitance : 0.2;\n      timing () {{ related_pin : \"{a}\"; timing_sense : non_unate; cell_rise (scalar) {{ values (\"{access:.3}\"); }} cell_fall (scalar) {{ values (\"{access:.3}\"); }} rise_transition (scalar) {{ values (\"0.3\"); }} fall_transition (scalar) {{ values (\"0.3\"); }} }}\n    }}"
            );
        }
    }
    let _ = writeln!(s, "  }}\n}}");
    s
}
