//! Facing and pocket rows. Only Both permits alternate-direction cutting.
use super::{Builder, Direction, Entry, Res, ensure};
/// Width lost to one rounded corner at a given Y, relative to the
/// rectangle's unfilleted side. The stock and helix use nested outlines.
fn inset(y: f64, lo: f64, hi: f64, radius: f64) -> f64 {
    let delta = (radius - (y - lo).min(hi - y)).max(0.);
    radius - (radius * radius - delta * delta).max(0.).sqrt()
}
impl Builder<'_> {
    pub(super) fn face(&mut self, previous: f64, z: f64) -> Res<()> {
        let over = self.t.diameter / 2. + 2.;
        let n = (self.s.y / self.o.stepover).ceil().max(1.) as usize;
        let both = self.cut.direction == Direction::Both;
        for i in 0..=n {
            let left_to_right = match self.cut.direction {
                Direction::Both => i % 2 == 0,
                Direction::Climb => false,
                Direction::Conventional => true,
            };
            let y = self.s.y * (i as f64 / n as f64);
            let x = if left_to_right { -over } else { self.s.x + over };
            if !both || i == 0 {
                self.enter(x, y, previous, z, if left_to_right { -1. } else { 1. })?;
            } else {
                self.point(x, y, z, self.o.feed);
            }
            self.point(self.s.x - x, y, z, self.o.feed);
            if !both || i == n {
                self.retract();
            }
            ensure(self.m.len() <= 120000, "Reduce the number of rows or helix turns")?;
        }
        Ok(())
    }
    pub(super) fn pocket(&mut self, previous: f64, z: f64) -> Res<()> {
        let o = self.o;
        let r = self.t.diameter / 2.;
        let x0 = self.s.left + o.px + r;
        let x1 = self.s.left + o.px + o.width - r;
        let y0 = self.s.front + o.py + r;
        let y1 = self.s.front + o.py + o.height - r;
        let corner = o.floor.as_ref().map_or(0., |f| (f.radius - r).max(0.));
        let n = ((y1 - y0) / o.stepover).ceil().max(1.) as usize;
        let both = self.cut.direction == Direction::Both;
        let mut prev = None;
        for k in 0..=n {
            let y = y0 + (y1 - y0) * k as f64 / n as f64;
            let loss = inset(y, y0, y1, corner);
            let xl = x0 + loss;
            let xr = x1 - loss;
            let forward = match self.cut.direction {
                Direction::Both => k % 2 == 0,
                Direction::Climb => false,
                Direction::Conventional => true,
            };
            let (start, end, sign) = if forward { (xl, xr, 1.) } else { (xr, xl, -1.) };
            if !both || k == 0 {
                match self.cut.entry_type {
                    Entry::Helix => {
                        let d = self.cut.helix_diameter / 2.;
                        // Fit the entire circular entry, not just its first
                        // point. The centre follows the cutter-centre outline
                        // inset once more by the helix radius. At exact fit
                        // take the midpoint even if bounds cross by an ulp.
                        let (lo, hi) = (y0 + d, y1 - d);
                        ensure(lo <= hi + 1e-8 && 2. * d <= x1 - x0 + 1e-8, "Reduce the helix diameter")?;
                        let cy = if lo < hi { y.clamp(lo, hi) } else { (y0 + y1) * 0.5 };
                        let pad = inset(cy, lo, hi, (corner - d).max(0.));
                        let entry = if forward { x0 + pad } else { x1 - pad };
                        self.enter(entry, cy, previous, z, sign)?;
                        self.point(start, y, z, o.entry);
                    }
                    Entry::Ramp => {
                        ensure(o.ramp <= xr - xl + 1e-6, "The ramp reaches a rounded pocket corner")?;
                        self.enter(start, y, previous, z, sign)?;
                    }
                    Entry::Plunge => self.enter(start, y, previous, z, sign)?,
                }
            }
            self.point(start, y, z, o.feed);
            self.point(end, y, z, o.feed);
            if !both && k < n {
                self.retract();
            }
            prev = Some(end);
            ensure(self.m.len() <= 120000, "Reduce the number of pocket moves")?;
        }
        // A complete wall lap removes any scallops left between the lanes.
        let right = prev.is_some_and(|x| x > (x0 + x1) / 2.);
        let mut wall = super::adaptive::Outline { x0, y0, x1, y1, r: corner }.points(false, 0.004);
        if self.reverse {
            wall.reverse();
        }
        let at = if right { x1 - corner } else { x0 + corner };
        let start = wall.iter().position(|p| (p[0] - at).abs() < 1e-5 && (p[1] - y1).abs() < 1e-5).unwrap_or(0);
        for p in wall.iter().cycle().skip(start).take(wall.len() + 1) {
            self.point(p[0], p[1], z, o.feed);
        }
        self.retract();
        Ok(())
    }
}
