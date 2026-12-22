//! A bounded, transient display supplied by an approved workspace read command.
//! The existing part viewport owns the camera and the GPU. No design data is edited here.
mod library;
mod mesh;
mod stock;
use crate::gpu::{Frame, GpuScene, SceneSlot};
use crate::{SolveApp, ui_kit as kit};
use egui::{Align2, Context, Rect, vec2};
use serde_json::Value;
use solidcraft_theme::Tokens;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use stock::{Cut, Playback};

/// A design snapshot is immutable. Any edit, undo, tab change or plugin update
/// makes the cached motion unusable. Only the approved provider can reuse it.
struct Cached {
    session: u64,
    doc: std::sync::Weak<solidcraft_engine::doc::Document>,
    approval: String,
    plugin: String,
    workspace: String,
    payload: Value,
}

pub(crate) fn reuse(app: &mut SolveApp, plugin: &str, approval: &str, entry: &str, mode: &str) -> bool {
    if !matches!(mode, "stock" | "path") {
        return false;
    }
    let Some(c) = &app.plugin_motion.cache else { return false };
    if c.session != app.session.uid
        || !std::ptr::eq(c.doc.as_ptr(), Arc::as_ptr(&app.session.doc))
        || c.plugin != plugin
        || c.approval != approval
        || crate::plugin_workspaces::active_id(app) != Some(c.workspace.as_str())
    {
        return false;
    }
    let mut data = c.payload.clone();
    data["carving"] = Value::Bool(mode == "stock");
    if let Err(error) = receive(app, plugin, entry, &data) {
        app.set_status(error, true);
    }
    true
}

#[derive(Default)]
pub(crate) struct State {
    cache: Option<Cached>,
    pub focus: Option<(bool, u32)>,
    session: u64,
    document: std::sync::Weak<solidcraft_engine::doc::Document>,
    workspace: String,
    provider: String,
    labels: Labels,
    player: Option<Player>,
    tools: Option<library::Library>,
    restore: bool,
    serial: u64,
    original: Option<(u64, solidcraft_viewport::Camera)>,
    framed: Option<u32>,
}
#[derive(Default)]
struct Labels(BTreeMap<String, String>);
impl Labels {
    fn get<'a>(&'a self, key: &'a str) -> &'a str {
        self.0.get(key).map_or(key, String::as_str)
    }
}

struct Player {
    play: Playback,
    playing: bool,
    last: f64,
    speed: usize,
    stock: bool,
    tool: bool,
    paths: bool,
    rapid: bool,
    chain: bool,
    dirty: bool,
    key: u64,
    slot: SceneSlot,
    missing: Vec<String>,
}
impl Player {
    fn select(&mut self, index: usize) {
        self.play.choose(index);
        self.playing = false;
        self.dirty = true;
    }
    fn seek(&mut self, target: f64) {
        self.play.seek(target);
        self.dirty = true;
    }
    fn tick(&mut self, ctx: &Context) {
        let now = ctx.input(|inp| inp.time);
        let dt = (now - self.last).clamp(0., 0.15);
        self.last = now;
        if !self.playing {
            return;
        }
        let end = self.play.end();
        let speed = match self.speed {
            0..=4 => f64::from(1u32 << self.speed) / 60.,
            5 => end / 10.,
            _ => end / 20.,
        };
        let next = self.play.at + dt * speed;
        self.seek(next);
        if next >= end {
            let k = self.play.active;
            if self.chain && self.play.ops.get(k + 1).is_some_and(|o| o.setup_id == self.play.ops[k].setup_id) {
                self.select(k + 1);
                self.playing = true;
            } else {
                self.playing = false;
            }
        }
        ctx.request_repaint();
    }
}

impl State {
    pub(crate) fn pick(&mut self, scope: Option<(bool, u32)>) {
        self.focus = scope;
        if let Some(p) = &mut self.player
            && scope.is_some()
        {
            match Playback::index(&p.play.ops, scope) {
                Some(index) if index != p.play.active => p.select(index),
                None => self.stop(),
                _ => {}
            }
        }
    }
    fn stop(&mut self) {
        self.restore |= self.player.take().is_some();
        self.tools = None;
        self.framed = None;
    }
}

