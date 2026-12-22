//! A document catalog and its usage links. Every editor is a guarded plugin form.
use super::{
    Labels,
    stock::{Cutter, Shape},
};
use crate::ui_kit as kit;
use cad_geom::det::DetMath;
use egui::{Align2, Context, Rect, pos2, vec2};
use serde::Deserialize;
use serde_json::{Value, json};
use solidcraft_theme::Tokens;

#[derive(Deserialize)]
struct Link {
    label: String,
    setup: String,
    tool: u16,
    id: u32,
    kind: String,
}
pub(super) struct Library {
    tools: Vec<Cutter>,
    links: Vec<Link>,
    query: String,
    shape: usize,
    selected: Option<u16>,
}
type Edit = Option<(String, Value)>;

impl Library {
    pub(super) fn read(data: &Value) -> Result<Self, String> {
        let tools: Vec<Cutter> = serde_json::from_value(data["tools"].clone()).map_err(|e| e.to_string())?;
        let links: Vec<Link> = serde_json::from_value(data["links"].clone()).map_err(|e| e.to_string())?;
        if tools.len() > 255 || links.len() > 255 || !tools.iter().all(Cutter::valid) {
            return Err(tr!("ui.plugin_no_result").to_owned());
        }
        Ok(Self { tools, links, query: String::new(), shape: 0, selected: None })
    }
    pub(super) fn show(&mut self, ctx: &Context, rect: Rect, labels: &Labels, inline: bool, mut editor: impl FnMut(&mut egui::Ui)) -> (bool, Edit) {
        let text = |key: &'static str| labels.get(key);
        let tokens = Tokens::get();
        let mut edit = None;
        let cards = ((rect.width() - tokens.space_16 * 2.) / tokens.form_card_width).clamp(1.2, 2.95);
        let closed = kit::Window::new(egui::Id::unique("sc_workspace_library"), "library", text("library"))
            .placed(Align2::CENTER_CENTER, rect.center())
            .cards(cards)
            .show_body(ctx, |ui| {
                ui.columns(2, |cols| {
                    if inline {
                        cols[0].disable();
                        cols[1].disable();
                    }
                    kit::hint_field(&mut cols[0], &mut self.query, text("filter"));
                    kit::dropdown(&mut cols[1], "catalog_shape", &mut self.shape, &[text("all"), text("flat"), text("ball"), text("roundover")]);
                });
                let search = self.query.trim().to_lowercase();
                let matches = self
                    .tools
                    .iter()
                    .filter(|item| {
                        let family = match item.shape {
                            Shape::Flat => 1,
                            Shape::Ball => 2,
                            Shape::Roundover => 3,
                        };
                        (self.shape == 0 || self.shape == family)
                            && format!("t{} {} {}", item.id, item.name, item.diameter).to_lowercase().contains(&search)
                    })
                    .collect::<Vec<_>>();
                if !matches.iter().any(|t| Some(t.id) == self.selected) {
                    self.selected = matches.first().map(|t| t.id);
                }
                ui.separator();
                ui.columns(2, |cols| {
                    let list = &mut cols[0];
                    if inline {
                        list.disable();
                    }
                    list.strong(format!("{}   ·   {} / {}", text("document_tools"), matches.len(), self.tools.len()));
                    egui::ScrollArea::vertical().max_height(tokens.control_height * 10.).id_salt("library_rows").show(list, |ui| {
                        if matches.is_empty() {
                            ui.label(text("empty"));
                        }
                        for t in &matches {
                            let label = format!("T{}   {}", t.id, t.name);
                            let item = kit::Item::action(&format!("cutter-{}", t.id), &label, "hole");
                            if kit::menu::list_row_lit(ui, &item, self.selected == Some(t.id)).is_some() {
                                self.selected = Some(t.id);
                                if ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary)) {
                                    edit = Some(("tool".into(), json!({"record":t.id.to_string()})));
                                }
                            }
                        }
                    });
                    if inline {
                        if let Some(tool) = matches.iter().find(|t| Some(t.id) == self.selected) {
                            geometry(list, tool);
                        }
                        editor(&mut cols[1]);
                        return;
                    }
                    let info = &mut cols[1];
                    if let Some(t) = matches.iter().find(|t| Some(t.id) == self.selected) {
                        info.strong(format!("T{}   {}", t.id, t.name));
                        geometry(info, t);
                        info.horizontal_wrapped(|ui| {
                            ui.label(text(match t.shape {
                                Shape::Flat => "flat",
                                Shape::Ball => "ball",
                                Shape::Roundover => "roundover",
                            }));
                            ui.colored_label(
                                if t.verified { tokens.agent_ok } else { tokens.warning },
                                if t.verified { text("verified") } else { text("draft") },
                            );
                        });
                        let number = |v: f64| format!("{v:.3}").trim_end_matches('0').trim_end_matches('.').to_string();
                        let label_width = (info.available_width() * 0.41).max(tokens.control_height * 3.);
                        egui::Grid::new("library_geometry").num_columns(2).min_col_width(label_width).show(info, |ui| {
                            for (l, r) in [
                                (text("diameter"), format!("Ø {} / {} mm", number(t.diameter), number(t.shank))),
                                (text("flutes"), format!("{}   ·   {} mm", t.flutes, number(t.cut_length))),
                                (text("stickout"), format!("{} mm", number(t.stickout))),
                                (text("speed"), format!("{} rpm", t.rpm)),
                                (text("feeds"), format!("{} / {} mm/min", number(t.feed), number(t.entry))),
                            ] {
                                ui.add(egui::Label::new(egui::RichText::new(l).color(tokens.text_dim)).wrap());
                                ui.add(egui::Label::new(r).wrap());
                                ui.end_row();
                            }
                        });
                        info.separator();
                        info.strong(text("used"));
                        if !self.links.iter().any(|l| l.tool == t.id) {
                            info.label(text("unused"));
                        }
                        for l in self.links.iter().filter(|l| l.tool == t.id) {
                            // A link is a prefilled form, never a programmatic command.
                            let label = format!("{}   /   {}", l.setup, l.label);
                            if kit::text_button(info, &label, true).clicked() {
                                edit = Some((l.kind.clone(), json!({"record":l.id.to_string()})));
                            }
                        }
                    }
                });
                if inline {
                    return;
                }
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if kit::button(ui, text("new_tool"), kit::Button::Normal).clicked() {
                        edit = Some(("tool".into(), json!({"record":"new"})));
                    }
                    if let Some(id) = self.selected {
                        if kit::button(ui, text("edit_tool"), kit::Button::Primary).clicked() {
                            edit = Some(("tool".into(), json!({"record":id.to_string()})));
                        }
                        if kit::button(ui, text("copy_tool"), kit::Button::Normal).clicked() {
                            edit = Some(("tool".into(), json!({"record":id.to_string(),"action":"copy"})));
                        }
                        if kit::button(ui, text("delete_tool"), kit::Button::Enabled(!self.links.iter().any(|l| l.tool == id))).clicked() {
                            edit = Some(("tool".into(), json!({"record":id.to_string(),"action":"delete"})));
                        }
                    }
                });
            });
        (closed, edit)
    }
}

