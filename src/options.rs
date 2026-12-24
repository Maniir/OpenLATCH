//! Every option a config file can set, with its default. Names and meanings
//! follow OpenRAM's `options.py` wherever both tools have the option.

use crate::array::{Spec, read_names};
use crate::config::{Value, Vars};

#[derive(Clone, Debug)]
pub struct Options {
    // ---- The memory ----
    /// Bits per word. Required.
    pub word_size: u32,
    /// Words, any number from 2. Required.
    pub num_words: u32,
    pub num_rw_ports: u32,
    pub num_r_ports: u32,
    pub num_w_ports: u32,
    /// Register the read data: it comes one cycle after the address.
    pub sync_read: bool,
    /// Bits per write enable; `None` writes whole words.
    pub write_size: Option<u32>,

    // ---- Its shape ----
    /// 1, 2, 4 or 8 words side by side in a row; `None` picks the squarest.
    pub words_per_row: Option<u32>,
    /// Fold each word over 1, 2 or 4 rows.
    pub rows_per_word: u32,
    /// `none`, `cw` or `ccw`: turn the finished macro a quarter.
    pub rotate: String,
    /// `none` (controls and addresses west, write data south, read data
    /// north), or the one edge every pin is on: `south`, `north`, `west` or
    /// `east`.
    pub pin_edge: String,
    /// Look for the smallest layout that routes (takes longer).
    pub dense: bool,
    /// Leave met4 open to the level above wherever the macro has none.
    pub open_met4: bool,

    // ---- Technology and corners ----
    pub tech_name: String,
    pub nominal_corner_only: bool,
    pub process_corners: Vec<String>,
    pub supply_voltages: Vec<f64>,
    pub temperatures: Vec<f64>,
    pub use_specified_corners: Vec<(String, f64, f64)>,
    /// Clock period the macro is timed at, ns.
    pub clock_period: f64,

    // ---- What runs ----
    /// No layout views: netlists, models and analytical timing only.
    pub netlist_only: bool,
    /// Run Magic to write the GDS. Off, nothing needs external tools.
    pub write_gds: bool,
    pub check_lvsdrc: bool,
    /// Estimated timing instead of characterization with OpenROAD.
    pub analytical_delay: bool,
    /// Tool processes at once; `None` is one per core.
    pub num_threads: Option<u32>,
    /// Seconds the router may take.
    pub route_timeout: u32,
    /// Run the tools in LibreLane's Nix shell when they are not on PATH.
    pub use_nix: bool,
    pub keep_temp: bool,

    // ---- Output ----
    pub print_banner: bool,
    pub verbose_level: u32,
    pub output_path: String,
    /// Base name of the files and name of the macro.
    pub output_name: String,
    pub output_extended_config: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            word_size: 0,
            num_words: 0,
            num_rw_ports: 0,
            num_r_ports: 1,
            num_w_ports: 1,
            sync_read: false,
            write_size: None,
            words_per_row: None,
            rows_per_word: 1,
            rotate: "none".into(),
            pin_edge: "none".into(),
            dense: false,
            open_met4: false,
            tech_name: "sky130".into(),
            nominal_corner_only: false,
            process_corners: Vec::new(),
            supply_voltages: Vec::new(),
            temperatures: Vec::new(),
            use_specified_corners: Vec::new(),
            clock_period: 10.0,
            netlist_only: false,
            write_gds: true,
            check_lvsdrc: true,
            analytical_delay: false,
            num_threads: None,
            route_timeout: 600,
            use_nix: true,
            keep_temp: false,
            print_banner: true,
            verbose_level: 0,
            output_path: ".".into(),
            output_name: String::new(),
            output_extended_config: false,
        }
    }
}

/// OpenRAM options for parts a latch array does not have, accepted so a
/// config can be shared. They change nothing here.
const NO_EFFECT: &[&str] = &[
    "accuracy_requirement", "bitcell", "data_type", "debug", "delay_chain_fanout_per_stage", "delay_chain_stages", "detailed_lef", "drc_exe", "drc_name", "inline_lvsdrc", "load_scales",
    "local_array_size", "lvs_exe", "lvs_name", "magic_exe", "max_transition", "model_name", "multi_delay_chain_pinouts", "num_sim_threads", "only_use_config_corners", "output_datasheet_info",
    "perimeter_pins", "pex_exe", "pex_name", "rbl_delay_percentage", "replica_bitcell", "route_supplies", "slew_scales", "spice_exe", "spice_name", "supply_pin_type", "trim_netlist", "uniquify",
    "use_pex", "use_specified_load_slew", "write_graph",
];