pub(crate) fn receive(app: &mut SolveApp, plugin: &str, entry: &str, data: &Value) -> Result<(), String> {
    let ws = crate::plugin_workspaces::active_workspace(&app.plugin_workspaces).ok_or_else(|| tr!("ui.plugin_no_result").to_owned())?;
    let kind = data.get("type").and_then(Value::as_str);
    let schema = ws.plugin.entries.iter().find(|e| e.name == entry).map(|e| &e.input_schema);
    if ws.plugin.id != plugin
        || data["version"] != 1
        || kind.is_none()
        || schema.and_then(|s| s.get("x-solidcraft-workspace-view")).and_then(Value::as_str) != kind
    {
        return Err(tr!("ui.plugin_no_result").to_owned());
    }
    let labels: BTreeMap<String, String> = serde_json::from_value(data["labels"].clone()).map_err(|e| e.to_string())?;
    if labels.len() > 128 || labels.values().any(|s| s.len() > 320) {
        return Err(tr!("ui.plugin_no_result").to_owned());
    }
    let state = &mut app.plugin_motion;
    if kind == Some("motion")
        && let Some(mode) = schema.and_then(|s| s["x-solidcraft-motion"].as_str())
    {
        state.cache = Some(Cached {
            session: app.session.uid,
            doc: Arc::downgrade(&app.session.doc),
            approval: ws.plugin.approval.clone(),
            plugin: plugin.to_owned(),
            workspace: ws.id.clone(),
            payload: data.clone(),
        });
        if mode == "prime" {
            return Ok(());
        }
    }
    state.stop();
    state.session = app.session.uid;
    state.document = Arc::downgrade(&app.session.doc);
    state.workspace.clone_from(&ws.id);
    state.provider = plugin.to_owned();
    state.labels = Labels(labels);
    match kind {
        Some("motion") => {
            let cuts: Vec<Cut> = serde_json::from_value(data["ops"].clone()).map_err(|e| e.to_string())?;
            let index = match (state.focus, Playback::index(&cuts, state.focus)) {
                (_, Some(index)) => index,
                (None, None) => 0,
                (Some(_), None) => {
                    let reason = data["skipped"].get(0).and_then(Value::as_str).unwrap_or_else(|| state.labels.get("skipped"));
                    return Err(reason.to_owned());
                }
            };
            let play = Playback::new(cuts, index).ok_or_else(|| state.labels.get("limit").to_owned())?;
            let stock = data["carving"] == true;
            let missing = serde_json::from_value(data["skipped"].clone()).map_err(|e| e.to_string())?;
            state.player = Some(Player {
                play,
                playing: stock,
                last: 0.,
                speed: 6,
                stock,
                tool: true,
                paths: !stock,
                rapid: true,
                chain: state.focus.is_none_or(|(s, _)| s),
                dirty: true,
                key: 0,
                slot: Default::default(),
                missing,
            });
        }
        Some("library") => state.tools = Some(library::Library::read(data)?),
        _ => return Err(tr!("ui.plugin_no_result").to_owned()),
    }
    Ok(())
}

/// Drop a stale stock mesh before rendering another workspace, edit, undo or document.
pub(crate) fn prepare(app: &mut SolveApp, ctx: &Context) {
    let workspace = crate::plugin_workspaces::active_id(app).map(str::to_owned);
    let state = &mut app.plugin_motion;
    if state.session != app.session.uid
        || !std::ptr::eq(state.document.as_ptr(), Arc::as_ptr(&app.session.doc))
        || workspace.as_deref() != Some(state.workspace.as_str())
    {
        if state.session != app.session.uid || workspace.as_deref() != Some(state.workspace.as_str()) {
            state.focus = None;
        }
        state.stop();
        if state.cache.as_ref().is_some_and(|c| {
            c.session != app.session.uid
                || !std::ptr::eq(c.doc.as_ptr(), Arc::as_ptr(&app.session.doc))
                || workspace.as_deref() != Some(c.workspace.as_str())
        }) {
            state.cache = None;
        }
        state.session = app.session.uid;
        state.document = Arc::downgrade(&app.session.doc);
        state.workspace = workspace.unwrap_or_default();
    }
    if std::mem::take(&mut state.restore) {
        app.viewport.invalidate_view_uploads();
    }
    if let Some(p) = &mut state.player {
        p.tick(ctx);
    }
    frame_setup(app);
}

