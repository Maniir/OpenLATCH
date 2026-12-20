//! Runs the `openlatch` command without external tools and looks at the
//! files it writes.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn dir(test: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(d: &Path, args: &[&str]) -> (Output, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_openlatch")).current_dir(d).args(args).output().unwrap();
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    (o, text)
}

#[test]
fn a_config_file_becomes_a_macro() {
    let d = dir("macro");
    std::fs::write(d.join("shared.py"), "process_corners = [\"TT\", \"SS\"]\n").unwrap();
    std::fs::write(d.join("cfg.py"), "word_size = 8\nnum_words = 12\nfrom shared import *\noutput_name = \"tags_{}x{}\".format(word_size, num_words)\noutput_path = \"out/\" + output_name\noutput_extended_config = True\n").unwrap();
    // The .py may be left off, as with OpenRAM.
    let (o, text) = run(&d, &["--no_gds", "cfg"]);
    assert!(o.status.success(), "{text}");
    let out = d.join("out/tags_8x12");
    let mut files: Vec<String> = std::fs::read_dir(&out).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap().replace("tags_8x12", "")).collect();
    files.sort();
    assert_eq!(files, [".bb.v", ".def", ".html", ".lef", ".log", ".nl.v", ".pnl.v", ".py", ".sp", ".v", "_SS_1p6V_100C.lib", "_TT_1p8V_25C.lib", "_extended.py"]);
    let read = |s: &str| std::fs::read_to_string(out.join(format!("tags_8x12{s}"))).unwrap();
    assert!(read(".lef").contains("MACRO tags_8x12") && read(".v").contains("module tags_8x12 (") && read(".sp").contains(".SUBCKT tags_8x12 clk"));
    assert!(read(".log").contains("** End"));
    assert_eq!(read(".py"), std::fs::read_to_string(d.join("cfg.py")).unwrap());
    // The extended config builds the same macro.
    let lef = read(".lef");
    let (o, text) = run(&d, &["--no_gds", "-p", "again", "out/tags_8x12/tags_8x12_extended.py"]);
    assert!(o.status.success(), "{text}");
    assert_eq!(std::fs::read_to_string(d.join("again/tags_8x12.lef")).unwrap(), lef);
}

#[test]
fn options_on_the_command_line_win() {
    let d = dir("options");
    std::fs::write(d.join("c.py"), "word_size = 4\nnum_words = 4\noutput_name = \"a\"\nprint_banner = False\n").unwrap();
    let (o, text) = run(&d, &["--netlist_only", "-ob", "--outpath=res", "-vn", "c.py"]);
    assert!(o.status.success() && !text.contains("|===="), "{text}");
    assert!(d.join("res/b.v").is_file() && !d.join("res/b.lef").exists());
}

/// No config file: flags alone give the same macro as a config file, and the
/// config written beside it builds it again.
#[test]
fn flags_replace_the_config_file() {
    let d = dir("flags");
    std::fs::write(d.join("c.py"), "word_size = 8\nnum_words = 12\nnum_r_ports = 2\nsync_read = True\nrows_per_word = 2\nrotate = \"cw\"\nprocess_corners = [\"TT\", \"SS\"]\ntemperatures = [25, -40]\nsupply_voltages = [1.8, 1.6]\nclock_period = 7.5\nwrite_gds = False\noutput_name = \"m\"\noutput_path = \"a\"\noutput_extended_config = True\n").unwrap();
    let (o, text) = run(&d, &["c"]);
    assert!(o.status.success(), "{text}");
    let flags = ["--word_size", "8", "--num-words=12", "--num_r_ports", "2", "--sync_read", "--rows_per_word", "2", "--rotate", "cw", "--process_corners", "TT,SS", "--temperatures", "25,-40", "--supply_voltages", "1.8,1.6", "--clock_period", "7.5", "--no_gds", "-o", "m", "-p", "b", "--output_extended_config"];
    let (o, text) = run(&d, &flags);
    assert!(o.status.success() && text.contains("From the command line: "), "{text}");
    let (o, text) = run(&d, &["b/m.py", "-p", "c"]);
    assert!(o.status.success(), "{text}");
    let read = |dir: &str, s: &str| std::fs::read_to_string(d.join(dir).join(format!("m{s}"))).unwrap();
    for again in ["b", "c"] {
        for f in [".lef", ".def", ".v", ".sp", "_TT_1p8V_25C.lib", "_SS_1p6V_-40C.lib"] {
            assert_eq!(read("a", f), read(again, f), "{again}/m{f}");
        }
        assert_eq!(read("a", "_extended.py").replace("\"a\"", "\"?\""), read(again, "_extended.py").replace(&format!("\"{again}\""), "\"?\""));
    }
}

#[test]
fn mistakes_are_explained() {
    let d = dir("mistakes");
    std::fs::write(d.join("rw.py"), "word_size = 4\nnum_words = 4\nnum_rw_ports = 1\n").unwrap();
    std::fs::write(d.join("big.py"), "word_size = 8\nnum_words = 64\nnum_r_ports = 6\n").unwrap();
    for (args, code, want) in [
        (&[][..], 2, "no config file"),
        (&["--word_size", "8"], 2, "--num_words are needed"),
        (&["--word_size", "8", "--num_words", "1"], 1, "less than 2"),
        (&["--wat", "rw.py"], 2, "no such option: --wat"),
        (&["-j"], 2, "-j needs a value"),
        (&["missing"], 1, "cannot read config file"),
        (&["rw"], 1, "num_rw_ports = 0"),
        (&["--no_gds", "big"], 1, "do not fit the tiler"),
    ] {
        let (o, text) = run(&d, args);
        assert_eq!(o.status.code(), Some(code), "{args:?}: {text}");
        assert!(text.contains(want), "{args:?}: {text}");
    }
}

#[test]
fn every_example_config_is_read() {
    let configs = Path::new(env!("CARGO_MANIFEST_DIR")).join("macros/latch_configs");
    for f in std::fs::read_dir(configs).unwrap() {
        let path = f.unwrap().path();
        if path.to_string_lossy().ends_with("_common.py") {
            continue;
        }
        let (_, vars) = openlatch::config::read(&path).unwrap();
        let mut o = openlatch::options::Options::default();
        assert_eq!(o.apply(&vars).unwrap(), Vec::<String>::new(), "{}", path.display());
        o.finish().unwrap();
        assert_eq!(Some(o.output_name.as_str()), path.file_stem().and_then(|s| s.to_str()));
        openlatch::shape(&o.spec()).unwrap();
    }
}
