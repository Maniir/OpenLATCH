//! The command line: every config option as a flag, the short flags OpenRAM
//! has, and at most one config file.

use openlatch::config::{Value, Vars};
use openlatch::options::{Options, closest};
use std::collections::VecDeque;

pub const USAGE: &str = "Usage: openlatch [options] [config file]\nUse -h for help.";

pub const HELP: &str = "Usage: openlatch [options] [config file]

Compiles a latch array for SKY130 or ASAP7, described by options, by a config
file, or by both. The config file is a Python file of assignments, as
OpenRAM's are (.py may be left off its name). Options win over it. Without a
config file, --word_size and --num_words are required.

  openlatch --word_size 32 --num_words 16 -o my_latch -p macro/my_latch
  openlatch my_config.py --num_r_ports 2

Every config option is an option here, as --name VALUE or --name=VALUE, with _
or - between words. An on/off option is --name or --no_name.

The memory:
      --word_size N               bits per word
      --num_words N               words, from 2
      --num_r_ports N             read ports (default 1)
      --num_w_ports N             write ports: 1
      --num_rw_ports N            read/write ports: 0
      --sync_read                 register the read data
      --write_size N              bits per write enable: adds byte_enable pins
                                  (default: whole words)

Its shape:
      --words_per_row N           1, 2, 4 or 8 (default: the squarest)
      --rows_per_word N           1, 2 or 4 (default 1)
      --rotate DIR                none, cw or ccw
      --pin_edge EDGE             every pin on one edge: south, north, west or
                                  east (default none: controls west, write
                                  data south, read data north)
      --dense                     look for the smallest layout that routes
      --open_met4                 let the chip route on met4 over the macro,
                                  wherever the macro itself has no met4

Technology and corners:
  -t, --tech, --tech_name NAME    sky130 (default) or asap7 (requires
                                  --netlist_only, no layout or timing views)
      --process_corners LIST      such as TT,SS,FF (the default)
      --supply_voltages LIST      such as 1.8,1.6
      --temperatures LIST         such as 25,-40
      --nominal_corner_only       only TT, 1.8 V, 25 C
      --use_specified_corners LIST  exact corners, such as TT:1.8:25,SS:1.6:-40
      --clock_period NS           period the macro is timed at (default 10)

The run:
  -n, --nocheck                   disable DRC and LVS (--no_check_lvsdrc)
      --check_lvsdrc              run DRC and LVS (the default)
  -a, --analytical                estimate the timing (--analytical_delay)
  -c, --characterize              characterize it with OpenROAD (the default)
      --netlist_only              write netlists and models only, no layout
      --no_gds                    run no external tools: no GDS, no checks,
                                  estimated timing (--no_write_gds)
      --write_gds                 write the GDS (the default)
  -j, --threads, --num_threads N  tool processes at once (default: one per core)
      --route_timeout S           seconds the router may take (default 600)
      --no_use_nix                do not look for tools in LibreLane's Nix shell
  -k, --keeptemp, --keep_temp     keep the temporary files after a good run

Output:
  -o, --output, --output_name NAME   macro name and base name of the files
  -p, --outpath, --output_path PATH  output folder (default: this one)
      --output_extended_config    also write a config with every option's value
  -v, --verbose                   print the tools' output too (--verbose_level N)
      --no_print_banner           leave the banner out
  -h, --help                      show this help message and exit
      --version                   show the version and exit

Environment:
  OPENLATCH_PDK_ROOT, PDK_ROOT   folder that holds sky130A (default: ~/.ciel)
  LIBRELANE_HOME                 LibreLane checkout (default: ~/librelane)
  OPENLATCH_TMP                  folder for temporary files";

#[derive(Debug)]
pub enum Asked {
    Help,
    Version,
    Run(Run),
}

#[derive(Debug, Default)]
pub struct Run {
    pub config: Option<String>,
    /// Config options set by flags.
    pub set: Vars,
    /// How many `-v` there were.
    pub verbose: u32,
}

/// Flags that set a config option under another name. `None` takes a value.
const ALIASES: &[(&str, &str, Option<bool>)] = &[
    ("output", "output_name", None),
    ("outpath", "output_path", None),
    ("threads", "num_threads", None),
    ("tech", "tech_name", None),
    ("nocheck", "check_lvsdrc", Some(false)),
    ("analytical", "analytical_delay", Some(true)),
    ("characterize", "analytical_delay", Some(false)),
    ("no_gds", "write_gds", Some(false)),
    ("keeptemp", "keep_temp", Some(true)),
];

