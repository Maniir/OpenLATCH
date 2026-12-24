//! A whole run, from options to files: what `sram_compiler.py` is to OpenRAM.

use crate::array::{Built, Spec};
use crate::job::{self, Checks, OPENLATCH};
use crate::log::Log;
use crate::options::{Corner, Options};
use crate::verify::{self, Results};
use crate::{datasheet, liberty, verilog};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where the options came from, kept next to the results as `NAME.py`.
#[derive(Clone, Copy, Debug)]
pub enum Config<'a> {
    File(&'a Path),
    /// A config file's text that gives the same options.
    Text(&'a str),
    None,
}

/// Builds the macro and writes its files. The log is written even when the
/// run fails.
pub fn run(opts: &Options, config: Config, log: &mut Log) -> Result<(), String> {
    let out = PathBuf::from(&opts.output_path);
    std::fs::create_dir_all(&out).map_err(|e| {
        let e = format!("cannot make the output folder {}: {e}", out.display());
        log.error(&e);
        e
    })?;
    let start = Instant::now();
    log.print(&format!("** Start: {} UTC", utc()));
    let r = build_and_save(opts, config, &out, log);
    if let Err(e) = &r {
        log.error(e);
    }
    log.print(&format!("** End: {:.1} seconds", start.elapsed().as_secs_f64()));
    let path = out.join(format!("{}.log", opts.output_name));
    r.and(std::fs::write(&path, log.text()).map_err(|e| {
        let e = format!("cannot write {}: {e}", path.display());
        log.error(&e);
        e
    }))
}

fn build_and_save(opts: &Options, config: Config, out: &Path, log: &mut Log) -> Result<(), String> {
    let (corners, notes) = opts.corners()?;
    if opts.tech_name == "asap7" {
        return save_asap7(opts, config, out, log);
    }
    let spec = opts.spec();
    for n in notes {
        log.warning(&n);
    }
    let words_per_row = crate::shape(&spec)?;
    report_status(opts, &spec, words_per_row, &corners, log);

    let name = &spec.name;
    let at = |suffix: &str| out.join(format!("{name}{suffix}"));
    let lib_path = |c: &Corner| at(&format!("_{}.lib", c.suffix()));

    let t = Instant::now();
    let b = lay_out(&spec, Duration::from_secs(u64::from(opts.route_timeout)))?;
    done(log, "Placement and routing", t);
    let (w, h) = b.die_um();
    let n = b.counts();
    log.print(&format!("Macro: {w:.2} x {h:.2} um, {:.1} um2 per bit", w * h / (f64::from(spec.width) * f64::from(spec.depth))));
    log.print(&format!("Cells: {} latches, {} clock gates, {} flops, {} others", n.latches, n.clock_gates, n.flops, n.other));

    // Views of an earlier run must not pass for this one's if it fails.
    for stale in [".gds", ".lef", ".def", ".ext.sp", ".json"] {
        let _ = std::fs::remove_file(at(stale));
    }
    for c in crate::options::CORNERS {
        let _ = std::fs::remove_file(lib_path(c));
    }
    let g = OPENLATCH.generator;
    write(log, "SP", &at(".sp"), &b.layout.spice(g))?;
    write(log, "Netlist", &at(".nl.v"), &b.layout.verilog(false, g))?;
    write(log, "Netlist", &at(".pnl.v"), &b.layout.verilog(true, g))?;
    write(log, "Verilog", &at(".v"), &verilog::model(&spec, g))?;
    write(log, "Verilog", &at(".bb.v"), &verilog::blackbox(&spec, g))?;
    for c in &corners {
        write(log, "LIB", &lib_path(c), &liberty::analytical(&spec, &b, c.lib, g))?;
    }
    if !opts.netlist_only {
        write(log, "LEF", &at(".lef"), &b.layout.lef(&b.edge_free))?;
        write(log, "DEF", &at(".def"), &b.layout.def())?;
    }
    save_config(opts, config, out, log)?;

    let mut results = Results::default();
    let mut failed = None;
    if opts.runs_tools() {
        match run_tools(opts, &spec, &b, &corners, out, log) {
            Ok(r) => results = r,
            Err(e) => failed = Some(format!("no GDS: {e}")),
        }
    }
    write(log, "Datasheet", &at(".html"), &datasheet::html(opts, &spec, &b, &corners, &results))?;
    if let Some(e) = failed {
        return Err(e);
    }
    let mut bad = Vec::new();
    for (what, n) in [("DRC", results.drc), ("LVS", results.lvs)] {
        if let Some(n) = n {
            log.print(&format!("{what}: {}", if n == 0 { "clean".into() } else { format!("{n} errors (see {name}.reports)") }));
            if n > 0 {
                bad.push(format!("{n} {what} errors"));
            }
        } else if opts.runs_tools() && opts.check_lvsdrc {
            bad.push(format!("no {what} result"));
        }
    }
    if let (Some(s), Some(h)) = (results.setup, results.hold) {
        log.print(&format!("Timing at {} ns: worst setup slack {s:.3} ns, worst hold slack {h:.3} ns", opts.clock_period));
        if s < 0.0 || h < 0.0 {
            log.warning(&format!("the macro misses timing inside at clock_period = {} in at least one corner", opts.clock_period));
        }
    }
    if bad.is_empty() { Ok(()) } else { Err(bad.join(", ")) }
}

fn save_config(opts: &Options, config: Config, out: &Path, log: &mut Log) -> Result<(), String> {
    let at = |suffix: &str| out.join(format!("{}{suffix}", opts.output_name));
    if let Config::Text(text) = config {
        write(log, "Config", &at(".py"), text)?;
    }
    if let Config::File(src) = config {
        let dst = at(".py");
        let same = std::fs::canonicalize(src).ok().is_some_and(|s| std::fs::canonicalize(&dst).ok() == Some(s));
        if !same {
            log.print(&format!("Config: Writing to {}", dst.display()));
            std::fs::copy(src, &dst).map_err(|e| format!("cannot write {}: {e}", dst.display()))?;
        }
    }
    if opts.output_extended_config {
        write(log, "Extended Config", &at("_extended.py"), &opts.extended_config())?;
    }
    Ok(())
}

/// Keep ASAP7 out of the SKY130 tiler, analytical models and signoff flow.
fn save_asap7(opts: &Options, config: Config, out: &Path, log: &mut Log) -> Result<(), String> {
    let spec = opts.spec();
    let name = &spec.name;
    let at = |suffix: &str| out.join(format!("{name}{suffix}"));
    // Refuse to mix technologies or leave old physical views alongside the
    // new logical views. Preserve the previous run for inspection.
    for entry in std::fs::read_dir(out).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let Some(tail) = path.file_name().and_then(|s| s.to_str()).and_then(|s| s.strip_prefix(name)) else { continue };
        if matches!(tail, ".gds" | ".def" | ".lef" | ".sp" | ".ext.sp" | ".pnl.v" | ".html" | ".json" | ".reports" | ".lib") || tail.starts_with('_') && tail.ends_with(".lib") {
            return Err(format!("{} exists. Choose a separate output folder or name for the ASAP7 netlist.", path.display()));
        }
    }
    let mapped = crate::asap7::map(&spec)?;
    log.print("Technology: ASAP7 7.5t RVT, netlist only. No layout or timing views.");
    log.print(&format!("{} cells, {:.5} um2 of cell area before placement", mapped.instances, mapped.cell_area_um2()));
    write(log, "Netlist", &at(".nl.v"), &mapped.verilog)?;
    write(log, "Verilog", &at(".v"), &verilog::model_with_supplies(&spec, "OpenLATCH ASAP7", "VDD", "VSS"))?;
    write(log, "Black box", &at(".bb.v"), &format!("(* blackbox *)\n{}endmodule\n", verilog::declaration(&spec)))?;
    save_config(opts, config, out, log)
}

