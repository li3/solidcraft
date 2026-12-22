//! Lifecycle hooks have a closed grammar. Every enabled hook is checked on
//! read-back. A physical tool change takes place outside two separate files.
use crate::Result;
use serde::{Deserialize, Serialize};
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    BeforeProgram,
    AfterProgram,
    BeforeToolChange,
    AfterToolChange,
    BeforeM,
    AfterM,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hook {
    pub stage: Stage,
    /// 0 selects all M codes.
    #[serde(default)]
    pub code: u8,
    #[serde(default)]
    pub block: String,
    // Accept the previous document shape, but present one editable code block.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "zero")]
    pub seconds: u8,
}
fn zero(x: &u8) -> bool {
    *x == 0
}
fn gcode(line: &str) -> bool {
    if line.is_empty() {
        return true;
    }
    if let Some(comment) = line.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        return comment.bytes().all(|c| c == b' ' || c.is_ascii_graphic() && !b"()%".contains(&c));
    }
    let words = line.split_ascii_whitespace().collect::<Vec<_>>();
    if let ["G4", wait] = words.as_slice() {
        return wait
            .strip_prefix('P')
            .is_some_and(|s| s.bytes().all(|c| c == b'.' || c.is_ascii_digit()) && s.parse::<f64>().is_ok_and(|n| n > 0. && n <= 60.));
    }
    if matches!(line, "M7" | "M8" | "M9" | "M5" | "M0") {
        return true;
    }
    let mut seen = std::collections::BTreeSet::new();
    !words.is_empty() && words.iter().all(|&s| matches!(s, "G17" | "G21" | "G54" | "G90" | "G94") && seen.insert(s))
}
impl Hook {
    pub fn text(&self) -> String {
        let mut lines = vec![];
        if !self.note.is_empty() {
            lines.push(format!("(HOOK {})", self.note));
        }
        if self.seconds > 0 {
            lines.push(format!("G4 P{}", self.seconds));
        }
        lines.extend(self.block.lines().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string));
        lines.join("\n")
    }
    pub fn check(&self) -> Result<()> {
        if self.note.len() > 45
            || !self.note.bytes().all(|c| c.is_ascii_alphanumeric() || b" .-_".contains(&c))
            || self.seconds > 60
            || !matches!(self.code, 0 | 3 | 5 | 8 | 9 | 30)
            || (!matches!(self.stage, Stage::BeforeM | Stage::AfterM) && self.code != 0)
        {
            return Err("Check hook code, delay and plain text (45 characters)".into());
        }
        if self.seconds != 0
            && (matches!(self.stage, Stage::AfterProgram | Stage::BeforeProgram) || (self.stage == Stage::AfterM && matches!(self.code, 0 | 30)))
        {
            return Err("A dwell requires metric mode and must precede program end".into());
        }
        if self.block.len() > 1600 || self.block.lines().count() > 30 || !self.block.is_ascii() {
            return Err("Use up to 30 ASCII lines and 1,600 characters".into());
        }
        for line in self.block.lines().map(str::trim) {
            if line.len() > 79 || !gcode(line) {
                return Err(
                    "Use comments, G17 G21 G54 G90 G94, G4 Pseconds, M7, M8, M9, M0 or M5. Motion and mode changes are excluded from hooks.".into()
                );
            }
            if matches!(line, "M0" | "M5")
                && !matches!(self.stage, Stage::BeforeProgram | Stage::AfterProgram | Stage::BeforeToolChange | Stage::AfterToolChange)
                && !matches!((self.stage, self.code), (Stage::BeforeM, 3 | 30) | (Stage::AfterM, 5))
            {
                return Err("A stop is allowed only at a program or tool boundary, before M3 or M30, or after M5".into());
            }
            if self.stage == Stage::AfterM && matches!(self.code, 0 | 30) && !line.is_empty() && !line.starts_with('(') {
                return Err("Only comments may follow M30. Select a specific M number or use After program for executable code.".into());
            }
        }
        Ok(())
    }
}
fn m_code(s: &str) -> Option<u8> {
    s.split_ascii_whitespace().last()?.strip_prefix('M')?.parse().ok()
}
fn at(hooks: &[Hook], stage: Stage, code: u8, out: &mut String) {
    for h in hooks.iter().filter(|h| h.stage == stage && (h.code == 0 || h.code == code)) {
        for line in h.text().lines() {
            out.push_str(line);
            out.push('\n');
        }
    }
}
pub(crate) fn apply(base: &str, hooks: &[Hook]) -> Result<String> {
    if hooks.is_empty() {
        return Ok(base.to_owned());
    }
    if hooks.len() > 20 {
        return Err("Use at most 20 hooks".into());
    }
    for h in hooks {
        h.check()?
    }
    let mut out = String::new();
    at(hooks, Stage::BeforeProgram, 0, &mut out);
    for line in base.lines() {
        let code = m_code(line);
        if line.starts_with("G0 Z") && !out.contains("\nG0 Z") {
            out.push_str(line);
            out.push('\n');
            at(hooks, Stage::AfterToolChange, 0, &mut out);
            continue;
        }
        if code == Some(30) {
            at(hooks, Stage::BeforeToolChange, 0, &mut out);
            at(hooks, Stage::AfterProgram, 0, &mut out);
        }
        if let Some(m) = code {
            at(hooks, Stage::BeforeM, m, &mut out)
        }
        out.push_str(line);
        out.push('\n');
        if let Some(m) = code {
            at(hooks, Stage::AfterM, m, &mut out)
        }
    }
    // Hook commands never trigger additional hooks. Reject a program that
    // inadvertently leaves an explicitly enabled accessory on at program end.
    let mut on = false;
    for l in out.lines() {
        match l {
            "M7" | "M8" => on = true,
            "M9" => on = false,
            _ => {}
        }
    }
    if on {
        return Err("Add M9 before the end of the program to switch off the accessory".into());
    }
    Ok(out)
}
