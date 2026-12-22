//! Resolve a picked floor against the host's exact faces and edges. An
//! enclosing box alone is never permission to clear the material inside it.
use crate::{Res, ensure};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::f64::consts::PI;
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Floor {
    pub body: String,
    pub face: String,
    pub z: f64,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub radius: f64,
}
const UNSUPPORTED: &str = "Select a single horizontal rectangular floor with straight sides and equal corner radii, without holes or islands.";
fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.00001
}
fn number(v: &Value) -> Res<f64> {
    v.as_f64().ok_or_else(|| "The surface has incomplete geometric data".into())
}
impl Floor {
    pub fn resolve(faces: &Value, edges: &Value, pick: &Value, base: [f64; 3]) -> Res<Self> {
        let body = faces["body"].as_str().ok_or("Pick a face on the model")?;
        ensure(pick["body"] == body && edges["body"] == body, "Reselect the floor on the reference body")?;
        let all = faces["faces"].as_array().ok_or("Select a planar face")?;
        let matches = |f: &&Value| {
            if let Some(name) = pick["name"].as_str() {
                f["name"] == name
            } else if let Some(n) = pick["index"].as_u64().or_else(|| pick["face"].as_u64()) {
                f["index"] == n
            } else {
                false
            }
        };
        let mut candidates = all.iter().filter(matches);
        let f = candidates.next().ok_or("Reselect a floor face in the viewport")?;
        ensure(
            candidates.next().is_none() && f["exact"] == true && f["surface_type"] == "plane" && number(&f["plane_normal"][2])? > 1. - 1e-10,
            UNSUPPORTED,
        )?;
        let name = f["name"].as_str().filter(|s| !s.is_empty()).ok_or("Use a named face")?;
        ensure(all.iter().filter(|a| a["name"] == name).count() == 1, UNSUPPORTED)?;
        let z = number(&f["centroid"][2])?;
        let path = edges["edges"]
            .as_array()
            .ok_or(UNSUPPORTED)?
            .iter()
            .filter(|e| {
                e["name"].as_str().is_some_and(|n| {
                    n.strip_prefix(name).is_some_and(|rest| rest.starts_with('|')) || n.strip_suffix(name).is_some_and(|rest| rest.ends_with('|'))
                })
            })
            .collect::<Vec<_>>();
        ensure(matches!(path.len(), 4 | 8), UNSUPPORTED)?;
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for e in &path {
            for end in ["start", "end"] {
                let pt = &e[end];
                ensure(close(number(&pt[2])?, z), UNSUPPORTED)?;
                for i in 0..2 {
                    let n = number(&pt[i])?;
                    lo[i] = lo[i].min(n);
                    hi[i] = hi[i].max(n);
                }
            }
        }
        let (w, h) = (hi[0] - lo[0], hi[1] - lo[1]);
        let area = number(&f["area"])?;
        let radius = if path.len() == 4 { 0. } else { ((w * h - area).max(0.) / (4. - PI)).sqrt() };
        ensure(w > 2. * radius && h > 2. * radius && (area - (w * h - (4. - PI) * radius * radius)).abs() < 1e-5, UNSUPPORTED)?;
        let mut sides = 0u8;
        let mut corners = 0u8;
        for e in path {
            let pt = |k: &str| -> Res<[f64; 2]> { Ok([number(&e[k][0])? - lo[0], number(&e[k][1])? - lo[1]]) };
            let a = pt("start")?;
            let b = pt("end")?;
            let mid = pt("mid")?;
            let len = number(&e["length"])?;
            let mut found = false;
            for (axis, size) in [w, h].into_iter().enumerate() {
                let cross = 1 - axis;
                let span = [w, h][cross];
                for (i, edge) in [0., size].into_iter().enumerate() {
                    if close(a[axis], edge)
                        && close(b[axis], edge)
                        && close(mid[axis], edge)
                        && close(a[cross].min(b[cross]), radius)
                        && close(a[cross].max(b[cross]), span - radius)
                        && close(len, span - 2. * radius)
                    {
                        sides |= 1 << (2 * axis + i);
                        found = true;
                    }
                }
            }
            if !found {
                ensure(radius > 0. && close(len, PI * radius * 0.5), UNSUPPORTED)?;
                for (i, x) in [radius, w - radius].into_iter().enumerate() {
                    for (k, y) in [radius, h - radius].into_iter().enumerate() {
                        let on_arc = |p: [f64; 2]| {
                            close(libm::hypot(p[0] - x, p[1] - y), radius)
                                && (p[0] - x) * (if i == 0 { -1. } else { 1. }) >= -1e-5
                                && (p[1] - y) * (if k == 0 { -1. } else { 1. }) >= -1e-5
                        };
                        if [a, b, mid].into_iter().all(on_arc) && close((a[0] - b[0]).abs(), radius) && close((a[1] - b[1]).abs(), radius) {
                            corners |= 1 << (2 * i + k);
                            found = true;
                        }
                    }
                }
            }
            ensure(found, UNSUPPORTED)?;
        }
        ensure(sides == 15 && if radius > 0. { corners == 15 } else { corners == 0 }, UNSUPPORTED)?;
        Ok(Self { body: body.into(), face: name.into(), z: z - base[2], x: lo[0] - base[0], y: lo[1] - base[1], width: w, height: h, radius })
    }
    pub fn unchanged(&self, next: &Self) -> bool {
        self.body == next.body
            && self.face == next.face
            && [self.x, self.y, self.z, self.width, self.height, self.radius]
                .into_iter()
                .zip([next.x, next.y, next.z, next.width, next.height, next.radius])
                .all(|(a, b)| close(a, b))
    }
}
