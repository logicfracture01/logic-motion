//! A small, dependency-free JavaScript-expression subset used by layer
//! expressions. Supports the documented API: `t`, `lt`, `value`, math helpers,
//! ternaries, arrays, member access, `compLayer()`, `thisComp.layer()` and
//! `marker.*`.

use std::collections::HashMap;

use crate::easing::{easing_for, noise_1d, random_seeded};
use crate::json::Json;
use crate::path::get_path;
use crate::util::{clamp, round, LogicError, Result};

#[derive(Clone, Debug)]
enum Expr {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Ident(String),
    Array(Vec<Expr>),
    Object(Vec<(String, Expr)>),
    Unary(String, Box<Expr>),
    Binary(String, Box<Expr>, Box<Expr>),
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    Member(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
}

#[derive(Clone, Debug)]
pub enum Val {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Val>),
    Obj(Vec<(String, Val)>),
    Callable(Callable),
}

#[derive(Clone, Debug)]
pub enum Callable {
    Builtin(&'static str),
    CompLayer(Box<Val>),
    MarkerNearest(Box<Val>, Box<Val>),
    MarkerBefore(Box<Val>, Box<Val>),
    MarkerAfter(Box<Val>, Box<Val>),
    MarkerAt(Box<Val>, Box<Val>),
    MarkerNamed(Box<Val>),
}

impl Val {
    pub fn from_json(j: &Json) -> Val {
        match j {
            Json::Null => Val::Null,
            Json::Bool(b) => Val::Bool(*b),
            Json::Int(i) => Val::Num(*i as f64),
            Json::Num(n) => Val::Num(*n),
            Json::Str(s) => Val::Str(s.clone()),
            Json::Arr(a) => Val::Arr(a.iter().map(Val::from_json).collect()),
            Json::Obj(o) => Val::Obj(o.iter().map(|(k, v)| (k.clone(), Val::from_json(v))).collect()),
        }
    }

    pub fn to_json(&self) -> Json {
        match self {
            Val::Null => Json::Null,
            Val::Bool(b) => Json::Bool(*b),
            Val::Num(n) => Json::num(*n),
            Val::Str(s) => Json::str(s.clone()),
            Val::Arr(a) => Json::Arr(a.iter().map(Val::to_json).collect()),
            Val::Obj(o) => Json::Obj(o.iter().map(|(k, v)| (k.clone(), v.to_json())).collect()),
            Val::Callable(_) => Json::Null,
        }
    }

    fn truthy(&self) -> bool {
        match self {
            Val::Null => false,
            Val::Bool(b) => *b,
            Val::Num(n) => *n != 0.0 && !n.is_nan(),
            Val::Str(s) => !s.is_empty(),
            Val::Arr(_) | Val::Obj(_) | Val::Callable(_) => true,
        }
    }

    fn number(&self) -> Option<f64> {
        match self {
            Val::Num(n) => Some(*n),
            Val::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            Val::Str(s) => s.trim().parse().ok(),
            _ => None,
        }
    }

