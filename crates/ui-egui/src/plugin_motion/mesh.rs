//! Build a transient GPU scene for the normal part viewport. Combine equal-height
//! strips so a large flat face does not require two triangles per stock sample.
use super::stock::{Cut, Playback, Shape, Stock};
use crate::gpu::{GpuScene, PaletteIndex};
use cad_geom::det::DetMath;
use solidcraft_theme::Tokens;
use std::f32::consts::{FRAC_PI_2, TAU};

type Vertex = [f32; 3];

fn triangle(g: &mut GpuScene, a: Vertex, b: Vertex, c: Vertex, color: PaletteIndex) {
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let d = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if d > 1e-9 {
        let normal = n.map(|x| x / d);
        for p in [a, b, c] {
            g.tri(p, normal, color);
        }
    }
}

fn quad(g: &mut GpuScene, [a, b, c, d]: [Vertex; 4], color: PaletteIndex) {
    triangle(g, a, b, c, color);
    triangle(g, a, c, d, color);
}

fn tint(g: &mut GpuScene, c: egui::Color32) -> PaletteIndex {
    g.color([c.r(), c.g(), c.b(), u8::MAX])
}

fn surface(g: &mut GpuScene, stock: &Stock, op: &Cut, t: &Tokens) {
    let raw = tint(g, t.body);
    let edge = tint(g, t.body_edge);
    let cut = tint(g, t.surface_accent);
    let side = tint(g, t.body.gamma_multiply(0.78));
    let [x, y, z] = op.base.map(|a| a as f32);
    let [w, h, _] = op.stock.map(|a| a as f32);
    let (nx, ny) = (stock.nx, stock.ny);
    let at = |i: usize, j: usize| stock.height[(j.saturating_sub(1).min(ny - 1)) * nx + i.saturating_sub(1).min(nx - 1)];
    let x_at = |i: usize| x + ((i as f32 - 0.5) * stock.dx as f32).clamp(0., w);
    let y_at = |i: usize| y + ((i as f32 - 0.5) * stock.dy as f32).clamp(0., h);
    let skin = |q: f32| if q < op.stock[2] as f32 - 0.0001 { cut } else { raw };
    // Connect cell centres, with an extra ring at the actual blank boundary. A
    // through cut has no bottom face. Real step walls meet at the sample boundary.
    for j in 0..=ny {
        let (y0, y1) = (y_at(j), y_at(j + 1));
        let mut i = 0;
        while i <= nx {
            let (a, d) = (at(i, j), at(i, j + 1));
            let mut end = i + 1;
            let (b, c) = (at(end, j), at(end, j + 1));
            if a == b && d == c {
                while end <= nx && at(end + 1, j) == a && at(end + 1, j + 1) == d {
                    end += 1;
                }
            }
            let (x0, x1) = (x_at(i), x_at(end));
            let lo = a.min(b).min(c).min(d);
            let hi = a.max(b).max(c).max(d);
            if hi > 0. {
                let mut plane = |lx, rx, by, ty, floor: f32| {
                    if floor > 0. {
                        let roof = z + floor;
                        quad(g, [[lx, by, roof], [rx, by, roof], [rx, ty, roof], [lx, ty, roof]], skin(floor));
                        quad(g, [[lx, ty, z], [rx, ty, z], [rx, by, z], [lx, by, z]], side);
                    }
                };
                if hi == lo {
                    plane(x0, x1, y0, y1, hi);
                } else if (lo == 0. || hi - lo > 1.2) && a == d && b == c {
                    let mid = (x0 + x1) * 0.5;
                    plane(x0, mid, y0, y1, a);
                    plane(mid, x1, y0, y1, b);
                    quad(g, [[mid, y0, z + b], [mid, y1, z + b], [mid, y1, z + a], [mid, y0, z + a]], side);
                } else if (lo == 0. || hi - lo > 1.2) && a == b && c == d {
                    let mid = (y0 + y1) * 0.5;
                    plane(x0, x1, y0, mid, a);
                    plane(x0, x1, mid, y1, d);
                    quad(g, [[x1, mid, z + d], [x0, mid, z + d], [x0, mid, z + a], [x1, mid, z + a]], side);
                } else {
                    quad(g, [[x0, y0, z + a], [x1, y0, z + b], [x1, y1, z + c], [x0, y1, z + d]], if lo == 0. { side } else { skin(lo) });
                    if lo > 0. {
                        quad(g, [[x0, y1, z], [x1, y1, z], [x1, y0, z], [x0, y0, z]], side);
                    }
                }
                if g.tris.len() > 72 * 1024 * 1024 {
                    return;
                }
            }
            i = end;
        }
    }
    let mut wall = |a: Vertex, b: Vertex| {
        if a[2] > z || b[2] > z {
            quad(g, [[a[0], a[1], z], [b[0], b[1], z], b, a], side);
            g.line(a, b, edge, 1., false);
        }
    };
    for i in 0..=nx {
        wall([x_at(i), y, z + at(i, 0)], [x_at(i + 1), y, z + at(i + 1, 0)]);
        wall([x_at(i + 1), y + h, z + at(i + 1, ny + 1)], [x_at(i), y + h, z + at(i, ny + 1)]);
    }
    for j in 0..=ny {
        wall([x + w, y_at(j), z + at(nx + 1, j)], [x + w, y_at(j + 1), z + at(nx + 1, j + 1)]);
        wall([x, y_at(j + 1), z + at(0, j + 1)], [x, y_at(j), z + at(0, j)]);
    }
}