/// Magic, Netgen and OpenROAD: GDS, checks and timing models.
fn run_tools(opts: &Options, spec: &Spec, b: &Built, corners: &[Corner], out: &Path, log: &mut Log) -> Result<Results, String> {
    let name = &spec.name;
    let t = Instant::now();
    let temp = std::env::var_os("OPENLATCH_TMP").filter(|_| !cfg!(windows)).map_or_else(std::env::temp_dir, PathBuf::from);
    let dir = temp.join(format!("openlatch_{name}_{}", std::process::id()));
    let io = |e: std::io::Error| format!("temporary folder {}: {e}", dir.display());
    std::fs::create_dir_all(&dir).map_err(io)?;
    let checks = Checks { drc_lvs: opts.check_lvsdrc, characterize: !opts.analytical_delay, separate_corners: true, threads: opts.num_threads };
    let libs: Vec<&str> = corners.iter().map(|c| c.lib).collect();
    for f in job::files(spec, b, &libs, &opts.clock_period.to_string(), &OPENLATCH, job::check_script(&OPENLATCH, &checks), "ol_check.sh") {
        std::fs::write(dir.join(&f.path), f.contents).map_err(io)?;
    }
    let mut need = vec!["magic", "python3"];
    if checks.drc_lvs {
        need.push("netgen");
    }
    if checks.characterize {
        need.push("openroad");
    }
    log.print("Tools: Writing the GDS, checking and timing the macro");
    let r = verify::run(&dir, name, &need, opts.use_nix, opts.keep_temp, log);
    let collected = r.and_then(|r| {
        let copy = |from: PathBuf, to: PathBuf, log: &mut Log, what: &str| {
            log.print(&format!("{what}: Writing to {}", to.display()));
            std::fs::copy(&from, &to).map(|_| ()).map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))
        };
        let made = dir.join("out");
        let at = |suffix: &str| out.join(format!("{name}{suffix}"));
        copy(made.join(format!("{name}.gds")), at(".gds"), log, "GDS")?;
        copy(made.join("metrics.json"), at(".json"), log, "Metrics")?;
        if checks.drc_lvs {
            copy(dir.join(format!("{name}.spice")), at(".ext.sp"), log, "Extracted")?;
            let reports = at(".reports");
            std::fs::create_dir_all(&reports).map_err(|e| format!("{}: {e}", reports.display()))?;
            for f in ["drc.magic.rpt", "lvs.netgen.rpt"] {
                copy(made.join("reports").join(f), reports.join(f), log, "Report")?;
            }
        }
        if r.characterized {
            for c in corners {
                copy(made.join(format!("{name}__nom_{}.lib", c.lib)), at(&format!("_{}.lib", c.suffix())), log, "LIB")?;
            }
        } else if checks.characterize {
            log.warning("this OpenROAD cannot write timing models (write_timing_model); the .lib files are the analytical estimates");
        }
        Ok(r)
    });
    if opts.keep_temp || collected.is_err() {
        log.print(&format!("Temporary files kept in {}", dir.display()));
    } else {
        let _ = std::fs::remove_dir_all(&dir);
    }
    done(log, "GDS, checks and characterization", t);
    collected
}