    fn text(&self) -> String {
        match self {
            Val::Null => "null".into(),
            Val::Bool(b) => b.to_string(),
            Val::Num(n) => crate::util::round(*n).to_string(),
            Val::Str(s) => s.clone(),
            Val::Arr(a) => a.iter().map(Val::text).collect::<Vec<_>>().join(","),
            Val::Obj(_) => "[object Object]".into(),
            Val::Callable(_) => "function".into(),
        }
    }
}

fn eq(a: &Val, b: &Val) -> bool {
    match (a, b) {
        (Val::Null, Val::Null) => true,
        (Val::Bool(x), Val::Bool(y)) => x == y,
        (Val::Num(x), Val::Num(y)) => x == y,
        (Val::Str(x), Val::Str(y)) => x == y,
        (Val::Arr(x), Val::Arr(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| eq(a, b)),
        (Val::Obj(x), Val::Obj(y)) => {
            x.len() == y.len()
                && x.iter().all(|(k, v)| {
                    y.iter().find(|(k2, _)| k2 == k).map(|(_, v2)| eq(v, v2)).unwrap_or(false)
                })
        }
        (Val::Null, Val::Num(n)) | (Val::Num(n), Val::Null) => *n == 0.0,
        (Val::Num(x), Val::Str(y)) | (Val::Str(y), Val::Num(x)) => y.trim().parse::<f64>().ok() == Some(*x),
        _ => false,
    }
}

/* ------------------------------- lexer ------------------------------- */

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Ident(String),
    Punct(String),
    Eof,
}

fn lex(src: &str) -> Result<Vec<Tok>> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i] as char;
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && i + 1 < b.len() && b[i + 1] == b'/' {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && i + 1 < b.len() && (b[i + 1] as char).is_ascii_digit()) {
            let start = i;
            while i < b.len() && ((b[i] as char).is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
                i += 1;
                if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
                    i += 1;
                }
                while i < b.len() && (b[i] as char).is_ascii_digit() {
                    i += 1;
                }
            }
            let text = &src[start..i];
            out.push(Tok::Num(text.parse().map_err(|_| {
                LogicError::invalid(format!("expression syntax error: bad number {text}"))
            })?));
            continue;
        }
        if c == '"' || c == '\'' {
            let quote = c;
            i += 1;
            let start = i;
            let mut s = String::new();
            while i < b.len() && b[i] as char != quote {
                if b[i] == b'\\' && i + 1 < b.len() {
                    i += 1;
                    match b[i] as char {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        other => s.push(other),
                    }
                    i += 1;
                } else {
                    let ch = src[i..].chars().next().unwrap();
                    s.push(ch);
                    i += ch.len_utf8();
                }
            }
            if i >= b.len() {
                return Err(LogicError::invalid("expression syntax error: unterminated string"));
            }
            let _ = start;
            i += 1;
            out.push(Tok::Str(s));
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' || c == '$' {
            let start = i;
            while i < b.len()
                && ((b[i] as char).is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'$')
            {
                i += 1;
            }
            out.push(Tok::Ident(src[start..i].to_string()));
            continue;
        }
        let three = if i + 3 <= b.len() { &src[i..i + 3] } else { "" };
        if three == "===" || three == "!==" {
            out.push(Tok::Punct(three.to_string()));
            i += 3;
            continue;
        }
        let two = if i + 2 <= b.len() { &src[i..i + 2] } else { "" };
        if ["==", "!=", "<=", ">=", "&&", "||", "**"].contains(&two) {
            out.push(Tok::Punct(two.to_string()));
            i += 2;
            continue;
        }
        if "+-*/%()[],.!?:<>{}".contains(c) {
            out.push(Tok::Punct(c.to_string()));
            i += 1;
            continue;
        }
        return Err(LogicError::invalid(format!(
            "expression syntax error: unexpected character '{c}'"
        )));
    }
    out.push(Tok::Eof);
    Ok(out)
}

