//! a.engine story: conversations written as scripts, and the quests they
//! move along.
//!
//! **Dialogue** ([`Script`], [`Dialogue`]) is written in files much like
//! [Yarn Spinner](https://yarnspinner.dev)'s: nodes, each a title, `---`,
//! its lines and `===`:
//!
//! ```text
//! title: Wren
//! ---
//! <<if $quest == "hunting">>
//!     Wren: It's still out there.
//!     <<stop>>
//! <<endif>>
//! Wren: Evening, {$name}. The lanterns went out.
//! -> What put them out?
//!     Wren: A shade-wolf.
//!     -> I'll drive it off.
//!         <<set $quest = "hunting">>
//!         <<deed hunt>>
//!     -> Not my trouble.
//! -> Goodnight. <<if $met>>
//! <<jump Farewell>>
//! ===
//! ```
//!
//! - `Who: text` is a line (`who` is optional); `{$var}` is replaced by the
//!   variable's value.
//! - `-> text` is a choice; the lines indented under it run when it's
//!   picked; `<<if expr>>` after a choice offers it only when true.
//! - `<<set $v = expr>>`, `<<if expr>>` / `<<elseif expr>>` / `<<else>>` /
//!   `<<endif>>`, `<<jump Node>>`, `<<stop>>`.
//! - Any other `<<command args>>` is handed to the game ([`Step::Command`]).
//! - Expressions: numbers, `"strings"`, `true` / `false`, `$variables`
//!   (unset ones are false, 0 or ""), `+ - * /`, `== != < <= > >=`,
//!   `and or not` (`&& || !`), parentheses, and functions: the game's own
//!   (`has_item("key")`, `hp() < 3`: [`Host::call`]) and built in
//!   (`visited("Node")`, `visited_count("Node")`, `min`, `max`, `floor`,
//!   `ceil`, `round`, `abs`).
//! - `//` starts a comment.
//! - `#line:id` at the end of a line or choice names it for translation
//!   ([`Script::translate`]); other `#tags` are handed on ([`Said::tags`]).
//!
//! [`Conversation`] runs a dialogue the way a game shows it: a line with
//! the choices that follow it, the script's commands handed back as they
//! come (`ae_ui::Speech` draws it).
//!
//! **Quests** ([`Quests`], [`Journal`]): each a title and stages, written as
//!
//! ```text
//! quest: wolf
//! title: The shade-wolf
//! - asked: Wren asked you to drive off the shade-wolf.
//! - slain: The wolf is gone. Tell Wren.
//! - done!: The lanterns are lit again.
//! ```
//!
//! (`!`: the quest is over at that stage.) The journal keeps where each
//! quest stands and the way it got there.

#![warn(missing_docs)]

use std::collections::HashMap;
use std::rc::Rc;

use serde::{Deserialize, Serialize};

mod expr;
pub use expr::{Expr, Value};
mod quest;
pub use quest::{Journal, JournalEntry, Quest, Quests, Stage};

/// What a script runs against: the game's variables, and its functions
/// (`hp()`, `has_item("key")`). `Vars` alone is a host with no functions
/// of its own.
pub trait Host {
    /// The variables (`$name`).
    fn vars(&self) -> &Vars;
    /// The variables, to set.
    fn vars_mut(&mut self) -> &mut Vars;
    /// The game's function `name` (None: not one of the game's; the
    /// built-ins are tried next).
    fn call(&mut self, _name: &str, _args: &[Value]) -> Option<Value> {
        None
    }
    /// A function nobody knows was called (it's false).
    fn unknown(&mut self, name: &str) {
        let _ = name;
    }
}

impl Host for Vars {
    fn vars(&self) -> &Vars {
        self
    }
    fn vars_mut(&mut self) -> &mut Vars {
        self
    }
}

/// A host of the game's variables and a function for its functions:
/// `With(&mut vars, |name, args| ...)`.
pub struct With<'a, F: FnMut(&str, &[Value]) -> Option<Value>>(pub &'a mut Vars, pub F);

impl<F: FnMut(&str, &[Value]) -> Option<Value>> Host for With<'_, F> {
    fn vars(&self) -> &Vars {
        self.0
    }
    fn vars_mut(&mut self) -> &mut Vars {
        self.0
    }
    fn call(&mut self, name: &str, args: &[Value]) -> Option<Value> {
        (self.1)(name, args)
    }
}