fn uint(name: &str, v: &Value) -> Result<u32, String> {
    match v {
        Value::Int(i) if *i >= 0 && *i <= 1_000_000 => Ok(*i as u32),
        _ => Err(format!("{name} must be a whole number, not {}", v.repr())),
    }
}

fn boolean(name: &str, v: &Value) -> Result<bool, String> {
    match v {
        Value::Bool(b) => Ok(*b),
        _ => Err(format!("{name} must be True or False, not {}", v.repr())),
    }
}

fn text(name: &str, v: &Value) -> Result<String, String> {
    match v {
        Value::Str(s) => Ok(s.clone()),
        _ => Err(format!("{name} must be a string, not {}", v.repr())),
    }
}

fn number(name: &str, v: &Value) -> Result<f64, String> {
    match v {
        Value::Int(i) => Ok(*i as f64),
        Value::Float(f) if f.is_finite() => Ok(*f),
        _ => Err(format!("{name} must be a number, not {}", v.repr())),
    }
}

/// A list, or one value standing for a list of it. Empty values (`""`, as
/// OpenRAM's defaults are) are an empty list.
fn list<T>(name: &str, v: &Value, item: impl Fn(&str, &Value) -> Result<T, String>) -> Result<Vec<T>, String> {
    match v {
        Value::List(l) => l.iter().map(|v| item(name, v)).collect(),
        Value::None => Ok(Vec::new()),
        Value::Str(s) if s.is_empty() => Ok(Vec::new()),
        v => Ok(vec![item(name, v)?]),
    }
}

fn corner(name: &str, v: &Value) -> Result<(String, f64, f64), String> {
    match v {
        Value::List(l) if l.len() == 3 => Ok((text(name, &l[0])?, number(name, &l[1])?, number(name, &l[2])?)),
        _ => Err(format!("{name} is a list of (process, voltage, temperature), such as (\"TT\", 1.8, 25)")),
    }
}

/// The option `name` looks like a misspelling of.
pub fn closest(name: &str) -> Option<&'static str> {
    let all = Options::default().all();
    all.iter().map(|(k, _)| (distance(k, name), *k)).filter(|(d, k)| k.len() > 5 && *d <= 2).min().map(|(_, k)| k)
}

/// Edits (insert, delete, replace) between two words.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diag = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (diag + usize::from(ca != *cb)).min(row[j] + 1).min(row[j + 1] + 1);
            diag = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