/// Match the camera to the actual setup, including documents that have no CAD
/// bodies. A preview owns only the temporary framing, never a stored named view.
pub(crate) fn bounds(app: &SolveApp) -> Option<solidcraft_engine::geom::Aabb3> {
    use cad_values::Vec3;
    let p = app.plugin_motion.player.as_ref()?;
    if !p.stock {
        return None;
    }
    let cut = &p.play.ops[p.play.active];
    let [x, y, z] = cut.base;
    let [w, h, d] = cut.stock;
    let margin = cut.tool.diameter * 0.5;
    Some(solidcraft_engine::geom::Aabb3 {
        min: Vec3::new(x - margin, y - margin, z),
        max: Vec3::new(x + w + margin, y + h + margin, z + d + cut.tool.stickout * 0.65),
    })
}

pub(crate) fn fitted(app: &SolveApp, cam: solidcraft_viewport::Camera) -> Option<solidcraft_viewport::Camera> {
    let bounds = bounds(app)?;
    let mut layout = app.viewport.layout.clone()?;
    let t = Tokens::get();
    // The playback window floats above the usual navigation bar. Use the
    // same framing calculation as Home and Fit, with free space left for it.
    let reserved = t.control_height * 7. + t.space_16;
    let bottom = (layout.viewport.bottom() - reserved).max(layout.viewport.top() + layout.viewport.height() * 0.38);
    // Leave the compass at the side on wide views, so its height need not
    // also be reserved above the stock.
    if layout.middle.width() > 3.0 * t.form_card_width && layout.axis_view.is_positive() {
        layout.drawable.min.y = layout.middle.top() + t.space_8;
        layout.drawable.max.x = layout.drawable.right().min(layout.axis_view.left() - t.space_8);
    }
    layout.drawable.max.y = layout.drawable.bottom().min(bottom);
    layout.middle = layout.drawable;
    crate::viewport_layout::fit_bounds_sized(cam, &bounds, &layout, app.view_fov(), 0.91)
}

fn frame_setup(app: &mut SolveApp) {
    let state = &mut app.plugin_motion;
    let Some(p) = state.player.as_ref().filter(|player| player.stock) else {
        state.framed = None;
        if let Some((session, cam)) = state.original.take()
            && app.session.uid == session
        {
            app.cancel_view_animation();
            app.cam = cam;
        }
        return;
    };
    let setup = p.play.ops[p.play.active].setup_id;
    if state.framed == Some(setup) {
        return;
    }
    if let Some(cam) = fitted(app, app.cam) {
        app.plugin_motion.original.get_or_insert((app.session.uid, app.cam));
        app.plugin_motion.framed = Some(setup);
        app.cancel_view_animation();
        app.cam = cam;
    }
}

pub(crate) fn present(app: &mut SolveApp, frame: &mut Frame) {
    let state = &mut app.plugin_motion;
    let Some(p) = &mut state.player else { return };
    if p.dirty {
        state.serial = state.serial.wrapping_add(1);
        p.key = 0x16f8_927e_e000_0000 ^ state.serial;
        p.slot = Arc::new(Mutex::new(Some(mesh::scene(&p.play, p.stock, p.tool, p.paths, p.rapid))));
        p.dirty = false;
    }
    // Keep ephemeral uploads out of the document's own cached slots. In Paths mode the
    // model remains present and only the temporary highlight layer is replaced.
    frame.hover_body = None;
    frame.selection_all = false;
    frame.pv_hide = true;
    if p.stock {
        frame.key = p.key;
        frame.slot = Arc::clone(&p.slot);
        frame.hl_key = 0;
        frame.hl_slot = empty();
        frame.sketch_key = 0;
        frame.sketch_slot = empty();
        frame.moving = None;
        frame.images.clear();
        frame.clouds.clear();
        frame.outline = false;
        frame.ao_samples = 0;
        frame.ssaa = 1.;
        frame.occlusion = false;
    } else {
        frame.hl_key = p.key;
        frame.hl_slot = Arc::clone(&p.slot);
    }
}
fn empty() -> SceneSlot {
    Arc::new(Mutex::new(Some(GpuScene::default())))
}