/// The story's variables (`$name` in scripts), kept with a save.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vars(pub HashMap<String, Value>);

impl Vars {
    /// A variable's value (an unset one is false).
    pub fn get(&self, name: &str) -> Value {
        self.0.get(name.trim_start_matches('$')).cloned().unwrap_or(Value::Bool(false))
    }

    /// Sets a variable.
    pub fn set(&mut self, name: &str, v: impl Into<Value>) {
        self.0.insert(name.trim_start_matches('$').to_string(), v.into());
    }

    /// How many times a node was entered (kept as `visits:Node`).
    pub fn visits(&self, node: &str) -> u32 {
        match self.0.get(&format!("visits:{node}")) {
            Some(Value::Num(n)) => *n as u32,
            _ => 0,
        }
    }

    fn visit(&mut self, node: &str) {
        let n = self.visits(node) + 1;
        self.0.insert(format!("visits:{node}"), Value::Num(n as f64));
    }

    /// `{$var}` in `text` replaced by the values.
    pub fn fill(&self, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        while let Some(i) = rest.find("{$") {
            out.push_str(&rest[..i]);
            let after = &rest[i + 2..];
            match after.find('}') {
                Some(j) => {
                    out.push_str(&self.get(&after[..j]).to_string());
                    rest = &after[j + 1..];
                }
                None => {
                    out.push_str(&rest[i..]);
                    rest = "";
                }
            }
        }
        out.push_str(rest);
        out
    }
}