/// Lays the macro out; a panic in the generator is an error message.
fn lay_out(spec: &Spec, timeout: Duration) -> Result<Built, String> {
    let s = spec.clone();
    let worker = std::thread::Builder::new().stack_size(64 << 20).spawn(move || crate::build(&s, timeout)).map_err(|e| e.to_string())?;
    worker.join().unwrap_or_else(|_| Err(format!("{}: the generator failed on this shape; please report it with the config file", spec.name)))
}

fn report_status(opts: &Options, spec: &Spec, words_per_row: u32, corners: &[Corner], log: &mut Log) {
    log.print(&format!("Technology: {}", opts.tech_name));
    log.print(&format!("Total size: {} bits", u64::from(spec.width) * u64::from(spec.depth)));
    log.print(&format!("Word size: {}", spec.width));
    log.print(&format!("Words: {}", spec.depth));
    log.print(&format!("R/W ports: 0, R-only ports: {}{}, W-only ports: 1", spec.reads.len(), if spec.sync_read { " (registered)" } else { "" }));
    if spec.fold > 1 {
        log.print(&format!("Rows per word: {}", spec.fold));
    } else {
        log.print(&format!("Words per row: {words_per_row}{}", if opts.words_per_row.is_none() { " (picked)" } else { "" }));
    }
    log.print(&format!("Corners: {}", corners.iter().map(|c| format!("({}, {} V, {} C)", c.process, c.volt, c.temp)).collect::<Vec<_>>().join(", ")));
    if opts.netlist_only {
        log.print("Netlist only mode (no layout is written)");
    }
    if opts.runs_tools() && !opts.check_lvsdrc {
        log.print("DRC/LVS checking is disabled");
    }
    if opts.analytical_delay || !opts.runs_tools() {
        log.print("Timing models are estimates (analytical)");
    }
}

fn write(log: &mut Log, what: &str, path: &Path, text: &str) -> Result<(), String> {
    log.print(&format!("{what}: Writing to {}", path.display()));
    std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn done(log: &mut Log, what: &str, t: Instant) {
    log.print(&format!("** {what}: {:.1} seconds", t.elapsed().as_secs_f64()));
}

/// Date and time, `2026-12-20 16:15:27`.
fn utc() -> String {
    let s = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, s) = ((s / 86_400) as i64, s % 86_400);
    // Days to a civil date, with years starting in March.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y}-{m:02}-{:02} {:02}:{:02}:{:02}", doy - (153 * mp + 2) / 5 + 1, s / 3600, s / 60 % 60, s % 60)
}
