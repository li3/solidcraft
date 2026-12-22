//! Controller-neutral toolpaths and a post provider interface. No controller
//! dialect, hooks, device commands or file access belong to the registry.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Move {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Zero selects rapid. Every cutting block carries an explicit feed.
    pub f: f64,
}
#[derive(Clone, Debug)]
pub struct Path {
    pub origin: Datum,
    /// Physical height of the stock surface in work coordinates.
    pub surface_z: f64,
    pub zero_z: &'static str,
    pub diameter: f64,
    pub stock_xy: [f64; 2],
    pub id: u32,
    pub setup: u32,
    pub strategy: &'static str,
    pub tool: u16,
    pub rpm: u32,
    pub clearance: f64,
    pub moves: Vec<Move>,
}
#[derive(Debug, Clone, Copy)]
pub enum Datum {
    FrontLeft,
    FrontRight,
    BackLeft,
    BackRight,
    Center,
}

pub fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.00005001
}
pub fn trace_ok(m: &[Move], clear: f64) -> Result<()> {
    let Some(first) = m.first() else {
        return Err("Empty motion list".into());
    };
    if m.len() < 4
        || m.len() > 120000
        || first.f != 0.
        || !close(first.z, clear)
        || !m.last().is_some_and(|v| close(v.z, clear) && v.f == 0.)
        || !m.iter().any(|v| v.f > 0. && v.z < clear)
    {
        return Err("Check first move, cut and final retract".into());
    }
    for (i, b) in m.iter().enumerate() {
        if ![b.x, b.y, b.z].iter().all(|v| v.is_finite() && v.abs() < 10000.)
            || !(b.f == 0. || (1.0..=30000.).contains(&b.f))
            || b.z > clear + 0.000051
        {
            return Err(format!("Move {i} has an invalid coordinate or feed"));
        }
        if i > 0 && b.f == 0. {
            let a = &m[i - 1];
            if !close(b.z, clear) || (!close(a.z, clear) && (a.x != b.x || a.y != b.y)) {
                return Err(format!("Move {i} is a rapid below clearance"));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub clearance: f64,
    pub stock_max: [f64; 3],
    pub rpm: [u32; 2],
    pub max_feed: f64,
}

pub trait PostProcessor: Sync {
    fn id(&self) -> &'static str;
    fn descriptor(&self) -> Result<Value>;
    fn defaults(&self) -> Value;
    fn validate(&self, settings: &Value) -> Result<Limits>;
    fn fields(&self, settings: &Value, form: &str, params: &Value) -> Result<Value>;
    fn edit(&self, settings: &Value, form: &str, params: &Value) -> Result<Value>;
    fn emit(&self, path: &Path, settings: &Value) -> Result<String>;
    fn decode(&self, path: &Path, settings: &Value, text: &str) -> Result<Vec<Move>>;
}

pub struct Registry<'a> {
    entries: &'a [&'a dyn PostProcessor],
}
impl<'a> Registry<'a> {
    pub fn new(entries: &'a [&'a dyn PostProcessor]) -> Result<Self> {
        let mut seen = BTreeSet::new();
        for post in entries {
            let id = post.id();
            if id.is_empty()
                || id.len() > 64
                || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
                || !seen.insert(id)
            {
                return Err("Invalid or duplicate post ID".into());
            }
        }
        Ok(Self { entries })
    }
    pub fn find(&self, id: &str) -> Result<&'a dyn PostProcessor> {
        self.entries
            .iter()
            .copied()
            .find(|p| p.id() == id)
            .ok_or_else(|| format!("Post processor {id} is unavailable. Install the matching package."))
    }
    pub fn descriptors(&self) -> Result<Vec<Value>> {
        self.entries
            .iter()
            .map(|post| {
                let d = post.descriptor()?;
                if d["id"] != post.id() || d["api"] != 1 || !d["name"].is_string() || !d["settings"].is_object() {
                    return Err("Incompatible post description".into());
                }
                post.validate(&post.defaults())?;
                Ok(d)
            })
            .collect()
    }
    /// A provider cannot silently change a move, reorder a program or omit a retract.
    /// The CAM layer also checks the work envelope and the strategy's invariants.
    pub fn compile(&self, id: &str, settings: &Value, path: &Path) -> Result<Program> {
        let post = self.find(id)?;
        let limits = post.validate(settings)?;
        if !path.surface_z.is_finite()
            || !path.clearance.is_finite()
            || path.surface_z < -0.000001
            || path.surface_z > limits.stock_max[2] + 0.000001
            || path.clearance - path.surface_z < limits.clearance - 0.000001
            || !(limits.rpm[0]..=limits.rpm[1]).contains(&path.rpm)
            || path.moves.iter().any(|m| m.f > limits.max_feed)
            || path.stock_xy.iter().zip(limits.stock_max).any(|(&d, max)| d <= 0. || d > max)
        {
            return Err("Path outside post limits".into());
        }
        trace_ok(&path.moves, path.clearance)?;
        let nc = post.emit(path, settings)?;
        if nc.is_empty() || nc.len() > 8_000_000 {
            return Err("Unexpected program size".into());
        }
        let moves = post.decode(path, settings, &nc)?;
        if moves.len() != path.moves.len()
            || moves
                .iter()
                .zip(&path.moves)
                .any(|(a, b)| !close(a.x, b.x) || !close(a.y, b.y) || !close(a.z, b.z) || !close(a.f, b.f) || (a.f == 0.) != (b.f == 0.))
        {
            return Err("Decoded program does not match the requested path".into());
        }
        trace_ok(&moves, path.clearance)?;
        Ok(Program { nc, moves })
    }
}
#[derive(Debug)]
pub struct Program {
    pub nc: String,
    pub moves: Vec<Move>,
}