/* ------------------------------- parser ------------------------------- */

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos]
    }
    fn next(&mut self) -> Tok {
        let t = self.toks[self.pos].clone();
        self.pos += 1;
        t
    }
    fn eat(&mut self, p: &str) -> bool {
        if matches!(self.peek(), Tok::Punct(x) if x == p) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, p: &str) -> Result<()> {
        if self.eat(p) {
            Ok(())
        } else {
            Err(LogicError::invalid(format!(
                "expression syntax error: expected '{p}'"
            )))
        }
    }

    fn parse(&mut self) -> Result<Expr> {
        let e = self.expr(0)?;
        if !matches!(self.peek(), Tok::Eof) {
            return Err(LogicError::invalid("expression syntax error: trailing input"));
        }
        Ok(e)
    }

    fn expr(&mut self, min_bp: u8) -> Result<Expr> {
        let mut lhs = self.prefix()?;
        loop {
            let (op, bp) = match self.peek() {
                Tok::Punct(p) => match p.as_str() {
                    "||" => (p.clone(), 1),
                    "&&" => (p.clone(), 2),
                    "==" | "!=" | "===" | "!==" => (p.clone(), 3),
                    "<" | ">" | "<=" | ">=" => (p.clone(), 4),
                    "+" | "-" => (p.clone(), 5),
                    "*" | "/" | "%" => (p.clone(), 6),
                    "**" => (p.clone(), 7),
                    "?" => (p.clone(), 0),
                    _ => break,
                },
                _ => break,
            };
            if bp == 0 {
                if min_bp > 0 {
                    break;
                }
                self.next();
                let then = self.expr(0)?;
                self.expect(":")?;
                let other = self.expr(0)?;
                lhs = Expr::Ternary(Box::new(lhs), Box::new(then), Box::new(other));
                continue;
            }
            if bp < min_bp {
                break;
            }
            self.next();
            let rhs = self.expr(if op == "**" { bp } else { bp + 1 })?;
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn prefix(&mut self) -> Result<Expr> {
        let mut e = match self.next() {
            Tok::Num(n) => Expr::Num(n),
            Tok::Str(s) => Expr::Str(s),
            Tok::Ident(name) => match name.as_str() {
                "true" => Expr::Bool(true),
                "false" => Expr::Bool(false),
                "null" | "undefined" => Expr::Null,
                _ => Expr::Ident(name),
            },
            Tok::Punct(p) if p == "(" => {
                let e = self.expr(0)?;
                self.expect(")")?;
                e
            }
            Tok::Punct(p) if p == "[" => {
                let mut items = Vec::new();
                if !self.eat("]") {
                    loop {
                        items.push(self.expr(0)?);
                        if !self.eat(",") {
                            break;
                        }
                    }
                    self.expect("]")?;
                }
                Expr::Array(items)
            }
            Tok::Punct(p) if p == "{" => {
                let mut items = Vec::new();
                if !self.eat("}") {
                    loop {
                        let key = match self.next() {
                            Tok::Ident(k) => k,
                            Tok::Str(k) => k,
                            _ => {
                                return Err(LogicError::invalid(
                                    "expression syntax error: bad object key",
                                ))
                            }
                        };
                        self.expect(":")?;
                        items.push((key, self.expr(0)?));
                        if !self.eat(",") {
                            break;
                        }
                    }
                    self.expect("}")?;
                }
                Expr::Object(items)
            }
            Tok::Punct(p) if p == "-" || p == "+" || p == "!" => {
                Expr::Unary(p, Box::new(self.expr(8)?))
            }
            other => {
                return Err(LogicError::invalid(format!(
                    "expression syntax error: unexpected {:?}",
                    other
                )))
            }
        };
        loop {
            match self.peek().clone() {
                Tok::Punct(p) if p == "." => {
                    self.next();
                    let name = match self.next() {
                        Tok::Ident(n) => n,
                        other => {
                            return Err(LogicError::invalid(format!(
                                "expression syntax error: expected property after '.', got {:?}",
                                other
                            )))
                        }
                    };
                    e = Expr::Member(Box::new(e), name);
                }
                Tok::Punct(p) if p == "[" => {
                    self.next();
                    let idx = self.expr(0)?;
                    self.expect("]")?;
                    e = Expr::Index(Box::new(e), Box::new(idx));
                }
                Tok::Punct(p) if p == "(" => {
                    self.next();
                    let mut args = Vec::new();
                    if !self.eat(")") {
                        loop {
                            args.push(self.expr(0)?);
                            if !self.eat(",") {
                                break;
                            }
                        }
                        self.expect(")")?;
                    }
                    e = Expr::Call(Box::new(e), args);
                }
                _ => break,
            }
        }
        Ok(e)
    }
}

/* ------------------------------ evaluator ------------------------------ */

pub struct Scope<'a> {
    pub t: f64,
    pub lt: f64,
    pub comp: &'a Json,
    pub layer: &'a Json,
    pub value: Val,
    pub vars: HashMap<String, Val>,
}

impl<'a> Scope<'a> {
    fn lookup_layer(&self, r: &Val) -> Val {
        let key = r.text();
        let key = key.strip_prefix('#').unwrap_or(&key);
        let layers = match self.comp.get("layers").and_then(Json::as_arr) {
            Some(l) => l,
            None => return Val::Null,
        };
        if let Some(l) = layers
            .iter()
            .find(|l| l.get("id").and_then(Json::as_str) == Some(key))
        {
            return Val::from_json(l);
        }
        if let Some(l) = layers.iter().find(|l| {
            l.get("name")
                .and_then(Json::as_str)
                .map(|n| n.eq_ignore_ascii_case(key))
                .unwrap_or(false)
        }) {
            return Val::from_json(l);
        }
        if let Ok(idx) = key.parse::<usize>() {
            if idx >= 1 && idx <= layers.len() {
                return Val::from_json(&layers[idx - 1]);
            }
        }
        Val::Null
    }
}

fn marker_list(layer: &Json, comp: &Json) -> Vec<Json> {
    let own = layer
        .get("markers")
        .and_then(Json::as_arr)
        .filter(|m| !m.is_empty());
    own.or_else(|| comp.get("markers").and_then(Json::as_arr))
        .cloned()
        .unwrap_or_default()
}