impl Options {
    /// Takes the options out of a config file's variables. Other names are
    /// the file's own variables; the returned warnings point out ones that
    /// look like a misspelt option.
    pub fn apply(&mut self, vars: &Vars) -> Result<Vec<String>, String> {
        let mut warnings = Vec::new();
        for (n, v) in vars {
            match n.as_str() {
                "word_size" => self.word_size = uint(n, v)?,
                "num_words" => self.num_words = uint(n, v)?,
                "num_rw_ports" => self.num_rw_ports = uint(n, v)?,
                "num_r_ports" => self.num_r_ports = uint(n, v)?,
                "num_w_ports" => self.num_w_ports = uint(n, v)?,
                "sync_read" => self.sync_read = boolean(n, v)?,
                "words_per_row" => self.words_per_row = if *v == Value::None { None } else { Some(uint(n, v)?) },
                "rows_per_word" => self.rows_per_word = uint(n, v)?,
                "rotate" => self.rotate = text(n, v)?,
                "pin_edge" => self.pin_edge = text(n, v)?,
                "dense" => self.dense = boolean(n, v)?,
                "open_met4" => self.open_met4 = boolean(n, v)?,
                "write_size" => self.write_size = if *v == Value::None { None } else { Some(uint(n, v)?) },
                "tech_name" => self.tech_name = text(n, v)?,
                "nominal_corner_only" => self.nominal_corner_only = boolean(n, v)?,
                "process_corners" => self.process_corners = list(n, v, text)?,
                "supply_voltages" => self.supply_voltages = list(n, v, number)?,
                "temperatures" => self.temperatures = list(n, v, number)?,
                "use_specified_corners" => self.use_specified_corners = list(n, v, corner)?,
                "clock_period" => self.clock_period = number(n, v)?,
                "netlist_only" => self.netlist_only = boolean(n, v)?,
                "write_gds" => self.write_gds = boolean(n, v)?,
                "check_lvsdrc" => self.check_lvsdrc = boolean(n, v)?,
                "analytical_delay" => self.analytical_delay = boolean(n, v)?,
                "num_threads" => self.num_threads = if *v == Value::None { None } else { Some(uint(n, v)?) },
                "route_timeout" => self.route_timeout = uint(n, v)?,
                "use_nix" => self.use_nix = boolean(n, v)?,
                "keep_temp" => self.keep_temp = boolean(n, v)?,
                "print_banner" => self.print_banner = boolean(n, v)?,
                "verbose_level" => self.verbose_level = uint(n, v)?,
                "output_path" => self.output_path = text(n, v)?,
                "output_name" => self.output_name = text(n, v)?,
                "output_extended_config" => self.output_extended_config = boolean(n, v)?,
                // OpenRAM features that change what the memory does: never
                // ignored silently.
                "num_banks" if *v != Value::Int(1) => return Err("num_banks: a latch array is one bank; leave it out".into()),
                "num_spare_rows" | "num_spare_cols" if *v != Value::Int(0) => return Err(format!("{n}: latch arrays have no spare rows or columns; leave it out")),
                "num_banks" | "num_spare_rows" | "num_spare_cols" => {}
                _ if NO_EFFECT.contains(&n.as_str()) => {}
                _ => {
                    if let Some(known) = closest(n) {
                        warnings.push(format!("{n} is not an option; did you mean {known}?"));
                    }
                }
            }
        }
        Ok(warnings)
    }

