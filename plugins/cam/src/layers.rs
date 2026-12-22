//! Common stock, work-offset and layer model. All heights here are physical
//! millimetres above the stock bottom. Only the path emitter applies G54.
use crate::{
    Res, ensure,
    job::{Job, Kind, Operation, Setup, Tool},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    #[default]
    Min,
    Center,
    Max,
}
impl Anchor {
    fn coordinate(self, gap: f64, offset: f64) -> f64 {
        match self {
            Self::Min => offset,
            Self::Center => gap * 0.5 + offset,
            Self::Max => gap - offset,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Zero {
    #[default]
    Top,
    Center,
    Bottom,
}
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub part_z: f64,
    pub x_ref: Anchor,
    pub dx: f64,
    pub y_ref: Anchor,
    pub dy: f64,
    pub z_ref: Anchor,
    pub dz: f64,
    pub zero_z: Zero,
}
impl Placement {
    pub fn floor(&self, s: &Setup) -> f64 {
        self.z_ref.coordinate(s.stock.z - self.part_z, self.dz)
    }
    pub fn zero(&self, current: f64) -> f64 {
        match self.zero_z {
            Zero::Top => current,
            Zero::Center => current / 2.,
            Zero::Bottom => 0.,
        }
    }
    pub fn xy(&self, s: &Setup) -> [f64; 2] {
        [self.x_ref.coordinate(s.stock.x - s.part.x, self.dx), self.y_ref.coordinate(s.stock.y - s.part.y, self.dy)]
    }
    pub fn check(&self, s: &Setup) -> Res<()> {
        let [left, front] = self.xy(s);
        let z = self.floor(s);
        ensure(
            self.part_z > 0.
                && z >= -1e-6
                && z + self.part_z <= s.stock.z + 1e-6
                && (left - s.stock.left).abs() < 1e-6
                && (front - s.stock.front).abs() < 1e-6,
            "Fit the part between the stock faces. Check its thickness and offsets.",
        )
    }
}
impl Job {
    pub fn body_min(&self) -> [f64; 3] {
        let body = self.reference.as_ref().and_then(|r| r["bodies"].as_array()).filter(|b| b.len() == 1).and_then(|b| b.first());
        std::array::from_fn(|i| body.and_then(|b| b["bbox"]["min"][i].as_f64()).unwrap_or(0.))
    }
    pub fn placement(&self, s: &Setup) -> Placement {
        if let Some(pos) = s.placement {
            return pos;
        }
        // Version 2 stored the programmed top removal and XY margins. Recover
        // the finished thickness from a matching single body when possible.
        let after = s.stock.z - s.operations.iter().filter(|o| o.kind == Kind::Face).map(|o| o.depth).sum::<f64>();
        let bounds =
            self.reference.as_ref().and_then(|r| r["bodies"].as_array()).filter(|a| a.len() == 1).and_then(|a| a.first()).map(|b| &b["bbox"]);
        let span = |i: usize| bounds.and_then(|b| Some(b["max"][i].as_f64()? - b["min"][i].as_f64()?));
        let matches = |i, x: f64| span(i).is_some_and(|n| (n - x).abs() < 1e-5);
        let part_z = span(2).filter(|z| matches(0, s.part.x) && matches(1, s.part.y) && *z > 0. && *z <= s.stock.z + 1e-6).unwrap_or(if after > 0. {
            after
        } else {
            s.stock.z
        });
        let anchor = |gap: f64, offset: f64| if (gap / 2. - offset).abs() < 1e-6 { (Anchor::Center, 0.) } else { (Anchor::Min, offset) };
        let (x_ref, dx) = anchor(s.stock.x - s.part.x, s.stock.left);
        let (y_ref, dy) = anchor(s.stock.y - s.part.y, s.stock.front);
        let (z_ref, dz) = anchor(s.stock.z - part_z, (after - part_z).max(0.));
        Placement { part_z, x_ref, dx, y_ref, dy, z_ref, dz, zero_z: Zero::Top }
    }
    pub fn base(&self, s: &Setup) -> [f64; 3] {
        let [x, y, z] = self.body_min();
        [x - s.stock.left, y - s.stock.front, z - self.placement(s).floor(s)]
    }
    pub fn envelope(&self, s: &Setup, op: Option<(&Operation, &Tool, f64)>) -> Res<Value> {
        let base = self.base(s);
        let current = op.map_or(s.stock.z, |(_, _, z)| z);
        let [x, y] = s.stock.zero();
        let pos = self.placement(s);
        let mut planes = vec![];
        if let Some((o, t, _)) = op {
            let h = self.heights(s, o, t, current)?;
            for (name, z) in [("Clearance", h.clear), ("Retract", h.retract), ("Top", h.start), ("Bottom", h.end)] {
                planes.push(json!({"name":format!("{name} {:+.3} mm",z-h.zero),"z":base[2]+z}));
            }
        }
        Ok(json!({"base":base,"size":[s.stock.x,s.stock.y,current],
            "zero":[base[0]+x,base[1]+y,base[2]+pos.zero(current)],"planes":planes}))
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Plane {
    StockTop,
    StockBottom,
    PartTop,
    PartBottom,
    Start,
    Surface,
    Form,
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layers {
    pub start_ref: Plane,
    pub start_offset: f64,
    pub end_ref: Plane,
    pub end_offset: f64,
    /// Above the current stock. Zero clearance inherits the post minimum.
    pub clearance: f64,
    pub retract: f64,
}
#[derive(Debug, Clone, Copy)]
pub struct Heights {
    pub start: f64,
    pub end: f64,
    pub zero: f64,
    pub clear: f64,
    pub retract: f64,
}
impl Operation {
    pub fn layers(&self) -> Layers {
        if let Some(h) = self.layers {
            return h;
        }
        let (end_ref, end_offset) = match self.kind {
            Kind::Profile if self.outside() => (Plane::StockBottom, -self.through),
            Kind::EdgeFinish => (Plane::Form, self.lift),
            _ => (Plane::Start, -self.depth),
        };
        Layers { start_ref: Plane::StockTop, start_offset: 0., end_ref, end_offset, clearance: 0., retract: 0. }
    }
    pub fn surface_z(&self) -> Res<f64> {
        self.floor.as_ref().map(|pick| pick.z).ok_or_else(|| "Select a planar top-facing surface".into())
    }
}
impl Layers {
    pub fn planes(self, s: &Setup, p: Placement, o: &Operation, current: f64, radius: Option<f64>) -> Res<(f64, f64)> {
        let bottom = p.floor(s);
        let plane = |v| match v {
            Plane::StockTop => Ok(current),
            Plane::StockBottom => Ok(0.),
            Plane::PartTop => Ok(bottom + p.part_z),
            Plane::PartBottom => Ok(bottom),
            Plane::Surface => Ok(bottom + o.surface_z()?),
            _ => Err("Choose a valid height reference".to_string()),
        };
        let start = plane(self.start_ref)? + self.start_offset;
        let end = match self.end_ref {
            Plane::Start => start,
            Plane::Form if o.kind == Kind::EdgeFinish => start - radius.ok_or("Select a form tool")?,
            other => plane(other)?,
        } + self.end_offset;
        Ok((start, end))
    }
}
impl Job {
    pub fn heights(&self, s: &Setup, o: &Operation, t: &Tool, current: f64) -> Res<Heights> {
        let pos = self.placement(s);
        let layers = o.layers();
        let (start, end) = layers.planes(s, pos, o, current, Some(t.radius))?;
        let minimum = self.limits()?.clearance;
        let clearance = if layers.clearance == 0. { minimum } else { layers.clearance };
        let retract = if layers.retract == 0. { clearance } else { layers.retract };
        ensure(
            clearance >= minimum - 1e-6 && clearance <= 150. && retract >= 1. && retract <= clearance,
            "Set clearance at or above the post minimum. Keep retract between 1 mm and clearance.",
        )?;
        ensure(start >= current - 1e-6 && start <= current + 100., "The top must include remaining stock. Face it first or raise the top height.")?;
        ensure(
            end < current - 1e-5 && start - end >= 0.001 && if o.outside() { end >= -1.500001 } else { end - t.tip_drop > 0. },
            "Check the bottom height against the stock, start height and cutter tip.",
        )?;
        Ok(Heights { start, end, zero: pos.zero(current), clear: current + clearance, retract: current + retract })
    }
    pub fn range(&self, id: u32) -> Res<Heights> {
        let (s, o, t) = self.operation(id)?;
        self.heights(s, o, t, s.before(id)?)
    }
}
