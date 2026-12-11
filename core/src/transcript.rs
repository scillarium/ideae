//! Claude Code's transcript lines (`<config>/projects/<folder>/<id>.jsonl`),
//! what more than one reader takes of them: what each answer used, and the
//! agent's last answer. Each part of an answer (its text, a tool call) is a
//! line of its own, all with the answer's id and usage.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Tokens a model was paid for, as its answers count them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub input: u64,
    pub cache_write: u64,
    /// Of `cache_write`, what is kept an hour: twice the input's price, not 1.25 times.
    pub cache_write_1h: u64,
    pub cache_read: u64,
    pub output: u64,
}

impl Usage {
    /// Of an answer's `usage`.
    pub fn of(usage: &Value) -> Usage {
        let n = |key: &str| usage[key].as_u64().unwrap_or(0);
        Usage {
            input: n("input_tokens"),
            cache_write: n("cache_creation_input_tokens"),
            cache_write_1h: usage["cache_creation"]["ephemeral_1h_input_tokens"].as_u64().unwrap_or(0),
            cache_read: n("cache_read_input_tokens"),
            output: n("output_tokens"),
        }
    }

    /// What is shown: what the model read anew and wrote; reads of its cache are cheap and left out.
    pub fn shown(&self) -> u64 {
        self.input + self.cache_write + self.output
    }

    pub fn is_empty(&self) -> bool {
        *self == Usage::default()
    }

    pub fn add(&mut self, other: &Usage) {
        self.each(other, |a, b| *a += b);
    }

    /// `other` taken back out of it, never below nothing.
    pub fn take_back(&mut self, other: &Usage) {
        self.each(other, |a, b| *a = a.saturating_sub(b));
    }

    fn each(&mut self, other: &Usage, f: impl Fn(&mut u64, u64)) {
        f(&mut self.input, other.input);
        f(&mut self.cache_write, other.cache_write);
        f(&mut self.cache_write_1h, other.cache_write_1h);
        f(&mut self.cache_read, other.cache_read);
        f(&mut self.output, other.output);
    }
}

/// What a line of an answer says of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Answer<'a> {
    pub id: &'a str,
    /// None for Claude Code's own (`<synthetic>`).
    pub model: Option<&'a str>,
    /// Seconds since 1970.
    pub at: Option<u64>,
    pub usage: Usage,
    /// Fast mode, priced apart.
    pub fast: bool,
}

impl Answer<'_> {
    /// Its model as answers are counted by: in fast mode, ` fast` after it.
    pub fn priced_as(&self) -> Option<String> {
        let model = self.model?;
        Some(if self.fast { format!("{model} {FAST}") } else { model.to_string() })
    }
}

/// What a model's answers in fast mode are named by, after its id.
pub const FAST: &str = "fast";

/// The answer a line is a part of, when it is one with its usage.
pub fn answer(v: &Value) -> Option<Answer<'_>> {
    let message = &v["message"];
    let usage = &message["usage"];
    if v["type"] != "assistant" || !usage.is_object() {
        return None;
    }
    Some(Answer {
        id: message["id"].as_str().unwrap_or_default(),
        model: message["model"].as_str().filter(|m| !m.starts_with('<')),
        at: v["timestamp"].as_str().and_then(crate::time::epoch),
        usage: Usage::of(usage),
        fast: usage["speed"] == "fast",
    })
}

/// Answers counted once each: a line of the answer counted last counts
/// what it has more than that one did (nothing, when its copies are the
/// same, as they are).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ByMessage {
    id: String,
    last: Usage,
}

impl ByMessage {
    /// What `answer` adds to what was counted: of a copy of the same
    /// answer, only what it says beyond the most of those before it.
    pub fn take(&mut self, answer: &Answer) -> Usage {
        let mut more = answer.usage;
        if !answer.id.is_empty() && answer.id == self.id {
            more.take_back(&self.last);
            self.last.each(&answer.usage, |a, b| *a = (*a).max(b));
        } else {
            self.id = answer.id.to_string();
            self.last = answer.usage;
        }
        more
    }
}

/// The agent's last answer, read a line at a time: its text, its parts
/// joined, and whether anything came after it (a tool call, a prompt).
/// A subagent's lines and Claude Code's own are not the agent's words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LastAnswer {
    id: String,
    text: Option<String>,
    after: bool,
}

impl LastAnswer {
    pub fn take(&mut self, v: &Value) {
        if v["isSidechain"] == true || v["isMeta"] == true {
            return;
        }
        let content = &v["message"]["content"];
        let blocks = content.as_array().map(Vec::as_slice).unwrap_or_default();
        let has = |kind: &str| blocks.iter().any(|b| b["type"] == kind);
        match v["type"].as_str() {
            Some("user") if content.is_string() || has("text") || has("tool_result") => self.after = true,
            Some("assistant") => {
                let text: Vec<&str> = blocks.iter().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
                let text = text.join("\n");
                let id = v["message"]["id"].as_str().unwrap_or_default();
                if !text.trim().is_empty() {
                    self.text = Some(match self.text.take() {
                        Some(before) if !self.after && !id.is_empty() && id == self.id => format!("{before}\n{text}"),
                        _ => text,
                    });
                    self.id = id.to_string();
                    self.after = false;
                }
                if has("tool_use") {
                    self.after = true;
                }
            }
            _ => {}
        }
    }

    /// The latest answer with words, whatever came after it.
    pub fn latest(&self) -> Option<String> {
        self.text.as_deref().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string)
    }

    /// The words that end the turn: none when a tool call or a prompt came
    /// after them, as when the file lags behind the session.
    pub fn of_turn(&self) -> Option<String> {
        if self.after { None } else { self.text.clone() }
    }
}

#[cfg(test)]
mod tests;
