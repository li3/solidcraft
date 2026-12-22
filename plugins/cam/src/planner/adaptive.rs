//! Load-limited 2D clearing for a single convex rounded rectangle.
//!
//! A lap is a continuous spiral between two nested cutter-centre envelopes.
//! Limit the displacement of corresponding points, then reduce radial advance
//! on concave stock using the intersection of two cutter circles. The opening,
//! any full-width ramp, and the small-radius corner cleanup run at entry feed.
//! This is a geometric engagement target, not a force or acceleration model.
use super::{Builder, Entry, FRAC_PI_2, Kind, Res, TOL, ensure};

#[derive(Clone, Copy, Debug)]
pub(super) struct Outline {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub r: f64,
}
type Point = [f64; 2];
fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
impl Outline {
    fn corners(self) -> [Point; 4] {
        let Self { x0, y0, x1, y1, r } = self;
        [[x1 - r, y0 + r], [x1 - r, y1 - r], [x0 + r, y1 - r], [x0 + r, y0 + r]]
    }
    fn between(self, b: Self, t: f64) -> Self {
        Self {
            x0: lerp(self.x0, b.x0, t),
            y0: lerp(self.y0, b.y0, t),
            x1: lerp(self.x1, b.x1, t),
            y1: lerp(self.y1, b.y1, t),
            r: lerp(self.r, b.r, t),
        }
    }
    fn bound(self, b: Self) -> f64 {
        self.corners().into_iter().zip(b.corners()).map(|(a, b)| libm::hypot(a[0] - b[0], a[1] - b[1])).fold(0., f64::max) + (self.r - b.r).abs()
    }
    fn samples(self, tolerance: f64) -> usize {
        if self.r < 1e-6 {
            return 1;
        }
        (FRAC_PI_2 / (2. * libm::acos(self.r / (self.r + tolerance)))).ceil().max(2.) as usize
    }
    pub(super) fn points(self, outer: bool, tolerance: f64) -> Vec<Point> {
        self.polygon(outer, self.samples(tolerance))
    }
    fn polygon(self, outer: bool, n: usize) -> Vec<Point> {
        let mut result = vec![[(self.x0 + self.x1) * 0.5, self.y0]];
        let stride = FRAC_PI_2 / n as f64;
        let r = if outer { self.r / libm::cos(stride * 0.5) } else { self.r };
        for (i, [x, y]) in self.corners().into_iter().enumerate() {
            let start = (i as f64 - 1.) * FRAC_PI_2;
            result.push([x + self.r * libm::cos(start), y + self.r * libm::sin(start)]);
            for k in 0..n {
                let theta = start + stride * (k as f64 + if outer { 0.5 } else { 1. });
                result.push([x + r * libm::cos(theta), y + r * libm::sin(theta)]);
            }
            if outer {
                let end = start + FRAC_PI_2;
                result.push([x + self.r * libm::cos(end), y + self.r * libm::sin(end)]);
            }
        }
        result.push(result[0]);
        result
    }
}
/// At a curve of radius rho solve
/// (rho + radius - step)^2 = (rho + radius)^2 - 2 rho * load.
/// This keeps the nominal engagement angle no larger than on a straight.
fn advance(rho: f64, radius: f64, load: f64) -> f64 {
    let sum = rho + radius;
    let d = 2. * rho * load;
    d / (sum + (sum * sum - d).sqrt())
}
impl Builder<'_> {
    fn laps(&mut self, from: Outline, to: Outline, z: f64, outer: bool, cleanup: bool) -> Res<()> {
        let bound = from.bound(to);
        if bound < 1e-6 {
            return Ok(());
        }
        let r = self.t.diameter / 2.;
        let load = self.cut.optimal_load;
        let mut t = 0.;
        let mut current = from;
        let mut turns = 0;
        while t < 1. - 1e-9 {
            let rho = current.r.max(0.4 * r);
            let delta = if outer { load } else { advance(rho, r, load) };
            // Reserve a chord-error allowance on either side of the sweep.
            let tolerance = (delta * 0.08).min(0.03);
            let dt = (delta - 2. * tolerance) / bound;
            let next_t = (t + dt).min(1.);
            let next = from.between(to, next_t);
            let n = current.samples(tolerance).max(next.samples(tolerance));
            let mut a = current.polygon(outer, n);
            let mut b = next.polygon(outer, n);
            if self.reverse {
                a.reverse();
                b.reverse();
            }
            let size = (a.len() - 1) as f64;
            for (i, (p, q)) in a.into_iter().zip(b).enumerate().skip(1) {
                let u = i as f64 / size;
                let k = u * u * (3. - 2. * u);
                let feed = if cleanup || (!outer && rho < r) { self.o.entry } else { self.o.feed };
                self.point(lerp(p[0], q[0], k), lerp(p[1], q[1], k), z, feed);
            }
            turns += 1;
            ensure(self.m.len() <= 120000 && turns <= 3500, "Too many adaptive moves. Increase optimal load or stepdown.")?;
            current = next;
            t = next_t;
        }
        Ok(())
    }
    fn lap(&mut self, outline: Outline, z: f64, outer: bool, feed: f64) {
        let mut points = outline.points(outer, TOL);
        if self.reverse {
            points.reverse();
        }
        for [x, y] in points {
            self.point(x, y, z, feed);
        }
    }
    pub(super) fn adaptive(&mut self, previous: f64, z: f64) -> Res<()> {
        let r = self.t.diameter / 2.;
        let stock = self.s;
        let o = self.o;
        if o.kind == Kind::Clearing {
            let gap = r + 1.;
            let outside = Outline { x0: -gap, y0: -gap, x1: stock.x + gap, y1: stock.y + gap, r: gap };
            let wall = Outline {
                x0: stock.left - r,
                y0: stock.front - r,
                x1: stock.left + self.b.x + r,
                y1: stock.front + self.b.y + r,
                r: self.b.corner + r,
            };
            // Entire entry is in front of the blank, including a helix.
            let y = outside.y0 - if self.cut.entry_type == Entry::Helix { self.cut.helix_diameter / 2. } else { 0. };
            self.enter(stock.x / 2., y, previous, z, -1.)?;
            self.point(stock.x / 2., outside.y0, z, o.entry);
            self.laps(outside, wall, z, true, false)?;
            self.lap(wall, z, true, o.feed);
        } else {
            let x0 = stock.left + o.px + r;
            let y0 = stock.front + o.py + r;
            let x1 = x0 + o.width - 2. * r;
            let y1 = y0 + o.height - 2. * r;
            let cx = (x0 + x1) / 2.;
            let cy = (y0 + y1) / 2.;
            let width = x1 - x0;
            let short = width.min(y1 - y0);
            let corner = o.floor.as_ref().map_or(0., |f| (f.radius - r).max(0.));
            let wall = Outline { x0, y0, x1, y1, r: corner };
            let seed = match self.cut.entry_type {
                Entry::Helix => self.cut.helix_diameter / 2.,
                Entry::Ramp => {
                    ensure(o.ramp <= width + 1e-6, "Shorten the adaptive ramp to fit the floor")?;
                    0.
                }
                Entry::Plunge => 0.,
            };
            ensure(2. * seed <= short + 1e-6, "Reduce the helix diameter")?;
            let start = Outline { x0: cx - seed, y0: cy - seed, x1: cx + seed, y1: cy + seed, r: seed };
            let rough = Outline { r: (r * 1.5).min(short / 2.).max(corner), ..wall };
            if self.cut.entry_type == Entry::Ramp {
                self.enter(cx + o.ramp * 0.5, cy, previous, z, -1.)?;
                self.point(cx, cy, z, o.entry);
            } else {
                self.enter(cx + seed, cy, previous, z, -1.)?;
            }
            self.lap(start, z, false, o.entry);
            self.laps(start, rough, z, false, false)?;
            self.laps(rough, wall, z, false, true)?;
            self.lap(wall, z, false, if corner < r { o.entry } else { o.feed });
        }
        self.retract();
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn advance_tracks_concave_engagement() {
        for radius in [1., 3., 9.] {
            for load in [0.1, 0.25, 0.5] {
                let mut old = 0.;
                for rho in [0.5, 1., 2., 5., 30., 1e6] {
                    let a = advance(rho, radius, load);
                    assert!(a > old && a < load);
                    let cosine = 1. - a * (2. * (rho + radius) - a) / (2. * rho * radius);
                    assert!((cosine - (1. - load / radius)).abs() < 1e-7);
                    old = a;
                }
            }
        }
    }
}
