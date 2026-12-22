//! Resolve a native SketchCurve/Profile pick to a connected XY tool-centre path.
//! Read the solved sketch in world coordinates. The setup supplies placement and Z.
use crate::{Res, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::f64::consts::TAU;
pub type XY = [f64; 2];
const EPS: f64 = 1e-5;
const CHORD: f64 = 0.004;
const POINT_LIMIT: usize = 4096;
pub fn distance(a: XY, b: XY) -> f64 {
    libm::hypot(a[0] - b[0], a[1] - b[1])
}
pub fn between(a: XY, b: XY, t: f64) -> XY {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Default, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProfileMode {
    #[default]
    Outside,
    OnLine,
    Single,
    Inset,
}
impl ProfileMode {
    pub fn sketched(self) -> bool {
        matches!(self, Self::OnLine | Self::Single)
    }
    pub fn outside(&self) -> bool {
        *self == Self::Outside
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Trace {
    pub sketch: u64,
    pub name: String,
    pub seed: String,
    pub index: Option<usize>,
    pub curves: Vec<String>,
    pub points: Vec<XY>,
}
impl Trace {
    pub fn validate(&self) -> Res<()> {
        ensure(
            self.sketch > 0
                && self.name.len() <= 250
                && !self.seed.is_empty()
                && self.curves.iter().any(|x| x == &self.seed)
                && self.curves.len() <= 256
                && self.curves.iter().all(|x| !x.is_empty() && x.len() <= 128),
            "Check the selected sketch curves",
        )?;
        ensure(
            (2..=POINT_LIMIT).contains(&self.points.len())
                && self.points.iter().flatten().all(|x| x.abs() < 1e6)
                && self.points.windows(2).all(|w| distance(w[0], w[1]) > 1e-6),
            "Check the sketch path length and point count",
        )
    }
    pub fn closed(&self) -> bool {
        self.points.first() == self.points.last()
    }
    pub fn length(&self) -> f64 {
        self.points.windows(2).map(|w| distance(w[0], w[1])).sum()
    }
    pub fn unchanged(&self, other: &Self) -> bool {
        self.sketch == other.sketch
            && self.seed == other.seed
            && self.curves == other.curves
            && self.points.len() == other.points.len()
            && self.points.iter().zip(&other.points).all(|(&a, &b)| distance(a, b) < 1e-6)
    }
    /// Independent check on decoded XY. The line segment must lie on the selected chain.
    pub fn contains(&self, p: XY) -> bool {
        self.points.windows(2).any(|w| {
            let [a, b] = [w[0], w[1]];
            if (0..2).any(|k| p[k] < a[k].min(b[k]) - 0.0001 || p[k] > a[k].max(b[k]) + 0.0001) {
                return false;
            }
            let [x, y] = [b[0] - a[0], b[1] - a[1]];
            let q = ((p[0] - a[0]) * x + (p[1] - a[1]) * y) / (x * x + y * y);
            distance(p, between(a, b, q.clamp(0., 1.))) <= 0.0001
        })
    }
}
fn read<T: serde::de::DeserializeOwned>(x: &Value) -> Res<T> {
    serde_json::from_value(x.clone()).map_err(|_| "Check sketch geometry and reference".to_owned())
}
fn id(x: &Value) -> Res<&str> {
    x["id"].as_str().ok_or_else(|| "Select a sketch curve".into())
}
pub fn pick(v: &Value) -> Res<u64> {
    ensure(matches!(v["type"].as_str(), Some("profile" | "external_sketch_curve" | "sketch_curve")), "Pick a sketch curve or a sketch profile")?;
    v["sketch"].as_u64().filter(|x| *x > 0).ok_or_else(|| "Pick a curve in a sketch".into())
}
struct Segment {
    id: String,
    pts: Vec<XY>,
}
fn segment(c: &Value) -> Res<Segment> {
    let id = id(c)?.to_owned();
    let kind = c["type"].as_str().unwrap_or("");
    if kind == "line" {
        let (a, b) = (read(&c["start_at"])?, read(&c["end_at"])?);
        ensure(distance(a, b) > EPS, "The sketch has a zero length line")?;
        return Ok(Segment { id, pts: vec![a, b] });
    }
    ensure(matches!(kind, "arc" | "circle"), "Select lines, circular arcs or circles in a planar sketch")?;
    let center: XY = read(&c["center_at"])?;
    let radius: f64 = read(&c["radius"])?;
    ensure((0.01..=5000.).contains(&radius), "Check the sketch arc radius")?;
    let (a, b) = if kind == "circle" {
        let q = [center[0] + radius, center[1]];
        (q, q)
    } else {
        (read(&c["start_at"])?, read(&c["end_at"])?)
    };
    ensure((distance(center, a) - radius).abs() < EPS && (distance(center, b) - radius).abs() < EPS, "The sketch arc is not solved")?;
    let angle = |xy: XY| libm::atan2(xy[1] - center[1], xy[0] - center[0]);
    let start = angle(a);
    let sweep = if kind == "circle" { TAU } else { (angle(b) - start).rem_euclid(TAU) };
    ensure(sweep > 1e-9, "Check arc endpoints")?;
    let steps = (sweep / (2. * libm::acos(radius / (radius + CHORD)))).ceil().max(2.) as usize;
    ensure(steps <= POINT_LIMIT, "Simplify the sketch arc")?;
    let mut pts = vec![a];
    for k in 1..steps {
        let u = start + sweep * (k as f64 / steps as f64);
        pts.push([center[0] + radius * libm::cos(u), center[1] + radius * libm::sin(u)]);
    }
    pts.push(b);
    Ok(Segment { id, pts })
}
/// A chain may go in either direction. Refuse a fork instead of guessing which edge the user meant.
fn extend(out: &mut Vec<XY>, keys: &mut Vec<String>, free: &mut Vec<Segment>) -> Res<()> {
    loop {
        let end = *out.last().unwrap();
        let mut next = None;
        for (i, s) in free.iter().enumerate() {
            let a = distance(s.pts[0], end) < EPS;
            let b = distance(*s.pts.last().unwrap(), end) < EPS;
            if a || b {
                ensure(next.is_none() && a != b, "The sketch branches. Pick one curve or a closed profile.")?;
                next = Some((i, b));
            }
        }
        let Some((i, back)) = next else { break };
        let mut s = free.remove(i);
        if back {
            s.pts.reverse()
        }
        keys.push(s.id);
        out.extend(s.pts.into_iter().skip(1));
        ensure(out.len() <= POINT_LIMIT, "Simplify the sketch chain")?;
        if distance(*out.last().unwrap(), out[0]) < EPS {
            break;
        }
    }
    Ok(())
}

pub fn resolve(sk: &Value, pick_value: &Value, mode: ProfileMode, base: XY) -> Res<Trace> {
    let sid = pick(pick_value)?;
    ensure(sk["id"] == sid && sk["status"] == "solved", "Choose a solved sketch")?;
    let plane = &sk["world_plane"];
    let origin: [f64; 3] = read(&plane["origin"])?;
    let u: [f64; 3] = read(&plane["x_dir"])?;
    let v: [f64; 3] = read(&plane["y_dir"])?;
    ensure(
        u[2].abs() < 1e-8 && v[2].abs() < 1e-8 && ((u[0] * v[1] - u[1] * v[0]).abs() - 1.).abs() < 1e-8,
        "Use a sketch parallel to the setup XY plane",
    )?;
    let all = sk["curves"].as_array().ok_or("The sketch has no curves")?;
    ensure(all.len() <= 512, "Use a sketch with at most 512 curves")?;
    let index = if pick_value["type"] == "profile" {
        ensure(mode == ProfileMode::OnLine, "Pick a single curve instead of the whole profile")?;
        Some(read::<usize>(&pick_value["index"])?)
    } else {
        None
    };
    let active = if let Some(i) = index {
        let profile = sk["profiles"].as_array().and_then(|ps| ps.iter().find(|p| p["index"] == i)).ok_or("Select the sketch profile again")?;
        Some(read::<Vec<String>>(&profile["curves"])?)
    } else {
        None
    };
    let wanted = active.as_ref().and_then(|v| v.first()).map(String::as_str).or_else(|| pick_value["id"].as_str()).unwrap_or("");
    let single = mode == ProfileMode::Single;
    let mut free = Vec::new();
    let mut samples = 0;
    for c in all {
        if c["construction"] == true {
            continue;
        }
        let name = id(c)?;
        if single && name != wanted || active.as_ref().is_some_and(|v| !v.iter().any(|s| s == name)) {
            continue;
        }
        let geom = segment(c)?;
        samples += geom.pts.len();
        ensure(samples <= 16384 && free.len() < 256, "Simplify the sketch or select a single curve")?;
        free.push(geom);
    }
    let chosen = if wanted.is_empty() && !free.is_empty() {
        0
    } else {
        free.iter().position(|s| s.id == wanted).ok_or("Pick a visible, non-construction sketch curve")?
    };
    let start = free.remove(chosen);
    let mut points = start.pts;
    let seed = start.id;
    let mut curves = vec![seed.clone()];
    if !single && distance(points[0], *points.last().unwrap()) >= EPS {
        extend(&mut points, &mut curves, &mut free)?;
        if distance(points[0], *points.last().unwrap()) >= EPS {
            points.reverse();
            curves.reverse();
            extend(&mut points, &mut curves, &mut free)?;
            points.reverse();
            curves.reverse();
        }
    }
    if active.is_some() || wanted.is_empty() {
        ensure(free.is_empty(), "The sketch has separate paths. Pick one in the viewport.")?;
    }
    if distance(points[0], *points.last().unwrap()) < EPS {
        *points.last_mut().unwrap() = points[0];
        if !single {
            ensure(
                !free.iter().any(|s| distance(s.pts[0], points[0]) < EPS || distance(*s.pts.last().unwrap(), points[0]) < EPS),
                "The sketch branches. Pick a closed profile.",
            )?;
        }
    } else {
        ensure(active.is_none(), "The profile loop is not closed")?;
    }
    for p in &mut points {
        *p = std::array::from_fn(|k| origin[k] + p[0] * u[k] + p[1] * v[k] - base[k]);
    }
    let trace = Trace { sketch: sid, name: sk["name"].as_str().unwrap_or("Sketch").chars().take(60).collect(), seed, index, curves, points };
    trace.validate()?;
    Ok(trace)
}

impl Trace {
    pub fn pick_value(&self) -> Value {
        if let Some(index) = self.index {
            serde_json::json!({"type":"profile","sketch":self.sketch,"index":index})
        } else {
            serde_json::json!({"type":"sketch_curve","sketch":self.sketch,"id":self.seed})
        }
    }

    /// A ramp follows the real path, even through corners. Retrace the ramp at
    /// cutting depth on an open chain. Finish a loop by overlapping the ramp.
    pub fn traverse(&self, ramp: f64, reverse: bool) -> Res<Vec<(XY, f64)>> {
        self.validate()?;
        let mut pts = self.points.clone();
        let closed = self.closed();
        let area = pts.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum::<f64>();
        if reverse ^ (closed && area < 0.) {
            pts.reverse()
        }
        let lead = distance(pts[0], pts[1]);
        let straight = closed && lead > ramp + 1.;
        if straight {
            let a = between(pts[0], pts[1], 0.5 - ramp * 0.5 / lead);
            pts[0] = a;
            pts.push(a);
        }
        let mut run = vec![(pts[0], 0.)];
        let mut along = 0.;
        let mut finish = None;
        for (k, pair) in pts.windows(2).enumerate() {
            let d = distance(pair[0], pair[1]);
            if along + d >= ramp - 1e-9 {
                run.push((between(pair[0], pair[1], ((ramp - along) / d).clamp(0., 1.)), 1.));
                finish = Some(k + 1);
                break;
            }
            along += d;
            run.push((pair[1], along / ramp));
        }
        let k = finish.ok_or("Shorten the ramp to fit the selected path")?;
        let start = run.clone();
        if closed {
            run.extend(pts[k..pts.len() - usize::from(straight)].iter().map(|&p| (p, 1.)));
            run.extend(start.iter().skip(1).map(|&(p, _)| (p, 1.)));
        } else {
            run.extend(start.iter().rev().skip(1).map(|&(p, _)| (p, 1.)));
            run.extend(pts.iter().skip(1).map(|&p| (p, 1.)));
        }
        Ok(run)
    }
}
