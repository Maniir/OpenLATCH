//! The `openlatch` command.

mod cli;

use cli::{Asked, HELP, Run, USAGE};
use openlatch::compiler::{self, Config, VERSION};
use openlatch::config::{self, Vars};
use openlatch::log::Log;
use openlatch::options::Options;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn banner() {
    let bar = "=".repeat(78);
    println!("|{bar}|");
    for l in [format!("OpenLATCH v{VERSION}"), String::new(), "A latch-array memory compiler for SKY130".into(), "https://github.com/maniir/OpenLATCH".into()] {
        println!("|========={l:^60}=========|");
    }
    println!("|{bar}|");
}

/// The config file, if there is one, with the flags over it.
fn load(run: &Run) -> Result<(Options, Option<PathBuf>, Vec<String>), String> {
    let (path, mut vars) = match &run.config {
        Some(c) => config::read(Path::new(c)).map(|(p, v)| (Some(p), v))?,
        None => (None, Vars::new()),
    };
    vars.extend(run.set.clone());
    let mut opts = Options::default();
    let warnings = opts.apply(&vars)?;
    opts.verbose_level += run.verbose;
    opts.finish()?;
    Ok((opts, path, warnings))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let run = match cli::parse(&args) {
        Ok(Asked::Help) => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        Ok(Asked::Version) => {
            println!("{VERSION}");
            return ExitCode::SUCCESS;
        }
        Ok(Asked::Run(r)) => r,
        Err(e) => {
            eprintln!("openlatch: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let (opts, path, warnings) = match load(&run) {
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
    let set: Vec<String> = run.set.iter().map(|(n, v)| format!("{n} = {}", v.repr())).collect();
    if !set.is_empty() {
        log.print(&format!("From the command line: {}", set.join(", ")));
    }
    let text = format!("# The options of this run, given on the command line.\n{}\n", set.join("\n"));
    let config = path.as_deref().map_or(Config::Text(&text), Config::File);
    match compiler::run(&opts, config, &mut log) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