/// Side elevation of the cutting envelope, with dimensions from the selected tool.
fn geometry(ui: &mut egui::Ui, t: &Cutter) {
    let tokens = Tokens::get();
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), tokens.control_height * 3.4), egui::Sense::hover());
    let k = (area.width() * 0.86 / t.stickout as f32).min(area.height() * 0.86 / t.diameter.max(t.shank) as f32);
    let r = t.diameter as f32 / 2.;
    let a = t.radius as f32;
    let drop = t.tip_drop as f32;
    let x0 = area.center().x - k * t.stickout as f32 / 2.;
    let pt = |x: f32, y: f32| pos2(x0 + x * k, area.center().y - y * k);
    let head = (t.cut_length as f32 + drop).min(t.stickout as f32);
    let shank = t.shank as f32 / 2.;
    let painter = ui.painter_at(area);
    painter.rect_filled(Rect::from_two_pos(pt(head, shank), pt(t.stickout as f32, -shank)), 0., tokens.text_dim);
    let neck = (r - a).max(0.);
    let mut rings = vec![];
    match t.shape {
        Shape::Flat => rings.push((0., r)),
        Shape::Ball => {
            for i in 0..=20 {
                let u = i as f32 * std::f32::consts::FRAC_PI_2 / 20.;
                rings.push((r * (1. - u.det_cos()), r * u.det_sin()));
            }
        }
        Shape::Roundover => {
            if t.pilot_diameter > 0. {
                rings.extend([(0., t.pilot_diameter as f32 * 0.5), (drop, t.pilot_diameter as f32 * 0.5)]);
            }
            rings.push((drop, neck));
            for i in 1..=20 {
                let u = i as f32 * std::f32::consts::FRAC_PI_2 / 20.;
                rings.push((drop + a * u.det_sin(), r - a * u.det_cos()));
            }
        }
    }
    rings.push((head, r));
    for seg in rings.windows(2) {
        let [(x, u), (y, v)] = [seg[0], seg[1]];
        painter.add(egui::Shape::convex_polygon(vec![pt(x, u), pt(y, v), pt(y, -v), pt(x, -u)], tokens.accent, egui::Stroke::NONE));
    }
}