const SHORT: &[(char, &str)] = &[('o', "output"), ('p', "outpath"), ('j', "threads"), ('t', "tech"), ('n', "nocheck"), ('a', "analytical"), ('c', "characterize"), ('k', "keeptemp"), ('v', "verbose"), ('h', "help")];

fn number(flag: &str, s: &str) -> Result<Value, String> {
    let s = s.trim();
    if let Ok(i) = s.parse::<i64>() {
        return Ok(Value::Int(i));
    }
    s.parse::<f64>().ok().filter(|f| f.is_finite()).map(Value::Float).ok_or_else(|| format!("{flag} needs a number, not \"{s}\""))
}

fn boolean(flag: &str, s: &str) -> Result<bool, String> {
    match s.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(format!("{flag} is True or False, not \"{s}\"")),
    }
}

/// The text of a flag's value as the config option it sets would have it.
fn value(flag: &str, option: &str, s: &str) -> Result<Value, String> {
    let items = || s.split(',').map(str::trim).filter(|i| !i.is_empty());
    let numbers = || items().map(|i| number(flag, i)).collect::<Result<_, _>>().map(Value::List);
    match option {
        "tech_name" | "rotate" | "pin_edge" | "output_path" | "output_name" => Ok(Value::Str(s.into())),
        "process_corners" => Ok(Value::List(items().map(|i| Value::Str(i.into())).collect())),
        "supply_voltages" | "temperatures" => numbers(),
        "use_specified_corners" => items()
            .map(|c| match c.split(':').collect::<Vec<_>>()[..] {
                [p, v, t] => Ok(Value::List(vec![Value::Str(p.into()), number(flag, v)?, number(flag, t)?])),
                _ => Err(format!("{flag}: a corner is PROCESS:VOLTAGE:TEMPERATURE, such as TT:1.8:25, not \"{c}\"")),
            })
            .collect::<Result<_, _>>()
            .map(Value::List),
        "words_per_row" | "num_threads" | "write_size" if ["none", "auto"].contains(&s.to_ascii_lowercase().as_str()) => Ok(Value::None),
        _ => number(flag, s),
    }
}