// ----- the script ---------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
enum Stmt {
    Line { who: Option<String>, text: String, tags: Vec<String> },
    Choices(Vec<Choice>),
    Set(String, Expr),
    If(Vec<(Option<Expr>, Rc<Vec<Stmt>>)>),
    Jump(String),
    Stop,
    Command(String, Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
struct Choice {
    text: String,
    tags: Vec<String>,
    when: Option<Expr>,
    body: Rc<Vec<Stmt>>,
}

/// Dialogue nodes read from a script ([`Script::parse`]).
#[derive(Clone, Debug, Default)]
pub struct Script {
    nodes: HashMap<String, Rc<Vec<Stmt>>>,
}

/// A script that didn't read, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptError {
    /// The line it is on (1 = the first).
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl std::fmt::Display for ScriptError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ScriptError {}

/// A source line: its number, indent and text (comments and the line's
/// ends trimmed).
#[derive(Clone, Debug)]
struct Src<'a> {
    n: usize,
    indent: usize,
    text: &'a str,
}

fn err<T>(n: usize, message: impl Into<String>) -> Result<T, ScriptError> {
    Err(ScriptError { line: n, message: message.into() })
}

/// `<<inner>>` → inner.
fn command(text: &str) -> Option<&str> {
    text.strip_prefix("<<").and_then(|t| t.strip_suffix(">>")).map(str::trim)
}

/// A trailing `<<if expr>>` split off a choice or line.
fn trailing_if(text: &str) -> (&str, Option<&str>) {
    if let Some(i) = text.rfind("<<if ")
        && text.ends_with(">>")
    {
        return (text[..i].trim_end(), Some(text[i + 5..text.len() - 2].trim()));
    }
    (text, None)
}

/// Trailing `#tags` split off a line.
fn trailing_tags(text: &str) -> (&str, Vec<String>) {
    let mut text = text.trim_end();
    let mut tags = Vec::new();
    while let Some(i) = text.rfind(' ').map(|i| i + 1).or(Some(0))
        && text[i..].starts_with('#')
        && text[i..].len() > 1
    {
        tags.insert(0, text[i + 1..].to_string());
        text = text[..i].trim_end();
        if i == 0 {
            break;
        }
    }
    (text, tags)
}

/// Words, with "quoted strings" kept whole.
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in text.chars() {
        match c {
            '"' => quoted = !quoted,
            ' ' if !quoted => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

impl Script {
    /// Reads a script (any number of nodes).
    pub fn parse(text: &str) -> Result<Self, ScriptError> {
        let mut script = Script::default();
        let lines: Vec<(usize, &str)> = text.lines().enumerate().map(|(i, l)| (i + 1, l)).collect();
        let mut i = 0;
        while i < lines.len() {
            let (n, l) = lines[i];
            let l = strip_comment(l).trim();
            i += 1;
            if l.is_empty() {
                continue;
            }
            let Some(title) = l.strip_prefix("title:") else {
                return err(n, format!("expected `title:`, found `{l}`"));
            };
            let title = title.trim().to_string();
            // Header lines up to `---`.
            loop {
                let Some(&(_, l)) = lines.get(i) else { return err(n, "a node without `---`") };
                i += 1;
                if l.trim() == "---" {
                    break;
                }
            }
            let mut body = Vec::new();
            loop {
                let Some(&(n, l)) = lines.get(i) else { return err(n, format!("node `{title}` without `===`")) };
                i += 1;
                if l.trim() == "===" {
                    break;
                }
                let t = strip_comment(l);
                if t.trim().is_empty() {
                    continue;
                }
                let indent = t.len() - t.trim_start().len();
                body.push(Src { n, indent, text: t.trim() });
            }
            let mut at = 0;
            let stmts = parse_block(&body, &mut at, 0)?;
            if at < body.len() {
                return err(body[at].n, format!("unexpected `{}`", body[at].text));
            }
            if script.nodes.insert(title.clone(), Rc::new(stmts)).is_some() {
                return err(n, format!("node `{title}` twice"));
            }
        }
        // Every jump goes somewhere.
        fn jumps(s: &[Stmt], out: &mut Vec<String>) {
            for st in s {
                match st {
                    Stmt::Jump(t) => out.push(t.clone()),
                    Stmt::Choices(cs) => cs.iter().for_each(|c| jumps(&c.body, out)),
                    Stmt::If(bs) => bs.iter().for_each(|(_, b)| jumps(b, out)),
                    _ => {}
                }
            }
        }
        let mut targets = Vec::new();
        script.nodes.values().for_each(|b| jumps(b, &mut targets));
        if let Some(t) = targets.iter().find(|t| !script.nodes.contains_key(*t)) {
            return err(0, format!("a jump to `{t}`, which isn't a node"));
        }
        Ok(script)
    }

    /// Whether there is a node titled `node`.
    pub fn has(&self, node: &str) -> bool {
        self.nodes.contains_key(node)
    }

    /// The nodes' titles.
    pub fn nodes(&self) -> impl Iterator<Item = &str> {
        self.nodes.keys().map(String::as_str)
    }

    /// The script in another language: each line and choice named
    /// `#line:id` takes the text `table` gives for the id (`None`: as it
    /// is). A line's speaker can be translated too: `table("who:Wren")`.
    pub fn translate(&self, table: impl Fn(&str) -> Option<String>) -> Script {
        fn id(tags: &[String]) -> Option<&str> {
            tags.iter().find_map(|t| t.strip_prefix("line:"))
        }
        fn block(b: &[Stmt], table: &dyn Fn(&str) -> Option<String>) -> Rc<Vec<Stmt>> {
            Rc::new(b.iter().map(|s| stmt(s, table)).collect())
        }
        fn stmt(s: &Stmt, table: &dyn Fn(&str) -> Option<String>) -> Stmt {
            match s {
                Stmt::Line { who, text, tags } => Stmt::Line {
                    who: who.as_ref().map(|w| table(&format!("who:{w}")).unwrap_or_else(|| w.clone())),
                    text: id(tags).and_then(table).unwrap_or_else(|| text.clone()),
                    tags: tags.clone(),
                },
                Stmt::Choices(cs) => Stmt::Choices(
                    cs.iter()
                        .map(|c| Choice {
                            text: id(&c.tags).and_then(table).unwrap_or_else(|| c.text.clone()),
                            tags: c.tags.clone(),
                            when: c.when.clone(),
                            body: block(&c.body, table),
                        })
                        .collect(),
                ),
                Stmt::If(bs) => Stmt::If(bs.iter().map(|(c, b)| (c.clone(), block(b, table))).collect()),
                other => other.clone(),
            }
        }
        Script { nodes: self.nodes.iter().map(|(k, b)| (k.clone(), block(b, &table))).collect() }
    }

    /// The lines and choices named `#line:id`, and their text (a table to
    /// translate from).
    pub fn lines(&self) -> Vec<(String, String)> {
        fn walk(b: &[Stmt], out: &mut Vec<(String, String)>) {
            for s in b {
                match s {
                    Stmt::Line { text, tags, .. } => {
                        if let Some(id) = tags.iter().find_map(|t| t.strip_prefix("line:")) {
                            out.push((id.to_string(), text.clone()));
                        }
                    }
                    Stmt::Choices(cs) => {
                        for c in cs {
                            if let Some(id) = c.tags.iter().find_map(|t| t.strip_prefix("line:")) {
                                out.push((id.to_string(), c.text.clone()));
                            }
                            walk(&c.body, out);
                        }
                    }
                    Stmt::If(bs) => bs.iter().for_each(|(_, b)| walk(b, out)),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        self.nodes.values().for_each(|b| walk(b, &mut out));
        out.sort();
        out
    }

    /// A conversation from `node`.
    pub fn start(&self, node: &str) -> Option<Dialogue> {
        let body = self.nodes.get(node)?.clone();
        Some(Dialogue {
            nodes: self.nodes.clone(),
            stack: vec![(body, 0)],
            choices: Vec::new(),
            entered: Some(node.to_string()),
        })
    }
}

fn strip_comment(l: &str) -> &str {
    // (Not inside a string: "http://" in a line stays.)
    let mut quoted = false;
    let b = l.as_bytes();
    for i in 0..b.len() {
        match b[i] {
            b'"' => quoted = !quoted,
            b'/' if !quoted && b.get(i + 1) == Some(&b'/') && (i == 0 || b[i - 1] == b' ') => return &l[..i],
            _ => {}
        }
    }
    l
}

/// Statements from `lines[*at..]` at `indent` or deeper, until a line less
/// indented, or an `elseif` / `else` / `endif` (left for the `if`).
fn parse_block(lines: &[Src], at: &mut usize, indent: usize) -> Result<Vec<Stmt>, ScriptError> {
    let mut out = Vec::new();
    while let Some(l) = lines.get(*at) {
        if l.indent < indent {
            break;
        }
        if let Some(c) = command(l.text) {
            let w = c.split_whitespace().next().unwrap_or("");
            if matches!(w, "elseif" | "else" | "endif") {
                break;
            }
        }
        *at += 1;
        if let Some(text) = l.text.strip_prefix("->") {
            // A group of choices at this indent.
            let mut choices = Vec::new();
            let mut cur = Some((l.n, text, l.indent));
            while let Some((n, text, ind)) = cur.take() {
                let (text, when) = trailing_if(text.trim());
                let (text, tags) = trailing_tags(text);
                let when = when.map(|w| Expr::parse(w).map_err(|e| ScriptError { line: n, message: e })).transpose()?;
                let body = match lines.get(*at) {
                    Some(next) if next.indent > ind => {
                        let deeper = next.indent;
                        parse_block(lines, at, deeper)?
                    }
                    _ => Vec::new(),
                };
                choices.push(Choice { text: text.to_string(), tags, when, body: Rc::new(body) });
                if let Some(next) = lines.get(*at)
                    && next.indent == ind
                    && let Some(t) = next.text.strip_prefix("->")
                {
                    *at += 1;
                    cur = Some((next.n, t, ind));
                }
            }
            out.push(Stmt::Choices(choices));
            continue;
        }
        if let Some(c) = command(l.text) {
            let (head, rest) = c.split_once(' ').unwrap_or((c, ""));
            let rest = rest.trim();
            match head {
                "set" => {
                    let Some((var, e)) = rest.split_once('=').or_else(|| rest.split_once(" to ")) else {
                        return err(l.n, "`<<set $var = value>>`");
                    };
                    let e = Expr::parse(e.trim()).map_err(|m| ScriptError { line: l.n, message: m })?;
                    out.push(Stmt::Set(var.trim().trim_start_matches('$').to_string(), e));
                }
                "if" => {
                    let mut branches = Vec::new();
                    let mut cond = Some(Expr::parse(rest).map_err(|m| ScriptError { line: l.n, message: m })?);
                    loop {
                        let body = match lines.get(*at) {
                            Some(next) if next.indent >= l.indent => parse_block(lines, at, l.indent)?,
                            _ => Vec::new(),
                        };
                        branches.push((cond.take(), Rc::new(body)));
                        let Some(end) = lines.get(*at) else { return err(l.n, "`<<if>>` without `<<endif>>`") };
                        *at += 1;
                        let c = command(end.text).unwrap_or("");
                        let (w, r) = c.split_once(' ').unwrap_or((c, ""));
                        match w {
                            "endif" => break,
                            "else" => cond = None,
                            "elseif" => {
                                cond = Some(Expr::parse(r.trim()).map_err(|m| ScriptError { line: end.n, message: m })?)
                            }
                            _ => return err(end.n, format!("unexpected `{}` in an `<<if>>`", end.text)),
                        }
                        if branches.last().is_some_and(|(c, _)| c.is_none()) && w != "endif" {
                            return err(end.n, "nothing may follow `<<else>>` but `<<endif>>`");
                        }
                    }
                    out.push(Stmt::If(branches));
                }
                "jump" => out.push(Stmt::Jump(rest.to_string())),
                "stop" => out.push(Stmt::Stop),
                _ => out.push(Stmt::Command(head.to_string(), words(rest))),
            }
            continue;
        }
        // A line: `Who: text` (a colon in the first few words), or text.
        let (line, tags) = trailing_tags(l.text);
        let (who, text) = match line.split_once(": ") {
            Some((w, t)) if !w.is_empty() && w.len() <= 32 && !w.contains('{') => (Some(w.to_string()), t),
            _ => (None, line),
        };
        out.push(Stmt::Line { who, text: text.to_string(), tags });
    }
    Ok(out)
}

// ----- running ------------------------------------------------------------------

/// A line said.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    /// Who says it (`None`: no speaker written).
    pub who: Option<String>,
    /// What is said, variables filled in.
    pub text: String,
    /// The line's `#tags` (`line:w1`, `angry`).
    pub tags: Vec<String>,
}

/// What a conversation does next.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// A line to show (then [`Dialogue::next`] again).
    Line(Said),
    /// Choices offered (only those whose condition holds): answer with
    /// [`Dialogue::choose`].
    Choices(Vec<String>),
    /// A command for the game (`<<deed hunt>>`: "deed", ["hunt"]).
    Command(String, Vec<String>),
    /// It's over.
    End,
}

/// A conversation running ([`Script::start`]).
#[derive(Clone, Debug)]
pub struct Dialogue {
    nodes: HashMap<String, Rc<Vec<Stmt>>>,
    /// Blocks being run and where in each.
    stack: Vec<(Rc<Vec<Stmt>>, usize)>,
    /// The bodies of the choices last offered.
    choices: Vec<Rc<Vec<Stmt>>>,
    /// The node started, to count as visited at the first step.
    entered: Option<String>,
}

impl Dialogue {
    /// Runs on to the next line, choices, command or the end, with the
    /// game's variables (`&mut vars`) or its [`Host`] (variables and
    /// functions).
    pub fn next(&mut self, host: &mut dyn Host) -> Step {
        if let Some(node) = self.entered.take() {
            host.vars_mut().visit(&node);
        }
        if !self.choices.is_empty() {
            // (Waiting for a choice.)
            return Step::End;
        }
        // (Nodes jumping round without a word, `<<jump A>>` in A, would
        // run forever: past this many steps with nothing to show, it ends.)
        let mut budget = 100_000u32;
        loop {
            budget -= 1;
            if budget == 0 {
                self.stack.clear();
                return Step::End;
            }
            let Some((block, i)) = self.stack.last_mut() else { return Step::End };
            let Some(st) = block.get(*i).cloned() else {
                self.stack.pop();
                continue;
            };
            *i += 1;
            match st {
                Stmt::Line { who, text, tags } => return Step::Line(Said { who, text: host.vars().fill(&text), tags }),
                Stmt::Set(v, e) => {
                    let x = e.eval_in(host);
                    host.vars_mut().set(&v, x);
                }
                Stmt::If(branches) => {
                    if let Some((_, body)) =
                        branches.iter().find(|(c, _)| c.as_ref().is_none_or(|c| c.eval_in(host).truthy()))
                    {
                        self.stack.push((body.clone(), 0));
                    }
                }
                Stmt::Choices(cs) => {
                    let open: Vec<&Choice> =
                        cs.iter().filter(|c| c.when.as_ref().is_none_or(|w| w.eval_in(host).truthy())).collect();
                    if open.is_empty() {
                        continue;
                    }
                    self.choices = open.iter().map(|c| c.body.clone()).collect();
                    return Step::Choices(open.iter().map(|c| host.vars().fill(&c.text)).collect());
                }
                Stmt::Jump(node) => {
                    self.stack.clear();
                    if let Some(b) = self.nodes.get(&node) {
                        self.stack.push((b.clone(), 0));
                        host.vars_mut().visit(&node);
                    }
                }
                Stmt::Stop => {
                    self.stack.clear();
                    return Step::End;
                }
                Stmt::Command(name, args) => return Step::Command(name, args),
            }
        }
    }

    /// Answers the choices offered (by their place in the list given).
    pub fn choose(&mut self, i: usize) {
        if let Some(body) = self.choices.get(i).cloned() {
            self.stack.push((body, 0));
        }
        self.choices.clear();
    }

    /// Waiting for a choice.
    pub fn choosing(&self) -> bool {
        !self.choices.is_empty()
    }
}

// ----- a conversation as shown --------------------------------------------------

/// A command from a script: its name and words.
pub type Command = (String, Vec<String>);

/// A dialogue run the way a game shows it: the line on screen with the
/// choices after it, or the next line waiting. Commands come back from
/// [`Conversation::start`] and [`Conversation::next`] as they're reached
/// (a command right after a line comes as that line shows).
#[derive(Clone, Debug)]
pub struct Conversation {
    dialogue: Dialogue,
    /// The line shown (speaker, text, its tags; empty when choices come
    /// without a line before them).
    pub who: String,
    /// What is said.
    pub text: String,
    /// Its `#tags`.
    pub tags: Vec<String>,
    /// The choices after it.
    pub choices: Vec<String>,
    queued: Option<Said>,
    /// It has ended.
    pub over: bool,
    /// Counts the lines shown (a new one: spell it out again).
    pub serial: u64,
}

impl Conversation {
    /// Starts `node`: None when it doesn't exist or says nothing. With the
    /// commands before its first line.
    pub fn start(script: &Script, node: &str, host: &mut dyn Host) -> Option<(Self, Vec<Command>)> {
        let mut dialogue = script.start(node)?;
        let mut cmds = Vec::new();
        let first = Self::fetch(&mut dialogue, host, &mut cmds)?;
        let mut c = Self {
            dialogue,
            who: String::new(),
            text: String::new(),
            tags: Vec::new(),
            choices: Vec::new(),
            queued: None,
            over: false,
            serial: 0,
        };
        c.show(first, host, &mut cmds);
        Some((c, cmds))
    }

    /// Runs to the next line, or choices offered without one.
    fn fetch(d: &mut Dialogue, host: &mut dyn Host, cmds: &mut Vec<Command>) -> Option<(Said, Vec<String>)> {
        loop {
            match d.next(host) {
                Step::Line(s) => return Some((s, Vec::new())),
                Step::Choices(cs) => return Some((Said { who: None, text: String::new(), tags: Vec::new() }, cs)),
                Step::Command(c, a) => cmds.push((c, a)),
                Step::End => return None,
            }
        }
    }

    /// Shows a line, then looks past it: its choices, the next line, or
    /// the end.
    fn show(&mut self, (said, choices): (Said, Vec<String>), host: &mut dyn Host, cmds: &mut Vec<Command>) {
        self.who = said.who.unwrap_or_default();
        self.text = said.text;
        self.tags = said.tags;
        self.choices = choices;
        self.serial += 1;
        if !self.choices.is_empty() {
            return;
        }
        loop {
            match self.dialogue.next(host) {
                Step::Line(s) => {
                    self.queued = Some(s);
                    return;
                }
                Step::Choices(cs) => {
                    self.choices = cs;
                    return;
                }
                Step::Command(c, a) => cmds.push((c, a)),
                Step::End => return,
            }
        }
    }

    /// On: takes choice `pick` (when there are choices; out of range does
    /// nothing), or the next line, or ends. Returns the commands reached.
    pub fn next(&mut self, pick: Option<usize>, host: &mut dyn Host) -> Vec<Command> {
        let mut cmds = Vec::new();
        if self.over {
            return cmds;
        }
        if !self.choices.is_empty() {
            let i = pick.unwrap_or(0);
            if i >= self.choices.len() {
                return cmds;
            }
            self.dialogue.choose(i);
            match Self::fetch(&mut self.dialogue, host, &mut cmds) {
                Some(next) => self.show(next, host, &mut cmds),
                None => self.over = true,
            }
        } else if let Some(s) = self.queued.take() {
            self.show((s, Vec::new()), host, &mut cmds);
        } else {
            self.over = true;
        }
        cmds
    }
}

#[cfg(test)]
mod tests;
