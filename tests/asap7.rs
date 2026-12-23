//! Netlist checks run without a PDK. When available, Icarus also compares
//! the structural and behavioural views over the same sequence of writes.
use openlatch::{Spec, asap7, array::read_names, options::Options};
use std::path::Path;
use std::process::Command;

#[test]
fn footprint_and_cell_counts() {
    let spec = Spec::new("pair", 1, 2);
    let gates = asap7::map(&spec).unwrap();
    // One input flop, two address inverters, two word enables, two tie/gate
    // pairs, two storage latches, two read ANDs and one OR.
    assert_eq!(gates.instances, 14);
    let sites = 25 + 2 * 4 + 2 * 6 + 2 * (3 + 18) + 2 * 15 + 2 * 6 + 6;
    assert!((gates.cell_area_um2() - f64::from(sites) * 0.054 * 0.270).abs() < 1e-9);
    assert!(!gates.verilog.contains("sky130"));
    assert!(!gates.verilog.contains("byte_enable"));
    assert!(!gates.body().contains("module") && !gates.body().contains("[0]"));
    assert!(gates.body().contains("assign read_data = "));

    let mut spec = Spec::new("masked", 16, 5);
    spec.write_size = Some(8);
    spec.sync_read = true;
    spec.reads = read_names(2);
    let gates = asap7::map(&spec).unwrap();
    assert_eq!(gates.verilog.matches("ICGx1_ASAP7_75t_R").count(), 10);
    assert_eq!(gates.verilog.matches("DHLx1_ASAP7_75t_R").count(), 80);
    assert_eq!(gates.verilog.matches("DFFHQx4_ASAP7_75t_R").count(), 48);
    assert_eq!(gates.verilog.matches("TIELOx1_ASAP7_75t_R").count(), 10);
    assert_eq!(gates.verilog.matches("byte_enable[1]").count(), 5);
    spec.write_size = Some(3);
    assert!(asap7::map(&spec).is_err());
}

#[test]
fn no_sky130_fallback() {
    let mut opts = Options { tech_name: "asap7".into(), num_words: 8, word_size: 4, ..Options::default() };
    assert!(opts.finish().unwrap_err().contains("--netlist_only"));
    opts.netlist_only = true;
    opts.finish().unwrap();
    assert!(opts.corners().unwrap().0.is_empty());
    opts.dense = true;
    assert!(opts.finish().is_err());
    assert!(asap7::map(&opts.spec()).is_err());
    opts.dense = false;
    opts.process_corners = vec!["TT".into()];
    assert!(opts.finish().is_err());
}

#[test]
fn command_writes_only_logical_views() {
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("asap7_{}", std::process::id()));
    let run = || Command::new(env!("CARGO_BIN_EXE_openlatch"))
        .args(["--tech", "asap7", "--netlist_only", "--word_size", "4", "--num_words", "8", "--output_extended_config", "-p"])
        .arg(&out).output().unwrap();
    let result = run();
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let file = |suffix: &str| out.join(format!("latch_4_8_asap7{suffix}"));
    let model = std::fs::read_to_string(file(".v")).unwrap();
    assert!(model.contains("inout VDD;") && model.contains("inout VSS;") && !model.contains("VPWR"));
    assert!(std::fs::read_to_string(file(".nl.v")).unwrap().contains("DHLx1_ASAP7_75t_R"));
    assert!(file(".bb.v").exists() && file("_extended.py").exists());
    assert!(!std::fs::read_dir(&out).unwrap().any(|p| {
        let path = p.unwrap().path();
        !matches!(path.extension().and_then(|x| x.to_str()), Some("v" | "log" | "py"))
    }));
    std::fs::write(file(".lef"), "previous layout").unwrap();
    assert!(!run().status.success());
    assert_eq!(std::fs::read_to_string(file(".lef")).unwrap(), "previous layout");
}

#[test]
fn mapped_views_match_the_model() {
    if matches!(Command::new("iverilog").arg("-V").output(), Err(e) if e.kind() == std::io::ErrorKind::NotFound) {
        eprintln!("Skipping gate simulation because iverilog is unavailable");
        return;
    }
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("asap7_sim");
    std::fs::create_dir_all(&out).unwrap();
    for sync in [true, false] {
        let mut spec = Spec::new("gates", 8, 5);
        spec.reads = read_names(2);
        spec.sync_read = sync;
        spec.write_size = Some(4);
        std::fs::write(out.join("gates.v"), asap7::map(&spec).unwrap().verilog).unwrap();
        spec.name = "reference".into();
        std::fs::write(out.join("model.v"), openlatch::verilog::model(&spec, "test")).unwrap();
        let tb = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/asap7_tb.v");
        let built = Command::new("iverilog").current_dir(&out)
            .args(["-g2012", "-s", "tb", "-o", "sim", "model.v", "gates.v"]).arg(tb).output().unwrap();
        assert!(built.status.success(), "iverilog {}: {}{}", built.status, String::from_utf8_lossy(&built.stdout), String::from_utf8_lossy(&built.stderr));
        let sim = Command::new("vvp").current_dir(&out).arg("sim").output().unwrap();
        let log = String::from_utf8_lossy(&sim.stdout);
        assert!(sim.status.success() && log.contains("PASS"), "sync={sync}: {log}\n{}", String::from_utf8_lossy(&sim.stderr));
    }
}
