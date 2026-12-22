//! Temporary, non-pickable work envelope in the existing viewport. A dialog
//! hook supplies world coordinates. No tessellation is used to plan a cut.
use super::{SolveApp, sheet};
use crate::viewport::Proj;
use egui::{Align2, FontId, Painter, Pos2, Shape, Stroke, vec2};
use serde::Deserialize;
use serde_json::Value;
use solidcraft_theme::Tokens;

#[derive(Deserialize)]
struct Plane {
    name: String,
    z: f64,
}

#[derive(Deserialize)]
struct Envelope {
    base: [f64; 3],
    size: [f64; 3],
    zero: [f64; 3],
    #[serde(default)]
    planes: Vec<Plane>,
}
impl Envelope {
    fn checked(text: &str) -> Option<Self> {
        if text.len() > 4096 {
            return None;
        }
        let area: Self = serde_json::from_str(text).ok()?;
        (area.base.iter().chain(&area.zero).all(|x| x.abs() < 1e7)
            && area.size.iter().all(|x| (0.001..=1e5).contains(x))
            && area.planes.len() <= 5
            && area.planes.iter().all(|p| p.z.abs() < 1e7 && p.name.len() <= 80))
        .then_some(area)
    }
    fn frame(&self, proj: &Proj, z: f64) -> Option<[Pos2; 4]> {
        let [x, y, _] = self.base;
        let [dx, dy, _] = self.size;
        Some([
            proj.on_screen_at([x, y, z])?,
            proj.on_screen_at([x + dx, y, z])?,
            proj.on_screen_at([x + dx, y + dy, z])?,
            proj.on_screen_at([x, y + dy, z])?,
        ])
    }
    fn paint(&self, p: &Painter, proj: &Proj, room: egui::Rect) {
        let t = Tokens::get();
        let ink = t.warning;
        let Some(lo) = self.frame(proj, self.base[2]) else { return };
        let Some(hi) = self.frame(proj, self.base[2] + self.size[2]) else { return };
        let shade = if self.planes.is_empty() { 0.078 } else { 0.023 };
        let fill = ink.gamma_multiply(shade);
        let line = Stroke::new(1., ink.gamma_multiply(if self.planes.is_empty() { 0.71 } else { 0.34 }));
        for i in 0..4 {
            let k = (i + 1) % 4;
            p.add(Shape::convex_polygon(vec![lo[i], lo[k], hi[k], hi[i]], fill, Stroke::NONE));
            p.line_segment([lo[i], hi[i]], line);
        }
        for points in [lo, hi] {
            p.add(Shape::convex_polygon(points.to_vec(), fill, line));
        }
        if !self.planes.is_empty() {
            let colors = [t.warning, t.agent_ok, t.accent, t.axis_z, t.axis_x];
            let mut marks = self
                .planes
                .iter()
                .zip(colors)
                .filter_map(|(layer, col)| {
                    let corners = self.frame(proj, layer.z)?;
                    let anchor = corners.iter().min_by(|a, b| a.x.total_cmp(&b.x)).copied()?;
                    p.add(Shape::convex_polygon(corners.to_vec(), col.gamma_multiply(0.047), Stroke::new(1.5, col)));
                    Some((anchor, col, layer))
                })
                .collect::<Vec<_>>();
            marks.sort_by(|a, b| a.0.y.total_cmp(&b.0.y));
            // Keep one legend clear of the Browser, even at a tight zoom. Put it
            // above the corner when there is no room between stock and panel.
            let font = FontId::proportional(t.space_12);
            let line = t.space_16 + t.space_4;
            let height = line * marks.len() as f32;
            let width = marks.iter().map(|(_, _, layer)| p.layout_no_wrap(layer.name.clone(), font.clone(), t.text).size().x).fold(0_f32, f32::max)
                + t.space_24;
            if let Some(&(a, _, _)) = marks.first() {
                let x = (a.x - width - t.space_24).min(room.right() - width).max(room.left() + t.space_8);
                let fits = x + width + t.space_16 <= a.x;
                let y = if fits { a.y - line } else { a.y - height - t.control_height * 2. };
                let y = y.min(room.bottom() - height - t.space_8).max(room.top() + t.space_8);
                let bounds = egui::Rect::from_min_size(egui::pos2(x, y), vec2(width, height));
                for (i, (at, col, _)) in marks.iter().enumerate() {
                    let tip = egui::pos2(x + width, y + line * (i as f32 + 0.5));
                    p.line_segment([*at, tip], Stroke::new(1., *col));
                    p.circle_filled(*at, t.space_2, *col);
                }
                p.rect_filled(bounds, t.space_4, t.panel.gamma_multiply(0.97));
                for (i, (_, col, layer)) in marks.iter().enumerate() {
                    let start = egui::pos2(x + t.space_8, y + line * (i as f32 + 0.5));
                    p.circle_filled(start, t.space_4, *col);
                    p.text(start + vec2(t.space_10, 0.), Align2::LEFT_CENTER, &layer.name, font.clone(), t.text);
                }
            }
        }
        let Some(at) = proj.on_screen_at(self.zero) else { return };
        p.circle_filled(at, t.space_4, t.text);
        for (i, (axis, ink)) in [("X", t.axis_x), ("Y", t.axis_y), ("Z", t.axis_z)].into_iter().enumerate() {
            let mut end = self.zero;
            end[i] += 1.;
            if let Some(tip) = proj.on_screen_at(end) {
                let v = tip - at;
                if v.length() < 0.0001 {
                    continue;
                }
                let v = v / v.length().max(0.001);
                p.arrow(at, v * (t.control_height * 1.55), Stroke::new(2.3, ink));
                p.text(at + v * (t.control_height * 1.55 + t.space_10), Align2::CENTER_CENTER, axis, FontId::proportional(t.space_12), ink);
            }
        }
        p.text(at + vec2(t.space_6, -t.space_4), Align2::LEFT_BOTTOM, "G54", FontId::proportional(t.space_12), t.text);
    }
}
pub(crate) fn draw(app: &SolveApp, painter: &Painter, proj: &Proj) {
    let Some(dialog) = app.plugin_menu.dialog() else { return };
    if dialog.session != app.session.uid {
        return;
    }
    let Some(config) = sheet::spec(dialog) else { return };
    let Some(source) = config["overlay"].as_str() else { return };
    if let Some(tab) = config["overlay_page"].as_u64()
        && tab as usize != sheet::page(painter.ctx(), dialog.id)
    {
        return;
    }
    if let Some((field, _)) = dialog.fields.iter().flatten().find(|(f, _)| f.key == source)
        && let Some(data) = field.hook.as_ref().and_then(|patch| patch.get("default")).and_then(Value::as_str)
        && let Some(area) = Envelope::checked(data)
    {
        let room = app
            .viewport
            .layout
            .as_ref()
            .map(|v| {
                // The largest unobstructed piece can be below the dialog.
                // Use its horizontal extent without pinning the key below it.
                egui::Rect::from_x_y_ranges(v.middle.x_range(), v.viewport.y_range())
            })
            .filter(|r| r.is_finite() && r.is_positive())
            .unwrap_or_else(|| painter.clip_rect());
        area.paint(painter, proj, room);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_malformed_envelopes() {
        assert!(Envelope::checked(r#"{"base":[0,0,0],"size":[50,40,3],"zero":[0,0,3]}"#).is_some());
        assert!(Envelope::checked(r#"{"base":[0,0,0],"size":[50,40,-3],"zero":[0,0,3]}"#).is_none());
    }
}
