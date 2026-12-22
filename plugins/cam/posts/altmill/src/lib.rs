//! AltMill is a post plugin. It owns its settings, validation, mode sequence,
//! lifecycle events, text emitter and strict read-back implementation.
mod hooks;
use cam_postprocess::{Datum, Limits, Move, Path, PostProcessor, Result, close, trace_ok};
pub use hooks::{Hook, Stage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeSet, fmt::Write};
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Controller {
    #[serde(default)]
    pub hooks: Vec<Hook>,
    pub clearance: f64,
    pub dwell_s: u16,
    pub accessory: bool,
    pub controlled: bool,
}

fn settings(v: &Value) -> Result<Controller> {
    let c: Controller = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
    if !(2.0..=75.).contains(&c.clearance) || !(1..=120).contains(&c.dwell_s) {
        return Err("Check retract height and spindle dwell".into());
    }
    if c.hooks.len() > 20 {
        return Err("Use up to 20 hooks".into());
    }
    let mut keys = BTreeSet::new();
    for h in &c.hooks {
        h.check()?;
        if !keys.insert((h.stage as u8, h.code)) {
            return Err("Duplicate post hook".into());
        }
    }
    Ok(c)
}
pub struct AltMill;
impl PostProcessor for AltMill {
    fn id(&self) -> &'static str {
        "altmill"
    }
    fn descriptor(&self) -> Result<Value> {
        serde_json::from_str(include_str!("../plugin.json")).map_err(|e| e.to_string())
    }
    fn defaults(&self) -> Value {
        json!(Controller { clearance: 15., dwell_s: 5, controlled: true, accessory: false, hooks: vec![] })
    }
    fn validate(&self, v: &Value) -> Result<Limits> {
        let c = settings(v)?;
        Ok(Limits { clearance: c.clearance, stock_max: [1219.2, 1219.2, 150.], rpm: [1000, 24000], max_feed: 20000. })
    }
    fn fields(&self, v: &Value, form: &str, p: &Value) -> Result<Value> {
        let c = settings(v)?;
        match form {
            "machine" => Ok(json!({"clearance":c.clearance,"controlled":c.controlled,"accessory":c.accessory,"dwell_s":c.dwell_s})),
            "hook" => Ok(
                if let Some(h) = c.hooks.iter().find(|h| {
                    json!(h.stage) == p.get("stage").cloned().unwrap_or(json!("before_program"))
                        && p["code"].as_u64().unwrap_or(0) == u64::from(h.code)
                }) {
                    json!({"block":h.text()})
                } else {
                    json!({"block":""})
                },
            ),
            _ => Err("Unknown AltMill settings form".into()),
        }
    }
    fn edit(&self, v: &Value, form: &str, p: &Value) -> Result<Value> {
        let mut c = settings(v)?;
        match form {
            "machine" => {
                let mut current = json!(c);
                for (key, value) in p.as_object().ok_or("Check post settings")? {
                    match key.as_str() {
                        "post_id" => continue,
                        "clearance" | "controlled" | "accessory" | "dwell_s" => current[key] = value.clone(),
                        _ => return Err(format!("Unknown AltMill setting {key}")),
                    }
                }
                c = settings(&current)?;
            }
            "hook" => {
                let mut u = p.clone();
                u.as_object_mut().ok_or("Check hook")?.remove("remove");
                if !matches!(p["stage"].as_str(), Some("before_m" | "after_m")) {
                    u["code"] = json!(0);
                }
                if p["remove"] == true {
                    u["block"] = json!("");
                }
                let h: Hook = serde_json::from_value(u).map_err(|e| e.to_string())?;
                h.check()?;
                c.hooks.retain(|old| old.stage != h.stage || old.code != h.code);
                if p["remove"] != true && !h.text().is_empty() {
                    c.hooks.push(h);
                }
            }
            _ => return Err("Unknown AltMill settings form".into()),
        }
        let result = json!(c);
        self.validate(&result)?;
        Ok(result)
    }
    fn emit(&self, path: &Path, v: &Value) -> Result<String> {
        Program { path, controller: settings(v)? }.post()
    }
    fn decode(&self, path: &Path, v: &Value, text: &str) -> Result<Vec<Move>> {
        Program { path, controller: settings(v)? }.read_back(text)
    }
}
fn label(origin: Datum) -> &'static str {
    match origin {
        Datum::FrontLeft => "FRONT LEFT",
        Datum::FrontRight => "FRONT RIGHT",
        Datum::BackLeft => "BACK LEFT",
        Datum::BackRight => "BACK RIGHT",
        Datum::Center => "CENTER",
    }
}

