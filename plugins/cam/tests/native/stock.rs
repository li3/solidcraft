//! Transient 3-axis material-removal preview. Millimetres, top-down cutter envelopes.
//! Playback never executes NC or changes the design. A point is X, Y, Z, feed (0 for rapid).
use serde::Deserialize;

pub(super) type Point = [f64; 4];
#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(super) enum Shape {
    Flat,
    Ball,
    Roundover,
}

#[derive(Clone, Deserialize)]
pub(super) struct Cutter {
    pub id: u16,
    pub name: String,
    pub shape: Shape,
    pub diameter: f64,
    pub radius: f64,
    pub shank: f64,
    pub cut_length: f64,
    pub stickout: f64,
    pub tip_drop: f64,
    pub pilot_diameter: f64,
    pub rpm: u32,
    pub feed: f64,
    pub entry: f64,
    pub flutes: u8,
    pub verified: bool,
}
impl Cutter {
    pub fn valid(&self) -> bool {
        self.id > 0
            && self.name.len() <= 256
            && (0.01..=250.).contains(&self.diameter)
            && (0.01..=250.).contains(&self.shank)
            && (0.01..=500.).contains(&self.stickout)
            && (0.01..=self.stickout).contains(&self.cut_length)
            && (0.0..=self.stickout).contains(&self.tip_drop)
            && (0.0..=self.diameter).contains(&self.pilot_diameter)
            && match self.shape {
                Shape::Flat => self.radius == 0.,
                Shape::Ball => (2. * self.radius - self.diameter).abs() < 1e-4,
                Shape::Roundover => self.radius > 0. && 2. * self.radius <= self.diameter + 1e-6,
            }
    }
}

#[derive(Deserialize)]
pub(super) struct Cut {
    pub id: u32,
    pub label: String,
    pub setup: String,
    pub setup_id: u32,
    pub tool: Cutter,
    /// Setup stock (X, Y, initial height). Top is the G54 Z datum measured from the setup floor.
    pub stock: [f64; 3],
    pub top: f64,
    /// XY zero relative to the stock. Base is its lower-left bottom in the CAD view.
    pub zero: [f64; 2],
    pub base: [f64; 3],
    pub corner: f64,
    pub moves: Vec<Point>,
}

impl Cut {
    pub fn valid(&self) -> bool {
        self.id > 0
            && self.setup_id > 0
            && self.tool.valid()
            && self.label.len() <= 256
            && self.setup.len() <= 256
            && self.stock.iter().all(|d| (0.01..=5000.).contains(d))
            && (0.0..=self.stock[2] + 1e-6).contains(&self.top)
            && (0.0..=self.stock[0].min(self.stock[1]) * 0.5).contains(&self.corner)
            && self.zero.iter().chain(&self.base).all(|d| d.abs() < 1e7)
            && self.moves.len() >= 2
            && self.moves.len() <= 45000
            && self.moves.iter().all(|p| p.iter().all(|v| v.abs() < 1e6) && p[3] >= 0.)
    }
    pub fn world(&self, p: Point) -> [f32; 3] {
        [(self.base[0] + self.zero[0] + p[0]) as f32, (self.base[1] + self.zero[1] + p[1]) as f32, (self.base[2] + self.top + p[2]) as f32]
    }
    /// Feed-proportional distances. Rapids are illustrative and do not predict cycle time.
    pub fn schedule(&self) -> Vec<f64> {
        let mut times = Vec::with_capacity(self.moves.len());
        let mut elapsed = 0.;
        times.push(elapsed);
        for pair in self.moves.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let (dx, dy, dz) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
            let distance = (dx * dx + dy * dy + dz * dz).sqrt();
            elapsed += (distance / if b[3] > 0. { b[3].max(1.) } else { 6000. }).max(1e-7);
            times.push(elapsed);
        }
        times
    }
}

pub(super) fn lerp(a: Point, b: Point, t: f64) -> Point {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t, b[3]]
}

#[derive(Clone, Default)]
pub(super) struct Stock {
    pub nx: usize,
    pub ny: usize,
    pub dx: f64,
    pub dy: f64,
    pub height: Vec<f32>,
}