pub(crate) fn controls(app: &mut SolveApp, ctx: &Context, rect: Rect) {
    if crate::plugin_menu::inline_active(app) && app.plugin_motion.tools.is_none() && !crate::plugin_menu::inline_pending(app) {
        // A document change removes its catalog. Keep the guarded editor in the normal dock.
        app.plugin_menu.inline = None;
    }
    if crate::plugin_menu::inline_active(app)
        && !ctx.egui_wants_keyboard_input()
        && !egui::Popup::is_any_open(ctx)
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        crate::plugin_menu::inline_cancel(app);
        ctx.request_repaint();
        return;
    }
    if (app.plugin_motion.tools.is_some() || app.plugin_motion.player.is_some())
        && app.dialog.is_none()
        && app.plugin_menu.dialog().is_none()
        && !ctx.egui_wants_keyboard_input()
        && !egui::Popup::is_any_open(ctx)
        && !kit::Menu::any_open(ctx)
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        app.plugin_motion.stop();
        ctx.request_repaint();
        return;
    }
    if let Some(mut tools) = app.plugin_motion.tools.take() {
        let inline = crate::plugin_menu::inline_active(app);
        let labels = std::mem::take(&mut app.plugin_motion.labels);
        let (closed, edit) = tools.show(ctx, rect, &labels, inline, |ui| crate::plugin_menu::inline_editor(app, ui));
        app.plugin_motion.labels = labels;
        if closed {
            crate::plugin_menu::inline_cancel(app);
        } else {
            app.plugin_motion.tools = Some(tools);
            if let Some((entry, params)) = edit {
                let plugin = app.plugin_motion.provider.clone();
                let result = if entry == "tool" {
                    crate::plugin_menu::inline_open(app, &plugin, &entry, &params)
                } else {
                    app.plugin_motion.tools = None;
                    crate::plugin_menu::open_form(app, &plugin, &entry, &params)
                };
                if let Err(msg) = result {
                    app.set_status(msg, true);
                }
            }
        }
        return;
    }
    let state = &mut app.plugin_motion;
    let Some(p) = &mut state.player else {
        return;
    };
    let old = p.stock;
    let before = p.play.active;
    let closed = player_ui(ctx, rect, p, &state.labels);
    if p.play.active != before {
        state.focus = Some((false, p.play.ops[p.play.active].id));
    }
    if p.stock != old {
        state.restore = true;
    }
    if closed {
        state.stop();
        ctx.request_repaint();
    }
}