pub fn parse(args: &[String]) -> Result<Asked, String> {
    let known = Options::default().all();
    let mut run = Run::default();
    let mut args: VecDeque<String> = args.iter().cloned().collect();
    let mut only_files = false;
    while let Some(a) = args.pop_front() {
        if a == "--" && !only_files {
            only_files = true;
            continue;
        }
        if only_files || !a.starts_with('-') || a.len() == 1 {
            if run.config.replace(a).is_some() {
                return Err("give at most one config file".into());
            }
            continue;
        }
        // The flag as typed, its name, and a value attached to it.
        let (flag, name, attached) = if let Some(long) = a.strip_prefix("--") {
            let (n, v) = long.split_once('=').map_or((long, None), |(n, v)| (n, Some(v.to_string())));
            (format!("--{n}"), n.replace('-', "_"), v)
        } else {
            let c = a.chars().nth(1).unwrap();
            let rest = &a[1 + c.len_utf8()..];
            let Some((_, name)) = SHORT.iter().find(|s| s.0 == c) else { return Err(format!("no such option: -{c}")) };
            let takes_value = ALIASES.iter().any(|(n, _, v)| n == name && v.is_none());
            // `-vn` is `-v -n`; `-oname` is `-o name`.
            if !takes_value && !rest.is_empty() {
                args.push_front(format!("-{rest}"));
            }
            (format!("-{c}"), name.to_string(), Some(rest.to_string()).filter(|r| takes_value && !r.is_empty()))
        };
        if ["help", "version", "verbose"].contains(&name.as_str()) && attached.is_some() {
            return Err(format!("{flag} takes no value"));
        }
        match name.as_str() {
            "help" => return Ok(Asked::Help),
            "version" => return Ok(Asked::Version),
            "verbose" => {
                run.verbose += 1;
                continue;
            }
            _ => {}
        }
        // What the flag sets, and to what when it stands alone.
        let is_bool = |o: &str| known.iter().any(|(n, v)| *n == o && matches!(v, Value::Bool(_)));
        let (option, alone) = if let Some((_, o, v)) = ALIASES.iter().find(|(n, ..)| *n == name) {
            (o.to_string(), *v)
        } else if known.iter().any(|(n, _)| *n == name) {
            let alone = is_bool(&name).then_some(true);
            (name.clone(), alone)
        } else if let Some(o) = name.strip_prefix("no_").filter(|o| is_bool(o)) {
            (o.to_string(), Some(false))
        } else {
            let hint = closest(&name).map(|k| format!("; did you mean --{k}?")).unwrap_or_default();
            return Err(format!("no such option: {flag}{hint}"));
        };
        let v = match (alone, attached) {
            (Some(b), None) => Value::Bool(b),
            // `--sync_read=False`, but not `--no_sync_read=False`.
            (Some(_), Some(v)) if option == name => Value::Bool(boolean(&flag, &v)?),
            (Some(_), Some(_)) => return Err(format!("{flag} takes no value")),
            (None, v) => {
                let v = v.or_else(|| args.pop_front().filter(|v| !v.starts_with("--"))).ok_or_else(|| format!("{flag} needs a value"))?;
                value(&flag, &option, &v)?
            }
        };
        run.set.insert(option, v);
    }
    if run.config.is_none() && !(run.set.contains_key("word_size") && run.set.contains_key("num_words")) {
        return Err("no config file given; without one, --word_size and --num_words are needed".into());
    }
    Ok(Asked::Run(run))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(args: &str) -> Result<String, String> {
        let args: Vec<String> = args.split_whitespace().map(String::from).collect();
        match parse(&args)? {
            Asked::Run(r) => Ok(r.set.iter().map(|(n, v)| format!("{n}={} ", v.repr())).collect::<String>().trim_end().to_string()),
            a => Err(format!("{a:?}")),
        }
    }

    #[test]
    fn flags_become_config_values() {
        assert_eq!(set("--word-size 8 --num_words=12 --sync-read --no_check_lvsdrc -j4").unwrap(), "check_lvsdrc=False num_threads=4 num_words=12 sync_read=True word_size=8");
        assert_eq!(set("c --temperatures -40,100 --supply_voltages 1.8 --process_corners tt,SS").unwrap(), "process_corners=[\"tt\", \"SS\"] supply_voltages=[1.8] temperatures=[-40, 100]");
        assert_eq!(set("c --use_specified_corners TT:1.8:25,SS:1.6:-40 --words_per_row auto").unwrap(), "use_specified_corners=[[\"TT\", 1.8, 25], [\"SS\", 1.6, -40]] words_per_row=None");
        // The last one wins.
        assert_eq!(set("c --sync_read=False -ac --clock_period 2.5").unwrap(), "analytical_delay=False clock_period=2.5 sync_read=False");
    }

    #[test]
    fn every_option_is_a_flag_and_in_the_help() {
        for (name, v) in Options::default().all() {
            assert!(HELP.contains(&format!("--{name}")) || HELP.contains(&format!("--no_{name}")), "--{name} is not in the help");
            let args = match v {
                Value::Bool(_) => format!("c --{name}"),
                _ => format!("c --{name} {}", if name == "use_specified_corners" { "TT:1.8:25" } else { "1" }),
            };
            assert!(set(&args).unwrap().starts_with(&format!("{name}=")));
        }
    }

    #[test]
    fn mistakes_name_the_flag() {
        for (args, want) in [
            ("", "--word_size and --num_words are needed"),
            ("--word_size 8", "--word_size and --num_words are needed"),
            ("--wrd_size 8", "no such option: --wrd_size; did you mean --word_size?"),
            ("c --word_size --num_words 4", "--word_size needs a value"),
            ("c --word_size eight", "--word_size needs a number, not \"eight\""),
            ("c --use_specified_corners TT", "PROCESS:VOLTAGE:TEMPERATURE"),
            ("c --no_gds=1", "--no_gds takes no value"),
            ("c d", "at most one config file"),
            ("c -x", "no such option: -x"),
        ] {
            let e = set(args).unwrap_err();
            assert!(e.contains(want), "{args}: {e}");
        }
    }
}