fn cutter(g: &mut GpuScene, op: &Cut, pos: Vertex, t: &Tokens) {
    let tool = &op.tool;
    let flute = tint(g, t.warning);
    let shank = tint(g, t.text_dim);
    let rim = tint(g, t.body_edge);
    let r = (tool.diameter * 0.5) as f32;
    let sr = (tool.shank * 0.5) as f32;
    let form = tool.radius as f32;
    let drop = tool.tip_drop as f32;
    let pilot = (tool.pilot_diameter * 0.5) as f32;
    let neck = (r - form).max(0.);
    let mut rings = vec![(0., 0.)];
    match tool.shape {
        Shape::Flat => rings.push((r, 0.)),
        Shape::Ball => {
            for i in 1..=12 {
                let a = i as f32 * FRAC_PI_2 / 12.;
                rings.push((r * a.det_sin(), r * (1. - a.det_cos())));
            }
        }
        Shape::Roundover => {
            if pilot > 0. {
                rings.extend([(pilot, 0.), (pilot, drop)]);
            }
            rings.push((neck, drop));
            for i in 1..=12 {
                let a = i as f32 * FRAC_PI_2 / 12.;
                rings.push((r - form * a.det_cos(), drop + form * a.det_sin()));
            }
        }
    }
    let high = (tool.cut_length as f32 + drop).min(tool.stickout as f32).max(rings.last().map_or(0., |q| q.1));
    rings.push((r, high));
    rings.push((sr, high));
    let shoulder = rings.len();
    rings.push((sr, tool.stickout as f32));
    rings.push((0., tool.stickout as f32));
    for k in 0..40 {
        let vertex = |(rad, z): (f32, f32), step: i32| {
            let angle = step as f32 * TAU / 40.;
            [pos[0] + rad * angle.det_cos(), pos[1] + rad * angle.det_sin(), pos[2] + z]
        };
        for (n, pair) in rings.windows(2).enumerate() {
            let a = vertex(pair[0], k);
            let b = vertex(pair[0], k + 1);
            let c = vertex(pair[1], k + 1);
            let d = vertex(pair[1], k);
            quad(g, [a, b, c, d], if n + 1 >= shoulder { shank } else { flute });
            if n == 1 || n + 1 == shoulder || n + 2 == rings.len() {
                g.line(a, b, rim, 0.9, false);
            }
        }
    }
}

pub(super) fn scene(play: &Playback, carve: bool, tool: bool, paths: bool, rapids: bool) -> GpuScene {
    let op = &play.ops[play.active];
    let t = Tokens::get();
    let mut g = GpuScene::default();
    if carve {
        surface(&mut g, &play.stock, op, &t);
    }
    let pos = op.world(play.position);
    if tool {
        cutter(&mut g, op, pos, &t);
    }
    if paths {
        let cut = tint(&mut g, t.accent);
        let travel = tint(&mut g, t.warning);
        let done = tint(&mut g, t.agent_ok);
        for (k, pair) in op.moves.windows(2).enumerate() {
            let a = op.world(pair[0]);
            let b = op.world(pair[1]);
            if pair[1][3] == 0. {
                if rapids {
                    g.line(a, b, travel, 1.15, true);
                }
            } else {
                let passed = k < play.segment;
                g.line(a, b, if passed { done } else { cut }, if passed { 1.65 } else { 1.15 }, true);
                if k == play.segment {
                    g.line(a, pos, done, 2.4, true);
                }
            }
        }
    }
    g
}