fn player_ui(ctx: &Context, rect: Rect, p: &mut Player, labels: &Labels) -> bool {
    use kit::HistoryTransport as Step;
    let text = |key: &'static str| labels.get(key);
    let t = Tokens::get();
    let cards = ((rect.width() - t.space_16 * 2.) / t.form_card_width).clamp(1., 1.58);
    let title = text(if p.stock { "simulation" } else { "paths" });
    let pos = rect.center_bottom() - vec2(0., t.control_height * 2. + t.space_8);
    kit::Window::new(egui::Id::unique("sc_workspace_motion"), "play", title).cards(cards).placed(Align2::CENTER_BOTTOM, pos).show_body(ctx, |ui| {
        let mut index = p.play.active;
        let options = p.play.ops.iter().map(|o| format!("{}   /   {}   ·   T{}", o.setup, o.label, o.tool.id)).collect::<Vec<_>>();
        let names = options.iter().map(String::as_str).collect::<Vec<_>>();
        let height = t.control_height;
        ui.horizontal(|ui| {
            let rate_width = height * 3.25;
            let w = (ui.available_width() - rate_width - ui.spacing().item_spacing.x).max(height);
            ui.allocate_ui_with_layout(vec2(w, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                kit::dropdown(ui, "motion_cut", &mut index, &names);
            });
            ui.allocate_ui_with_layout(vec2(rate_width, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                let ten = tr!("ui.agent_chat_span_s", n = "10");
                let twenty = tr!("ui.agent_chat_span_s", n = "20");
                kit::dropdown(ui, "motion_rate", &mut p.speed, &["1×", "2×", "4×", "8×", "16×", &ten, &twenty]);
            });
        });
        if index != p.play.active {
            p.select(index);
        }
        let end = p.play.end();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = t.space_2;
            for button in Step::WITH_PLAY {
                let (_, hit) = ui.allocate_space(vec2(height, height));
                let labels = kit::PlayLabels { play: text("play"), stop: text("pause") };
                if button.show_as(ui, hit, p.playing, "motion:", labels).clicked() {
                    p.playing = match button {
                        Step::First => {
                            p.seek(0.);
                            false
                        }
                        Step::Back => {
                            let n = p.play.segment;
                            let last = if p.play.at > p.play.times[n] + 1e-10 { n } else { n.saturating_sub(1) };
                            p.seek(p.play.times[last]);
                            false
                        }
                        Step::Play => {
                            if p.play.at >= end {
                                p.seek(0.);
                            }
                            !p.playing
                        }
                        Step::Forward => {
                            p.seek(p.play.times.get(p.play.segment + 1).copied().unwrap_or(end));
                            false
                        }
                        Step::Last => {
                            p.seek(end);
                            false
                        }
                    };
                }
            }
            let mut time = p.play.at;
            // In a wrapped row available_width() includes the transport
            // buttons. Measure the rest of this line to avoid an empty row.
            let w = (ui.available_size_before_wrap().x - height * 1.9).max(height * 3.);
            ui.allocate_ui_with_layout(vec2(w, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                if kit::slider(ui, &mut time, 0.0..=end, kit::Slider { show_value: false, ..Default::default() }).changed() {
                    p.playing = false;
                    p.seek(time);
                }
            });
            let progress = ui.monospace(format!("{:3.0}%", p.play.at / end * 100.));
            kit::Container::tooltip(&progress, &format!("{} / {}", p.play.segment + 1, p.play.ops[p.play.active].moves.len()));
        });
        let old = (p.stock, p.tool, p.paths, p.rapid);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = t.space_2;
            for (icon, label, state) in [
                ("box", "stock", &mut p.stock),
                ("hole", "tool", &mut p.tool),
                ("pattern_path", "paths", &mut p.paths),
                ("move", "rapids", &mut p.rapid),
                ("chain", "chain", &mut p.chain),
            ] {
                let (_, hit) = ui.allocate_space(vec2(height, height));
                let r = kit::icon_toggle_at(ui, hit, icon, text(label), *state);
                kit::Container::tooltip(&r, text(label));
                if r.clicked() {
                    *state = !*state;
                }
            }
            let [x, y, z, feed] = p.play.position;
            ui.add_space(t.space_4);
            let readout = ui.monospace(format!("X{x:.2}  Y{y:.2}  Z{z:.2}"));
            let velocity = if feed == 0. { text("rapid").to_owned() } else { format!("F {feed:.1} mm/min") };
            kit::Container::tooltip(&readout, &format!("{velocity}   ·   {} {:.2} mm", text("pitch"), p.play.stock.dx.max(p.play.stock.dy)));
        });
        if p.stock != old.0 && !p.stock {
            p.paths = true;
        }
        if old != (p.stock, p.tool, p.paths, p.rapid) {
            p.dirty = true;
        }
        for msg in p.missing.iter().take(2) {
            ui.colored_label(t.warning, format!("{}  {}", text("skipped"), msg));
        }
        if p.playing || p.dirty {
            ctx.request_repaint();
        }
    })
}
