//! The job a layout goes through in Magic, Netgen and OpenROAD: its input
//! files and the script (`check.sh`) that runs the tools.

use crate::array::{Built, Spec};
use crate::{layout, liberty, verilog};

/// The program running the generator: its name in file headers, the prefix
/// of the lines its check script reports with, of the job's file names and
/// of its PDK variable. A tool that embeds OpenLATCH passes its own.
#[derive(Clone, Copy, Debug)]
pub struct Host {
    pub generator: &'static str,
    /// Progress lines are `<tag>-STEP ...`, `<tag>-LATCH-DRC n` and so on.
    pub tag: &'static str,
    /// Prefix of fatal error lines.
    pub error: &'static str,
    /// What every line the OpenROAD script reports starts with.
    pub lines: &'static str,
    /// Files are `<prefix>_period.txt` and so on.
    pub prefix: &'static str,
    /// The variable naming the PDK folder is `<env>_PDK_ROOT`.
    pub env: &'static str,
}

/// OpenLATCH run on its own.
pub const OPENLATCH: Host = Host { generator: "OpenLATCH", tag: "OPENLATCH", error: "OPENLATCH-ERROR", lines: "OPENLATCH", prefix: "ol", env: "OPENLATCH" };

/// What the check script runs besides Magic's GDS export.
#[derive(Clone, Copy, Debug)]
pub struct Checks {
    pub drc_lvs: bool,
    /// Parasitics and timing models from OpenROAD; otherwise the analytical
    /// models stay.
    pub characterize: bool,
    /// Each corner's timing model from an OpenROAD run of its own. Without
    /// it one run writes them all, and OpenROAD then gives every model the
    /// slowest corner's output delays.
    pub separate_corners: bool,
    /// Tool processes at once (`None`: one per core).
    pub threads: Option<u32>,
}

impl Default for Checks {
    fn default() -> Self {
        Checks { drc_lvs: true, characterize: true, separate_corners: true, threads: None }
    }
}

/// One input file of the job.
#[derive(Clone, Debug)]
pub struct File {
    pub path: String,
    /// `layout`, `rtl`, `script`, `constraints`, `report` or `timing`.
    pub kind: &'static str,
    pub contents: String,
}

const CHECK_SCRIPT: &str = include_str!("check.sh");

/// The script, run as `bash <prefix>_check.sh OUT_DIR NAME` in the job's
/// directory with the tools on PATH. It leaves the GDS, a timing model per
/// corner (`NAME__nom_<corner>.lib`), `metrics.json` and `reports/` in
/// OUT_DIR.
pub fn check_script(host: &Host, checks: &Checks) -> String {
    let mut out = String::new();
    for section in CHECK_SCRIPT.split("#@@ ").skip(1) {
        let (name, body) = section.split_once('\n').unwrap_or((section, ""));
        match name.trim_end() {
            "drc" | "drc-report" if !checks.drc_lvs => {}
            "gds" if !checks.drc_lvs => {
                out += "echo \"@TAG@-STEP magic: GDS\"\n";
                out += body;
            }
            "lvs" if !checks.drc_lvs => out += "lvs=skipped\n",
            "timing-start" | "timing" if !checks.characterize => {}
            "timing-corners" if !(checks.characterize && checks.separate_corners) => {}
            "metrics" if !checks.drc_lvs => {
                // Not checked is not the same as no errors: leave the counts out.
                out += &body.replace("int(sys.argv[3])", "None").replace("\njson.dump(", "\ndel m[\"design__lvs_error__count\"]\njson.dump(");
            }
            _ => out += body,
        }
    }
    let jobs = checks.threads.map_or("$(nproc 2>/dev/null || echo 2)".to_string(), |n| n.max(1).to_string());
    out.replace("@GEN@", host.generator).replace("@TAG@", host.tag).replace("@ERR@", host.error).replace("@GREP@", host.lines).replace("@P@", host.prefix).replace("@ENV@", host.env).replace("@JOBS@", &jobs)
}

/// Every input file of the job: the layout (DEF) and its LEF abstract,
/// netlists, the DEF of each DRC stripe, an analytical timing model per
/// corner (sky130 library corners such as `tt_025C_1v80`) and the script.
pub fn files(spec: &Spec, b: &Built, corners: &[&str], period_ns: &str, host: &Host, script: String, script_name: &str) -> Vec<File> {
    let name = &spec.name;
    let p = host.prefix;
    let l = &b.layout;
    let file = |path: String, kind, contents| File { path, kind, contents };
    let mut files = vec![
        file(format!("{name}.def"), "layout", l.def()),
        file(format!("{name}.lef"), "layout", l.lef(&b.edge_free)),
        file(format!("{name}.nl.v"), "rtl", l.verilog(false, host.generator)),
        file(format!("{name}.pnl.v"), "rtl", l.verilog(true, host.generator)),
        file(format!("{name}.vh"), "rtl", verilog::blackbox(spec, host.generator)),
        file(script_name.into(), "script", script),
        file(format!("{p}_corners.txt"), "constraints", corners.join(" ") + "\n"),
        file(format!("{p}_period.txt"), "constraints", format!("{period_ns}\n")),
    ];
    // DRC stripes: about 60 µm bands, at most 24 (the script runs as many at
    // once as the machine has cores).
    let h = l.die.1;
    let n = (h / 60_000).clamp(1, 24);
    let mut stripes = String::new();
    for i in 0..n {
        let (y0, y1) = (h * i / n, h * (i + 1) / n);
        // The first and last bands reach past the die edges.
        let (a, z) = (if i == 0 { -1_000_000 } else { y0 }, if i + 1 == n { h + 1_000_000 } else { y1 });
        stripes += &format!("{i} {} {}\n", a as f64 / 1000.0, z as f64 / 1000.0);
        files.push(file(format!("{name}_s{i}.def"), "layout", l.def_window(Some((y0 - layout::DRC_HALO, y1 + layout::DRC_HALO)))));
    }
    files.push(file(format!("{p}_stripes.txt"), "constraints", stripes));
    let cells = l.insts.iter().filter(|i| !i.cell.name.starts_with("fill")).count();
    let (w, h) = b.die_um();
    files.push(file(format!("{p}_info.txt"), "report", format!("die_area={:.3} cell_area={:.3} cells={cells}\n", w * h, b.cell_area_um2)));
    for c in corners {
        files.push(file(format!("{name}.fallback.{c}.lib"), "timing", liberty::analytical(spec, b, c, host.generator)));
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_script_runs_what_was_asked() {
        let all = check_script(&OPENLATCH, &Checks::default());
        assert!(!all.contains('@') || !["@TAG@", "@P@", "@ERR@", "@JOBS@", "@GEN@", "@ENV@", "@GREP@"].iter().any(|t| all.contains(t)));
        assert!(all.contains("netgen -batch") && all.contains("ol_lib_$c.tcl"));
        let one_run = check_script(&OPENLATCH, &Checks { separate_corners: false, ..Checks::default() });
        assert!(one_run.contains("write_timing_model -corner") && !one_run.contains("ol_lib_"));
        let gds = check_script(&OPENLATCH, &Checks { drc_lvs: false, characterize: false, threads: Some(3), ..Checks::default() });
        assert!(gds.contains("gds write") && !gds.contains("netgen") && !gds.contains("openroad -exit"));
    }
}
