//! Dynamic form data. IDs travel as strings in SolidCraft selectors.
use crate::{
    Res, edit,
    job::*,
    layers::{Plane, Zero},
};
use serde_json::{Value, json};

fn choice(key: impl ToString, title: impl ToString) -> Value {
    json!({"const":key.to_string(),"title":title.to_string()})
}
fn selector(items: Vec<Value>, default: impl ToString, none: &str) -> Value {
    if items.is_empty() {
        return json!({"default":"none","choices":[choice("none",none)]});
    }
    let v = default.to_string();
    let picked = if items.iter().any(|i| i["const"] == v) { json!(v) } else { items[0]["const"].clone() };
    json!({"default":picked,"choices":items})
}
fn add(out: &mut Value, v: Value) {
    if let Value::Object(fields) = v {
        for (k, val) in fields {
            out[&k] = json!({"default":val});
        }
    }
}
fn setups(j: &Job) -> Vec<Value> {
    j.setups.iter().map(|s| choice(s.id, format!("S{}  {}", s.id, s.name))).collect()
}
fn new_item(label: &str) -> Value {
    choice("new", format!("New {label}"))
}
fn ops(j: &Job, kind: Option<Kind>) -> Vec<Value> {
    j.setups
        .iter()
        .flat_map(|s| {
            s.operations
                .iter()
                .filter(move |o| kind.is_none_or(|k| k == o.kind))
                .map(|o| choice(o.id, format!("S{}  {}   ·   OP{}  T{}", s.id, o.name, o.id, o.tool)))
        })
        .collect()
}
fn overlay(out: &mut Value, result: Res<Value>, field: &str) {
    match result {
        Ok(v) => out["envelope"] = json!({"visible":false,"default":v.to_string()}),
        Err(reason) => {
            out["envelope"] = json!({"visible":false,"default":""});
            out[field]["hint"] = json!(reason);
        }
    }
}
fn defaults(out: &mut Value, source: &Value, keys: &[&str]) {
    for &name in keys {
        if let Some(value) = source.get(name) {
            out[name] = json!({"default":value});
        }
    }
}
pub fn updates(j: &Job, key: &str, p: &Value) -> Res<Value> {
    let mut out = json!({});
    let record = p["record"].as_str().unwrap_or("new");
    let id = record.parse::<u32>().ok();
    let existing = id.and_then(|n| j.setup(n).ok());
    match key {
        "setup" | "stock" => {
            let mut list = setups(j);
            let mut selected = existing;
            if key == "setup" {
                list.insert(0, new_item("setup"));
                if let Some(s) = selected {
                    add(&mut out, json!({"name":s.name,"part_x":s.part.x,"part_y":s.part.y,"corner":s.part.corner}));
                } else {
                    add(&mut out, json!({"name":format!("Setup {}",j.next_setup)}));
                }
            } else if selected.is_none() {
                selected = j.setups.first();
            }
            out["record"] = selector(list, record, "Create a setup first");
            let mut q = p.clone();
            q["record"] = out["record"]["default"].clone();
            q["action"] = json!("save");
            if let Some(s) = selected {
                defaults(&mut out, &json!(s.stock), &["released", "x", "y", "z", "origin"]);
                add(&mut out, json!(j.placement(s)));
            } else if key == "setup" {
                let mut dims = [100., 60., 10.];
                if let Some(b) = j.reference.as_ref().and_then(|r| r["bodies"].as_array()).filter(|v| v.len() == 1).and_then(|v| v.first()) {
                    let lo = j.body_min();
                    for (i, d) in dims.iter_mut().enumerate() {
                        if let Some(max) = b["bbox"]["max"][i].as_f64() {
                            *d = max - lo[i];
                        }
                    }
                }
                add(
                    &mut out,
                    json!({
                        "part_x":dims[0],"part_y":dims[1],"part_z":dims[2],"corner":0.,
                        "x":dims[0]+20.,"y":dims[1]+20.,"z":dims[2]+2.,
                        "x_ref":"center","y_ref":"center","z_ref":"center",
                        "dx":0.,"dy":0.,"dz":0.,"origin":"lower_left","zero_z":"top","released":false
                    }),
                );
                for name in ["part_x", "part_y", "part_z", "x", "y", "z", "x_ref", "y_ref", "z_ref"] {
                    if q.get(name).is_none() {
                        q[name] = out[name]["default"].clone();
                    }
                }
            }
            let result = edit::apply(j, key, &q).and_then(|trial| {
                let s = trial.setup(trial.focus.ok_or("Choose a setup")?)?;
                trial.envelope(s, None)
            });
            overlay(&mut out, result, "z");
        }
        "create" => out["setup"] = selector(setups(j), p["setup"].as_str().unwrap_or(""), "Add a setup first"),
        "tool" => {
            let mut choices = vec![new_item("tool")];
            choices.extend(j.tools.iter().map(|t| choice(t.id, format!("T{}  {}", t.id, t.name))));
            out["record"] = selector(choices, record, "Add a cutter");
            if let Some(t) = id.and_then(|id| u16::try_from(id).ok()).and_then(|id| j.tool(id).ok()) {
                add(&mut out, json!(t));
            } else {
                out["id"] = json!({"default":edit::next_tool(j)});
            }
        }
        "machine" | "hook" => {
            let selected = if key == "machine" { p["post_id"].as_str().unwrap_or(&j.post_id) } else { &j.post_id };
            let provider = crate::posts::get(selected)?;
            let defaults = if selected == j.post_id { j.machine.clone() } else { provider.defaults() };
            add(&mut out, provider.fields(&defaults, key, p)?);
            if key == "machine" {
                let choices = crate::posts::registry()?
                    .descriptors()?
                    .into_iter()
                    .map(|d| choice(d["id"].as_str().unwrap_or_default(), d["name"].as_str().unwrap_or_default()))
                    .collect();
                out["post_id"] = selector(choices, selected, "No registered posts");
            }
        }
        "post" => {
            out["record"] = selector(ops(j, None), record, "Add an operation first");
            if let Some(n) = out["record"]["default"].as_str().and_then(|s| s.parse::<u32>().ok()) {
                let (s, _, t) = j.operation(n)?;
                let message = (|| -> Res<String> {
                    j.ready(n)?;
                    let op = j.effective(n)?;
                    let h = j.range(n)?;
                    let z = match j.placement(s).zero_z {
                        Zero::Top => "current top",
                        Zero::Bottom => "bottom",
                        Zero::Center => "centre",
                    };
                    let xy = match s.stock.origin {
                        Origin::LowerLeft => "front left",
                        Origin::LowerRight => "front right",
                        Origin::UpperLeft => "back left",
                        Origin::UpperRight => "back right",
                        Origin::Center => "centre",
                    };
                    Ok(format!(
                        "T{} · {} rpm · {:.1} mm/min · plunge {:.1} mm/min · G54 {xy}, Z {z} · Lowest tip {:+.3} mm.",
                        t.id,
                        op.rpm,
                        op.feed,
                        op.entry,
                        h.end - h.zero - t.tip_drop
                    ))
                })();
                out["record"]["hint"] = json!(message.unwrap_or_else(|e| e));
            }
        }
        _ => {
            let k = edit::strategy(key)?;
            let mut list = ops(j, Some(k));
            list.insert(0, new_item("operation"));
            out["record"] = selector(list, record, "Add an operation");
            let current = id.and_then(|id| j.operation(id).ok()).filter(|(_, o, _)| o.kind == k);
            let setup = edit::id(p, "setup")
                .ok()
                .and_then(|id| j.setup(id).ok())
                .or_else(|| current.map(|(s, _, _)| s))
                .or_else(|| j.focus.and_then(|id| j.setup(id).ok()))
                .or_else(|| j.setups.first());
            out["setup"] = selector(setups(j), setup.map(|s| s.id).unwrap_or_default(), "Add a setup first");
            let saved_mode = current.map(|(_, o, _)| o.mode).unwrap_or_default();
            let mode = if k == Kind::Profile {
                out["mode"] = json!({"default":saved_mode});
                let mut options = vec![choice("pick", "Pick in viewport")];
                let mut source = "pick";
                if let Some(trace) = current.and_then(|(_, o, _)| o.trace.as_ref()) {
                    options.insert(0, choice("saved", format!("{} · {} curves", trace.name, trace.curves.len())));
                    source = "saved";
                }
                out["source"] = selector(options, source, "Pick in viewport");
                serde_json::from_value(p["mode"].clone()).unwrap_or(saved_mode)
            } else {
                ProfileMode::Outside
            };
            let accepts = |t: &Tool| Operation::accepts(k, mode, t.shape);
            let tools = j.tools.iter().filter(|t| accepts(t)).collect::<Vec<_>>();
            let t = edit::tool_id(p)
                .ok()
                .and_then(|id| j.tool(id).ok())
                .filter(|t| accepts(t))
                .or_else(|| current.map(|(_, _, t)| t).filter(|t| accepts(t)))
                .or_else(|| tools.first().copied());
            let default = t.map(|t| format!("T{}", t.id)).unwrap_or_default();
            let prompt = if mode == ProfileMode::Inset {
                "Add a ball cutter first"
            } else if mode.sketched() {
                "Add a flat or ball cutter first"
            } else {
                match k.shape() {
                    Shape::Flat => "Add a flat end mill first",
                    Shape::Roundover => "Add a roundover tool first",
                    Shape::Ball => "Add a ball cutter first",
                }
            };
            out["tool"] = selector(tools.iter().map(|t| choice(format!("T{}", t.id), format!("T{}  {}", t.id, t.name))).collect(), default, prompt);
            if let (Some(s), Some(t)) = (setup, t) {
                let mut op = current.map(|(_, o, _)| o.clone()).unwrap_or_else(|| edit::defaults(j, k, s, t));
                if !op.override_cut || op.tool != t.id {
                    op.rpm = t.rpm;
                    op.feed = t.feed;
                    op.entry = t.entry;
                }
                let stock_top = s.before(op.id).unwrap_or_else(|_| edit::remaining(s));
                if current.is_none() || mode != saved_mode {
                    op.mode = mode;
                    if k == Kind::Profile {
                        op.layers = None;
                        op.cutting = None;
                    }
                }
                if k == Kind::Pocket {
                    let surface = p["boundary"].as_str().map_or(op.floor.is_some(), |b| b == "surface");
                    out["boundary"] = json!({"default":if surface{"surface"}else{"rectangle"}});
                    if surface && (op.floor.is_none() || p.get("_resolved_floor").is_some()) && p.get("end_ref").is_none() {
                        let mut h = op.layers();
                        h.end_ref = Plane::Surface;
                        h.end_offset = 0.;
                        op.layers = Some(h);
                    } else if !surface && op.layers().end_ref == Plane::Surface {
                        let mut h = op.layers();
                        h.end_ref = Plane::Start;
                        h.end_offset = -op.depth;
                        op.layers = Some(h);
                    }
                    let mut choices = vec![choice("pick", "Pick in viewport")];
                    let mut selected = "pick";
                    if let Some(f) = &op.floor {
                        choices.insert(0, choice("saved", format!("{} · {}", f.body, f.face)));
                        selected = "saved";
                    }
                    out["surface"] = selector(choices, selected, "Pick a floor");
                }
                // Older face/edge operations had no ramp. A change of entry
                // should expose a usable length without changing the entry itself.
                if op.ramp <= 0. {
                    op.ramp = (op.step * 10.).clamp(15., 500.);
                }
                defaults(&mut out, &json!(op), &edit::op_fields(k));
                if k == Kind::Profile {
                    out["mode"] = json!({"default":mode});
                }
                let mut h = op.layers();
                let pos = j.placement(s);
                if k == Kind::Face && op.layers.is_none() && (stock_top - op.depth - pos.floor(s) - pos.part_z).abs() < 0.000001 {
                    h.end_ref = Plane::PartTop;
                    h.end_offset = 0.;
                    op.layers = Some(h);
                }
                if h.clearance == 0. {
                    h.clearance = j.limits()?.clearance;
                }
                if h.retract == 0. {
                    h.retract = h.clearance;
                }
                defaults(&mut out, &json!(h), edit::LAYERS);
                defaults(&mut out, &json!(op.options(t)), &edit::cut_keys(k));
                let result = edit::apply_fields(&mut op, t, p).and_then(|()| {
                    let h = j.heights(s, &op, t, stock_top)?;
                    out["end_offset"]["hint"] =
                        json!(format!("Z {:+.3} to {:+.3} mm   ·   {:.3} mm deep", h.start - h.zero, h.end - h.zero, h.start - h.end));
                    j.envelope(s, Some((&op, t, stock_top)))
                });
                overlay(&mut out, result, "end_offset");
            }
        }
    }
    Ok(out)
}
