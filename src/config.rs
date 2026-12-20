//! Reads config files. Like OpenRAM's, a config is a Python file of
//! assignments; it is read here without Python, so only what such files use
//! is understood: literals, names set earlier, arithmetic, lists and tuples,
//! `"...".format(...)` and f-strings, `from common import *`, and OpenRAM's
//! `exec(open(...).read())` idiom for shared options.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    /// A list or a tuple.
    List(Vec<Value>),
}

impl Value {
    fn num(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            Value::Bool(b) => Some(f64::from(u8::from(*b))),
            _ => None,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Value::None => "None",
            Value::Bool(_) => "a boolean",
            Value::Int(_) => "an integer",
            Value::Float(_) => "a number",
            Value::Str(_) => "a string",
            Value::List(_) => "a list",
        }
    }
}

/// As Python's `str()` prints it.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Value::Str(s) => f.write_str(s),
            v => f.write_str(&v.repr()),
        }
    }
}

impl Value {
    /// As Python's `repr()` prints it, so it can go back in a config file.
    pub fn repr(&self) -> String {
        match self {
            Value::None => "None".into(),
            Value::Bool(b) => if *b { "True" } else { "False" }.into(),
            Value::Int(i) => i.to_string(),
            Value::Float(v) => format!("{v:?}"),
            Value::Str(s) => format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")),
            Value::List(v) => format!("[{}]", v.iter().map(Value::repr).collect::<Vec<_>>().join(", ")),
        }
    }
}

/// The variables a config file sets, by name.
pub type Vars = BTreeMap<String, Value>;

/// Reads a config file; `.py` may be left off its name.
pub fn read(path: &Path) -> Result<(PathBuf, Vars), String> {
    let found = if path.is_file() { path.to_path_buf() } else { path.with_file_name(format!("{}.py", path.file_name().unwrap_or_default().to_string_lossy())) };
    let mut vars = Vars::new();
    read_into(&found, &mut vars, 0)?;
    Ok((found, vars))
}

fn read_into(path: &Path, vars: &mut Vars, depth: u32) -> Result<(), String> {
    if depth > 8 {
        return Err(format!("{}: config files include each other too deeply", path.display()));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read config file {}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new("."));
    parse(&text, &path.display().to_string(), vars, &mut |file, vars| read_into(&dir.join(file), vars, depth + 1))
}