impl Stock {
    pub fn blank(op: &Cut) -> Self {
        let [w, h, z] = op.stock;
        // Keep the grid bounded independently of the supplied design and screen resolution.
        let pitch = (w.max(h) / 720.).max(0.2).min((w.min(h) / 8.).max(0.2));
        let nx = ((w / pitch).ceil() as usize).clamp(2, 720);
        let ny = ((h / pitch).ceil() as usize).clamp(2, 720);
        let dx = w / nx as f64;
        let dy = h / ny as f64;
        let mut height = vec![z as f32; nx * ny];
        let corner = op.corner;
        if corner > 0. {
            for (k, value) in height.iter_mut().enumerate() {
                let x = ((k % nx) as f64 + 0.5) * dx;
                let y = ((k / nx) as f64 + 0.5) * dy;
                let a = (corner - x.min(w - x)).max(0.);
                let b = (corner - y.min(h - y)).max(0.);
                if a * a + b * b > corner * corner {
                    *value = 0.;
                }
            }
        }
        Self { nx, ny, dx, dy, height }
    }
    /// Apply the analytic sweep for each feed segment, including the ramp, the two
    /// end caps and a vertical plunge. A rapid never removes stock.
    pub fn sweep(&mut self, op: &Cut, a: Point, b: Point) {
        if b[3] == 0. || a[2].min(b[2]) + op.top >= op.stock[2] {
            return;
        }
        let tool = &op.tool;
        let r = tool.diameter / 2.;
        let ax = a[0] + op.zero[0];
        let ay = a[1] + op.zero[1];
        let bx = b[0] + op.zero[0];
        let by = b[1] + op.zero[1];
        let mut vx = bx - ax;
        let mut vy = by - ay;
        let len = (vx * vx + vy * vy).sqrt();
        let dz = b[2] - a[2];
        let dist = (len * len + dz * dz).sqrt();
        let x0 = (((ax.min(bx) - r) / self.dx).floor() as usize).min(self.nx);
        let x1 = (((ax.max(bx) + r) / self.dx).ceil() as usize).min(self.nx);
        let y0 = (((ay.min(by) - r) / self.dy).floor() as usize).min(self.ny);
        let y1 = (((ay.max(by) + r) / self.dy).ceil() as usize).min(self.ny);
        if len > 0. {
            vx /= len;
            vy /= len;
        }
        for iy in y0..y1 {
            let v = (iy as f64 + 0.5) * self.dy - ay;
            for ix in x0..x1 {
                let u = (ix as f64 + 0.5) * self.dx - ax;
                let along = u * vx + v * vy;
                let perp2 = (u * u + v * v - along * along).max(0.);
                if perp2 > r * r {
                    continue;
                }
                let span = (r * r - perp2).sqrt();
                let lo = (along - span).max(0.);
                let hi = (along + span).min(len);
                if lo > hi {
                    continue;
                }
                let z = |at: f64| if len > 0. { a[2] + dz * at / len } else { a[2].min(b[2]) };
                let h = match tool.shape {
                    Shape::Flat => z(if dz < 0. { hi } else { lo }),
                    Shape::Ball => {
                        let at = if len > 0. { (along - dz * span / dist).clamp(lo, hi) } else { 0. };
                        z(at) + r - (span * span - (along - at) * (along - at)).max(0.).sqrt()
                    }
                    Shape::Roundover => {
                        let at = along.clamp(lo, hi);
                        let rho = (perp2 + (along - at) * (along - at)).sqrt();
                        if rho < r - tool.radius {
                            continue;
                        }
                        z(at) + tool.tip_drop + (tool.radius * tool.radius - (r - rho) * (r - rho)).max(0.).sqrt()
                    }
                };
                if let Some(q) = self.height.get_mut(iy * self.nx + ix) {
                    *q = q.min((op.top + h).max(0.) as f32);
                }
            }
        }
    }
    pub fn complete(&mut self, op: &Cut) {
        for pair in op.moves.windows(2) {
            self.sweep(op, pair[0], pair[1]);
        }
    }
}

pub(super) struct Playback {
    pub ops: Vec<Cut>,
    pub active: usize,
    pub times: Vec<f64>,
    pub stock: Stock,
    pub segment: usize,
    pub position: Point,
    pub at: f64,
    start: Stock,
}
impl Playback {
    pub fn new(ops: Vec<Cut>, index: usize) -> Option<Self> {
        if ops.is_empty() || ops.len() > 255 || !ops.iter().all(Cut::valid) || ops.iter().map(|op| op.moves.len()).sum::<usize>() > 45000 {
            return None;
        }
        // Cap the work a file can request. Bounds are checked before any sample array or mesh is built.
        let mut cells = 0.;
        for op in &ops {
            let pitch = (op.stock[0].max(op.stock[1]) / 720.).max(0.2).min((op.stock[0].min(op.stock[1]) / 8.).max(0.2));
            let d = op.tool.diameter;
            for w in op.moves.windows(2) {
                cells += ((w[0][0] - w[1][0]).abs() + d + pitch) * ((w[0][1] - w[1][1]).abs() + d + pitch) / (pitch * pitch);
                if cells > 3e8 {
                    return None;
                }
            }
        }
        let mut engine =
            Self { ops, active: 0, times: vec![], stock: Stock::default(), segment: 0, position: [0.; 4], at: 0., start: Stock::default() };
        engine.choose(index);
        Some(engine)
    }
    pub fn index(ops: &[Cut], focus: Option<(bool, u32)>) -> Option<usize> {
        let (setup, id) = focus?;
        ops.iter().position(|o| if setup { o.setup_id == id } else { o.id == id })
    }
    pub fn choose(&mut self, index: usize) {
        let Some(op) = self.ops.get(index) else { return };
        self.active = index;
        self.times = op.schedule();
        self.start = Stock::blank(op);
        for prev in self.ops.iter().take(index).filter(|o| o.setup_id == op.setup_id && o.stock == op.stock) {
            self.start.complete(prev);
        }
        self.rewind();
    }
    fn rewind(&mut self) {
        self.stock.clone_from(&self.start);
        self.segment = 0;
        self.at = 0.;
        self.position = self.ops[self.active].moves[0];
    }
    pub fn end(&self) -> f64 {
        self.times.last().copied().unwrap_or(0.)
    }
    pub fn seek(&mut self, at: f64) {
        if !at.is_finite() {
            return;
        }
        let at = at.clamp(0., self.end());
        if at < self.at {
            self.rewind();
        }
        let op = &self.ops[self.active];
        while let Some(&next) = self.times.get(self.segment + 1) {
            let b = op.moves[self.segment + 1];
            let mut a = self.position;
            a[3] = b[3];
            if at < next {
                let t0 = self.times[self.segment];
                let end = lerp(op.moves[self.segment], b, ((at - t0) / (next - t0)).clamp(0., 1.));
                self.stock.sweep(op, a, end);
                self.position = end;
                break;
            }
            self.stock.sweep(op, a, b);
            self.position = b;
            self.segment += 1;
        }
        self.at = at;
    }
}