fn marker_api(list: &[Json]) -> Val {
    let mut sorted: Vec<Json> = list.to_vec();
    sorted.sort_by(|a, b| {
        a.get("time")
            .and_then(Json::as_f64)
            .unwrap_or(0.0)
            .partial_cmp(&b.get("time").and_then(Json::as_f64).unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let list_val = Box::new(Val::Arr(sorted.iter().map(Val::from_json).collect()));
    let mut obj = Vec::new();
    obj.push(("list".into(), (*list_val).clone()));
    obj.push((
        "nearest".into(),
        Val::Callable(Callable::MarkerNearest(list_val.clone(), Box::new(Val::Null))),
    ));
    obj.push((
        "before".into(),
        Val::Callable(Callable::MarkerBefore(list_val.clone(), Box::new(Val::Null))),
    ));
    obj.push((
        "after".into(),
        Val::Callable(Callable::MarkerAfter(list_val.clone(), Box::new(Val::Null))),
    ));
    obj.push((
        "at".into(),
        Val::Callable(Callable::MarkerAt(list_val.clone(), Box::new(Val::Null))),
    ));
    obj.push((
        "named".into(),
        Val::Callable(Callable::MarkerNamed(list_val)),
    ));
    Val::Obj(obj)
}

fn comp_object(comp: &Json) -> Val {
    let mut obj = vec![(
        "layer".to_string(),
        Val::Callable(Callable::CompLayer(Box::new(Val::from_json(comp)))),
    )];
    for key in ["width", "height", "fps", "duration", "name", "id"] {
        if let Some(v) = comp.get(key) {
            obj.push((key.to_string(), Val::from_json(v)));
        }
    }
    Val::Obj(obj)
}

fn math_object() -> Val {
    let fns = [
        "sin", "cos", "tan", "abs", "floor", "ceil", "round", "min", "max", "pow", "sqrt",
        "atan2", "exp", "log",
    ];
    let mut obj = Vec::new();
    for f in fns {
        obj.push((f.to_string(), Val::Callable(Callable::Builtin(f))));
    }
    obj.push(("PI".into(), Val::Num(std::f64::consts::PI)));
    obj.push(("E".into(), Val::Num(std::f64::consts::E)));
    Val::Obj(obj)
}

/// Parse an expression without evaluating it (validation).
pub fn check(src: &str) -> Result<()> {
    let src = src.trim();
    if src.is_empty() {
        return Err(LogicError::invalid("expression is empty"));
    }
    let toks = lex(src)?;
    Parser { toks, pos: 0 }.parse().map(|_| ())
}

pub fn evaluate(expr: &str, scope: &mut Scope) -> Result<Val> {
    let src = expr.trim();
    if src.is_empty() {
        return Err(LogicError::invalid("expression is empty"));
    }
    let toks = lex(src)?;
    let ast = Parser { toks, pos: 0 }.parse()?;
    let mut ev = Eval { scope };
    ev.eval(&ast)
}

struct Eval<'a, 'b> {
    scope: &'a mut Scope<'b>,
}

impl<'a, 'b> Eval<'a, 'b> {
    fn eval(&mut self, e: &Expr) -> Result<Val> {
        match e {
            Expr::Null => Ok(Val::Null),
            Expr::Bool(b) => Ok(Val::Bool(*b)),
            Expr::Num(n) => Ok(Val::Num(*n)),
            Expr::Str(s) => Ok(Val::Str(s.clone())),
            Expr::Array(items) => {
                let mut out = Vec::new();
                for i in items {
                    out.push(self.eval(i)?);
                }
                Ok(Val::Arr(out))
            }
            Expr::Object(items) => {
                let mut out = Vec::new();
                for (k, v) in items {
                    out.push((k.clone(), self.eval(v)?));
                }
                Ok(Val::Obj(out))
            }
            Expr::Ident(name) => self.ident(name),
            Expr::Unary(op, inner) => {
                let v = self.eval(inner)?;
                match op.as_str() {
                    "!" => Ok(Val::Bool(!v.truthy())),
                    "-" => Ok(Val::Num(-v.number().unwrap_or(0.0))),
                    "+" => Ok(Val::Num(v.number().unwrap_or(0.0))),
                    _ => Err(LogicError::invalid("bad unary operator")),
                }
            }
            Expr::Binary(op, a, b) => self.binary(op, a, b),
            Expr::Ternary(c, a, b) => {
                if self.eval(c)?.truthy() {
                    self.eval(a)
                } else {
                    self.eval(b)
                }
            }
            Expr::Member(obj, name) => {
                let v = self.eval(obj)?;
                Ok(member(&v, name))
            }
            Expr::Index(obj, idx) => {
                let v = self.eval(obj)?;
                let i = self.eval(idx)?;
                Ok(index(&v, &i))
            }
            Expr::Call(callee, args) => {
                let c = self.eval(callee)?;
                let mut argv = Vec::new();
                for a in args {
                    argv.push(self.eval(a)?);
                }
                if matches!(c, Val::Null) {
                    if let Expr::Ident(name) = &**callee {
                        return Err(LogicError::invalid(format!("{name} is not defined")));
                    }
                }
                self.call(c, argv)
            }
        }
    }

    fn ident(&mut self, name: &str) -> Result<Val> {
        if let Some(v) = self.scope.vars.get(name) {
            return Ok(v.clone());
        }
        match name {
            "PI" => Ok(Val::Num(std::f64::consts::PI)),
            "TAU" => Ok(Val::Num(std::f64::consts::TAU)),
            "E" => Ok(Val::Num(std::f64::consts::E)),
            "Math" => Ok(math_object()),
            "value" => Ok(self.scope.value.clone()),
            "t" | "time" => Ok(Val::Num(self.scope.t)),
            "lt" => Ok(Val::Num(self.scope.lt)),
            "layer" | "thisLayer" => Ok(Val::from_json(self.scope.layer)),
            "comp" | "thisComp" => Ok(comp_object(self.scope.comp)),
            "marker" => Ok(marker_api(&marker_list(self.scope.layer, self.scope.comp))),
            "markers" => Ok(Val::Arr(
                marker_list(self.scope.layer, self.scope.comp)
                    .iter()
                    .map(Val::from_json)
                    .collect(),
            )),
            name if is_builtin(name) => Ok(Val::Callable(Callable::Builtin(static_name(name)))),
            "undefined" => Ok(Val::Null),
            _ => Ok(Val::Null),
        }
    }

    fn binary(&mut self, op: &str, a: &Expr, b: &Expr) -> Result<Val> {
        if op == "&&" {
            let l = self.eval(a)?;
            return if l.truthy() { self.eval(b) } else { Ok(l) };
        }
        if op == "||" {
            let l = self.eval(a)?;
            return if l.truthy() { Ok(l) } else { self.eval(b) };
        }
        let l = self.eval(a)?;
        let r = self.eval(b)?;
        match op {
            "===" | "==" => Ok(Val::Bool(eq(&l, &r))),
            "!==" | "!=" => Ok(Val::Bool(!eq(&l, &r))),
            "<" | ">" | "<=" | ">=" => {
                let (x, y) = match (&l, &r) {
                    (Val::Str(a), Val::Str(b)) => (a.clone(), b.clone()),
                    _ => (l.text(), r.text()),
                };
                let ord = x.partial_cmp(&y).unwrap_or(std::cmp::Ordering::Equal);
                Ok(Val::Bool(match op {
                    "<" => ord == std::cmp::Ordering::Less,
                    ">" => ord == std::cmp::Ordering::Greater,
                    "<=" => ord != std::cmp::Ordering::Greater,
                    _ => ord != std::cmp::Ordering::Less,
                }))
            }
            "+" => {
                if matches!(l, Val::Str(_)) || matches!(r, Val::Str(_)) {
                    Ok(Val::Str(format!("{}{}", l.text(), r.text())))
                } else {
                    Ok(Val::Num(l.number().unwrap_or(0.0) + r.number().unwrap_or(0.0)))
                }
            }
            "-" => Ok(Val::Num(l.number().unwrap_or(0.0) - r.number().unwrap_or(0.0))),
            "*" => Ok(Val::Num(l.number().unwrap_or(0.0) * r.number().unwrap_or(0.0))),
            "/" => {
                let d = r.number().unwrap_or(0.0);
                Ok(Val::Num(if d == 0.0 { f64::NAN } else { l.number().unwrap_or(0.0) / d }))
            }
            "%" => {
                let d = r.number().unwrap_or(0.0);
                Ok(Val::Num(if d == 0.0 { f64::NAN } else { l.number().unwrap_or(0.0) % d }))
            }
            "**" => Ok(Val::Num(l.number().unwrap_or(0.0).powf(r.number().unwrap_or(0.0)))),
            _ => Err(LogicError::invalid(format!("bad operator {op}"))),
        }
    }

    fn call(&mut self, callee: Val, args: Vec<Val>) -> Result<Val> {
        let name = match &callee {
            Val::Callable(Callable::Builtin(n)) => *n,
            Val::Callable(Callable::CompLayer(_comp)) => return Ok(self.scope.lookup_layer(&args[0])),
            Val::Callable(Callable::MarkerNearest(list, _)) => {
                return Ok(marker_pick(list, &args, MarkerPick::Nearest))
            }
            Val::Callable(Callable::MarkerBefore(list, _)) => {
                return Ok(marker_pick(list, &args, MarkerPick::Before))
            }
            Val::Callable(Callable::MarkerAfter(list, _)) => {
                return Ok(marker_pick(list, &args, MarkerPick::After))
            }
            Val::Callable(Callable::MarkerAt(list, _)) => {
                return Ok(marker_pick(list, &args, MarkerPick::At))
            }
            Val::Callable(Callable::MarkerNamed(list)) => {
                let want = args.first().map(|v| v.text().to_lowercase()).unwrap_or_default();
                if let Val::Arr(items) = &**list {
                    for m in items {
                        if let Val::Obj(o) = m {
                            let name = o
                                .iter()
                                .find(|(k, _)| k == "name")
                                .map(|(_, v)| v.text().to_lowercase())
                                .unwrap_or_default();
                            if name == want {
                                return Ok(m.clone());
                            }
                        }
                    }
                }
                return Ok(Val::Null);
            }
            _ => {
                return Err(LogicError::invalid(
                    "expression tried to call a value that is not a function",
                ))
            }
        };
        let n = |i: usize| args.get(i).and_then(Val::number).unwrap_or(0.0);
        let out = match name {
            "sin" => Val::Num(n(0).sin()),
            "cos" => Val::Num(n(0).cos()),
            "tan" => Val::Num(n(0).tan()),
            "abs" => Val::Num(n(0).abs()),
            "floor" => Val::Num(n(0).floor()),
            "ceil" => Val::Num(n(0).ceil()),
            "round" => Val::Num(n(0).round()),
            "min" => Val::Num(args.iter().map(|v| v.number().unwrap_or(f64::INFINITY)).fold(f64::INFINITY, f64::min)),
            "max" => Val::Num(args.iter().map(|v| v.number().unwrap_or(f64::NEG_INFINITY)).fold(f64::NEG_INFINITY, f64::max)),
            "pow" => Val::Num(n(0).powf(n(1))),
            "sqrt" => Val::Num(n(0).sqrt()),
            "atan2" => Val::Num(n(0).atan2(n(1))),
            "exp" => Val::Num(n(0).exp()),
            "log" => Val::Num(n(0).ln()),
            "deg" => Val::Num(n(0) * 180.0 / std::f64::consts::PI),
            "rad" => Val::Num(n(0) * std::f64::consts::PI / 180.0),
            "lerp" => {
                let a = num_or_arr(&args, 0)?;
                let b = num_or_arr(&args, 1)?;
                let u = n(2);
                lerp_val(&a, &b, u)
            }
            "clamp" => Val::Num(clamp(n(0), n(1), n(2))),
            "smoothstep" => {
                let u = clamp((n(2) - n(0)) / if n(1) - n(0) == 0.0 { 1.0 } else { n(1) - n(0) }, 0.0, 1.0);
                Val::Num(u * u * (3.0 - 2.0 * u))
            }
            "linear" => {
                if n(2) == n(1) {
                    Val::Num(if n(0) < n(1) { n(3) } else { n(4) })
                } else {
                    Val::Num(n(3) + (n(4) - n(3)) * clamp((n(0) - n(1)) / (n(2) - n(1)), 0.0, 1.0))
                }
            }
            "ease" => {
                let style = args.get(5).map(|v| v.text());
                let style_json = style.map(Json::str);
                let easing = easing_for(style_json.as_ref())?;
                let u = clamp((n(0) - n(1)) / if n(2) == n(1) { 1.0 } else { n(2) - n(1) }, 0.0, 1.0);
                Val::Num(n(3) + (n(4) - n(3)) * easing.eval(u))
            }
            "loop" => {
                let d = n(1);
                Val::Num(if d == 0.0 { 0.0 } else { ((n(0) % d) + d) % d })
            }
            "pingpong" => {
                let d = n(1);
                if d == 0.0 {
                    Val::Num(0.0)
                } else {
                    let u = (((n(0) % (d * 2.0)) + d * 2.0) % (d * 2.0)) / d;
                    Val::Num(if u <= 1.0 { u } else { 2.0 - u })
                }
            }
            "wiggle" => {
                let freq = args.get(0).and_then(Val::number).unwrap_or(1.0);
                let amp = args.get(1).and_then(Val::number).unwrap_or(10.0);
                let seed = args.get(2).and_then(Val::number).unwrap_or(1.0) as u32;
                Val::Num(noise_1d(self.scope.lt * freq, seed) * amp)
            }
            "noise" => {
                let seed = args.get(1).and_then(Val::number).unwrap_or(1.0) as u32;
                Val::Num(noise_1d(n(0), seed))
            }
            "random" => {
                let seed = args.get(0).and_then(Val::number).unwrap_or(1.0) as u32;
                let i = args.get(1).and_then(Val::number).unwrap_or(0.0) as i64;
                Val::Num(random_seeded(seed, i))
            }
            "valueAt" => {
                let path = args.first().map(Val::text).unwrap_or_default();
                let time = args.get(1).and_then(Val::number).unwrap_or(self.scope.t);
                if let Some(kfs) = self
                    .scope
                    .layer
                    .get("keyframes")
                    .and_then(|k| k.get(&path))
                    .and_then(Json::as_arr)
                {
                    if !kfs.is_empty() {
                        return crate::anim::sample_keyframes_json(kfs, time).map(|v| Val::from_json(&v));
                    }
                }
                Val::from_json(get_path(self.scope.layer, &path).unwrap_or(&Json::Null))
            }
            "compLayer" | "otherLayer" => {
                self.scope.lookup_layer(args.first().unwrap_or(&Val::Null))
            }
            "seedRandom" => Val::Null,
            _ => return Err(LogicError::invalid(format!("unknown function {name}"))),
        };
        Ok(out)
    }
}

fn is_builtin(name: &str) -> bool {
    matches!(
        name,
        "sin" | "cos" | "tan" | "abs" | "floor" | "ceil" | "round" | "min" | "max" | "pow"
            | "sqrt" | "atan2" | "exp" | "log" | "deg" | "rad" | "lerp" | "clamp"
            | "smoothstep" | "linear" | "ease" | "loop" | "pingpong" | "wiggle" | "noise"
            | "random" | "valueAt" | "compLayer" | "otherLayer" | "seedRandom"
    )
}

fn static_name(name: &str) -> &'static str {
    // The list above is static; map to the same &'static str.
    match name {
        "sin" => "sin",
        "cos" => "cos",
        "tan" => "tan",
        "abs" => "abs",
        "floor" => "floor",
        "ceil" => "ceil",
        "round" => "round",
        "min" => "min",
        "max" => "max",
        "pow" => "pow",
        "sqrt" => "sqrt",
        "atan2" => "atan2",
        "exp" => "exp",
        "log" => "log",
        "deg" => "deg",
        "rad" => "rad",
        "lerp" => "lerp",
        "clamp" => "clamp",
        "smoothstep" => "smoothstep",
        "linear" => "linear",
        "ease" => "ease",
        "loop" => "loop",
        "pingpong" => "pingpong",
        "wiggle" => "wiggle",
        "noise" => "noise",
        "random" => "random",
        "valueAt" => "valueAt",
        "compLayer" => "compLayer",
        "otherLayer" => "otherLayer",
        "seedRandom" => "seedRandom",
        _ => "seedRandom",
    }
}

fn member(v: &Val, name: &str) -> Val {
    match v {
        Val::Obj(o) => o
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
            .unwrap_or(Val::Null),
        Val::Arr(a) => match name {
            "length" => Val::Num(a.len() as f64),
            _ => Val::Null,
        },
        Val::Str(s) => match name {
            "length" => Val::Num(s.chars().count() as f64),
            _ => Val::Null,
        },
        _ => Val::Null,
    }
}

fn index(v: &Val, i: &Val) -> Val {
    match v {
        Val::Arr(a) => {
            let idx = i.number().unwrap_or(-1.0) as i64;
            if idx >= 0 && (idx as usize) < a.len() {
                a[idx as usize].clone()
            } else {
                Val::Null
            }
        }
        Val::Obj(_) => member(v, &i.text()),
        Val::Str(s) => {
            let chars: Vec<char> = s.chars().collect();
            let idx = i.number().unwrap_or(-1.0) as i64;
            if idx >= 0 && (idx as usize) < chars.len() {
                Val::Str(chars[idx as usize].to_string())
            } else {
                Val::Null
            }
        }
        _ => Val::Null,
    }
}

fn num_or_arr(args: &[Val], i: usize) -> Result<Val> {
    args.get(i)
        .cloned()
        .ok_or_else(|| LogicError::invalid("missing argument"))
}

fn lerp_num(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn lerp_val(a: &Val, b: &Val, t: f64) -> Val {
    match (a, b) {
        (Val::Num(x), Val::Num(y)) => Val::Num(lerp_num(*x, *y, t)),
        (Val::Arr(x), Val::Arr(y)) => {
            let n = x.len().max(y.len());
            let mut out = Vec::new();
            for i in 0..n {
                let xx = x.get(i).or_else(|| x.last()).and_then(Val::number).unwrap_or(0.0);
                let yy = y.get(i).or_else(|| y.last()).and_then(Val::number).unwrap_or(0.0);
                out.push(Val::Num(lerp_num(xx, yy, t)));
            }
            Val::Arr(out)
        }
        _ => Val::Num(lerp_num(
            a.number().unwrap_or(0.0),
            b.number().unwrap_or(0.0),
            t,
        )),
    }
}

enum MarkerPick {
    Nearest,
    Before,
    After,
    At,
}

fn marker_pick(list: &Val, args: &[Val], kind: MarkerPick) -> Val {
    let t = args.first().and_then(Val::number).unwrap_or(0.0);
    let items = match list {
        Val::Arr(a) => a,
        _ => return Val::Null,
    };
    let time = |m: &Val| member(m, "time").number().unwrap_or(0.0);
    match kind {
        MarkerPick::Nearest => {
            let mut best: Option<&Val> = None;
            for m in items {
                if best.is_none() || (time(m) - t).abs() < (time(best.unwrap()) - t).abs() {
                    best = Some(m);
                }
            }
            best.cloned().unwrap_or(Val::Null)
        }
        MarkerPick::Before => items
            .iter()
            .rev()
            .find(|m| time(m) <= t)
            .cloned()
            .unwrap_or(Val::Null),
        MarkerPick::After => items
            .iter()
            .find(|m| time(m) >= t)
            .cloned()
            .unwrap_or(Val::Null),
        MarkerPick::At => items
            .iter()
            .find(|m| (time(m) - t).abs() < 1e-6)
            .cloned()
            .unwrap_or(Val::Null),
    }
}

/// Round numeric results like the JS engine (5 decimals).
pub fn round_value(v: &Val) -> Json {
    match v {
        Val::Num(n) => Json::num(if n.is_finite() { round(*n) } else { 0.0 }),
        Val::Arr(a) => Json::Arr(a.iter().map(round_value).collect()),
        other => other.to_json(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer() -> Json {
        let mut l = Json::obj();
        l.set("id", Json::str("l_a"))
            .set("name", Json::str("A"))
            .set("start", Json::num(0.0))
            .set("duration", Json::num(2.0));
        l
    }

    fn comp() -> Json {
        let mut c = Json::obj();
        c.set("layers", Json::Arr(vec![layer()]))
            .set("width", Json::num(100.0));
        c
    }

    fn eval(src: &str) -> Json {
        let layer = layer();
        let comp = comp();
        let mut vars = HashMap::new();
        vars.insert("t".into(), Val::Num(0.5));
        let mut scope = Scope {
            t: 0.5,
            lt: 0.5,
            comp: &comp,
            layer: &layer,
            value: Val::Num(0.0),
            vars,
        };
        round_value(&evaluate(src, &mut scope).unwrap())
    }

    #[test]
    fn arithmetic_and_ternary() {
        assert_eq!(eval("1 + 2 * 3").as_f64(), Some(7.0));
        assert_eq!(eval("t > 0.2 ? [2, 2] : [1, 1]").as_arr().unwrap().len(), 2);
    }

    #[test]
    fn builtins() {
        assert_eq!(eval("clamp(t/0.5, 0, 1)").as_f64(), Some(1.0));
        assert!((eval("sin(0)").as_f64().unwrap()).abs() < 1e-9);
    }

    #[test]
    fn layer_and_comp() {
        assert_eq!(eval("layer.id").as_str(), Some("l_a"));
        assert_eq!(
            eval("compLayer('1').id === layer.id ? [2, 2] : [1, 1]")
                .as_arr()
                .unwrap()[0]
                .as_f64(),
            Some(2.0)
        );
        assert_eq!(eval("thisComp.layer('A').name").as_str(), Some("A"));
    }
}
