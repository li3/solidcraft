//! Check decoded coordinates, independently of the path builder.
use crate::{Res, ensure, job::*, planner};
use cam_postprocess::Move;
use serde::Serialize;
use serde_json::{Value, json};
#[derive(Debug, Serialize)]
pub struct Review {
    pub id: u32,
    pub label: String,
    pub setup: String,
    pub tool: u16,
    pub moves: Vec<Move>,
    pub min: [f64; 3],
    pub max: [f64; 3],
    pub feed_minutes: f64,
    pub travel: f64,
    pub passes: usize,
    pub tabs: Vec<[f64; 3]>,
    pub cut: Operation,
    pub stock: Stock,
    pub part: Part,
    pub setup_id: u32,
    pub depth: f64,
    pub ready: bool,
}
pub struct Program {
    pub report: Review,
    pub nc: String,
}
/// Signed distance from an exact rounded rectangle. Negative means inside.
pub(crate) fn distance(x: f64, y: f64, w: f64, h: f64, r: f64) -> f64 {
    let u = (x - w / 2.).abs() - w / 2. + r;
    let v = (y - h / 2.).abs() - h / 2. + r;
    libm::hypot(u.max(0.), v.max(0.)) + u.max(v).min(0.) - r
}
fn check_tabs(b: &Part, thickness: f64, t: &Tool, o: &Operation, m: &[Move], org: [f64; 2]) -> Res<Vec<[f64; 3]>> {
    let mut points = vec![];
    let radius = t.diameter / 2.;
    let ceiling = -thickness + o.tab_height;
    for axis in 0..2 {
        let length = if axis == 0 { b.x } else { b.y };
        let across = if axis == 0 { b.y } else { b.x };
        let n = o.tab_count(axis == 1);
        for i in 0..n {
            let u = b.corner + (length - 2. * b.corner) * (i as f64 + 0.5) / (n as f64);
            for v in [-radius, across + radius] {
                let (x, y) = if axis == 0 { (u, v) } else { (v, u) };
                let x = x + org[0];
                let y = y + org[1];
                let half = o.tab_width / 2. + radius;
                // Bound every segment that can reach the flat tab. Include
                // the cutter footprint on the approach and departure slopes.
                let mut flat = false;
                for pair in m.windows(2) {
                    let (a, c) = (pair[0], pair[1]);
                    let (p, q, perp, perq) = if axis == 0 { (a.x - x, c.x - x, a.y - y, c.y - y) } else { (a.y - y, c.y - y, a.x - x, c.x - x) };
                    if perp.abs() > 0.001 || perq.abs() > 0.001 {
                        continue;
                    }
                    if p.min(q) < half - 0.0002 && p.max(q) > -half + 0.0002 {
                        ensure(a.z.min(c.z) >= ceiling - 0.0001, "A pass cuts into a tab")?;
                        if p.min(q) <= -half + 0.0002 && p.max(q) >= half - 0.0002 && (a.z - ceiling).abs() < 0.0001 && (c.z - ceiling).abs() < 0.0001
                        {
                            flat = true
                        }
                    }
                }
                ensure(flat, "The final pass did not leave a full tab")?;
                points.push([x, y, axis as f64]);
            }
        }
    }
    Ok(points)
}
pub fn verify(j: &Job, id: u32, m: Vec<Move>) -> Res<Review> {
    j.check()?;
    let (s, _, t) = j.operation(id)?;
    let o = j.effective(id)?;
    j.validate_cut(id)?;
    let b = &s.part;
    let mut stock = s.stock.clone();
    stock.z = s.before(id)?;
    let [ox, oy] = stock.zero();
    let org = [stock.left - ox, stock.front - oy];
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    let mut feed_minutes = 0.;
    let mut travel = 0.;
    let mut rows = Vec::new();
    let mut passes = 0;
    let h = j.range(id)?;
    let limit = h.end - h.zero - t.tip_drop;
    for (i, p) in m.iter().enumerate() {
        for (k, v) in [p.x, p.y, p.z].iter().enumerate() {
            min[k] = min[k].min(*v);
            max[k] = max[k].max(*v);
        }
        if i == 0 {
            continue;
        }
        let a = m[i - 1];
        let len = libm::hypot(libm::hypot(p.x - a.x, p.y - a.y), p.z - a.z);
        travel += len;
        if p.f == 0. {
            if a.f > 0. {
                passes += 1
            }
            continue;
        }
        feed_minutes += len / p.f;
        ensure(p.z >= limit - 0.00006, "Tool tip exceeds the permitted depth")?;
        let (x, y) = (p.x - org[0], p.y - org[1]);
        let r = t.diameter / 2.;
        match o.kind {
            Kind::Face => {
                if (p.z - limit).abs() < 0.00006
                    && (a.z - p.z).abs() < 1e-6
                    && a.y == p.y
                    && a.x.min(p.x) + ox < -r
                    && a.x.max(p.x) + ox > stock.x + r
                {
                    rows.push(p.y + oy)
                }
                if (p.z - a.z).abs() > 0.00001 {
                    ensure(p.x + ox < -r || p.x + ox > stock.x + r, "Facing entry touches stock")?
                }
            }
            Kind::Profile if o.sketched() => {
                let trace = o.trace()?;
                for f in [0., 0.5, 1.] {
                    let xy = [x + f * (a.x - p.x), y + f * (a.y - p.y)];
                    ensure(trace.contains(xy), "Posted motion leaves the selected sketch path")?;
                }
            }
            Kind::Profile if !o.outside() => {
                for f in [0., 0.5, 1.] {
                    let d = distance(x + f * (a.x - p.x) - o.inset, y + f * (a.y - p.y) - o.inset, b.x - 2. * o.inset, b.y - 2. * o.inset, o.turn);
                    ensure(d.abs() <= 0.0041, "On-line profile differs from the design")?;
                }
            }
            Kind::Profile | Kind::EdgeFinish => {
                let wall = if o.kind == Kind::Profile { r } else { r - t.radius };
                // On a straight or tangent segment the midpoint catches a chord gouge.
                for f in [0., 0.5, 1.] {
                    let d = distance(x + f * (a.x - p.x), y + f * (a.y - p.y), b.x, b.y, b.corner);
                    ensure(d >= wall - 0.0001, "The outside path crosses the nominal wall")?;
                    if o.kind == Kind::Profile {
                        ensure(d <= wall + 0.0041, "Profile exceeds chord allowance")?
                    }
                }
            }
            Kind::Clearing => {
                let d = distance(x, y, b.x, b.y, b.corner);
                ensure(d >= r - 0.0001, "The clearing path touches the protected part")?;
                for f in [0.25, 0.5, 0.75] {
                    ensure(distance(x + f * (a.x - p.x), y + f * (a.y - p.y), b.x, b.y, b.corner) >= r - 0.0001, "A clearing link crosses the part")?;
                }
            }
            Kind::Pocket => {
                let (u, v) = (x - o.px, y - o.py);
                ensure(
                    u >= r - 0.0001 && v >= r - 0.0001 && u <= o.width - r + 0.0001 && v <= o.height - r + 0.0001,
                    "A pocket move crosses a wall",
                )?;
                if let Some(f) = &o.floor {
                    ensure(distance(u, v, o.width, o.height, f.radius.max(r)) <= -r + 0.00011, "The cutter crosses a pocket corner")?;
                }
                if (p.z - limit).abs() < 0.00006 && (p.z - a.z).abs() < 1e-6 && a.y == p.y && (a.x - p.x).abs() >= o.width - 2. * r - 0.0001 {
                    rows.push(v - r);
                }
            }
        }
    }
    ensure((min[2] - limit).abs() <= 0.00006 && passes > 0, "The final pass is incomplete")?;
    ensure(max[0] - min[0] < 1219.2 && max[1] - min[1] < 1219.2, "Path exceeds the nominal table span")?;
    if o.kind == Kind::Face {
        ensure(
            rows.first().is_some_and(|y| y.abs() < 0.0001)
                && rows.last().is_some_and(|y| (y - stock.y).abs() < 0.0001)
                && rows.windows(2).all(|w| w[1] > w[0] && w[1] - w[0] <= o.stepover + 0.00011),
            "The final rows do not cover the face",
        )?;
    }
    if o.kind == Kind::Pocket && !o.adaptive(t) && o.floor.as_ref().is_none_or(|f| f.radius <= t.diameter / 2. + 1e-5) {
        rows.sort_by(f64::total_cmp);
        ensure(
            rows.first().is_some_and(|y| y.abs() < 0.0001)
                && rows.last().is_some_and(|y| (y - o.height + t.diameter).abs() < 0.0001)
                && rows.windows(2).all(|w| w[1] - w[0] <= o.stepover + 0.0002),
            "Incomplete pocket floor",
        )?;
    }
    let tabs = if o.outside() { check_tabs(b, h.zero, t, &o, &m, org)? } else { vec![] };
    Ok(Review {
        id,
        label: o.name.clone(),
        setup: s.name.clone(),
        setup_id: s.id,
        part: b.clone(),
        depth: j.depth(&o)?,
        tool: t.id,
        moves: m,
        min,
        max,
        feed_minutes,
        travel,
        passes,
        tabs,
        cut: o,
        stock,
        ready: j.ready(id).is_ok(),
    })
}
pub fn generate(j: &Job, id: u32) -> Res<Program> {
    let path = planner::plan(j, id)?;
    let cam_postprocess::Program { nc, moves: m } = crate::posts::registry()?.compile(&j.post_id, &j.machine, &path)?;
    let report = verify(j, id, m)?;
    Ok(Program { report, nc })
}
pub fn simulate(j: &Job) -> Res<Value> {
    j.check()?;
    let mut ops = vec![];

    let mut total = 0;
    for s in &j.setups {
        for o in &s.operations {
            let r = generate(j, o.id).map_err(|e| format!("{} / {} • {e}", s.name, o.name))?.report;
            total += r.moves.len();
            ensure(total <= 100000, "For this long project, simulate individual operations")?;
            ops.push(r);
        }
    }
    ensure(!ops.is_empty(), "Add an operation to simulate")?;
    Ok(json!({"job":j,"ops":ops}))
}
pub fn filename(j: &Job, id: u32) -> Res<String> {
    let (s, o, t) = j.operation(id)?;
    let seq = j.setups.iter().flat_map(|s| &s.operations).position(|o| o.id == id).ok_or("Unknown operation")? + 1;
    Ok(format!("{seq:02}-S{}-OP{}-{}-T{}", s.id, o.id, o.kind.key(), t.id))
}
