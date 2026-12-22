//! Thin SolidCraft adapter. All edits are host transactions.
wit_bindgen::generate!({path:"wit",world:"panel-dialog-plugin"});
use crate::{Res, dialog, edit, ensure, job::*, review};
use craft::plugin::{
    commands, forms,
    types::{FieldFailure, PluginError},
    ui::*,
};
#[cfg(not(feature = "native-browser"))]
use craft::plugin::{
    files,
    types::{Datum, Value as Cell},
};
use exports::craft::plugin::{dialog_provider, entry, ui_provider};
use serde_json::{Value, json};

struct Plugin;
fn invalid(reason: String) -> PluginError {
    PluginError::InvalidInput(FieldFailure { field: "job".into(), reason })
}
fn host(id: &str, args: Value) -> Res<Value> {
    let s = commands::run(id, &args.to_string()).map_err(|e| format!("{id}: {e:?}"))?;
    serde_json::from_str(&s).map_err(|e| e.to_string())
}

#[derive(serde::Deserialize)]
struct Envelope {
    document: Option<Job>,
}

fn source() -> Res<String> {
    commands::run("storage.get", "{}").map_err(|e| format!("Cannot read CAM project. {e:?}"))
}
fn parse(raw: &str) -> Res<Job> {
    let v: Envelope = serde_json::from_str(raw).map_err(|e| format!("Check the saved CAM project. {e}"))?;
    Ok(v.document.unwrap_or_default())
}
fn read() -> Res<Job> {
    let j = parse(&source()?)?;
    j.check()?;
    Ok(j)
}
// A workspace hook has a fixed budget independent of the command budget.
// Keep large jobs in the Browser. The normal command path fills the checks panel.
#[cfg(feature = "native-browser")]
fn enter(_: bool) -> Res<Value> {
    Ok(json!({}))
}
#[cfg(not(feature = "native-browser"))]
fn enter(listener: bool) -> Res<Value> {
    let raw = source()?;
    if raw.len() > 6000 {
        if !listener {
            clear_data("plan").map_err(|e| format!("{e:?}"))?;
        }
        let data = [("id", "refresh"), ("label", "Open project rows"), ("tool", ""), ("status", "Refresh")].map(|(k, v)| Datum {
            path: if cfg!(feature = "native-browser") { format!("/ops/0/{k}") } else { format!("/tree/0/{k}") },
            value: Cell::Text(v.into()),
        });
        set_data("plan", &data).map_err(|e| format!("{e:?}"))?;
    } else {
        let j = parse(&raw)?;
        paint_panel(&j, None, "Check paths", "*", !listener)?;
    }
    Ok(json!({}))
}
fn store(j: &Job) -> Res<()> {
    j.check()?;
    let doc = json!(j);
    ensure(doc.to_string().len() <= 480000, "Project size limit reached")?;
    host("storage.set", json!({"document":doc}))?;
    Ok(())
}
fn snapshot() -> Res<Value> {
    let info = host("document.inspect", json!({"measure":true,"timeline":"summary"}))?;
    let bodies = info["bodies"]
        .as_array()
        .ok_or("No design information")?
        .iter()
        .map(|b| json!({"name":b["name"],"bbox":b["bbox"],"faces":b["faces"],"volume":b["volume_mm3"],"closed":b["closed"]}))
        .collect::<Vec<_>>();
    let features = info["timeline"].as_array().ok_or("No timeline")?;
    ensure(features.iter().all(|v| v["error"].is_null()), "Clear design errors before calculating paths")?;
    let features = features.iter().map(|v| json!([v["type"], v["suppressed"], v["rolled_back"]])).collect::<Vec<_>>();
    let dimensions = info["params"].as_array().into_iter().flatten().map(|p| json!([p["name"], p["value"]])).collect::<Vec<_>>();
    Ok(json!({"bodies":bodies,"features":features,"parameters":dimensions}))
}
fn resolve_pick(j: &Job, picked: &Value, mode: ProfileMode) -> Res<Trace> {
    let sketch = crate::sketch::pick(picked)?;
    let geometry = host("sketch.inspect", json!({"sketch":sketch}))?;
    let bodies = j.reference.as_ref().and_then(|v| v["bodies"].as_array());
    ensure(bodies.is_none_or(|b| b.len() <= 1), "Use at most one body for a sketch profile")?;
    let min = |i: usize| bodies.and_then(|b| b.first()).and_then(|body| body["bbox"]["min"][i].as_f64()).unwrap_or(0.);
    crate::sketch::resolve(&geometry, picked, mode, [min(0), min(1)])
}
fn resolve_form(j: &Job, p: &Value) -> Res<Value> {
    let mut data = p.clone();
    data.as_object_mut().ok_or("Select a profile")?.remove("_resolved_path");
    if p["action"] == "delete" {
        return Ok(data);
    }
    let current = edit::id(p, "record").ok().and_then(|id| j.operation(id).ok()).map(|(_, o, _)| o);
    let mode = serde_json::from_value::<ProfileMode>(p["mode"].clone()).unwrap_or_else(|_| current.map(|o| o.mode).unwrap_or_default());
    if mode.sketched() {
        let pick = if let Some(pick) = p["curve"].as_array().and_then(|v| v.first()) {
            pick.clone()
        } else if let Some(sid) = p["source"].as_str().and_then(|s| s.strip_prefix('S')).and_then(|s| s.parse::<u64>().ok()) {
            json!({"type":"sketch_curve","sketch":sid,"id":""})
        } else if p["source"] == "saved" || p["source"].is_null() {
            current.and_then(|o| o.trace.as_ref()).ok_or("Pick a sketch curve or select a sketch")?.pick_value()
        } else {
            return Err("Pick a sketch curve or select a sketch".into());
        };
        data["_resolved_path"] = json!(resolve_pick(j, &pick, mode)?);
    }
    Ok(data)
}
fn check_sketches(j: &Job) -> Res<()> {
    for o in j.setups.iter().flat_map(|s| &s.operations).filter(|o| o.sketched()) {
        let original = o.trace()?;
        let new = resolve_pick(j, &original.pick_value(), o.mode)?;
        ensure(original.unchanged(&new), &format!("The path for {} changed. Edit its profile and check the sketch again.", o.name))?;
    }
    Ok(())
}
fn body(j: &Job) -> Res<&str> {
    j.reference
        .as_ref()
        .and_then(|v| v["bodies"].as_array())
        .filter(|a| a.len() == 1)
        .and_then(|a| a[0]["name"].as_str())
        .ok_or("Use one solid body to select a pocket floor".into())
}
fn resolve_floor(j: &Job, pick: &Value) -> Res<crate::floor::Floor> {
    let body = body(j)?;
    let faces = host("model.faces", json!({"body":body}))?;
    let edges = host("model.edges", json!({"body":body}))?;
    crate::floor::Floor::resolve(&faces, &edges, pick, j.body_min())
}
fn resolve_pocket(j: &Job, p: &Value) -> Res<Value> {
    let mut q = p.clone();
    q.as_object_mut().ok_or("Choose a pocket")?.remove("_resolved_floor");
    if p["action"] == "delete" || p["boundary"] != "surface" {
        return Ok(q);
    }
    let body = body(j)?;
    let pick = if let Some(pt) = p["floor_pick"].as_array().and_then(|v| v.first()) {
        pt.clone()
    } else if let Some(index) = p["surface"].as_str().and_then(|s| s.strip_prefix('F')).and_then(|s| s.parse::<u64>().ok()) {
        json!({"body":body,"index":index})
    } else if matches!(p["surface"].as_str(), Some("saved") | None) {
        let (_, o, _) = j.operation(edit::id(p, "record")?)?;
        let floor = o.floor.as_ref().ok_or("Choose a pocket floor")?;
        json!({"body":floor.body,"name":floor.face})
    } else {
        return Err("Pick a pocket floor or choose it by name".into());
    };
    q["_resolved_floor"] = json!(resolve_floor(j, &pick)?);
    Ok(q)
}
fn check_floors(j: &Job) -> Res<()> {
    if !j.setups.iter().flat_map(|s| &s.operations).any(|o| o.floor.is_some()) {
        return Ok(());
    }
    let name = body(j)?;
    let faces = host("model.faces", json!({"body":name}))?;
    let edges = host("model.edges", json!({"body":name}))?;
    for o in j.setups.iter().flat_map(|s| &s.operations) {
        if let Some(f) = &o.floor {
            let current = crate::floor::Floor::resolve(&faces, &edges, &json!({"body":f.body,"name":f.face}), j.body_min())?;
            ensure(f.unchanged(&current), &format!("Reselect the changed pocket floor for {}", o.name))?;
        }
    }
    Ok(())
}
fn check_model(j: &Job) -> Res<()> {
    let actual = snapshot()?;
    ensure(j.reference.as_ref() == Some(&actual), "The design changed. Check the setup geometry and update the model reference before you post.")?;
    check_floors(j)?;
    check_sketches(j)
}
#[cfg(not(feature = "native-browser"))]
fn output(p: &Value, name: &str, text: &str) -> Res<String> {
    let label = p["run"].as_str().ok_or("Name the output folder")?;
    ensure(
        !label.is_empty() && label.len() <= 40 && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
        "Use 1 to 40 letters, numbers, dashes or underscores",
    )?;
    let path = format!("{label}/{name}");
    files::write_file("output", &path, text.as_bytes()).map_err(|e| format!("Check output folder grant: {e:?}"))?;
    Ok(path)
}
fn execute(key: &str, p: &Value) -> Res<Value> {
    if matches!(key, "enter" | "changed") {
        return enter(key == "changed");
    }
    let mut j = read()?;
    let mut result = json!({"ok":true});
    #[cfg(not(feature = "native-browser"))]
    let mut data = None;
    match key {
        #[cfg(feature = "native-browser")]
        "paths" | "simulate" | "library" | "plan" => {
            let mut view = if key == "library" {
                crate::viewport::library(&j)
            } else {
                let generated = check_model(&j).and_then(|()| crate::viewport::motion(&j, key == "simulate"));
                if key == "plan" && generated.is_err() {
                    return Ok(result);
                }
                generated?
            };
            view["labels"] = serde_json::from_str(include_str!("view-labels.json")).map_err(|e| e.to_string())?;
            return Ok(json!({"ok":true,"workspace_view":view}));
        }
        "edit" | "newsetup" | "newcut" | "newtool" | "refresh" => return Ok(result),
        "load" => {
            ensure(j.tools.is_empty() && j.setups.is_empty(), "Only attach a project to an empty CAM document")?;
            j = serde_json::from_str(p["json"].as_str().ok_or("Supply CAM project JSON")?).map_err(|e| e.to_string())?;
            let current = snapshot()?;
            if let Some(reference) = &j.reference {
                ensure(*reference == current, "The attached project uses a different design")?;
            }
            j.reference = Some(current);
            check_sketches(&j)?;
            check_floors(&j)?;
            store(&j)?;
        }
        "create" => {
            let s = j.setup(edit::id(p, "setup")?)?;
            let k = edit::strategy(p["kind"].as_str().ok_or("Choose a type")?)?;
            forms::open(k.key(), &json!({"setup":s.id.to_string(),"record":"new"}).to_string())
                .map_err(|e| format!("Cannot open operation. {e:?}"))?;
            return Ok(result);
        }
        "check" => {
            check_model(&j)?;
            let v = review::simulate(&j)?;
            result["operations"] = json!(v["ops"].as_array().map_or(0, Vec::len));
            #[cfg(not(feature = "native-browser"))]
            {
                data = Some(v);
            }
        }
        "post" => {
            let n = edit::id(p, "record")?;
            check_model(&j)?;
            j.ready(n)?;
            let pr = review::generate(&j, n)?;
            let name = review::filename(&j, n)?;
            #[cfg(feature = "native-browser")]
            {
                ensure(pr.nc.len() <= 950000, "This program is too large for the desktop file dialog. Reduce passes or path density.")?;
                result["nc"] = json!({"name":name,"text":pr.nc});
            }
            #[cfg(not(feature = "native-browser"))]
            {
                result["file"] = json!(output(p, &format!("{name}.nc"), &pr.nc)?);
            }
            result["minimum"] = json!(pr.report.min);
            result["maximum"] = json!(pr.report.max);
        }
        _ => {
            if key == "setup" && (j.reference.is_none() || p["relink"] == true || p["bounds"] == true) {
                let current = snapshot()?;
                if j.reference.is_some() && j.reference.as_ref() != Some(&current) {
                    ensure(p["relink"] == true, "The model changed. Check the dimensions and update the model reference.")?;
                }
                j.reference = Some(current);
            }
            let params;
            let p = if key == "profile" {
                params = resolve_form(&j, p)?;
                &params
            } else if key == "pocket" {
                params = resolve_pocket(&j, p)?;
                &params
            } else {
                p
            };
            j = edit::apply(&j, key, p)?;
            store(&j)?;
        }
    }
    #[cfg(not(feature = "native-browser"))]
    panel(
        &j,
        data.as_ref(),
        match key {
            "post" => "NC written",
            "check" => "Paths checked",
            _ => "Check paths",
        },
    )?;
    result["setups"] = json!(j.setups.len());
    result["tools"] = json!(j.tools.len());
    Ok(result)
}
impl entry::Guest for Plugin {
    fn execute(key: String, args: String) -> Result<String, PluginError> {
        let p: Value = serde_json::from_str(&args).map_err(|e| invalid(e.to_string()))?;
        execute(&key, &p).map(|v| v.to_string()).map_err(invalid)
    }
}
impl dialog_provider::Guest for Plugin {
    fn update_fields(key: String, args: String) -> Result<String, PluginError> {
        let mut j = read().map_err(invalid)?;
        let p: Value = serde_json::from_str(&args).map_err(|e| invalid(e.to_string()))?;
        if key == "setup" && (j.reference.is_none() || p["bounds"] == true) {
            j.reference = snapshot().ok().or(j.reference);
        }
        let resolved = if key == "pocket" { resolve_pocket(&j, &p) } else { Ok(p.clone()) };
        let mut updates = dialog::updates(&j, &key, resolved.as_ref().unwrap_or(&p)).map_err(invalid)?;
        if key == "pocket" {
            if let Ok(name) = body(&j)
                && let Ok(info) = host("model.faces", json!({"body":name}))
                && let Some(faces) = info["faces"].as_array()
                && let Some(opts) = updates["surface"]["choices"].as_array_mut()
            {
                for face in faces.iter().filter(|f| f["plane_normal"][2].as_f64().is_some_and(|z| z > 1. - 1e-10) && f["exact"] == true).take(60) {
                    if let (Some(index), Some(title), Some(z)) = (face["index"].as_u64(), face["name"].as_str(), face["centroid"][2].as_f64()) {
                        opts.push(json!({"const":format!("F{index}"),"title":format!("{title} · Z {z:.3} mm")}));
                    }
                }
            }
            match resolved {
                Ok(v) if v.get("_resolved_floor").is_some() => {
                    let f = &v["_resolved_floor"];
                    updates["surface"]["hint"] = json!(format!(
                        "{:.3} × {:.3} mm · R {:.3} mm",
                        f["width"].as_f64().unwrap_or_default(),
                        f["height"].as_f64().unwrap_or_default(),
                        f["radius"].as_f64().unwrap_or_default()
                    ));
                }
                Err(e) => updates["surface"]["hint"] = json!(e),
                _ => {}
            }
        }
        if key == "profile"
            && let Ok(info) = host("document.inspect", json!({}))
            && let Some(sketches) = info["sketches"].as_array()
            && let Some(choices) = updates["source"]["choices"].as_array_mut()
        {
            for sk in sketches.iter().filter(|sk| sk["status"] == "solved").take(64) {
                if let Some(id) = sk["id"].as_u64() {
                    let name = sk["name"].as_str().unwrap_or("Sketch");
                    choices.push(json!({"const":format!("S{id}"),"title":format!("{name} · S{id}")}));
                }
            }
        }
        Ok(updates.to_string())
    }
}
#[cfg(feature = "native-browser")]
include!("workspace.rs");
#[cfg(not(feature = "native-browser"))]
include!("cam_browser.rs");
export!(Plugin);