    /// Checks the options together and fills in the default name.
    pub fn finish(&mut self) -> Result<(), String> {
        if self.word_size == 0 {
            return Err("word_size is not set: the number of bits in a word".into());
        }
        if self.num_words < 2 {
            return Err("num_words is not set, or less than 2".into());
        }
        if self.word_size > 4096 {
            return Err("word_size is at most 4096".into());
        }
        self.check_technology()?;
        if self.num_rw_ports != 0 || self.num_w_ports != 1 {
            return Err(format!(
                "a latch array has one write port and separate read ports: set num_rw_ports = 0, num_w_ports = 1 and num_r_ports (here {} rw, {} w, {} r)",
                self.num_rw_ports, self.num_w_ports, self.num_r_ports
            ));
        }
        if self.num_r_ports == 0 {
            return Err("num_r_ports must be at least 1".into());
        }
        if let Some(m) = self.write_size {
            if m == 0 || self.word_size % m != 0 {
                return Err(format!("write_size = {m} must divide word_size ({}): the bits each write enable covers", self.word_size));
            }
        }
        if ![1, 2, 4].contains(&self.rows_per_word) {
            return Err(format!("rows_per_word is 1, 2 or 4, not {}", self.rows_per_word));
        }
        if !["none", "cw", "ccw"].contains(&self.rotate.as_str()) {
            return Err(format!("rotate is \"none\", \"cw\" or \"ccw\", not \"{}\"", self.rotate));
        }
        if !["none", "south", "north", "west", "east"].contains(&self.pin_edge.as_str()) {
            return Err(format!("pin_edge is \"none\", \"south\", \"north\", \"west\" or \"east\", not \"{}\"", self.pin_edge));
        }
        if self.pin_edge != "none" && self.rotate != "none" {
            return Err("pin_edge picks the macro's rotation itself: leave rotate out".into());
        }
        if self.clock_period <= 0.0 {
            return Err("clock_period must be more than 0 ns".into());
        }
        if self.num_threads == Some(0) {
            return Err("num_threads must be at least 1".into());
        }
        if self.output_name.is_empty() {
            self.output_name = format!("latch_{}_{}_{}", self.word_size, self.num_words, self.tech_name);
        }
        // It names the Verilog module, the SPICE subcircuit and the GDS cell.
        let n = &self.output_name;
        if !n.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(format!("output_name \"{n}\" must be a Verilog name: letters, digits and _, not starting with a digit"));
        }
        Ok(())
    }

    /// Also checked by the compiler for clients that construct Options directly.
    pub(crate) fn check_technology(&self) -> Result<(), String> {
        match self.tech_name.as_str() {
            "sky130" | "sky130A" => Ok(()),
            "asap7" if !self.netlist_only => Err("ASAP7 supports standard-cell netlists only. Use --netlist_only. Hard layout and characterization are unavailable.".into()),
            "asap7" if self.words_per_row.is_some() || self.rows_per_word != 1 || self.rotate != "none" || self.pin_edge != "none" || self.dense || self.open_met4 => {
                Err("ASAP7 netlists have no physical layout. Omit words_per_row, rows_per_word, rotate, pin_edge, dense and open_met4.".into())
            }
            "asap7" if self.nominal_corner_only || !self.process_corners.is_empty() || !self.supply_voltages.is_empty() || !self.temperatures.is_empty() || !self.use_specified_corners.is_empty() => {
                Err("ASAP7 netlists are untimed. Omit corner options and supply Liberty files to the downstream flow.".into())
            }
            "asap7" => Ok(()),
            name => Err(format!("tech_name \"{name}\" is not supported: use sky130 or asap7 (netlists only)")),
        }
    }

    /// Logical interface and SKY130 placement preferences. For ASAP7 call
    /// [crate::asap7::map] with this spec instead of [crate::build].
    pub fn spec(&self) -> Spec {
        Spec {
            name: self.output_name.clone(),
            width: self.word_size,
            depth: self.num_words,
            reads: read_names(self.num_r_ports),
            sync_read: self.sync_read,
            words_per_row: self.words_per_row,
            fold: self.rows_per_word,
            // One edge: laid out with every pin south, then mirrored or
            // turned; a clockwise turn takes the south edge west.
            turn: match (self.rotate.as_str(), self.pin_edge.as_str()) {
                ("cw", _) | (_, "west") => 1,
                ("ccw", _) | (_, "east") => 3,
                _ => 0,
            },
            one_edge: self.pin_edge != "none",
            flip: self.pin_edge == "north",
            write_size: self.write_size,
            dense: self.dense,
            open_met4: self.open_met4,
        }
    }

    /// Whether the run needs Magic and the rest.
    pub fn runs_tools(&self) -> bool {
        self.write_gds && !self.netlist_only
    }

    /// Every option and its value, as a config file spells them.
    pub fn all(&self) -> Vec<(&'static str, Value)> {
        let int = |v: u32| Value::Int(i64::from(v));
        let opt = |v: Option<u32>| v.map_or(Value::None, int);
        let s = |v: &String| Value::Str(v.clone());
        let nums = |v: &[f64]| Value::List(v.iter().map(|&x| Value::Float(x)).collect());
        vec![
            ("word_size", int(self.word_size)),
            ("num_words", int(self.num_words)),
            ("num_rw_ports", int(self.num_rw_ports)),
            ("num_r_ports", int(self.num_r_ports)),
            ("num_w_ports", int(self.num_w_ports)),
            ("sync_read", Value::Bool(self.sync_read)),
            ("write_size", opt(self.write_size)),
            ("words_per_row", opt(self.words_per_row)),
            ("rows_per_word", int(self.rows_per_word)),
            ("rotate", s(&self.rotate)),
            ("pin_edge", s(&self.pin_edge)),
            ("dense", Value::Bool(self.dense)),
            ("open_met4", Value::Bool(self.open_met4)),
            ("tech_name", s(&self.tech_name)),
            ("nominal_corner_only", Value::Bool(self.nominal_corner_only)),
            ("process_corners", Value::List(self.process_corners.iter().map(s).collect())),
            ("supply_voltages", nums(&self.supply_voltages)),
            ("temperatures", nums(&self.temperatures)),
            ("use_specified_corners", Value::List(self.use_specified_corners.iter().map(|(p, v, t)| Value::List(vec![s(p), Value::Float(*v), Value::Float(*t)])).collect())),
            ("clock_period", Value::Float(self.clock_period)),
            ("netlist_only", Value::Bool(self.netlist_only)),
            ("write_gds", Value::Bool(self.write_gds)),
            ("check_lvsdrc", Value::Bool(self.check_lvsdrc)),
            ("analytical_delay", Value::Bool(self.analytical_delay)),
            ("num_threads", opt(self.num_threads)),
            ("route_timeout", int(self.route_timeout)),
            ("use_nix", Value::Bool(self.use_nix)),
            ("keep_temp", Value::Bool(self.keep_temp)),
            ("print_banner", Value::Bool(self.print_banner)),
            ("verbose_level", int(self.verbose_level)),
            ("output_path", s(&self.output_path)),
            ("output_name", s(&self.output_name)),
            ("output_extended_config", Value::Bool(self.output_extended_config)),
        ]
    }

    /// A config file that sets every option.
    pub fn extended_config(&self) -> String {
        self.all().into_iter().map(|(n, v)| format!("{n} = {}\n", v.repr())).collect()
    }

    /// The corners to time, the nominal one first when it is among them,
    /// and a note per combination the PDK has no library for.
    pub fn corners(&self) -> Result<(Vec<Corner>, Vec<String>), String> {
        self.check_technology()?;
        if self.tech_name == "asap7" {
            return Ok((Vec::new(), Vec::new()));
        }
        let mut notes = Vec::new();
        let mut out: Vec<Corner> = Vec::new();
        if !self.use_specified_corners.is_empty() {
            for (p, v, t) in &self.use_specified_corners {
                let c = find_corner(p, *v, *t).ok_or_else(|| format!("use_specified_corners: sky130_fd_sc_hd has no library for ({p}, {v} V, {t} C); it has {}", corner_list()))?;
                out.push(c);
            }
        } else if self.nominal_corner_only {
            out.push(CORNERS[0]);
        } else {
            let listed: Vec<String> = self.process_corners.iter().map(|p| p.to_ascii_uppercase()).collect();
            for p in &listed {
                if !CORNERS.iter().any(|c| c.process == p) {
                    return Err(format!("process_corners: \"{p}\" is not a sky130 corner; use TT, SS or FF"));
                }
            }
            let processes: Vec<&str> = if listed.is_empty() { vec!["TT", "SS", "FF"] } else { listed.iter().map(String::as_str).collect() };
            if self.supply_voltages.is_empty() && self.temperatures.is_empty() {
                // The sign-off corner of each process: the first in the table.
                out.extend(processes.iter().filter_map(|p| CORNERS.iter().find(|c| c.process == *p)));
            } else {
                for p in &processes {
                    let before = out.len();
                    out.extend(CORNERS.iter().filter(|c| {
                        c.process == *p && (self.supply_voltages.is_empty() || self.supply_voltages.iter().any(|v| (v - c.volt).abs() < 1e-6)) && (self.temperatures.is_empty() || self.temperatures.iter().any(|t| (t - c.temp).abs() < 1e-6))
                    }));
                    if out.len() == before {
                        notes.push(format!("no {p} library matches supply_voltages and temperatures; skipped"));
                    }
                }
                if out.is_empty() {
                    return Err(format!("supply_voltages and temperatures match no sky130_fd_sc_hd library; it has {}", corner_list()));
                }
            }
        }
        let mut seen = Vec::new();
        out.retain(|c| !seen.contains(&c.lib) && { seen.push(c.lib); true });
        out.sort_by_key(|c| c.lib != CORNERS[0].lib);
        Ok((out, notes))
    }
}