struct Program<'a> {
    path: &'a Path,
    controller: Controller,
}
impl std::ops::Deref for Program<'_> {
    type Target = Path;
    fn deref(&self) -> &Self::Target {
        self.path
    }
}
impl Program<'_> {
    fn check(&self) -> Result<()> {
        if !(1.0..=100.).contains(&self.diameter)
            || !self.stock_xy.iter().all(|s| (1.0..=1219.2).contains(s))
            || self.id == 0
            || self.setup == 0
            || self.strategy.is_empty()
            || self.strategy.len() > 32
            || !self.strategy.bytes().all(|b| b.is_ascii_uppercase() || b == b' ')
            || self.tool == 0
            || !(1..=24000).contains(&self.rpm)
            || !(1.0..=100.).contains(&self.controller.clearance)
            || !(1..=120).contains(&self.controller.dwell_s)
        {
            return Err("Check operation, tool, spindle speed, clearance and dwell".into());
        }
        if self.clearance - self.surface_z < self.controller.clearance - 1e-6
            || !self.surface_z.is_finite()
            || !self.clearance.is_finite()
            || !matches!(self.zero_z, "TOP" | "CENTER" | "BOTTOM")
        {
            return Err("Check the vertical work origin and clearance".into());
        }
        trace_ok(&self.moves, self.clearance)
    }
    fn setup_comments(&self) -> [String; 3] {
        let op = format!("{} {}", self.setup, self.strategy);
        let bottom = self.moves.iter().map(|m| m.z).fold(f64::INFINITY, f64::min);
        [
            format!("(SETUP {op} D{:.4} ZMIN{:.4})", self.diameter, bottom),
            format!("(STOCK X{:.4} Y{:.4} MM)", self.stock_xy[0], self.stock_xy[1]),
            format!("(G54 {} {} - CHECK START CLEARANCE)", label(self.origin), self.zero_z),
        ]
    }
    pub fn post(&self) -> Result<String> {
        hooks::apply(&self.base_text()?, &self.controller.hooks)
    }
    fn base_text(&self) -> Result<String> {
        self.check()?;
        let c = &self.controller;
        let mut s = format!(
            "(CAM ALTMILL OP {:02} TOOL {} RPM {})\n{}\nG90 G94\nG17\nG21\nG54\nG0 Z{:.4}\n",
            self.id,
            self.tool,
            self.rpm,
            self.setup_comments().join("\n"),
            self.clearance
        );
        if c.controlled {
            writeln!(s, "S{} M3\nG4 P{}", self.rpm, c.dwell_s).map_err(|e| e.to_string())?;
        } else {
            s.push_str("(MANUAL SPINDLE MUST BE AT SPEED BEFORE START)\n");
        }
        if c.accessory {
            s.push_str("M8\n")
        }
        for (i, m) in self.moves.iter().enumerate() {
            if i == 0 {
                writeln!(s, "G0 X{:.4} Y{:.4}", m.x, m.y)
            } else if m.f == 0. {
                if self.moves[i - 1].z < self.clearance { writeln!(s, "G0 Z{:.4}", m.z) } else { writeln!(s, "G0 X{:.4} Y{:.4}", m.x, m.y) }
            } else {
                writeln!(s, "G1 X{:.4} Y{:.4} Z{:.4} F{:.4}", m.x, m.y, m.z, m.f)
            }
            .map_err(|e| e.to_string())?;
        }
        if c.accessory {
            s.push_str("M9\n")
        }
        if c.controlled {
            s.push_str("M5\n")
        }
        s.push_str("M30\n");
        Ok(s)
    }
    /// Parse only the small language emitted here. No silent modal assumptions.
    pub fn read_back(&self, nc: &str) -> Result<Vec<Move>> {
        self.check()?;
        if !nc.is_ascii() || nc.len() > 8_000_000 || !nc.ends_with('\n') {
            return Err("Invalid program size or encoding".into());
        }
        let plain;
        let nc = if self.controller.hooks.is_empty() {
            nc
        } else {
            // Require an exact byte match, including the position of every dwell.
            plain = self.base_text()?;
            if nc != hooks::apply(&plain, &self.controller.hooks)? {
                return Err("Hook or program differs from plan".into());
            }
            &plain
        };
        let mut lines = nc.lines();
        let c = &self.controller;
        fn eat(lines: &mut std::str::Lines<'_>, s: &str) -> Result<()> {
            if lines.next() != Some(s) {
                return Err(format!("Expected NC block {s}"));
            }
            Ok(())
        }
        eat(&mut lines, &format!("(CAM ALTMILL OP {:02} TOOL {} RPM {})", self.id, self.tool, self.rpm))?;
        for comment in self.setup_comments() {
            eat(&mut lines, &comment)?
        }
        for block in ["G90 G94", "G17", "G21", "G54"] {
            eat(&mut lines, block)?
        }
        fn number(word: &str, letter: char) -> Result<f64> {
            let s = word.strip_prefix(letter).ok_or_else(|| format!("Expected axis {letter}"))?;
            let v = s.parse::<f64>().map_err(|_| "Bad number")?;
            if !v.is_finite() || format!("{v:.4}") != s {
                return Err(format!("Invalid NC number {s}"));
            }
            Ok(v)
        }
        let z0 = number(lines.next().and_then(|s| s.strip_prefix("G0 ")).ok_or("Missing initial retract")?, 'Z')?;
        if !close(z0, self.clearance) {
            return Err("Wrong clearance".into());
        }
        if c.controlled {
            eat(&mut lines, &format!("S{} M3", self.rpm))?;
            eat(&mut lines, &format!("G4 P{}", c.dwell_s))?;
        } else {
            eat(&mut lines, "(MANUAL SPINDLE MUST BE AT SPEED BEFORE START)")?
        }
        if c.accessory {
            eat(&mut lines, "M8")?
        }
        let mut prev = Move { x: 0., y: 0., z: z0, f: 0. };
        let mut decoded = Vec::with_capacity(self.moves.len());
        for (i, p) in self.moves.iter().enumerate() {
            let words = lines.next().ok_or("Truncated NC")?.split(' ').collect::<Vec<_>>();
            let m = match words.as_slice() {
                ["G0", x, y] => Move { x: number(x, 'X')?, y: number(y, 'Y')?, z: prev.z, f: 0. },
                ["G0", z] if i > 0 => Move { z: number(z, 'Z')?, f: 0., ..prev },
                ["G1", x, y, z, f] if i > 0 => Move { x: number(x, 'X')?, y: number(y, 'Y')?, z: number(z, 'Z')?, f: number(f, 'F')? },
                _ => return Err(format!("Unexpected motion block {i}")),
            };
            if !close(p.x, m.x) || !close(p.y, m.y) || !close(p.z, m.z) || !close(p.f, m.f) || (p.f == 0.) != (m.f == 0.) {
                return Err(format!("Posted move {i} differs from plan"));
            }
            prev = m;
            decoded.push(m);
        }
        if c.accessory {
            eat(&mut lines, "M9")?
        }
        if c.controlled {
            eat(&mut lines, "M5")?
        }
        eat(&mut lines, "M30")?;
        if lines.next().is_some() {
            return Err("Extra blocks after M30".into());
        }
        trace_ok(&decoded, z0)?;
        Ok(decoded)
    }
}
