//! Optional, one-way reader for the first demonstration job. Never linked into the plugin.
use crate::{Res, ensure, job::*};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Board {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub corner: f64,
    pub edge: f64,
    pub lift: f64,
    pub inset: f64,
    pub turn: f64,
    pub ball: f64,
    pub depth: f64,
}
impl Board {
    pub fn lip(&self) -> f64 {
        self.inset - (self.depth * (2. * self.ball - self.depth)).sqrt()
    }
    pub fn shoulder(&self) -> f64 {
        self.edge - (self.lift * (2. * self.edge - self.lift)).sqrt()
    }
    pub fn check(&self) -> Res<()> {
        let side = self.x.min(self.y);
        ensure(
            [self.x, self.y, self.z, self.corner, self.edge, self.lift, self.inset, self.turn, self.ball, self.depth]
                .iter()
                .all(|x| x.is_finite() && *x > 0. && *x <= 1219.2),
            "Enter positive board dimensions within the AltMill envelope",
        )?;
        ensure(
            self.z < 100.
                && self.x >= 120.
                && self.y >= 80.
                && self.corner > self.edge
                && self.edge > self.lift
                && self.lift <= 1.
                && self.edge < self.z
                && self.corner < side * 0.4,
            "Check corner, edge radius and height adjustment",
        )?;
        ensure(
            self.turn > self.ball
                && self.inset + self.turn < side * 0.49
                && self.depth < self.ball
                && self.depth < self.z
                && self.inset + self.turn >= self.corner,
            "Keep the groove inside the board and use a turn larger than the cutter radius",
        )?;
        ensure(self.lip() - self.shoulder() > 0.25, "The groove meets the edge allowance. Increase the inset.")
    }
    /// Volume of a rounded rectangle with a clipped quarter round and a ball groove.
    /// Integrating horizontal slices avoids a tessellation dependency.
    pub fn volume(&self) -> f64 {
        let area = |d: f64| (self.x - 2. * d) * (self.y - 2. * d) - (4. - PI) * (self.corner - d) * (self.corner - d);
        let h = self.edge - self.lift;
        let r = self.edge;
        let n = 1024;
        let mut volume = area(0.) * (self.z - h);
        for i in 0..=n {
            let t = h * i as f64 / n as f64;
            let w = if i == 0 || i == n {
                1.
            } else if i % 2 == 0 {
                2.
            } else {
                4.
            };
            volume += area(r - (r * r - t * t).sqrt()) * w * h / (3. * n as f64);
        }
        let length = 2. * (self.x + self.y - 4. * self.inset - 4. * self.turn) + 2. * PI * self.turn;
        let b = self.ball;
        let a = b - self.depth;
        volume - length * (b * b * libm::acos(a / b) - a * (b * b - a * a).sqrt())
    }
}

use serde_json::{Value, json};
pub fn convert(v: &Value) -> Res<Job> {
    ensure(v["version"] == 1, "Expected a version 1 job")?;
    let read = |v: &Value| serde_json::from_value(v.clone()).map_err(|e| e.to_string());
    let board: Board = read(&v["board"])?;
    board.check()?;
    let mut j = Job {
        version: 2,
        next_setup: 4,
        focus: None,
        next_operation: 6,
        post_id: crate::posts::legacy_id(),
        machine: v["machine"].clone(),
        tools: serde_json::from_value(v["tools"].clone()).map_err(|e| e.to_string())?,
        reference: None,
        setups: vec![],
    };
    let setups = v["setups"].as_array().ok_or("Missing setups")?;
    ensure(setups.len() == 3, "Expected the original three setups")?;
    let after = setups[1]["stock"]["z"].as_f64().ok_or("Missing flip stock")?;
    let mut expected = 1;
    for (i, s) in setups.iter().enumerate() {
        let num = i as u32 + 1;
        let (key, title) = match i {
            0 => ("A", "A · First side"),
            1 => ("B", "B · Flip"),
            _ => ("C", "C · Finishing"),
        };
        ensure(s["id"] == key, "Check source setup order")?;
        let mut setup = Setup {
            placement: None,
            id: num,
            name: title.into(),
            stock: serde_json::from_value(s["stock"].clone()).map_err(|e| e.to_string())?,
            part: Part { x: board.x, y: board.y, corner: board.corner },
            operations: vec![],
        };
        setup.stock.released = num == 3;
        for op in s["operations"].as_array().ok_or("Missing operation list")? {
            ensure(op["id"] == expected, "Check source operation IDs")?;
            let (owner, name, kind, depth) = match expected {
                1 => (1, "Face A", Kind::Face, setup.stock.z - after),
                2 => (2, "Face B", Kind::Face, setup.stock.z - board.z),
                3 => (2, "Profile", Kind::Profile, 0.),
                4 => (3, "Roundover", Kind::EdgeFinish, 0.),
                5 => (3, "Juice groove", Kind::Profile, board.depth),
                _ => return Err("Unexpected legacy operation".into()),
            };
            ensure(
                num == owner
                    && op["kind"]
                        == match expected {
                            4 => "roundover",
                            5 => "groove",
                            _ => kind.key(),
                        },
                "Unexpected legacy strategy",
            )?;
            let mut data = op.clone();
            data.as_object_mut().ok_or("Invalid operation")?.remove("confirmed");
            data["kind"] = json!(kind);
            if expected == 5 {
                data["mode"] = json!("inset");
            }
            for (k, item) in [
                ("name", json!(name)),
                ("depth", json!(depth)),
                ("inset", json!(board.inset)),
                ("turn", json!(board.turn)),
                ("lift", json!(board.lift)),
                ("px", json!(0.)),
                ("py", json!(0.)),
                ("width", json!(0.)),
                ("height", json!(0.)),
            ] {
                data[k] = item;
            }
            let o: Operation = serde_json::from_value(data).map_err(|e| e.to_string())?;
            if kind == Kind::EdgeFinish {
                ensure((j.tool(o.tool)?.radius - board.edge).abs() < 1e-6, "Check the roundover radius")?;
            }
            if expected == 5 {
                ensure((j.tool(o.tool)?.radius - board.ball).abs() < 1e-6, "Check the groove cutter")?;
            }
            setup.operations.push(o);
            expected += 1;
        }
        j.setups.push(setup);
    }
    ensure(expected == 6, "Missing legacy operation")?;
    j.check()?;
    for o in j.setups.iter().flat_map(|s| &s.operations) {
        j.validate_cut(o.id)?;
    }
    Ok(j)
}