/// Runs the assignments of `text`. `include` runs another file, named
/// relative to this one.
pub fn parse(text: &str, name: &str, vars: &mut Vars, include: &mut dyn FnMut(&str, &mut Vars) -> Result<(), String>) -> Result<(), String> {
    let at = |line: usize, e: String| format!("{name}:{line}: {e}");
    let tokens = tokenize(text).map_err(|(l, e)| at(l, e))?;
    for stmt in tokens.split(|t| t.1 == Tok::End).filter(|s| !s.is_empty()) {
        let line = stmt[0].0;
        let toks: Vec<Tok> = stmt.iter().map(|t| t.1.clone()).collect();
        match &toks[..] {
            // `from common import *`
            [Tok::Name(from), module @ .., Tok::Name(import), Tok::Op("*")] if from == "from" && import == "import" => {
                let mut file = String::new();
                for t in module {
                    match t {
                        Tok::Name(n) => file += n,
                        Tok::Op(".") if file.is_empty() => {}
                        Tok::Op(".") => file.push('/'),
                        _ => return Err(at(line, "expected a module name".into())),
                    }
                }
                include(&format!("{file}.py"), vars)?;
            }
            // Modules are not run; `import os` serves the idiom below.
            [Tok::Name(i), ..] if i == "import" || i == "from" => {}
            // exec(open(os.path.join(os.path.dirname(__file__), 'x.py')).read())
            [Tok::Name(e), Tok::Op("("), Tok::Name(o), ..] if e == "exec" && o == "open" => {
                let file = toks.iter().find_map(|t| if let Tok::Str(s, _) = t { Some(s.clone()) } else { None }).ok_or_else(|| at(line, "exec needs the name of a config file".into()))?;
                include(&file, vars)?;
            }
            [Tok::Name(n), Tok::Op("="), rest @ ..] => {
                let v = eval(rest, vars).map_err(|e| at(line, e))?;
                vars.insert(n.clone(), v);
            }
            // A docstring.
            [Tok::Str(..)] => {}
            [Tok::Name(n), ..] if ["if", "for", "while", "def", "class", "with", "try", "else", "elif"].contains(&n.as_str()) => {
                return Err(at(line, format!("`{n}` is not supported: a config file is a list of assignments")));
            }
            _ => return Err(at(line, "expected `option = value`".into())),
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Name(String),
    Num(Value),
    /// Text, and whether it is an f-string.
    Str(String, bool),
    Op(&'static str),
    /// End of a statement.
    End,
}

type At<T> = Result<T, (usize, String)>;

fn tokenize(text: &str) -> At<Vec<(usize, Tok)>> {
    const OPS: [&str; 18] = ["**", "//", "(", ")", "[", "]", "{", "}", ",", "=", "+", "-", "*", "/", "%", ".", ":", ";"];
    let c: Vec<char> = text.strip_prefix('\u{feff}').unwrap_or(text).chars().collect();
    let (mut i, mut line, mut depth) = (0, 1, 0usize);
    let mut out = Vec::new();
    while i < c.len() {
        let ch = c[i];
        if ch == '\n' {
            if depth == 0 {
                out.push((line, Tok::End));
            }
            line += 1;
            i += 1;
        } else if ch == '\\' && c[i + 1..].iter().find(|&&x| x != '\r') == Some(&'\n') {
            i += if c[i + 1] == '\r' { 3 } else { 2 };
            line += 1;
        } else if ch.is_whitespace() {
            i += 1;
        } else if ch == '#' {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let start = i;
            while i < c.len() && (c[i].is_ascii_alphanumeric() || c[i] == '.' || c[i] == '_' || (matches!(c[i], '+' | '-') && matches!(c[i - 1], 'e' | 'E') && !c[start..i].contains(&'x'))) {
                i += 1;
            }
            let t: String = c[start..i].iter().filter(|&&x| x != '_').collect();
            let int = if let Some(h) = t.strip_prefix("0x") { i64::from_str_radix(h, 16).ok() } else if let Some(b) = t.strip_prefix("0b") { i64::from_str_radix(b, 2).ok() } else { t.parse().ok() };
            let v = int.map(Value::Int).or_else(|| t.parse().ok().map(Value::Float)).ok_or_else(|| (line, format!("`{t}` is not a number")))?;
            out.push((line, Tok::Num(v)));
        } else if ch == '"' || ch == '\'' {
            let s = string(&c, &mut i, &mut line, false)?;
            out.push((line, Tok::Str(s, false)));
        } else if ch.is_alphabetic() || ch == '_' {
            let start = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            let n: String = c[start..i].iter().collect();
            let quote = matches!(c.get(i), Some('"' | '\''));
            match n.to_ascii_lowercase().as_str() {
                "f" if quote => {
                    let s = string(&c, &mut i, &mut line, false)?;
                    out.push((line, Tok::Str(s, true)));
                }
                "r" if quote => {
                    let s = string(&c, &mut i, &mut line, true)?;
                    out.push((line, Tok::Str(s, false)));
                }
                _ => out.push((line, Tok::Name(n))),
            }
        } else {
            let op = OPS.iter().find(|o| c[i..].starts_with(&o.chars().collect::<Vec<_>>())).ok_or_else(|| (line, format!("unexpected `{ch}`")))?;
            i += op.len();
            match *op {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth = depth.checked_sub(1).ok_or_else(|| (line, format!("unmatched `{op}`")))?,
                _ => {}
            }
            out.push((line, if *op == ";" { Tok::End } else { Tok::Op(op) }));
        }
    }
    if depth > 0 {
        return Err((line, "a bracket is never closed".into()));
    }
    out.push((line, Tok::End));
    Ok(out)
}

/// A quoted string starting at `c[*i]`, single or triple quoted.
fn string(c: &[char], i: &mut usize, line: &mut usize, raw: bool) -> At<String> {
    let q = c[*i];
    let start = *line;
    let triple = c.get(*i + 1) == Some(&q) && c.get(*i + 2) == Some(&q);
    *i += if triple { 3 } else { 1 };
    let mut s = String::new();
    loop {
        let Some(&ch) = c.get(*i) else { return Err((start, "a string is never closed".into())) };
        if ch == q && (!triple || (c.get(*i + 1) == Some(&q) && c.get(*i + 2) == Some(&q))) {
            *i += if triple { 3 } else { 1 };
            return Ok(s);
        }
        if ch == '\n' {
            if !triple {
                return Err((start, "a string is never closed".into()));
            }
            *line += 1;
        }
        *i += 1;
        if ch == '\\' && !raw {
            let Some(&e) = c.get(*i) else { continue };
            *i += 1;
            match e {
                'n' => s.push('\n'),
                't' => s.push('\t'),
                '\\' | '\'' | '"' => s.push(e),
                '\n' => *line += 1,
                _ => s.extend(['\\', e]),
            }
        } else {
            s.push(ch);
        }
    }
}

fn eval(toks: &[Tok], vars: &Vars) -> Result<Value, String> {
    let mut p = Parser { t: toks, i: 0, vars };
    let first = p.sum()?;
    // A tuple without parentheses.
    let v = if p.at(",") { p.rest_of_list(first, None)? } else { first };
    if p.i < toks.len() {
        return Err("cannot read the rest of the expression".into());
    }
    Ok(v)
}

struct Parser<'a> {
    t: &'a [Tok],
    i: usize,
    vars: &'a Vars,
}

impl Parser<'_> {
    fn at(&self, op: &str) -> bool {
        matches!(self.t.get(self.i), Some(Tok::Op(o)) if *o == op)
    }
    fn eat(&mut self, op: &str) -> bool {
        let yes = self.at(op);
        self.i += usize::from(yes);
        yes
    }
    fn need(&mut self, op: &str) -> Result<(), String> {
        if self.eat(op) { Ok(()) } else { Err(format!("expected `{op}`")) }
    }

    /// After the first item of a list: the others, up to `close`.
    fn rest_of_list(&mut self, first: Value, close: Option<&str>) -> Result<Value, String> {
        let mut v = vec![first];
        while self.eat(",") {
            if close.map_or(self.i >= self.t.len(), |c| self.at(c)) {
                break;
            }
            v.push(self.sum()?);
        }
        if let Some(c) = close {
            self.need(c)?;
        }
        Ok(Value::List(v))
    }

    fn sum(&mut self) -> Result<Value, String> {
        let mut a = self.product()?;
        loop {
            let op = if self.eat("+") { "+" } else if self.eat("-") { "-" } else { return Ok(a) };
            let b = self.product()?;
            a = match (op, a, b) {
                ("+", Value::Str(x), Value::Str(y)) => Value::Str(x + &y),
                ("+", Value::List(mut x), Value::List(y)) => {
                    x.extend(y);
                    Value::List(x)
                }
                (_, a, b) => arith(op, &a, &b)?,
            };
        }
    }

    fn product(&mut self) -> Result<Value, String> {
        let mut a = self.unary()?;
        loop {
            let Some(op) = ["*", "//", "/", "%"].into_iter().find(|o| self.at(o)) else { return Ok(a) };
            self.i += 1;
            let b = self.unary()?;
            a = arith(op, &a, &b)?;
        }
    }

    fn unary(&mut self) -> Result<Value, String> {
        if self.eat("-") {
            return arith("-", &Value::Int(0), &self.unary()?);
        }
        if self.eat("+") {
            return self.unary();
        }
        let a = self.atom()?;
        if self.eat("**") {
            let b = self.unary()?;
            return arith("**", &a, &b);
        }
        Ok(a)
    }

    fn atom(&mut self) -> Result<Value, String> {
        let tok = self.t.get(self.i).cloned().ok_or("the expression ends early")?;
        self.i += 1;
        match tok {
            Tok::Num(v) => Ok(v),
            Tok::Str(s, f) => {
                let mut s = if f { self.fstring(&s)? } else { s };
                // Adjacent strings join.
                while let Some(Tok::Str(t, f)) = self.t.get(self.i).cloned() {
                    self.i += 1;
                    s += &if f { self.fstring(&t)? } else { t };
                }
                while self.at(".") {
                    self.i += 1;
                    if self.t.get(self.i) != Some(&Tok::Name("format".into())) {
                        return Err("the only string method supported is format()".into());
                    }
                    self.i += 1;
                    s = self.format_call(&s)?;
                }
                Ok(Value::Str(s))
            }
            Tok::Name(n) => match n.as_str() {
                "True" => Ok(Value::Bool(true)),
                "False" => Ok(Value::Bool(false)),
                "None" => Ok(Value::None),
                _ if self.at("(") => self.call(&n),
                _ => self.vars.get(&n).cloned().ok_or_else(|| format!("`{n}` is not set")),
            },
            Tok::Op("(") => {
                if self.eat(")") {
                    return Ok(Value::List(vec![]));
                }
                let v = self.sum()?;
                if self.at(",") {
                    return self.rest_of_list(v, Some(")"));
                }
                self.need(")")?;
                Ok(v)
            }
            Tok::Op("[") => {
                if self.eat("]") {
                    return Ok(Value::List(vec![]));
                }
                let v = self.sum()?;
                self.rest_of_list(v, Some("]"))
            }
            Tok::Op(o) => Err(format!("unexpected `{o}`")),
            Tok::End => Err("the expression ends early".into()),
        }
    }

    /// `int(x)`, `float(x)`, `str(x)`.
    fn call(&mut self, name: &str) -> Result<Value, String> {
        if !["int", "float", "str"].contains(&name) {
            return Err(format!("the function {name}() is not supported in config files"));
        }
        self.need("(")?;
        let v = self.sum()?;
        self.need(")")?;
        match (name, &v) {
            ("str", _) => Ok(Value::Str(v.to_string())),
            ("int", Value::Str(s)) => s.trim().parse().map(Value::Int).map_err(|_| format!("int({}) is not a number", v.repr())),
            ("float", Value::Str(s)) => s.trim().parse().map(Value::Float).map_err(|_| format!("float({}) is not a number", v.repr())),
            ("int", _) => v.num().map(|n| Value::Int(n as i64)).ok_or_else(|| format!("int() of {}", v.kind())),
            _ => v.num().map(Value::Float).ok_or_else(|| format!("float() of {}", v.kind())),
        }
    }

    fn format_call(&mut self, s: &str) -> Result<String, String> {
        self.need("(")?;
        let (mut args, mut named) = (Vec::new(), Vars::new());
        while !self.eat(")") {
            if self.eat("**") {
                // **locals(), **globals(), **vars()
                self.i += 1;
                self.need("(")?;
                self.need(")")?;
                named.extend(self.vars.iter().map(|(k, v)| (k.clone(), v.clone())));
            } else if let (Some(Tok::Name(n)), Some(Tok::Op("="))) = (self.t.get(self.i).cloned(), self.t.get(self.i + 1)) {
                self.i += 2;
                named.insert(n, self.sum()?);
            } else {
                args.push(self.sum()?);
            }
            if !self.at(")") {
                self.need(",")?;
            }
        }
        let mut auto = 0;
        format_str(s, &mut |field| {
            let field = field.trim();
            if field.is_empty() {
                auto += 1;
                return args.get(auto - 1).cloned().ok_or_else(|| "format() has too few values".into());
            }
            match field.parse::<usize>() {
                Ok(n) => args.get(n).cloned().ok_or_else(|| format!("format() has no value {n}")),
                Err(_) => named.get(field).cloned().ok_or_else(|| format!("format() has no value named `{field}`")),
            }
        })
    }

    fn fstring(&self, s: &str) -> Result<String, String> {
        format_str(s, &mut |field| {
            let toks = tokenize(field).map_err(|e| e.1)?;
            eval(&toks.into_iter().map(|t| t.1).filter(|t| *t != Tok::End).collect::<Vec<_>>(), self.vars)
        })
    }
}

/// Fills in `{field}` and `{field:spec}`; `{{` and `}}` are braces.
fn format_str(s: &str, value: &mut dyn FnMut(&str) -> Result<Value, String>) -> Result<String, String> {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(ch) = it.next() {
        match ch {
            '{' | '}' if it.peek() == Some(&ch) => {
                it.next();
                out.push(ch);
            }
            '{' => {
                let mut field = String::new();
                loop {
                    match it.next() {
                        Some('}') => break,
                        Some(x) => field.push(x),
                        None => return Err("a `{` in a format string is never closed".into()),
                    }
                }
                let (field, spec) = field.split_once(':').unwrap_or((&field, ""));
                out += &spec_format(&value(field)?, spec)?;
            }
            c => out.push(c),
        }
    }
    Ok(out)
}

/// The format specs config files use: `[0][width][.precision][d|f|g|s|x]`.
fn spec_format(v: &Value, spec: &str) -> Result<String, String> {
    if spec.is_empty() {
        return Ok(v.to_string());
    }
    let bad = || format!("the format `{spec}` is not supported for {}", v.kind());
    let (body, ty) = match spec.chars().last() {
        Some(c) if c.is_ascii_alphabetic() => (&spec[..spec.len() - 1], Some(c)),
        _ => (spec, None),
    };
    let (width, prec) = body.split_once('.').map_or((body, None), |(w, p)| (w, Some(p)));
    let zero = width.starts_with('0');
    let width: usize = if width.is_empty() { 0 } else { width.parse().map_err(|_| bad())? };
    let prec: Option<usize> = prec.map(|p| p.parse().map_err(|_| bad())).transpose()?;
    let text = match (ty, v) {
        (Some('f'), _) => format!("{:.*}", prec.unwrap_or(6), v.num().ok_or_else(bad)?),
        (Some('x'), Value::Int(i)) => format!("{i:x}"),
        (Some('d') | None, Value::Int(i)) if prec.is_none() => i.to_string(),
        (None | Some('g'), Value::Float(_) | Value::Int(_)) if prec.is_none() => v.to_string(),
        (None | Some('s'), Value::Str(s)) => s.chars().take(prec.unwrap_or(usize::MAX)).collect(),
        _ => return Err(bad()),
    };
    Ok(match (zero, v) {
        (true, _) => format!("{text:0>width$}"),
        (_, Value::Str(_)) => format!("{text:<width$}"),
        _ => format!("{text:>width$}"),
    })
}

fn arith(op: &str, a: &Value, b: &Value) -> Result<Value, String> {
    let bad = || format!("cannot compute {} {op} {}", a.kind(), b.kind());
    if let (Value::Int(x), Value::Int(y)) = (a, b) {
        let r = match op {
            "+" => x.checked_add(*y),
            "-" => x.checked_sub(*y),
            "*" => x.checked_mul(*y),
            "//" | "%" | "/" if *y == 0 => return Err("division by zero".into()),
            // Python rounds down, also for negative numbers.
            "//" => x.checked_div(*y).map(|q| if x % y != 0 && (*x < 0) != (*y < 0) { q - 1 } else { q }),
            "%" => Some(((x % y) + y) % y),
            "**" if *y >= 0 => u32::try_from(*y).ok().and_then(|y| x.checked_pow(y)),
            _ => return Ok(Value::Float(if op == "/" { *x as f64 / *y as f64 } else { (*x as f64).powf(*y as f64) })),
        };
        return r.map(Value::Int).ok_or_else(|| "the number is too large".into());
    }
    let (x, y) = (a.num().ok_or_else(bad)?, b.num().ok_or_else(bad)?);
    if y == 0.0 && ["/", "//", "%"].contains(&op) {
        return Err("division by zero".into());
    }
    Ok(Value::Float(match op {
        "+" => x + y,
        "-" => x - y,
        "*" => x * y,
        "/" => x / y,
        "//" => (x / y).floor(),
        "%" => x - y * (x / y).floor(),
        _ => x.powf(y),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(text: &str) -> Result<Vars, String> {
        let mut v = Vars::new();
        parse(text, "t.py", &mut v, &mut |file, vars| {
            vars.insert("included".into(), Value::Str(file.into()));
            Ok(())
        })?;
        Ok(v)
    }

    #[test]
    fn openram_style_configs() {
        let v = vars(
            "\"\"\"\nA docstring\n\"\"\"\nword_size = 32 # Bits\nnum_words = 256\nhuman = \"{:.0f}kbytes\".format((word_size * num_words)/1024/8)\n\
             process_corners = [\"TT\",\n    'SS', ]\nuse_specified_corners = [(\"TT\", 1.8, 25), (\"FF\", 1.95, -40)]\n\
             import os\nexec(open(os.path.join(os.path.dirname(__file__), 'common.py')).read())\n\
             output_name = \"a_{0}x{1}_{human}\".format(word_size,\n    num_words, human=human)\noutput_path = \"macro/{output_name}\".format(**locals())\nnetlist_only = not_set = None\n",
        );
        assert!(v.unwrap_err().starts_with("t.py:15: "), "chained assignment is refused with its line");
        let v = vars("w = 32\nn = 2**4\nx = f\"lat_{w}x{n:03d}\" '_b'\ny = \"{x}/{{z}}\".format(**locals())\nc = [(\"TT\", 1.8, -40)]\nfrom common import *\nq = 7 // 2, -7 // 2, 7 / 2\n").unwrap();
        assert_eq!(v["x"], Value::Str("lat_32x016_b".into()));
        assert_eq!(v["y"], Value::Str("lat_32x016_b/{z}".into()));
        assert_eq!(v["c"], Value::List(vec![Value::List(vec![Value::Str("TT".into()), Value::Float(1.8), Value::Int(-40)])]));
        assert_eq!(v["included"], Value::Str("common.py".into()));
        assert_eq!(v["q"], Value::List(vec![Value::Int(3), Value::Int(-4), Value::Float(3.5)]));
    }

    #[test]
    fn errors_name_the_line() {
        for (text, want) in [
            ("a = 1\nb = c\n", "t.py:2: `c` is not set"),
            ("if a:\n  b = 1\n", "t.py:1: `if` is not supported"),
            ("a = \"x\nb = 1", "t.py:1: a string is never closed"),
            ("a = [1,\n", "never closed"),
            ("a = open('x')\n", "open() is not supported"),
            ("a = 1 / 0\n", "division by zero"),
        ] {
            let e = vars(text).unwrap_err();
            assert!(e.contains(want), "{text}: {e}");
        }
    }

    #[test]
    fn repr_reads_back() {
        let text = "a = [1, -2.5, \"q\\\"uote\", None, True]\n";
        let v = vars(text).unwrap();
        assert_eq!(vars(&format!("a = {}\n", v["a"].repr())).unwrap(), v);
    }
}