/// A process, voltage and temperature the PDK's cells are characterized at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub process: &'static str,
    pub volt: f64,
    pub temp: f64,
    /// The library file's corner name.
    pub lib: &'static str,
}

impl Corner {
    /// OpenRAM's file name suffix: `TT_1p8V_25C`.
    pub fn suffix(&self) -> String {
        format!("{}_{}V_{}C", self.process, self.volt, self.temp).replace('.', "p")
    }
}

const fn c(process: &'static str, volt: f64, temp: f64, lib: &'static str) -> Corner {
    Corner { process, volt, temp, lib }
}

/// sky130_fd_sc_hd's libraries, the sign-off corner of each process first.
pub const CORNERS: &[Corner] = &[
    c("TT", 1.8, 25.0, "tt_025C_1v80"),
    c("TT", 1.8, 100.0, "tt_100C_1v80"),
    c("SS", 1.6, 100.0, "ss_100C_1v60"),
    c("SS", 1.4, 100.0, "ss_100C_1v40"),
    c("SS", 1.28, -40.0, "ss_n40C_1v28"),
    c("SS", 1.35, -40.0, "ss_n40C_1v35"),
    c("SS", 1.4, -40.0, "ss_n40C_1v40"),
    c("SS", 1.44, -40.0, "ss_n40C_1v44"),
    c("SS", 1.6, -40.0, "ss_n40C_1v60"),
    c("SS", 1.76, -40.0, "ss_n40C_1v76"),
    c("FF", 1.95, -40.0, "ff_n40C_1v95"),
    c("FF", 1.95, 100.0, "ff_100C_1v95"),
    c("FF", 1.65, 100.0, "ff_100C_1v65"),
    c("FF", 1.56, -40.0, "ff_n40C_1v56"),
    c("FF", 1.65, -40.0, "ff_n40C_1v65"),
    c("FF", 1.76, -40.0, "ff_n40C_1v76"),
];

