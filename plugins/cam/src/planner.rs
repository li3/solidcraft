//! Analytic 2.5D paths. Internal coordinates are measured from the front
//! left of stock. Only Builder::point applies the selected work origin.
use crate::{
    Res,
    cutting::{Cutting, Direction, Entry},
    ensure,
    job::*,
    layers::Zero,
};
mod adaptive;
mod raster;
use cam_postprocess::{Move, Path};
use std::f64::consts::{FRAC_PI_2, PI};
const TOL: f64 = 0.004;
struct Builder<'a> {
    s: &'a Stock,
    b: &'a Part,
    thickness: f64,
    o: &'a Operation,
    t: &'a Tool,
    clear: f64,
    retract: f64,
    shift: f64,
    reverse: bool,
    cut: Cutting,
    m: Vec<Move>,
}
impl Builder<'_> {
    fn point(&mut self, x: f64, y: f64, z: f64, f: f64) {
        let [ox, oy] = self.s.zero();
        // The two analytic outlines are mirror-symmetric. Never reflect a
        // selected path, an offset pocket or an off-centre stock boundary.
        let x = if self.reverse && !self.o.sketched() && matches!(self.o.kind, Kind::Profile | Kind::EdgeFinish) {
            2. * self.s.left + self.b.x - x
        } else {
            x
        };
        let p = Move { x: x - ox, y: y - oy, z: z + self.shift, f };
        if !self.m.last().is_some_and(|a| (a.x - p.x).abs() < 1e-7 && (a.y - p.y).abs() < 1e-7 && (a.z - p.z).abs() < 1e-7) {
            self.m.push(p)
        }
    }
    fn retract(&mut self) {
        if let Some(last) = self.m.last().copied() {
            if self.retract < self.clear - 1e-5 && last.z < self.retract + self.shift - 1e-5 {
                self.m.push(Move { z: self.retract + self.shift, f: self.o.entry, ..last });
            }
            self.m.push(Move { z: self.clear + self.shift, f: 0., ..last });
        }
    }
    /// Finish the descent at (x,y). The helix is tangent to the entry point
    /// and stays on the side specified by sign. A ramp uses the same side.
    fn enter(&mut self, x: f64, y: f64, previous: f64, z: f64, sign: f64) -> Res<()> {
        let f = self.o.entry;
        match self.cut.entry_type {
            Entry::Plunge => {
                self.point(x, y, self.clear, 0.);
                self.point(x, y, z, f);
            }
            Entry::Ramp => {
                let from = x + sign * self.o.ramp;
                self.point(from, y, self.clear, 0.);
                self.point(from, y, previous, f);
                self.point(x, y, z, f);
            }
            Entry::Helix => {
                let r = self.cut.helix_diameter / 2.;
                let n = ((previous - z) / self.cut.pitch - 1e-8).ceil().max(1.) as usize;
                let per = (PI / libm::acos(1. - TOL.min(r / 4.) / r)).ceil().max(16.) as usize;
                ensure(n * per <= 25000, "Shorten the helical entry")?;
                self.point(x, y, self.clear, 0.);
                self.point(x, y, previous, f);
                for i in 1..=n * per {
                    let a = 2. * PI * (i % per) as f64 / per as f64;
                    let t = i as f64 / (n * per) as f64;
                    self.point(
                        x + sign * r * (1. - libm::cos(a)),
                        y + sign * r * libm::sin(a) * (if self.reverse { 1. } else { -1. }),
                        previous + (z - previous) * t,
                        f,
                    );
                }
            }
        }
        Ok(())
    }
    /// Quarter circle. Tangent intersections on external cuts keep the polygon
    /// outside the nominal surface, even between the programmed points.
    fn arc(&mut self, c: [f64; 2], r: f64, start: f64, z: f64, external: bool, feed: f64) {
        let n = (FRAC_PI_2 / (2. * libm::acos(r / (r + TOL)))).ceil().max(2.) as usize;
        let da = FRAC_PI_2 / n as f64;
        let rr = if external { r / libm::cos(da / 2.) } else { r };
        for j in 0..n {
            let a = start + (j as f64 + if external { 0.5 } else { 1. }) * da;
            self.point(c[0] + rr * libm::cos(a), c[1] + rr * libm::sin(a), z, feed);
        }
        if external {
            let end = start + FRAC_PI_2;
            self.point(c[0] + r * libm::cos(end), c[1] + r * libm::sin(end), z, feed);
        }
    }
    fn side(&mut self, a: [f64; 2], b: [f64; 2], z: f64, portion: i8) -> Res<()> {
        let len = libm::hypot(b[0] - a[0], b[1] - a[1]);
        let (dx, dy) = ((b[0] - a[0]) / len, (b[1] - a[1]) / len);
        let o = self.o;
        let run = if o.kind == Kind::Profile { o.entry_distance(self.t) } else { 0. };
        let (from, to) = match portion {
            1 => (len / 2. + run / 2., len),
            -1 => (0., len / 2. + run / 2.),
            _ => (0., len),
        };
        if o.outside() {
            let count = o.tab_count(dx == 0.);
            let half = (o.tab_width + self.t.diameter) / 2.;
            let slope = (o.tab_height + o.through) * 2.;
            let top = -(self.thickness - o.tab_height);
            for k in 0..count {
                let u = len * (k as f64 + 0.5) / (count as f64);
                if u < from || u > to {
                    continue;
                }
                ensure(
                    u - half - slope > from + 1.
                        && u + half + slope < to - 1.
                        && (portion == 0 || (u - len / 2.).abs() > run / 2. + half + slope + 1.)
                        && len / count as f64 > 2. * (half + slope) + 2.,
                    "The tabs overlap a corner, another tab or the entry. Shorten the ramp or tabs.",
                )?;
                if z < top {
                    for (at, h, f) in
                        [(u - half - slope, z, o.feed), (u - half, top, o.entry), (u + half, top, o.feed), (u + half + slope, z, o.entry)]
                    {
                        self.point(a[0] + dx * at, a[1] + dy * at, h, f)
                    }
                }
            }
        }
        self.point(a[0] + dx * to, a[1] + dy * to, z, o.feed);
        Ok(())
    }
    fn on_line(&mut self, previous: f64, depth: f64) -> Res<()> {
        let o = self.o;
        let path = o.trace()?.traverse(o.entry_distance(self.t), self.reverse)?;
        let [left, front] = [self.s.left, self.s.front];
        let xy = |pt: [f64; 2]| [left + pt[0], front + pt[1]];
        let [x, y] = xy(path[0].0);
        self.point(x, y, self.clear, 0.);
        self.point(x, y, -previous, o.entry);
        let mut entering = true;
        for (pt, fraction) in path.into_iter().skip(1) {
            let [x, y] = xy(pt);
            let z = -(previous + (depth - previous) * fraction);
            self.point(x, y, z, if entering { o.entry } else { o.feed });
            entering &= fraction < 1.;
        }
        self.retract();
        Ok(())
    }
    fn contour(&mut self, previous: f64, depth: f64) -> Res<()> {
        let o = self.o;
        let b = self.b;
        let d = self.t.diameter / 2.;
        let (offset, r) = match o.kind {
            Kind::Profile if o.outside() => (-d, b.corner + d),
            Kind::EdgeFinish => (self.t.radius - d, b.corner + d - self.t.radius),
            Kind::Profile => (o.inset, o.turn),
            _ => return Err("Use face rows".into()),
        };
        let (x0, y0) = (self.s.left + offset, self.s.front + offset);
        let (x1, y1) = (x0 + b.x - 2. * offset, y0 + b.y - 2. * offset);
        let (xl, xr, yf, yb) = (x0 + r, x1 - r, y0 + r, y1 - r);
        let mid = (x0 + x1) * 0.5;
        let z = -(depth + self.t.tip_drop);
        let external = o.outside() || o.kind == Kind::EdgeFinish;
        if o.kind == Kind::EdgeFinish {
            let lead = if self.cut.lead_in { self.cut.in_radius } else { 0. };
            let exit = if self.cut.lead_out { self.cut.out_radius } else { 0. };
            ensure(xr - xl > 2. * lead.max(exit) + 0.001, "Reduce the edge lead radii to fit the straight side")?;
            self.enter(mid - lead, y0 - lead, -previous - self.t.tip_drop, z, -1.)?;
            if self.cut.lead_in {
                for j in 1..=64 {
                    let a = PI - FRAC_PI_2 * j as f64 / 64.;
                    self.point(mid + lead * libm::cos(a), y0 - lead + lead * libm::sin(a), z, o.entry);
                }
            }
        } else {
            let ramp = o.entry_distance(self.t);
            ensure(xr - xl > ramp + 0.001, "The entry ramp reaches a corner")?;
            self.enter(mid + ramp / 2., y0, -previous, z, -1.)?;
        }
        self.side([xl, y0], [xr, y0], z, 1)?;
        self.arc([xr, yf], r, -FRAC_PI_2, z, external, o.feed);
        self.side([x1, yf], [x1, yb], z, 0)?;
        self.arc([xr, yb], r, 0., z, external, o.feed);
        self.side([xr, y1], [xl, y1], z, 0)?;
        self.arc([xl, yb], r, FRAC_PI_2, z, external, o.feed);
        self.side([x0, yb], [x0, yf], z, 0)?;
        self.arc([xl, yf], r, PI, z, external, o.feed);
        self.side([xl, y0], [xr, y0], z, -1)?;
        if o.kind == Kind::EdgeFinish && self.cut.lead_out {
            let lead = self.cut.out_radius;
            for j in 1..=64 {
                let a = FRAC_PI_2 * (1. - j as f64 / 64.);
                self.point(mid + lead * libm::cos(a), y0 - lead + lead * libm::sin(a), z, o.entry)
            }
        }
        self.retract();
        Ok(())
    }
}
pub fn plan(j: &Job, id: u32) -> Res<Path> {
    j.check()?;
    j.validate_cut(id)?;
    let (s, _, t) = j.operation(id)?;
    let o = &j.effective(id)?;
    let current = s.before(id)?;
    let h = j.range(id)?;
    let mut p = Builder {
        s: &s.stock,
        b: &s.part,
        thickness: s.before(id)?,
        o,
        t,
        clear: h.clear - current,
        retract: h.retract - current,
        shift: current - h.zero,
        reverse: false,
        cut: o.options(t),
        m: vec![],
    };
    let depth = j.depth(o)?;
    let count = ((depth / o.step) - 1e-10).ceil().max(1.) as usize;
    // Distribute stock evenly so the last pass never becomes an unintended skim.
    for k in 1..=count {
        let z = current - h.start + depth * k as f64 / count as f64;
        let last = current - h.start + depth * (k - 1) as f64 / count as f64;
        let outside = o.outside() || matches!(o.kind, Kind::EdgeFinish | Kind::Clearing);
        p.reverse = match p.cut.direction {
            Direction::Climb => outside,
            Direction::Conventional => !outside,
            Direction::Both => k % 2 == 0,
        };
        if o.adaptive(t) {
            p.adaptive(-last, -z)?;
        } else if o.kind == Kind::Face {
            p.face(-last, -z)?;
        } else if o.kind == Kind::Pocket {
            p.pocket(-last, -z)?;
        } else if o.sketched() {
            p.on_line(last, z)?;
        } else {
            p.contour(last, z)?;
        }
        ensure(p.m.len() <= 120000, "Too many moves. Review the cutting settings.")?;
    }
    use cam_postprocess::Datum;
    let origin = match s.stock.origin {
        Origin::LowerLeft => Datum::FrontLeft,
        Origin::LowerRight => Datum::FrontRight,
        Origin::UpperLeft => Datum::BackLeft,
        Origin::UpperRight => Datum::BackRight,
        Origin::Center => Datum::Center,
    };
    Ok(Path {
        origin,
        zero_z: match j.placement(s).zero_z {
            Zero::Top => "TOP",
            Zero::Bottom => "BOTTOM",
            Zero::Center => "CENTER",
        },
        surface_z: p.shift,
        diameter: t.diameter,
        stock_xy: [s.stock.x, s.stock.y],
        id,
        setup: s.id,
        strategy: if o.kind == Kind::Pocket && o.adaptive(t) {
            "ADAPTIVE POCKET"
        } else if o.kind == Kind::Profile && !o.outside() {
            "ON LINE PROFILE"
        } else {
            o.kind.code()
        },
        tool: t.id,
        rpm: o.rpm,
        clearance: p.clear + p.shift,
        moves: p.m,
    })
}
