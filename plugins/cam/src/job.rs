use crate::posts;
pub use crate::sketch::{ProfileMode, Trace};
use crate::{Res, ensure};
use crate::{
    cutting::{Cutting, Entry},
    floor::Floor,
    layers::{Layers, Placement},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Flat,
    Roundover,
    Ball,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    pub rpm: u32,
    pub feed: f64,
    pub entry: f64,
    pub id: u16,
    pub name: String,
    pub shape: Shape,
    pub diameter: f64,
    pub shank: f64,
    pub flutes: u8,
    pub cut_length: f64,
    pub stickout: f64,
    pub max_rpm: u32,
    pub radius: f64,
    pub tip_drop: f64,
    pub pilot_diameter: f64,
    pub verified: bool,
}
impl Tool {
    pub fn check(&self) -> Res<()> {
        ensure(
            self.id > 0 && !self.name.trim().is_empty() && self.name.len() <= 75 && !self.name.chars().any(char::is_control),
            "Use a positive tool ID and a short name",
        )?;
        ensure(
            (1.0..=100.).contains(&self.diameter)
                && (1.0..=25.4).contains(&self.shank)
                && (1..=8).contains(&self.flutes)
                && self.cut_length > 0.
                && self.cut_length <= self.stickout
                && self.stickout <= 150.
                && (1000..=100000).contains(&self.max_rpm),
            "Check cutting diameter, shank, flutes, cutting length, free length and RPM limit",
        )?;
        ensure(
            (1000..=self.max_rpm).contains(&self.rpm) && (1.0..=20000.).contains(&self.feed) && (1.0..=self.feed).contains(&self.entry),
            "Check tool RPM, feed and entry defaults",
        )?;
        match self.shape {
            Shape::Flat => {
                ensure(self.radius == 0. && self.tip_drop == 0. && self.pilot_diameter == 0., "A flat end mill has no form radius or pilot")?
            }
            Shape::Ball => ensure(
                (2. * self.radius - self.diameter).abs() < 0.00001 && self.tip_drop == 0. && self.pilot_diameter == 0.,
                "Use a full-radius cutter. A flat-bottom bullnose needs another section.",
            )?,
            Shape::Roundover => {
                let neck = self.diameter - 2. * self.radius;
                ensure(
                    self.radius > 0.
                        && neck >= 0.
                        && self.tip_drop >= 0.
                        && self.pilot_diameter >= 0.
                        && (self.pilot_diameter == 0. || (self.pilot_diameter + 0.1 < neck && self.tip_drop > 0.))
                        && self.cut_length >= self.radius
                        && self.tip_drop + self.radius < self.stickout,
                    "Check roundover radius, small cutting diameter, free length and the remaining pilot clearance",
                )?
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    LowerLeft,
    LowerRight,
    UpperLeft,
    UpperRight,
    Center,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stock {
    #[serde(default)]
    pub released: bool,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub left: f64,
    pub front: f64,
    pub origin: Origin,
}
impl Stock {
    pub fn zero(&self) -> [f64; 2] {
        match self.origin {
            Origin::LowerLeft => [0., 0.],
            Origin::LowerRight => [self.x, 0.],
            Origin::UpperLeft => [0., self.y],
            Origin::UpperRight => [self.x, self.y],
            Origin::Center => [self.x / 2., self.y / 2.],
        }
    }
    pub fn margins(&self, b: &Part) -> [f64; 4] {
        [self.left, self.front, self.x - self.left - b.x, self.y - self.front - b.y]
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    pub x: f64,
    pub y: f64,
    pub corner: f64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Face,
    Profile,
    #[serde(rename = "edge-finish", alias = "roundover", alias = "edge_finish")]
    EdgeFinish,
    Pocket,
    Clearing,
}

impl Kind {
    pub fn shape(self) -> Shape {
        match self {
            Self::EdgeFinish => Shape::Roundover,
            _ => Shape::Flat,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Face => "face",
            Self::Profile => "profile",
            Self::EdgeFinish => "edge-finish",
            Self::Pocket => "pocket",
            Self::Clearing => "clearing",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Face => "Face",
            Self::Profile => "Profile",
            Self::EdgeFinish => "Edge finish",
            Self::Pocket => "Pocket",
            Self::Clearing => "Adaptive clearing",
        }
    }
    pub fn code(self) -> &'static str {
        match self {
            Self::Face => "FACE",
            Self::Profile => "OUTSIDE PROFILE",
            Self::EdgeFinish => "ROUNDOVER",
            Self::Pocket => "POCKET",
            Self::Clearing => "ADAPTIVE CLEARING",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layers: Option<Layers>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutting: Option<Cutting>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<Floor>,
    pub id: u32,
    pub name: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "ProfileMode::outside")]
    pub mode: ProfileMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trace: Option<Trace>,
    pub tool: u16,
    pub override_cut: bool,
    pub rpm: u32,
    pub feed: f64,
    pub entry: f64,
    pub step: f64,
    pub stepover: f64,
    pub clockwise: bool,
    pub through: f64,
    pub tab_width: f64,
    pub tab_height: f64,
    pub tabs: u8,
    pub ramp: f64,
    pub depth: f64,
    pub lift: f64,
    pub inset: f64,
    pub turn: f64,
    pub px: f64,
    pub py: f64,
    pub width: f64,
    pub height: f64,
}
impl Operation {
    pub fn accepts(kind: Kind, mode: ProfileMode, shape: Shape) -> bool {
        if kind != Kind::Profile {
            return mode.outside() && kind.shape() == shape;
        }
        match mode {
            ProfileMode::Outside => shape == Shape::Flat,
            ProfileMode::Inset => shape == Shape::Ball,
            ProfileMode::OnLine | ProfileMode::Single => matches!(shape, Shape::Flat | Shape::Ball),
        }
    }
    pub fn outside(&self) -> bool {
        self.kind == Kind::Profile && self.mode.outside()
    }
    pub fn sketched(&self) -> bool {
        self.kind == Kind::Profile && self.mode.sketched()
    }
    pub fn trace(&self) -> Res<&Trace> {
        self.trace.as_ref().ok_or_else(|| "Select a sketch path for this profile".to_owned())
    }

    pub fn tab_count(&self, y_side: bool) -> usize {
        match (self.tabs, y_side) {
            (0, _) | (4, true) => 0,
            (6, true) => 1,
            _ => 2,
        }
    }
    pub fn defaults(kind: Kind, s: &Setup, t: &Tool) -> Self {
        let d = t.diameter;
        let ramp = (s.part.x * 0.18).min(25.);
        let inset = (d * 0.85).max(2.);
        let step = 0.5_f64.min(d * 0.3);
        Self {
            id: 0,
            layers: None,
            cutting: None,
            floor: None,
            name: kind.title().into(),
            kind,
            mode: ProfileMode::Outside,
            trace: None,
            tool: t.id,
            override_cut: false,
            rpm: t.rpm,
            feed: t.feed,
            entry: t.entry,
            step,
            stepover: d * 0.45,
            clockwise: false,
            through: 0.,
            tab_width: 8.,
            tab_height: 2.,
            tabs: 0,
            ramp,
            depth: if kind == Kind::Face { step } else { 1. },
            lift: 0.15,
            inset,
            turn: d,
            px: s.part.x * 0.25,
            py: s.part.y * 0.25,
            width: s.part.x * 0.5,
            height: s.part.y * 0.5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setup {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<Placement>,
    pub id: u32,
    pub name: String,
    pub stock: Stock,
    pub part: Part,
    #[serde(deserialize_with = "read_operations")]
    pub operations: Vec<Operation>,
}
/// Upgrade the two old strategy names while reading a v2 project. IDs and paths stay stable.
fn read_operations<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Operation>, D::Error> {
    let mut entries = Vec::<serde_json::Value>::deserialize(d)?;
    for v in &mut entries {
        // Posting review belongs to a single export. Never persist approval.
        if let Some(fields) = v.as_object_mut() {
            fields.remove("confirmed");
        }
        if v["kind"] == "groove" {
            v["kind"] = serde_json::json!("profile");
            v["mode"] = serde_json::json!("inset");
        }
    }
    entries.into_iter().map(|v| serde_json::from_value(v).map_err(serde::de::Error::custom)).collect()
}
impl Setup {
    pub fn check(&self) -> Res<()> {
        name_ok(&self.name)?;
        if let Some(p) = self.placement {
            p.check(self)?;
        }
        let b = &self.part;
        let s = &self.stock;
        ensure((1.0..=5000.).contains(&s.x) && (1.0..=5000.).contains(&s.y) && (0.1..=5000.).contains(&s.z), "Check stock size. Use millimetres.")?;
        ensure(
            b.x >= 1.
                && b.y >= 1.
                && b.corner >= 0.
                && 2. * b.corner < b.x.min(b.y)
                && s.margins(b).iter().all(|m| *m >= -1e-6 && (!s.released || m.abs() < 1e-6)),
            "Fit the part inside the stock. Check its width, height, corner radius and offsets.",
        )
    }
    /// Each operation is a separate file. Touch Z on the current top after a facing file.
    pub fn before(&self, id: u32) -> Res<f64> {
        let mut z = self.stock.z;
        for o in &self.operations {
            if o.id == id {
                return Ok(z);
            }
            if o.kind == Kind::Face {
                let end = if let Some(h) = o.layers {
                    let p = self.placement.ok_or("Edit the setup to define the part thickness")?;
                    let (start, bottom) = h.planes(self, p, o, z, None)?;
                    ensure(start >= z - 1e-6, "Check the start of the earlier facing operation")?;
                    bottom
                } else {
                    z - o.depth
                };
                ensure(end > 0. && end < z - 1e-5, "Check the earlier facing heights in this setup")?;
                z = end;
            }
        }
        Err("Select an operation in this setup".into())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub version: u8,
    pub next_setup: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<u32>,
    pub next_operation: u32,
    pub setups: Vec<Setup>,
    pub tools: Vec<Tool>,
    /// Version 2 files without a selector always mean the original provider.
    #[serde(default = "posts::legacy_id", skip_serializing_if = "posts::legacy_default")]
    pub post_id: String,
    pub machine: serde_json::Value,
    /// Geometry snapshot used only to detect changes. It never defines a toolpath.
    pub reference: Option<serde_json::Value>,
}
pub fn name_ok(name: &str) -> Res<()> {
    ensure(!name.trim().is_empty() && name.chars().count() <= 60 && !name.chars().any(char::is_control), "Use a name with 1 to 60 characters")
}
impl Default for Job {
    fn default() -> Self {
        Self {
            version: 2,
            next_setup: 1,
            focus: None,
            next_operation: 1,
            setups: vec![],
            tools: vec![],
            post_id: posts::legacy_id(),
            machine: posts::initial_settings(),
            reference: None,
        }
    }
}
impl Job {
    pub fn operation(&self, id: u32) -> Res<(&Setup, &Operation, &Tool)> {
        let (s, o) = self.setups.iter().find_map(|s| s.operations.iter().find(|o| o.id == id).map(|o| (s, o))).ok_or("Unknown operation")?;
        Ok((s, o, self.tool(o.tool)?))
    }
    pub fn tool(&self, id: u16) -> Res<&Tool> {
        self.tools.iter().find(|t| t.id == id).ok_or_else(|| format!("Add tool T{id} to the library"))
    }
    pub fn setup(&self, id: u32) -> Res<&Setup> {
        self.setups.iter().find(|s| s.id == id).ok_or("Select a setup".into())
    }
    pub fn effective(&self, id: u32) -> Res<Operation> {
        let (_, base, t) = self.operation(id)?;
        let mut o = base.clone();
        if !o.override_cut {
            o.rpm = t.rpm;
            o.feed = t.feed;
            o.entry = t.entry;
        }
        let h = self.range(id)?;
        o.depth = h.start - h.end;
        if o.outside() {
            o.through = (-h.end).max(0.);
        }
        if o.kind == Kind::EdgeFinish {
            o.lift = t.radius - o.depth;
        }
        Ok(o)
    }
    pub fn depth(&self, o: &Operation) -> Res<f64> {
        let h = self.range(o.id)?;
        Ok(h.start - h.end)
    }
    /// Structural integrity is independent of release. Incomplete setups are valid documents.
    pub fn check(&self) -> Res<()> {
        ensure(self.version == 2 && self.next_setup > 0 && self.next_operation > 0, "Check the CAM project version and ID counters")?;
        ensure(self.tools.len() <= 255 && self.setups.len() <= 128, "Use up to 255 tools and 128 setups per project")?;
        let mut tools = BTreeSet::new();
        for t in &self.tools {
            t.check()?;
            ensure(tools.insert(t.id), "Tool numbers must be unique")?;
        }
        let mut setups = BTreeSet::new();
        let mut ops = BTreeSet::new();
        for s in &self.setups {
            s.check()?;
            ensure(s.id > 0 && s.id < self.next_setup && setups.insert(s.id), "Check setup IDs")?;
            for o in &s.operations {
                name_ok(&o.name)?;
                ensure(
                    (o.mode.outside() || o.kind == Kind::Profile) && o.trace.is_some() == o.sketched(),
                    "Check the profile shape and sketch reference",
                )?;
                if let Some(f) = &o.floor {
                    ensure(
                        o.kind == Kind::Pocket
                            && f.radius >= 0.
                            && 2. * f.radius < f.width.min(f.height)
                            && [f.x - o.px, f.y - o.py, f.width - o.width, f.height - o.height].into_iter().all(|d| d.abs() < 0.00001),
                        "Reselect the pocket floor to refresh its boundary",
                    )?;
                }
                if let Some(trace) = &o.trace {
                    trace.validate()?;
                }
                ensure(o.id > 0 && o.id < self.next_operation && ops.insert(o.id), "Check operation IDs")?;
                ensure(tools.contains(&o.tool), "An operation refers to a missing tool")?;
            }
        }
        ensure(ops.len() <= 255, "Use up to 255 operations per project")?;
        let limits = self.limits()?;
        for s in &self.setups {
            ensure(
                [s.stock.x, s.stock.y, s.stock.z].iter().zip(limits.stock_max).all(|(&d, max)| d <= max),
                "Stock dimensions exceed the post limits",
            )?;
        }
        Ok(())
    }
    pub fn limits(&self) -> Res<cam_postprocess::Limits> {
        posts::get(&self.post_id)?.validate(&self.machine)
    }
    pub fn validate_cut(&self, id: u32) -> Res<()> {
        let (s, _, t) = self.operation(id)?;
        let o = self.effective(id)?;
        let b = &s.part;
        let depth = self.depth(&o)?;
        let z = s.before(id)?;
        let h = self.range(id)?;
        let choices = o.options(t);
        choices.check(&o, t, depth)?;
        let ramp = o.entry_distance(t);
        ensure(h.start <= h.retract + 1e-6, "Lower the top height below retract")?;
        ensure(h.end <= z, "Move the bottom height below the stock top")?;
        ensure(Operation::accepts(o.kind, o.mode, t.shape), &format!("Choose a compatible cutter for {}", o.name))?;
        let limits = self.limits()?;
        ensure(
            (limits.rpm[0]..=limits.rpm[1]).contains(&o.rpm)
                && o.rpm <= t.max_rpm
                && (1.0..=limits.max_feed).contains(&o.feed)
                && (1.0..=o.feed).contains(&o.entry)
                && (0.05..=t.diameter).contains(&o.step)
                && (depth / o.step).ceil() <= 128.,
            "Check speed, feed, entry and maximum stepdown. Use up to 128 passes.",
        )?;
        ensure(depth >= 0.001 && (o.outside() || h.end > t.tip_drop), "Check the depth and remaining stock thickness")?;
        ensure(z - h.end <= t.cut_length + 1e-6 && z - h.end + t.tip_drop + 1. < t.stickout, "Check cutting length and holder clearance")?;
        if matches!(o.kind, Kind::Face | Kind::Pocket) && !o.adaptive(t) {
            let h = if o.kind == Kind::Face { s.stock.y } else { o.height };
            ensure(
                o.stepover >= 0.1 && o.stepover <= 0.95 * t.diameter && (h / o.stepover).ceil() * (depth / o.step).ceil() < 30000.,
                "Check stepover and pass count",
            )?;
        }
        match o.kind {
            Kind::Face => {}
            Kind::Clearing => {
                ensure(
                    !s.stock.released && s.stock.margins(b).iter().all(|m| *m >= t.diameter * 0.5),
                    "Allow at least one cutter radius around all four sides of the part",
                )?;
            }
            Kind::Profile if o.mode.outside() => {
                ensure(s.stock.margins(b).iter().all(|m| *m >= t.diameter + 1.), "Leave enough waste for the full slot and a connected frame")?;
                ensure(
                    (0.0..=1.5).contains(&o.through)
                        && matches!(o.tabs, 0 | 4 | 6 | 8)
                        && (o.tabs == 0
                            || h.end < o.tab_height - 0.001 && (1.0..=60.).contains(&o.tab_width) && (0.5..=z / 2.).contains(&o.tab_height)),
                    "Check spoilboard allowance and tabs. Use 0, 4, 6 or 8 tabs.",
                )?;
            }
            Kind::EdgeFinish => {
                ensure(
                    o.lift >= -1e-6 && o.lift < t.radius && b.corner >= t.radius && (h.start - z).abs() < 1e-5,
                    "Check the height adjustment and the part corner radius",
                )?;
                ensure(
                    s.stock.released && s.stock.margins(b).iter().all(|m| m.abs() < 0.0001),
                    "Use exposed edges. Set the stock footprint to the released part.",
                )?;
            }
            Kind::Profile => {
                if t.shape == Shape::Ball {
                    ensure(depth < t.radius, "Keep a ball profile shallower than its radius")?;
                }
                let mut shoulder: f64 = 0.;
                for r in s.operations.iter().filter(|r| r.kind == Kind::EdgeFinish) {
                    let edge = self.tool(r.tool)?.radius;
                    let r = self.effective(r.id)?;
                    ensure(r.lift >= 0. && r.lift < edge, "Check the edge lift")?;
                    shoulder = shoulder.max(edge - (r.lift * (2. * edge - r.lift)).sqrt());
                }
                let width = if t.shape == Shape::Ball { (depth * (2. * t.radius - depth)).sqrt() } else { t.diameter / 2. };
                let margin = width + shoulder + 0.25;
                if o.sketched() {
                    let trace = o.trace()?;
                    ensure(o.mode != ProfileMode::Single || trace.curves.len() == 1, "Pick a single curve for this profile")?;
                    ensure(
                        ramp < trace.length() && trace.points.len() as f64 * (depth / o.step).ceil() <= 30000.,
                        "Shorten the ramp or reduce the number of profile moves",
                    )?;
                    ensure(
                        trace.points.iter().all(|p| crate::review::distance(p[0], p[1], b.x, b.y, b.corner) < -margin - 0.004),
                        "The sketch path or cutter reaches the part edge or the edge finish",
                    )?;
                } else {
                    ensure(
                        o.turn > t.radius && o.inset + o.turn < b.x.min(b.y) / 2. && o.inset + o.turn >= b.corner,
                        "Keep the profile inside the part. Use a turn larger than the cutter radius.",
                    )?;
                    ensure(o.inset > margin, "The inside profile meets the outside edge or roundover. Increase the inset.")?;
                }
            }
            Kind::Pocket => {
                ensure(
                    o.px >= 0.
                        && o.py >= 0.
                        && o.width > t.diameter + 1.
                        && o.height > t.diameter + 0.1
                        && o.px + o.width <= b.x
                        && o.py + o.height <= b.y
                        && (ramp <= o.width - t.diameter || o.adaptive(t)),
                    "Fit the pocket and ramp inside the part. The pocket corners use the cutter radius.",
                )?;
                if let Some(f) = &o.floor {
                    ensure(f.radius <= 1e-6 || f.radius >= t.diameter / 2. - 1e-5, "Choose a cutter that fits the selected inside corners")?;
                    ensure(h.end >= self.placement(s).floor(s) + f.z - 1e-6, "The selected floor would be cut below its surface")?;
                }
                if choices.entry_type == Entry::Helix {
                    ensure(choices.helix_diameter + t.diameter <= o.width.min(o.height), "The helix must fit inside the pocket")?;
                }
                for x in [o.px, b.x - o.px - o.width] {
                    for y in [o.py, b.y - o.py - o.height] {
                        ensure(
                            libm::hypot((b.corner - x).max(0.), (b.corner - y).max(0.)) <= b.corner + 1e-7,
                            "The pocket extends beyond a rounded corner",
                        )?;
                    }
                }
            }
        }
        Ok(())
    }
    pub fn ready(&self, id: u32) -> Res<()> {
        self.check()?;
        self.validate_cut(id)?;
        let (_, _, t) = self.operation(id)?;
        ensure(t.verified, &format!("Verify T{} ({}) in the tool library before posting", t.id, t.name))
    }
}
