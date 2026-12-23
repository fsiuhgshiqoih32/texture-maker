//! Reads a material file: its controls and looks, and the statements that draw it.

use crate::graph::{Bin, un64, Un};
use std::fmt;
use std::sync::Arc;

/// Something wrong with a material's code, and where.
#[derive(Debug, Clone, PartialEq)]
pub struct Fault {
    pub line: usize,
    pub text: String,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if self.line > 0 { write!(f, "line {}: {}", self.line, self.text) } else { f.write_str(&self.text) }
    }
}

pub type Res<T> = Result<T, Fault>;
pub fn fault<T>(line: usize, text: impl Into<String>) -> Res<T> {
    Err(Fault { line, text: text.into() })
}

// ----------------------------------------------------------------- the program

#[derive(Debug, Clone)]
pub struct Expr {
    pub line: usize,
    pub kind: Kind,
}

#[derive(Debug, Clone)]
pub enum Kind {
    Num(f64),
    Color([f64; 3]),
    Str(String),
    Var(String),
    Call(String, Vec<(Option<String>, Expr)>),
    Member(Box<Expr>, String),
    Neg(Box<Expr>),
    Not(Box<Expr>),
    Bin(Bin, Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
}

#[derive(Debug)]
pub struct Func {
    pub name: String,
    pub params: Vec<(String, Option<Expr>)>,
    pub body: Vec<Stmt>,
    /// Comes with the app rather than from the material.
    pub built_in: bool,
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub line: usize,
    pub kind: Do,
}

#[derive(Debug, Clone)]
pub enum Do {
    Let(Vec<String>, Option<Bin>, Expr),
    If(Vec<(Expr, Vec<Stmt>)>, Vec<Stmt>),
    For(String, Expr, Expr, Vec<Stmt>),
    Fn(Arc<Func>),
    Return(Vec<Expr>),
    Out(String, Expr),
    Scatter(String, Vec<(Option<String>, Expr)>, Vec<Stmt>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// 0 to 1
    Dial { default: f64 },
    Count { default: i64, lo: i64, hi: i64, step: i64 },
    Color { default: String },
    Choice { options: Vec<String> },
    Picture,
}

#[derive(Debug, Default)]
pub struct Program {
    pub about: String,
    pub group: String,
    /// For a sticker: the material it is shown on.
    pub on: String,
    /// name, control, what it does, line
    pub controls: Vec<(String, Control, String, usize)>,
    pub looks: Vec<(String, Vec<(String, String)>, usize)>,
    pub body: Vec<Stmt>,
    /// Controls that the code never mentions.
    pub idle: Vec<String>,
}

// -------------------------------------------------------------------- reading

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Hex(String),
    Str(String),
    Id(String),
    Sym(&'static str),
    Line,
    End,
}

const SYMS: [&str; 34] = ["..", "+=", "-=", "*=", "/=", "<=", ">=", "==", "!=", "&&", "||", "+", "-", "*", "/", "%", "^", "<", ">", "=", "!", "?",
    ":", "(", ")", "{", "}", "[", "]", ",", ".", "|", ";", "\u{2212}"];

pub fn hex(text: &str) -> Option<[f64; 3]> {
    let s = text.trim().trim_start_matches('#');
    let s = if s.len() == 3 { s.chars().flat_map(|c| [c, c]).collect() } else { s.to_string() };
    if s.len() != 6 || !s.bytes().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some([0, 2, 4].map(|i| un64(Un::ToLinear, u8::from_str_radix(&s[i..i + 2], 16).unwrap() as f64 / 255.0)))
}

fn scan(source: &str) -> Res<Vec<(Tok, usize)>> {
    let mut out: Vec<(Tok, usize)> = vec![];
    let mut depth = 0;
    for (at, text) in source.lines().enumerate() {
        let line = at + 1;
        let mut rest = text.trim_start_matches('\u{feff}');
        loop {
            rest = rest.trim_start();
            let Some(c) = rest.chars().next() else { break };
            if rest.starts_with("//") {
                break;
            }
            if c == '#' {
                let word: String = rest[1..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                if hex(&word).is_some() {
                    rest = &rest[1 + word.len()..];
                    let full = if word.len() == 3 { word.chars().flat_map(|c| [c, c]).collect() } else { word };
                    out.push((Tok::Hex(format!("#{}", full.to_lowercase())), line));
                    continue;
                }
                if rest[1..].starts_with(|c: char| c.is_ascii_hexdigit()) && word.len() <= 8 && word.bytes().all(|c| c.is_ascii_hexdigit()) {
                    return fault(line, format!("#{word} is not a colour. Write six digits, like #8a5a33. Comments start with //"));
                }
                break; // a comment in the style of Python
            }
            if c == '"' {
                let Some(end) = rest[1..].find('"') else { return fault(line, "this text has no closing \"") };
                out.push((Tok::Str(rest[1..1 + end].to_string()), line));
                rest = &rest[end + 2..];
                continue;
            }
            if c.is_ascii_digit() || c == '.' && rest[1..].starts_with(|c: char| c.is_ascii_digit()) {
                let b = rest.as_bytes();
                let mut e = 0;
                while e < b.len() && b[e].is_ascii_digit() { e += 1 }
                if e < b.len() && b[e] == b'.' && b.get(e + 1) != Some(&b'.') {
                    e += 1;
                    while e < b.len() && b[e].is_ascii_digit() { e += 1 }
                }
                if e < b.len() && (b[e] | 32) == b'e' {
                    let sign = matches!(b.get(e + 1), Some(b'-' | b'+')) as usize;
                    if b.get(e + 1 + sign).is_some_and(u8::is_ascii_digit) {
                        e += 1 + sign;
                        while e < b.len() && b[e].is_ascii_digit() { e += 1 }
                    }
                }
                out.push((Tok::Num(rest[..e].parse().unwrap()), line));
                rest = &rest[e..];
                continue;
            }
            if c.is_alphabetic() || c == '_' {
                let word: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                rest = &rest[word.len()..];
                out.push((match word.as_str() { "and" => Tok::Sym("&&"), "or" => Tok::Sym("||"), "not" => Tok::Sym("!"), _ => Tok::Id(word) }, line));
                continue;
            }
            let Some(s) = SYMS.iter().find(|s| rest.starts_with(**s)) else { return fault(line, format!("I do not know the sign {c}")) };
            rest = &rest[s.len()..];
            match *s {
                "(" | "[" => depth += 1,
                ")" | "]" => depth -= 1,
                _ => {}
            }
            out.push((if *s == ";" { Tok::Line } else if *s == "\u{2212}" { Tok::Sym("-") } else { Tok::Sym(s) }, line));
        }
        // A line goes on inside brackets, and after a sign that needs something behind it.
        let open = depth > 0 || matches!(out.last(), Some((Tok::Sym(s), _)) if !matches!(*s, ")" | "}" | "]" | "{"));
        if !open && !matches!(out.last(), None | Some((Tok::Line, _))) {
            out.push((Tok::Line, line));
        }
    }
    let end = source.lines().count().max(1);
    out.push((Tok::Line, end));
    out.push((Tok::End, end));
    Ok(out)
}

struct Reader {
    toks: Vec<(Tok, usize)>,
    at: usize,
    built_in: bool,
    /// How many brackets and blocks are open.
    deep: usize,
}

pub const OUTS: [&str; 8] = ["color", "rough", "metal", "height", "normal", "glow", "alpha", "surface"];

pub fn parse(source: &str, built_in: bool) -> Res<Program> {
    let mut r = Reader { toks: scan(source)?, at: 0, built_in, deep: 0 };
    let mut p = Program::default();
    let mut said = std::collections::HashSet::new();
    loop {
        r.skip_lines();
        if *r.peek() == Tok::End {
            break;
        }
        let from = r.at;
        if !r.header(&mut p)? {
            let s = r.statement()?;
            p.body.push(s);
            said.extend(r.toks[from..r.at].iter().filter_map(|t| if let Tok::Id(s) = &t.0 { Some(s.clone()) } else { None }));
        }
    }
    p.idle = p.controls.iter().map(|c| c.0.clone()).filter(|c| !said.contains(c)).collect();
    let mut names: Vec<&String> = p.controls.iter().map(|c| &c.0).collect();
    names.sort();
    if let Some(w) = names.windows(2).find(|w| w[0] == w[1]) {
        return fault(p.controls.iter().rfind(|c| &c.0 == w[0]).unwrap().3, format!("there are two controls called {}", w[0]));
    }
    Ok(p)
}

fn say(t: &Tok) -> String {
    match t {
        Tok::Num(x) => x.to_string(),
        Tok::Hex(x) | Tok::Id(x) => x.clone(),
        Tok::Str(x) => format!("\"{x}\""),
        Tok::Sym(x) => x.to_string(),
        Tok::Line => "the end of the line".into(),
        Tok::End => "the end of the file".into(),
    }
}

impl Reader {
    fn peek(&self) -> &Tok { &self.toks[self.at].0 }
    fn ahead(&self, k: usize) -> &Tok { &self.toks[(self.at + k).min(self.toks.len() - 1)].0 }
    fn line(&self) -> usize { self.toks[self.at].1 }
    fn next(&mut self) -> Tok {
        let t = self.toks[self.at].0.clone();
        self.at = (self.at + 1).min(self.toks.len() - 1);
        t
    }
    fn is(&self, s: &str) -> bool { matches!(self.peek(), Tok::Sym(x) if *x == s) }
    fn take(&mut self, s: &str) -> bool {
        let yes = self.is(s);
        if yes { self.next(); }
        yes
    }
    fn need(&mut self, s: &str, why: &str) -> Res<()> {
        let line = self.line();
        if self.take(s) { Ok(()) } else { fault(line, format!("expected {s} {why}, found {}", say(self.peek()))) }
    }
    fn skip_lines(&mut self) { while *self.peek() == Tok::Line { self.next(); } }
    fn name(&mut self, what: &str) -> Res<String> {
        let line = self.line();
        match self.next() {
            Tok::Id(s) => Ok(s),
            t => fault(line, format!("expected {what}, found {}", say(&t))),
        }
    }
    fn end(&mut self) -> Res<()> {
        let line = self.line();
        if self.is("}") { return Ok(()) }
        match self.next() {
            Tok::Line | Tok::End => Ok(()),
            t => fault(line, format!("did not expect {} here", say(&t))),
        }
    }
    fn number(&mut self, what: &str) -> Res<f64> {
        let (line, minus) = (self.line(), self.take("-"));
        match self.next() {
            Tok::Num(x) => Ok(if minus { -x } else { x }),
            t => fault(line, format!("expected {what}, found {}", say(&t))),
        }
    }
    fn text(&mut self, what: &str) -> Res<String> {
        let line = self.line();
        match self.next() {
            Tok::Str(s) => Ok(s),
            t => fault(line, format!("expected {what} in \"quotes\", found {}", say(&t))),
        }
    }

    /// `about`, `group`, `on`, controls and looks.
    fn header(&mut self, p: &mut Program) -> Res<bool> {
        let line = self.line();
        let Tok::Id(word) = self.peek().clone() else { return Ok(false) };
        match (word.as_str(), self.ahead(1)) {
            ("about", Tok::Str(_)) => { self.next(); p.about = self.text("a description")?; }
            ("group", Tok::Str(_)) => { self.next(); p.group = self.text("a group name")?; }
            ("on", Tok::Str(_)) => { self.next(); p.on = self.text("a material")?; }
            ("look", Tok::Str(_)) => {
                self.next();
                let name = self.text("a name")?;
                self.need(":", "after the name of the look")?;
                let mut set = vec![];
                loop {
                    let key = self.name("a control")?;
                    self.need("=", "and a value")?;
                    let l = self.line();
                    let value = match self.next() {
                        Tok::Num(x) => x.to_string(),
                        Tok::Hex(s) | Tok::Id(s) | Tok::Str(s) => s,
                        t => return fault(l, format!("expected a value for {key}, found {}", say(&t))),
                    };
                    set.push((key, value));
                    if !self.take(",") { break }
                }
                p.looks.push((name, set, line));
            }
            ("dial" | "count" | "color" | "choice" | "picture", Tok::Id(_)) => {
                self.next();
                let name = self.name("a name")?;
                let control = if word == "picture" { Control::Picture } else {
                    self.need("=", "and a default")?;
                    match word.as_str() {
                        "dial" => {
                            let default = self.number("a number from 0 to 1")?;
                            if !(0.0..=1.0).contains(&default) { return fault(line, format!("a dial goes from 0 to 1, but {name} starts at {default}. Scale it in your code, or use count")) }
                            Control::Dial { default }
                        }
                        "count" => {
                            let default = self.number("a whole number")?;
                            if !matches!(self.next(), Tok::Id(s) if s == "in") { return fault(line, format!("a count needs its range: count {name} = {default} in 1..20 \"...\"")) }
                            let lo = self.number("the lowest value")?;
                            self.need("..", "between the lowest and highest value")?;
                            let hi = self.number("the highest value")?;
                            let step = if matches!(self.peek(), Tok::Id(s) if s == "step") { self.next(); self.number("a step")? } else { 1.0 };
                            if [default, lo, hi, step].iter().any(|x| x.fract() != 0.0 || x.abs() > 1e6) || step < 1.0 || lo > default || default > hi {
                                return fault(line, format!("the count {name} needs whole numbers, with its default between the lowest and highest"));
                            }
                            Control::Count { default: default as i64, lo: lo as i64, hi: hi as i64, step: step as i64 }
                        }
                        "color" => match self.next() {
                            Tok::Hex(default) => Control::Color { default },
                            t => return fault(line, format!("expected a colour like #8a5a33, found {}", say(&t))),
                        },
                        _ => {
                            let mut options = vec![];
                            loop {
                                options.push(match self.next() { Tok::Id(s) | Tok::Str(s) => s, t => return fault(line, format!("expected a choice, found {}", say(&t))) });
                                if !self.take("|") { break }
                            }
                            if options.len() < 2 { return fault(line, format!("a choice needs at least two options: choice {name} = plain | striped \"...\"")) }
                            Control::Choice { options }
                        }
                    }
                };
                let about = if let Tok::Str(s) = self.peek().clone() { self.next(); s } else { return fault(line, format!("say in \"quotes\" what the control {name} does")) };
                p.controls.push((name, control, about, line));
            }
            _ => return Ok(false),
        }
        self.end()?;
        Ok(true)
    }

    fn block(&mut self) -> Res<Vec<Stmt>> {
        let from = self.line();
        self.need("{", "to open the block")?;
        self.enter()?;
        let mut out = vec![];
        loop {
            self.skip_lines();
            if self.take("}") { self.deep -= 1; return Ok(out) }
            if *self.peek() == Tok::End { return fault(from, "this { is never closed") }
            out.push(self.statement()?);
        }
    }

    fn statement(&mut self) -> Res<Stmt> {
        let line = self.line();
        let word = if let Tok::Id(s) = self.peek() { s.clone() } else { return fault(line, format!("did not expect {} at the start of a line", say(self.peek()))) };
        let next_is_name = matches!(self.ahead(1), Tok::Id(_));
        let kind = match word.as_str() {
            "if" => {
                let mut arms = vec![];
                let mut other = vec![];
                loop {
                    self.next();
                    let test = self.expr()?;
                    arms.push((test, self.block()?));
                    let back = self.at;
                    self.skip_lines();
                    if !matches!(self.peek(), Tok::Id(s) if s == "else") { self.at = back; break }
                    self.next();
                    if !matches!(self.peek(), Tok::Id(s) if s == "if") { other = self.block()?; break }
                }
                Do::If(arms, other)
            }
            "for" => {
                self.next();
                let name = self.name("a name to count with")?;
                if !matches!(self.next(), Tok::Id(s) if s == "in") { return fault(line, "write a loop like: for i in 0..4 { ... }") }
                let from = self.expr()?;
                self.need("..", "between the first and last number, as in 0..4")?;
                let to = self.expr()?;
                Do::For(name, from, to, self.block()?)
            }
            "fn" if next_is_name => {
                self.next();
                let name = self.name("a name")?;
                self.need("(", "after the function's name")?;
                let mut params = vec![];
                while !self.take(")") {
                    let p = self.name("a parameter")?;
                    let default = if self.take("=") { Some(self.expr()?) } else { None };
                    params.push((p, default));
                    if !self.is(")") { self.need(",", "between parameters")? }
                }
                let body = if self.take("=") {
                    let at = self.line();
                    let e = self.expr()?;
                    vec![Stmt { line: at, kind: Do::Return(vec![e]) }]
                } else { self.block()? };
                Do::Fn(Arc::new(Func { name, params, body, built_in: self.built_in }))
            }
            "return" => {
                self.next();
                let mut all = vec![self.expr()?];
                while self.take(",") { all.push(self.expr()?) }
                Do::Return(all)
            }
            "out" if next_is_name => {
                self.next();
                let name = self.name("a map")?;
                let name = match name.as_str() { "roughness" => "rough".into(), "metallic" => "metal".into(), "colour" => "color".into(), "emission" | "emissive" => "glow".into(), "opacity" => "alpha".into(), _ => name };
                if !OUTS.contains(&name.as_str()) { return fault(line, format!("there is no map called {name}. The maps are: {}", OUTS.join(", "))) }
                self.need("=", "and what the map shows")?;
                Do::Out(name, self.expr()?)
            }
            "scatter" if next_is_name => {
                self.next();
                let name = self.name("a name for the pile")?;
                self.need("(", "and how many, as in scatter leaves (40) { ... }")?;
                let args = self.args()?;
                Do::Scatter(name, args, self.block()?)
            }
            "else" => return fault(line, "this else has no if before it"),
            _ => {
                let mut names = vec![self.name("a name")?];
                while self.take(",") { names.push(self.name("a name")?) }
                let op = match self.next() {
                    Tok::Sym("=") => None,
                    Tok::Sym("+=") => Some(Bin::Add),
                    Tok::Sym("-=") => Some(Bin::Sub),
                    Tok::Sym("*=") => Some(Bin::Mul),
                    Tok::Sym("/=") => Some(Bin::Div),
                    Tok::Sym("(") => return fault(line, format!("the result of {}(...) is not used. Write: name = {}(...)", names[0], names[0])),
                    t => return fault(line, format!("expected = after {}, found {}", names.join(", "), say(&t))),
                };
                if op.is_some() && names.len() > 1 { return fault(line, "only one name can stand before += -= *= /=") }
                Do::Let(names, op, self.expr()?)
            }
        };
        self.end()?;
        Ok(Stmt { line, kind })
    }

    fn args(&mut self) -> Res<Vec<(Option<String>, Expr)>> {
        let mut out: Vec<(Option<String>, Expr)> = vec![];
        while !self.take(")") {
            let name = match (self.peek(), self.ahead(1)) {
                (Tok::Id(s), Tok::Sym("=")) => Some(s.clone()),
                _ => None,
            };
            if name.is_some() { self.next(); self.next(); }
            else if out.iter().any(|a| a.0.is_some()) { return fault(self.line(), "values without a name must come before named ones") }
            out.push((name, self.expr()?));
            if !self.is(")") { self.need(",", "or ) after a value")? }
        }
        Ok(out)
    }

    /// One level further in. Without a limit, a silly text could crash the program.
    fn enter(&mut self) -> Res<()> {
        self.deep += 1;
        if self.deep > 60 { fault(self.line(), "brackets, blocks or signs are nested too deeply. Use names for parts of it") } else { Ok(()) }
    }

    fn expr(&mut self) -> Res<Expr> {
        let line = self.line();
        self.enter()?;
        let test = self.binary(0)?;
        if !self.take("?") { self.deep -= 1; return Ok(test) }
        let a = self.expr()?;
        self.need(":", "between the two choices of ?")?;
        let b = self.expr()?;
        self.deep -= 1;
        Ok(Expr { line, kind: Kind::Cond(Box::new(test), Box::new(a), Box::new(b)) })
    }

    fn binary(&mut self, level: usize) -> Res<Expr> {
        const LEVELS: [&[(&str, Bin)]; 5] = [
            &[("||", Bin::Or)],
            &[("&&", Bin::And)],
            &[("<=", Bin::Le), (">=", Bin::Ge), ("==", Bin::Eq), ("!=", Bin::Ne), ("<", Bin::Lt), (">", Bin::Gt)],
            &[("+", Bin::Add), ("-", Bin::Sub)],
            &[("*", Bin::Mul), ("/", Bin::Div), ("%", Bin::Mod)],
        ];
        if level == LEVELS.len() { return self.unary() }
        let mut a = self.binary(level + 1)?;
        let mut long = 0;
        loop {
            let line = self.line();
            long += 1;
            if long > 300 { return fault(line, "this is too long. Split it into several lines with names") }
            let Some((_, op)) = LEVELS[level].iter().find(|(s, _)| self.is(s)) else { return Ok(a) };
            self.next();
            let b = self.binary(level + 1)?;
            a = Expr { line, kind: Kind::Bin(*op, Box::new(a), Box::new(b)) };
        }
    }

    fn unary(&mut self) -> Res<Expr> {
        let line = self.line();
        self.enter()?;
        let e = self.signed(line);
        self.deep -= 1;
        e
    }

    fn signed(&mut self, line: usize) -> Res<Expr> {
        if self.take("-") { return Ok(Expr { line, kind: Kind::Neg(Box::new(self.unary()?)) }) }
        if self.take("+") { return self.unary() }
        if self.take("!") { return Ok(Expr { line, kind: Kind::Not(Box::new(self.unary()?)) }) }
        let base = self.postfix()?;
        if self.take("^") {
            let power = self.unary()?;
            return Ok(Expr { line, kind: Kind::Bin(Bin::Pow, Box::new(base), Box::new(power)) });
        }
        Ok(base)
    }

    fn postfix(&mut self) -> Res<Expr> {
        let line = self.line();
        let mut e = Expr { line, kind: match self.next() {
            Tok::Num(x) => Kind::Num(x),
            Tok::Hex(s) => Kind::Color(hex(&s).unwrap()),
            Tok::Str(s) => Kind::Str(s),
            Tok::Id(s) => if self.take("(") { Kind::Call(s, self.args()?) } else { Kind::Var(s) },
            Tok::Sym("(") => { let inner = self.expr()?; self.need(")", "to close the bracket")?; inner.kind }
            t => return fault(line, format!("expected a value, found {}", say(&t))),
        } };
        while self.take(".") {
            let part = self.name("a part, like .x or .edge")?;
            e = Expr { line, kind: Kind::Member(Box::new(e), part) };
        }
        Ok(e)
    }
}

/// The closest known word, for "did you mean".
pub fn closest<'a>(word: &str, known: impl IntoIterator<Item = &'a str>) -> String {
    let far = |a: &str, b: &str| {
        let b: Vec<char> = b.chars().collect();
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, x) in a.chars().enumerate() {
            let mut left = row[0];
            row[0] = i + 1;
            for j in 0..b.len() {
                let new = (left + (x != b[j]) as usize).min(row[j] + 1).min(row[j + 1] + 1);
                left = std::mem::replace(&mut row[j + 1], new);
            }
        }
        row[b.len()]
    };
    known.into_iter().map(|k| (far(word, k), k)).min().filter(|(d, _)| *d <= 1 + word.len() / 4)
        .map(|(_, k)| format!(" Did you mean {k}?")).unwrap_or_default()
}
