//! Quests (titles and stages, from a file) and the journal of where each
//! stands.

use serde::{Deserialize, Serialize};

/// A step of a quest: its id and what the journal says at it.
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    /// Its id, unique in the quest.
    pub id: String,
    /// What the journal says.
    pub text: String,
    /// The quest is over here.
    pub last: bool,
    /// The game's own (`marker: -11, 7`), in the order written.
    pub fields: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
/// A quest: its id, its title and its stages, in order.
pub struct Quest {
    /// Its id, unique among the quests.
    pub id: String,
    /// Its title in the journal.
    pub title: String,
    /// Its stages, in the order written.
    pub stages: Vec<Stage>,
    /// The game's own (`giver: Wren`, `reward: 20 gold`), in the order
    /// written.
    pub fields: Vec<(String, String)>,
}

fn field<'a>(fields: &'a [(String, String)], key: &str) -> Option<&'a str> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

impl Quest {
    /// One of the game's fields.
    pub fn get(&self, key: &str) -> Option<&str> {
        field(&self.fields, key)
    }

    /// A field read as a number, a list… (`get_as::<i32>("reward")`).
    pub fn get_as<T: std::str::FromStr>(&self, key: &str) -> Option<T> {
        self.get(key)?.parse().ok()
    }

    /// The stage `id`.
    pub fn stage(&self, id: &str) -> Option<&Stage> {
        self.stages.iter().find(|s| s.id == id)
    }
}

impl Stage {
    /// One of the stage's own fields (`marker`).
    pub fn get(&self, key: &str) -> Option<&str> {
        field(&self.fields, key)
    }

    /// One of the stage's own fields, parsed (`None` if absent or unparsable).
    pub fn get_as<T: std::str::FromStr>(&self, key: &str) -> Option<T> {
        self.get(key)?.parse().ok()
    }
}

/// The quests a game has ([`Quests::parse`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Quests(pub Vec<Quest>);

impl Quests {
    /// Reads quests:
    ///
    /// ```text
    /// quest: wolf
    /// title: The shade-wolf
    /// giver: Wren
    /// - asked: Wren asked you to drive it off.
    ///     marker: -11, 7
    /// - done!: The lanterns are lit again.
    /// ```
    ///
    /// Any `key: value` under a quest is the game's own field; indented
    /// under a stage, the stage's.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut out: Vec<Quest> = Vec::new();
        for (n, raw) in text.lines().enumerate() {
            let l = raw.trim();
            if l.is_empty() || l.starts_with("//") {
                continue;
            }
            let at = |m: &str| format!("line {}: {m}", n + 1);
            let indented = raw.starts_with([' ', '\t']);
            if let Some(id) = l.strip_prefix("quest:") {
                let id = id.trim().to_string();
                out.push(Quest { title: id.clone(), id, stages: Vec::new(), fields: Vec::new() });
            } else if let Some(s) = l.strip_prefix('-') {
                let q = out.last_mut().ok_or_else(|| at("a stage before `quest:`"))?;
                let (id, text) = s.split_once(':').ok_or_else(|| at("a stage is `- id: text`"))?;
                let id = id.trim();
                let (id, last) = match id.strip_suffix('!') {
                    Some(i) => (i, true),
                    None => (id, false),
                };
                q.stages.push(Stage { id: id.into(), text: text.trim().into(), last, fields: Vec::new() });
            } else if let Some((k, v)) = l.split_once(':') {
                let q = out.last_mut().ok_or_else(|| at("a field before `quest:`"))?;
                let (k, v) = (k.trim().to_string(), v.trim().to_string());
                match q.stages.last_mut() {
                    Some(stage) if indented => stage.fields.push((k, v)),
                    _ if k == "title" => q.title = v,
                    _ => q.fields.push((k, v)),
                }
            } else {
                return Err(at(&format!("unexpected `{l}`")));
            }
        }
        Ok(Quests(out))
    }

    /// The quest `id`.
    pub fn get(&self, id: &str) -> Option<&Quest> {
        self.0.iter().find(|q| q.id == id)
    }
}

/// Where each quest stands, and the stages it went through (kept with a
/// save).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Journal {
    /// (quest, stage) in the order reached.
    pub reached: Vec<(String, String)>,
}

/// A quest as the journal shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct JournalEntry {
    /// The quest's id and the stage reached (to look up their fields).
    pub quest: String,
    /// See `quest`.
    pub stage: String,
    /// The quest's title.
    pub title: String,
    /// What it says now (the stage reached last).
    pub now: String,
    /// What it said before, oldest first.
    pub before: Vec<String>,
    /// The quest is over.
    pub done: bool,
}

impl Journal {
    /// The quest reached `stage` (again: nothing changes). Returns whether
    /// it's new.
    pub fn reach(&mut self, quest: &str, stage: &str) -> bool {
        if self.reached.iter().any(|(q, s)| q == quest && s == stage) {
            return false;
        }
        self.reached.push((quest.into(), stage.into()));
        true
    }

    /// The stage a quest has reached last.
    pub fn stage(&self, quest: &str) -> Option<&str> {
        self.reached.iter().rev().find(|(q, _)| q == quest).map(|(_, s)| s.as_str())
    }

    /// The journal's pages: quests started, newest first, the open ones
    /// before the finished.
    pub fn entries(&self, quests: &Quests) -> Vec<JournalEntry> {
        let mut order: Vec<&str> = Vec::new();
        for (q, _) in self.reached.iter().rev() {
            if !order.contains(&q.as_str()) {
                order.push(q);
            }
        }
        let mut out: Vec<JournalEntry> = order
            .into_iter()
            .filter_map(|id| {
                let quest = quests.get(id)?;
                let text = |s: &str| quest.stages.iter().find(|st| st.id == s);
                let mut seen: Vec<&Stage> =
                    self.reached.iter().filter(|(q, _)| q == id).filter_map(|(_, s)| text(s)).collect();
                let now = seen.pop()?;
                Some(JournalEntry {
                    quest: quest.id.clone(),
                    stage: now.id.clone(),
                    title: quest.title.clone(),
                    now: now.text.clone(),
                    before: seen.iter().map(|s| s.text.clone()).collect(),
                    done: now.last,
                })
            })
            .collect();
        out.sort_by_key(|e| e.done);
        out
    }
}