fn find_corner(process: &str, volt: f64, temp: f64) -> Option<Corner> {
    CORNERS.iter().copied().find(|c| c.process.eq_ignore_ascii_case(process) && (c.volt - volt).abs() < 1e-6 && (c.temp - temp).abs() < 1e-6)
}

fn corner_list() -> String {
    CORNERS.iter().map(|c| format!("({}, {}, {})", c.process, c.volt, c.temp)).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(text: &str) -> Result<(Options, Vec<String>), String> {
        let mut vars = Vars::new();
        crate::config::parse(text, "t.py", &mut vars, &mut |_, _| Ok(()))?;
        let mut o = Options::default();
        let w = o.apply(&vars)?;
        o.finish()?;
        Ok((o, w))
    }

    fn libs(text: &str) -> Vec<&'static str> {
        opts(&format!("word_size = 8\nnum_words = 16\n{text}")).unwrap().0.corners().unwrap().0.iter().map(|c| c.lib).collect()
    }

    #[test]
    fn corners_follow_openram_options() {
        assert_eq!(libs(""), ["tt_025C_1v80", "ss_100C_1v60", "ff_n40C_1v95"]);
        assert_eq!(libs("nominal_corner_only = True"), ["tt_025C_1v80"]);
        assert_eq!(libs("process_corners = [\"SS\", \"TT\"]"), ["tt_025C_1v80", "ss_100C_1v60"]);
        assert_eq!(libs("process_corners = [\"SS\"]\nsupply_voltages = [1.4]\ntemperatures = [-40, 100]"), ["ss_100C_1v40", "ss_n40C_1v40"]);
        assert_eq!(libs("use_specified_corners = [(\"FF\", 1.65, 100)]"), ["ff_100C_1v65"]);
        assert_eq!(CORNERS[0].suffix(), "TT_1p8V_25C");
        assert!(opts("word_size = 8\nnum_words = 16\nsupply_voltages = [3.3]").unwrap().0.corners().is_err());
        for c in CORNERS {
            assert_eq!(crate::liberty::corner_conditions(c.lib), (c.volt, c.temp), "{}", c.lib);
        }
    }

    #[test]
    fn openram_features_a_latch_array_lacks_are_errors() {
        for (line, want) in [("num_rw_ports = 1", "num_rw_ports = 0"), ("write_size = 3", "must divide word_size"), ("num_banks = 2", "one bank"), ("num_spare_rows = 1", "spare"), ("tech_name = \"freepdk45\"", "not supported"), ("output_name = \"8x16\"", "Verilog name"), ("sync_read = 1", "True or False")] {
            let e = opts(&format!("word_size = 8\nnum_words = 16\n{line}")).unwrap_err();
            assert!(e.contains(want), "{line}: {e}");
        }
        assert!(opts("num_words = 16").is_err());
        let (o, w) = opts("word_size = 8\nnum_words = 16\nwrite_size = 8\nroute_supplies = \"ring\"\nword_per_row = 2\nhuman = 3").unwrap();
        assert_eq!(o.output_name, "latch_8_16_sky130");
        assert_eq!(w, ["word_per_row is not an option; did you mean words_per_row?"]);
    }

    #[test]
    fn the_extended_config_reads_back() {
        let (o, _) = opts("word_size = 8\nnum_words = 16\nuse_specified_corners = [(\"TT\", 1.8, 25)]").unwrap();
        assert_eq!(opts(&o.extended_config()).unwrap().0.extended_config(), o.extended_config());
    }
}
