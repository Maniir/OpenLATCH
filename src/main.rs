//! The `openlatch` command.

use openlatch::compiler::{self, VERSION};
use openlatch::log::Log;
use openlatch::{config, options::Options};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "Usage: openlatch [options] <config file>\nUse -h for help.";

const HELP: &str = "Usage: openlatch [options] <config file>

Compiles a latch-array memory for SKY130. The config file is a Python file of
assignments, as OpenRAM's are (.py may be left off its name).

Options (they win over the config file):
  -h, --help            show this help message and exit
      --version         show the version and exit
  -o, --output FILE     base output file name(s), and the macro's name
  -p, --outpath PATH    output file(s) location
  -n, --nocheck         disable DRC and LVS
  -a, --analytical      estimate the timing instead of characterizing it
  -c, --characterize    characterize the timing with OpenROAD (the default)
      --netlist_only    write netlists and models only, no layout
      --no_gds          run no external tools: no GDS, no checks, estimated timing
  -j, --threads N       tool processes at once (default: one per core)
  -t, --tech NAME       technology name (sky130)
  -k, --keeptemp        keep the temporary files after a successful run
  -v, --verbose         print the tools' output too

Environment:
  OPENLATCH_PDK_ROOT, PDK_ROOT   folder that holds sky130A (default: ~/.ciel)
  LIBRELANE_HOME                 LibreLane checkout (default: ~/librelane)
  OPENLATCH_TMP                  folder for temporary files";

/// A change a command-line option makes after the config file is read.
type Change = Box<dyn Fn(&mut Options)>;

enum Asked {
    Print(String),
    Run { config: String, changes: Vec<Change> },
}

fn parse_args(args: &[String]) -> Result<Asked, String> {
    let mut files = Vec::new();
    let mut changes: Vec<Change> = Vec::new();
    // Split `--name=value`, `-ovalue` and `-vn` as optparse does.
    let mut args: std::collections::VecDeque<String> = args.iter().cloned().collect();
    while let Some(a) = args.pop_front() {
        let mut arg = a.clone();
        if let Some((name, v)) = a.split_once('=').filter(|_| a.starts_with("--")) {
            arg = name.into();
            args.push_front(v.into());
            if !["--output", "--outpath", "--threads", "--tech"].contains(&name) {
                return Err(format!("{name} takes no value"));
            }
        } else if a.starts_with('-') && !a.starts_with("--") && a.chars().count() > 2 {
            let (flag, rest) = a.split_at(a.char_indices().nth(2).map_or(a.len(), |c| c.0));
            arg = flag.into();
            args.push_front(if "opjt".contains(&flag[1..]) { rest.into() } else { format!("-{rest}") });
        }
        let mut value = || args.pop_front().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => return Ok(Asked::Print(HELP.into())),
            "--version" => return Ok(Asked::Print(VERSION.into())),
            "-o" | "--output" => {
                let v = value()?;
                changes.push(Box::new(move |o| o.output_name = v.clone()));
            }
            "-p" | "--outpath" => {
                let v = value()?;
                changes.push(Box::new(move |o| o.output_path = v.clone()));
            }
            "-t" | "--tech" => {
                let v = value()?;
                changes.push(Box::new(move |o| o.tech_name = v.clone()));
            }
            "-j" | "--threads" => {
                let v: u32 = value()?.parse().map_err(|_| "-j needs a number".to_string())?;
                changes.push(Box::new(move |o| o.num_threads = Some(v)));
            }
            "-n" | "--nocheck" => changes.push(Box::new(|o| o.check_lvsdrc = false)),
            "-a" | "--analytical" => changes.push(Box::new(|o| o.analytical_delay = true)),
            "-c" | "--characterize" => changes.push(Box::new(|o| o.analytical_delay = false)),
            "--netlist_only" => changes.push(Box::new(|o| o.netlist_only = true)),
            "--no_gds" => changes.push(Box::new(|o| o.write_gds = false)),
            "-k" | "--keeptemp" => changes.push(Box::new(|o| o.keep_temp = true)),
            "-v" | "--verbose" => changes.push(Box::new(|o| o.verbose_level += 1)),
            _ if arg.starts_with('-') && arg.len() > 1 => return Err(format!("no such option: {arg}")),
            _ => files.push(arg),
        }
    }
    match <[String; 1]>::try_from(files) {
        Ok([config]) => Ok(Asked::Run { config, changes }),
        Err(f) if f.is_empty() => Err("no config file given".into()),
        Err(_) => Err("give one config file".into()),
    }
}

fn banner() {
    let bar = "=".repeat(78);
    println!("|{bar}|");
    for l in [format!("OpenLATCH v{VERSION}"), String::new(), "A latch-array memory compiler for SKY130".into(), "https://github.com/maniir/OpenLATCH".into()] {
        println!("|========={l:^60}=========|");
    }
    println!("|{bar}|");
}

fn load(config: &str, changes: &[Change]) -> Result<(Options, std::path::PathBuf, Vec<String>), String> {
    let (path, vars) = config::read(Path::new(config))?;
    let mut opts = Options::default();
    let warnings = opts.apply(&vars)?;
    for c in changes {
        c(&mut opts);
    }
    opts.finish()?;
    Ok((opts, path, warnings))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (config, changes) = match parse_args(&args) {
        Ok(Asked::Print(t)) => {
            println!("{t}");
            return ExitCode::SUCCESS;
        }
        Ok(Asked::Run { config, changes }) => (config, changes),
        Err(e) => {
            eprintln!("openlatch: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (opts, path, warnings) = match load(&config, &changes) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return ExitCode::FAILURE;
        }
    };
    if opts.print_banner {
        banner();
    }
    let mut log = Log::new(opts.verbose_level);
    for w in warnings {
        log.warning(&w);
    }
    match compiler::run(&opts, Some(&path), &mut log) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
