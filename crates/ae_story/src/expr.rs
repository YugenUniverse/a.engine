//! Expressions in scripts: `$gold >= 10 and not $angry`.

use serde::{Deserialize, Serialize};

use crate::{Host, Vars};

/// A variable's value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Value {
    /// `true` or `false`.
    Bool(bool),
    /// A number.
    Num(f64),
    /// Text.
    Str(String),
}

impl Value {
    /// True, non-zero, non-empty.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Bool(b) => *b,
            Value::Num(n) => *n != 0.0,
            Value::Str(s) => !s.is_empty(),
        }
    }

    /// As a number (true 1, a string read as one, else 0).
    pub fn num(&self) -> f64 {
        match self {
            Value::Bool(b) => *b as i32 as f64,
            Value::Num(n) => *n,
            Value::Str(s) => s.parse().unwrap_or(0.0),
        }
    }
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Bool(b) => write!(f, "{b}"),
            Value::Num(n) if n.fract() == 0.0 && n.abs() < 1e15 => write!(f, "{}", *n as i64),
            Value::Num(n) => write!(f, "{n}"),
            Value::Str(s) => write!(f, "{s}"),
        }
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl From<f64> for Value {
    fn from(n: f64) -> Self {
        Value::Num(n)
    }
}

impl From<i32> for Value {
    fn from(n: i32) -> Self {
        Value::Num(n as f64)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Str(s.to_string())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::Str(s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

/// A parsed expression.
#[derive(Clone, Debug, PartialEq)]
pub enum Expr {
    /// A value written out.
    Value(Value),
    /// A `$variable`.
    Var(String),
    /// `not` / `!`.
    Not(Box<Expr>),
    /// Minus.
    Neg(Box<Expr>),
    /// Two sides and an operator.
    Bin(Op, Box<Expr>, Box<Expr>),
    /// A function: the game's ([`Host::call`]) or built in
    /// (`visited("Node")`, `visited_count`, `min`, `max`, `floor`, `ceil`,
    /// `round`, `abs`).
    Call(String, Vec<Expr>),
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Var(String),
    Word(String),
    Op(&'static str),
    Open,
    Close,
    Comma,
}

fn tokens(s: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '(' {
            out.push(Tok::Open);
            i += 1;
        } else if ch == ')' {
            out.push(Tok::Close);
            i += 1;
        } else if ch == ',' {
            out.push(Tok::Comma);
            i += 1;
        } else if ch == '"' {
            let end = c[i + 1..].iter().position(|&x| x == '"').ok_or("a string without its closing \"")?;
            out.push(Tok::Str(c[i + 1..i + 1 + end].iter().collect()));
            i += end + 2;
        } else if ch.is_ascii_digit() || (ch == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())) {
            let start = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            let t: String = c[start..i].iter().collect();
            out.push(Tok::Num(t.parse().map_err(|_| format!("not a number: {t}"))?));
        } else if ch == '$' || ch.is_alphabetic() || ch == '_' {
            let start = i;
            i += 1;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            let t: String = c[start..i].iter().collect();
            out.push(if let Some(v) = t.strip_prefix('$') { Tok::Var(v.to_string()) } else { Tok::Word(t) });
        } else {
            let two: String = c[i..(i + 2).min(c.len())].iter().collect();
            let op = ["==", "!=", "<=", ">=", "&&", "||"].into_iter().find(|o| *o == two);
            if let Some(op) = op {
                out.push(Tok::Op(op));
                i += 2;
            } else {
                let op = ["+", "-", "*", "/", "<", ">", "!", "="].into_iter().find(|o| o.starts_with(ch));
                match op {
                    // (A lone `=` compares, as Yarn allows.)
                    Some("=") => out.push(Tok::Op("==")),
                    Some(o) => out.push(Tok::Op(o)),
                    None => return Err(format!("unexpected `{ch}`")),
                }
                i += 1;
            }
        }
    }
    Ok(out)
}

struct Parser {
    t: Vec<Tok>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }

    fn binop(&self) -> Option<(Op, u8)> {
        let op = match self.peek()? {
            Tok::Op(o) => *o,
            Tok::Word(w) => match w.as_str() {
                "and" => "&&",
                "or" => "||",
                "is" | "eq" => "==",
                "neq" => "!=",
                _ => return None,
            },
            _ => return None,
        };
        Some(match op {
            "||" => (Op::Or, 1),
            "&&" => (Op::And, 2),
            "==" => (Op::Eq, 3),
            "!=" => (Op::Ne, 3),
            "<" => (Op::Lt, 4),
            "<=" => (Op::Le, 4),
            ">" => (Op::Gt, 4),
            ">=" => (Op::Ge, 4),
            "+" => (Op::Add, 5),
            "-" => (Op::Sub, 5),
            "*" => (Op::Mul, 6),
            "/" => (Op::Div, 6),
            _ => return None,
        })
    }

    fn expr(&mut self, min: u8) -> Result<Expr, String> {
        let mut lhs = self.unary()?;
        while let Some((op, p)) = self.binop() {
            if p < min {
                break;
            }
            self.i += 1;
            let rhs = self.expr(p + 1)?;
            lhs = Expr::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        let t = self.peek().cloned().ok_or("an expression ended early")?;
        self.i += 1;
        Ok(match t {
            Tok::Num(n) => Expr::Value(Value::Num(n)),
            Tok::Str(s) => Expr::Value(Value::Str(s)),
            Tok::Var(v) => Expr::Var(v),
            Tok::Word(w) if w == "true" => Expr::Value(Value::Bool(true)),
            Tok::Word(w) if w == "false" => Expr::Value(Value::Bool(false)),
            Tok::Word(w) if w == "not" => Expr::Not(Box::new(self.unary()?)),
            Tok::Word(w) if self.peek() == Some(&Tok::Open) => {
                self.i += 1;
                let mut args = Vec::new();
                if self.peek() == Some(&Tok::Close) {
                    self.i += 1;
                } else {
                    loop {
                        args.push(self.expr(0)?);
                        match self.peek() {
                            Some(Tok::Comma) => self.i += 1,
                            Some(Tok::Close) => {
                                self.i += 1;
                                break;
                            }
                            _ => return Err(format!("`{w}(` without its `)`")),
                        }
                    }
                }
                Expr::Call(w, args)
            }
            Tok::Op("!") => Expr::Not(Box::new(self.unary()?)),
            Tok::Op("-") => Expr::Neg(Box::new(self.unary()?)),
            Tok::Open => {
                let e = self.expr(0)?;
                if self.peek() != Some(&Tok::Close) {
                    return Err("a `(` without its `)`".into());
                }
                self.i += 1;
                e
            }
            other => return Err(format!("unexpected {other:?}")),
        })
    }
}

impl Expr {
    /// Parses an expression (`$hp < 3 and has_item("key")`).
    pub fn parse(s: &str) -> Result<Self, String> {
        let mut p = Parser { t: tokens(s)?, i: 0 };
        let e = p.expr(0)?;
        if p.i < p.t.len() {
            return Err(format!("unexpected {:?} in `{s}`", p.t[p.i]));
        }
        Ok(e)
    }

    /// Its value with the variables (and the built-in functions only).
    pub fn eval(&self, vars: &Vars) -> Value {
        let mut v = vars.clone();
        self.eval_in(&mut v)
    }

    /// Its value with the game's variables and functions.
    pub fn eval_in(&self, host: &mut dyn Host) -> Value {
        match self {
            Expr::Value(v) => v.clone(),
            Expr::Var(v) => host.vars().get(v),
            Expr::Not(e) => Value::Bool(!e.eval_in(host).truthy()),
            Expr::Neg(e) => Value::Num(-e.eval_in(host).num()),
            Expr::Call(name, args) => {
                let args: Vec<Value> = args.iter().map(|a| a.eval_in(host)).collect();
                if let Some(v) = host.call(name, &args) {
                    return v;
                }
                let n = |i: usize| args.get(i).map_or(0.0, Value::num);
                let s = |i: usize| args.get(i).map_or(String::new(), |v| v.to_string());
                match name.as_str() {
                    "visited" => Value::Bool(host.vars().visits(&s(0)) > 0),
                    "visited_count" => Value::Num(host.vars().visits(&s(0)) as f64),
                    "min" => Value::Num(n(0).min(n(1))),
                    "max" => Value::Num(n(0).max(n(1))),
                    "floor" => Value::Num(n(0).floor()),
                    "ceil" => Value::Num(n(0).ceil()),
                    "round" => Value::Num(n(0).round()),
                    "abs" => Value::Num(n(0).abs()),
                    _ => {
                        host.unknown(name);
                        Value::Bool(false)
                    }
                }
            }
            Expr::Bin(op, a, b) => {
                let (a, b) = (a.eval_in(host), b.eval_in(host));
                match op {
                    Op::And => Value::Bool(a.truthy() && b.truthy()),
                    Op::Or => Value::Bool(a.truthy() || b.truthy()),
                    Op::Eq => Value::Bool(same(&a, &b)),
                    Op::Ne => Value::Bool(!same(&a, &b)),
                    Op::Lt => Value::Bool(a.num() < b.num()),
                    Op::Le => Value::Bool(a.num() <= b.num()),
                    Op::Gt => Value::Bool(a.num() > b.num()),
                    Op::Ge => Value::Bool(a.num() >= b.num()),
                    Op::Add => match (&a, &b) {
                        (Value::Str(x), _) => Value::Str(format!("{x}{b}")),
                        (_, Value::Str(y)) => Value::Str(format!("{a}{y}")),
                        _ => Value::Num(a.num() + b.num()),
                    },
                    Op::Sub => Value::Num(a.num() - b.num()),
                    Op::Mul => Value::Num(a.num() * b.num()),
                    Op::Div => Value::Num(if b.num() == 0.0 { 0.0 } else { a.num() / b.num() }),
                }
            }
        }
    }
}

/// Equal: strings by text, otherwise by number (an unset variable, false,
/// equals 0 and "" alike).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Str(s), Value::Bool(false)) | (Value::Bool(false), Value::Str(s)) => s.is_empty(),
        (Value::Str(_), _) | (_, Value::Str(_)) => false,
        _ => a.num() == b.num(),
    }
}
