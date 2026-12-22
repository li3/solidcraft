//! One authoritative edit path for Browser, ribbon, panel and command callers.
use crate::{
    Res,
    cutting::{Entry, Pattern},
    ensure,
    job::*,
    layers::{Anchor, Plane},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

fn decode<T: DeserializeOwned>(v: Value) -> Res<T> {
    serde_json::from_value(v).map_err(|e| e.to_string())
}
pub fn id(p: &Value, k: &str) -> Res<u32> {
    p[k].as_str().and_then(|s| s.parse().ok()).filter(|id| *id > 0).ok_or_else(|| format!("Select {k}"))
}
pub fn strategy(key: &str) -> Res<Kind> {
    decode(json!(key))
}
pub fn tool_id(p: &Value) -> Res<u16> {
    p["tool"]
        .as_str()
        .and_then(|x| x.strip_prefix('T'))
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| "Add a compatible cutter to the tool library".into())
}
fn allocate(next: &mut u32) -> Res<u32> {
    let id = *next;
    *next = id.checked_add(1).ok_or("ID limit reached")?;
    Ok(id)
}
fn patch<T: Serialize + DeserializeOwned>(target: &mut T, p: &Value, keys: &[&str]) -> Res<()> {
    let mut value = json!(target);
    for &k in keys {
        if let Some(x) = p.get(k) {
            value[k] = x.clone();
        }
    }
    *target = decode(value)?;
    Ok(())
}
fn action(p: &Value) -> Res<&str> {
    let a = p["action"].as_str().unwrap_or("save");
    ensure(matches!(a, "save" | "copy" | "delete" | "earlier" | "later"), "Choose an edit action")?;
    ensure(a != "delete" || p["remove"] == true, "Confirm the deletion")?;
    Ok(a)
}
fn move_one<T>(items: &mut [T], index: usize, a: &str) -> Res<()> {
    match a {
        "earlier" if index > 0 => items.swap(index, index - 1),
        "later" if index + 1 < items.len() => items.swap(index, index + 1),
        "earlier" | "later" => {
            return Err("This item is already at the end in that direction".into());
        }
        _ => {}
    }
    Ok(())
}
fn copy_name(name: &str) -> String {
    format!("{} copy", name.chars().take(55).collect::<String>())
}
fn edit_setup(j: &mut Job, key: &str, p: &Value, a: &str) -> Res<()> {
    let new = p["record"] == "new";
    ensure(!new || (key == "setup" && a == "save"), "Create the setup before editing or moving it")?;
    let mut setup = if new {
        let id = allocate(&mut j.next_setup)?;
        Setup {
            id,
            placement: None,
            name: format!("Setup {id}"),
            part: Part { x: 100., y: 60., corner: 0. },
            stock: Stock { x: 120., y: 80., z: 12., left: 10., front: 10., origin: Origin::LowerLeft, released: false },
            operations: vec![],
        }
    } else {
        j.setup(id(p, "record")?)?.clone()
    };
    if a == "delete" {
        j.setups.retain(|s| s.id != setup.id);
        return Ok(());
    }
    let mut pos = j.placement(&setup);
    if key == "setup" {
        if let Some(n) = p["name"].as_str() {
            setup.name = n.trim().to_owned();
        }
        for (dest, k) in [(&mut setup.part.x, "part_x"), (&mut setup.part.y, "part_y"), (&mut setup.part.corner, "corner")] {
            if let Some(value) = p.get(k) {
                *dest = decode(value.clone())?;
            }
        }
        if p["bounds"] == true {
            let body = j
                .reference
                .as_ref()
                .and_then(|v| v["bodies"].as_array())
                .filter(|v| v.len() == 1)
                .and_then(|v| v.first())
                .ok_or("Use one solid body to read model bounds")?;
            let d = |i: usize| -> Res<f64> {
                Ok(body["bbox"]["max"][i].as_f64().ok_or("No maximum")? - body["bbox"]["min"][i].as_f64().ok_or("No minimum")?)
            };
            setup.part.x = d(0)?;
            setup.part.y = d(1)?;
            pos.part_z = d(2)?;
        }
    }
    patch(&mut setup.stock, p, &["x", "y", "z", "left", "front", "origin", "released"])?;
    if let Some(z) = p.get("part_z").filter(|_| p["bounds"] != true) {
        pos.part_z = decode(z.clone())?;
    }
    patch(&mut pos, p, &["x_ref", "y_ref", "z_ref", "dx", "dy", "dz", "zero_z"])?;
    if p.get("left").is_some() {
        pos.x_ref = Anchor::Min;
        pos.dx = setup.stock.left;
    }
    if p.get("front").is_some() {
        pos.y_ref = Anchor::Min;
        pos.dy = setup.stock.front;
    }
    if p["center"] == true {
        pos.x_ref = Anchor::Center;
        pos.y_ref = Anchor::Center;
        pos.dx = 0.;
        pos.dy = 0.;
    }
    // A legacy command that did not specify Z described the entire blank.
    if new && p.get("part_z").is_none() && p["bounds"] != true {
        pos.part_z = setup.stock.z;
    }
    if setup.stock.released {
        setup.stock.x = setup.part.x;
        setup.stock.y = setup.part.y;
        pos.x_ref = Anchor::Center;
        pos.y_ref = Anchor::Center;
        pos.dx = 0.;
        pos.dy = 0.;
    }
    [setup.stock.left, setup.stock.front] = pos.xy(&setup);
    setup.placement = Some(pos);
    setup.check()?;
    if new {
        j.setups.push(setup);
        return Ok(());
    }
    let pos = j.setups.iter().position(|s| s.id == setup.id).ok_or("Setup is no longer present")?;
    if a == "copy" {
        setup.id = allocate(&mut j.next_setup)?;
        if setup.name == j.setups[pos].name {
            setup.name = copy_name(&setup.name);
        }
        if p["empty"] == true {
            setup.operations.clear();
        }
        for o in &mut setup.operations {
            o.id = allocate(&mut j.next_operation)?;
        }
        j.setups.insert(pos + 1, setup);
    } else {
        j.setups[pos] = setup;
        move_one(&mut j.setups, pos, a)?;
    }
    Ok(())
}

fn edit_tool(j: &mut Job, p: &Value, a: &str) -> Res<()> {
    let new = p["record"] == "new";
    ensure(matches!(a, "save" | "delete" | "copy") && (!new || a == "save"), "Check the tool action")?;
    let mut data = if new {
        json!({})
    } else {
        let old = u16::try_from(id(p, "record")?).map_err(|e| e.to_string())?;
        let current = j.tool(old)?;
        if a == "delete" {
            ensure(!j.setups.iter().flat_map(|s| &s.operations).any(|o| o.tool == old), "This tool is in use. Change its operations first.")?;
            j.tools.retain(|t| t.id != old);
            return Ok(());
        }
        let mut v = json!(current);
        if a != "copy" {
            ensure(p.get("id").is_none_or(|n| *n == old), "To change the tool number, copy the tool to a new number")?;
        } else {
            v["id"] = json!(next_tool(j));
        }
        v
    };
    for (k, v) in p.as_object().ok_or("Check the tool")? {
        if !matches!(k.as_str(), "record" | "action" | "remove") {
            data[k] = v.clone();
        }
    }
    if a == "copy" {
        if p["id"] == id(p, "record")? {
            data["id"] = json!(next_tool(j));
        }
        data["verified"] = json!(false);
    }
    if data["shape"] != "roundover" {
        data["tip_drop"] = json!(0.);
        data["pilot_diameter"] = json!(0.);
    }
    if data["shape"] == "flat" {
        data["radius"] = json!(0.);
    }
    let t: Tool = decode(data)?;
    t.check()?;
    if new || a == "copy" {
        ensure(j.tools.iter().all(|other| other.id != t.id), "Choose an unused tool number")?;
    }
    if let Some(old) = j.tools.iter().find(|old| old.id == t.id) {
        if json!(old) != json!(t) {
            for o in j.setups.iter_mut().flat_map(|s| &mut s.operations).filter(|o| o.tool == t.id) {
                ensure(Operation::accepts(o.kind, o.mode, t.shape), "This tool shape is required by an operation. Make a new tool.")?;
            }
        }
        j.tools.retain(|q| q.id != t.id);
    }
    j.tools.push(t);
    j.tools.sort_by_key(|q| q.id);
    Ok(())
}
pub fn next_tool(j: &Job) -> u16 {
    (1..=u16::MAX).find(|n| !j.tools.iter().any(|t| t.id == *n)).unwrap_or(1)
}
pub fn op_fields(k: Kind) -> Vec<&'static str> {
    let mut keys = vec!["name", "override_cut", "rpm", "feed", "entry", "step", "ramp"];
    keys.extend(match k {
        Kind::Face => vec!["stepover"],
        Kind::Profile => vec!["mode", "inset", "turn", "tabs", "tab_width", "tab_height"],
        Kind::EdgeFinish | Kind::Clearing => vec![],
        Kind::Pocket => vec!["stepover", "px", "py", "width", "height"],
    });
    keys
}
pub const LAYERS: &[&str] = &["start_ref", "start_offset", "end_ref", "end_offset", "clearance", "retract"];
pub fn cut_keys(k: Kind) -> Vec<&'static str> {
    let mut keys = vec!["entry_type", "direction"];
    if k != Kind::Profile {
        keys.extend(["helix_diameter", "pitch"]);
    }
    if k == Kind::EdgeFinish {
        keys.extend(["lead_in", "lead_out", "in_radius", "out_radius"]);
    }
    if matches!(k, Kind::Clearing | Kind::Pocket) {
        keys.push("optimal_load");
    }
    if k == Kind::Pocket {
        keys.push("pattern");
    }
    keys
}
pub fn defaults(j: &Job, k: Kind, s: &Setup, t: &Tool) -> Operation {
    let mut o = Operation::defaults(k, s, t);
    let mut h = o.layers();
    let pos = j.placement(s);
    let top = pos.floor(s) + pos.part_z;
    if k == Kind::Face && top < remaining(s) - 1e-6 {
        h.end_ref = Plane::PartTop;
        h.end_offset = 0.;
    }
    let mut options = o.options(t);
    if k == Kind::Pocket {
        options.entry_type = Entry::Helix;
        options.direction = crate::cutting::Direction::Climb;
    }
    o.layers = Some(h);
    o.cutting = Some(options);
    o
}
pub fn remaining(s: &Setup) -> f64 {
    let mut trial = s.clone();
    if let Some(last) = trial.operations.last().cloned() {
        let mut end = last;
        end.id = 0;
        trial.operations.push(end);
        trial.before(0).unwrap_or(s.stock.z)
    } else {
        s.stock.z
    }
}
pub fn apply_fields(o: &mut Operation, t: &Tool, p: &Value) -> Res<()> {
    let mut keys = op_fields(o.kind);
    // Old command clients can still supply depth, through or lift.
    keys.extend(["depth", "through", "lift", "clockwise"]);
    let old_mode = o.mode;
    patch(o, p, &keys)?;
    let mut h = o.layers();
    if p.get("depth").is_some() && p.get("end_ref").is_none() && !o.outside() && o.kind != Kind::EdgeFinish {
        h.end_ref = Plane::Start;
        h.end_offset = -o.depth;
    }
    if o.kind == Kind::Profile && p.get("end_ref").is_none() && o.mode != old_mode {
        if o.outside() {
            h.end_ref = Plane::StockBottom;
            h.end_offset = -o.through;
        } else {
            h.end_ref = Plane::Start;
            h.end_offset = -o.depth;
        }
    }
    if o.outside() && p.get("through").is_some() {
        h.end_ref = Plane::StockBottom;
        h.end_offset = -o.through;
    }
    if o.kind == Kind::EdgeFinish && p.get("lift").is_some() {
        h.end_ref = Plane::Form;
        h.end_offset = o.lift;
    }
    patch(&mut h, p, LAYERS)?;
    let mut c = o.options(t);
    patch(&mut c, p, &cut_keys(o.kind))?;
    if o.kind == Kind::Clearing {
        c.pattern = Pattern::Adaptive;
    }
    if let Some(v) = p.get("_resolved_floor").filter(|_| o.kind == Kind::Pocket) {
        let floor: crate::floor::Floor = decode(v.clone())?;
        o.px = floor.x;
        o.py = floor.y;
        o.width = floor.width;
        o.height = floor.height;
        o.floor = Some(floor);
    }
    if p["boundary"] == "rectangle" {
        o.floor = None;
    }
    if o.kind == Kind::Pocket && p["boundary"] == "surface" {
        ensure(o.floor.is_some(), "Pick a horizontal pocket floor or select it by name")?;
    }
    o.layers = Some(h);
    o.cutting = Some(c);
    Ok(())
}
fn edit_operation(j: &mut Job, k: Kind, p: &Value, a: &str) -> Res<()> {
    let new = p["record"] == "new";
    ensure(!new || a == "save", "Add the operation before moving or copying it")?;
    let original = if new {
        None
    } else {
        let (s, o, _) = j.operation(id(p, "record")?)?;
        ensure(o.kind == k, "Select the matching operation type")?;
        let i = j.setups.iter().position(|q| q.id == s.id).ok_or("Setup not found")?;
        let pos = s.operations.iter().position(|q| q.id == o.id).ok_or("Operation not found")?;
        Some((i, pos))
    };
    if a == "delete"
        && let Some((i, pos)) = original
    {
        j.setups[i].operations.remove(pos);
        return Ok(());
    }
    let sid = id(p, "setup")?;
    let destination = j.setups.iter().position(|s| s.id == sid).ok_or("Select a setup")?;
    let t = j.tool(tool_id(p)?)?;

    let mut o = match original {
        Some((i, pos)) => j.setups[i].operations[pos].clone(),
        None => defaults(j, k, &j.setups[destination], t),
    };
    o.tool = t.id;
    apply_fields(&mut o, t, p)?;
    ensure(Operation::accepts(k, o.mode, t.shape), "Choose a compatible tool")?;
    if o.sketched() {
        if let Some(trace) = p.get("_resolved_path") {
            let next: Trace = decode(trace.clone())?;
            o.trace = Some(next);
        }
        ensure(o.trace.is_some(), "Pick a sketch curve or choose a sketch")?;
    } else {
        o.trace = None;
    }
    if k == Kind::Profile && !o.outside() {
        o.tabs = 0;
        o.through = 0.;
    }
    o.name = o.name.trim().to_owned();
    if !o.override_cut {
        o.rpm = t.rpm;
        o.feed = t.feed;
        o.entry = t.entry;
    }
    if original.is_none() || a == "copy" {
        o.id = allocate(&mut j.next_operation)?;
        if let Some((i, pos)) = original
            && o.name == j.setups[i].operations[pos].name
        {
            o.name = copy_name(&o.name);
        }
    }
    if j.setups[destination].placement.is_none() {
        j.setups[destination].placement = Some(j.placement(&j.setups[destination]));
    }
    let oid = o.id;
    if let Some((i, pos)) = original
        && a != "copy"
    {
        if i == destination {
            let ops = &mut j.setups[i].operations;
            ops[pos] = o;
            move_one(ops, pos, a)?;
        } else {
            ensure(a == "save", "Save to the new setup before you change the order")?;
            j.setups[i].operations.remove(pos);
            j.setups[destination].operations.push(o);
        }
    } else {
        j.setups[destination].operations.push(o);
    }
    if a == "save" {
        j.validate_cut(oid)?;
    }
    Ok(())
}

pub fn apply(source: &Job, key: &str, p: &Value) -> Res<Job> {
    let mut j = source.clone();
    let a = action(p)?;
    match key {
        "setup" | "stock" => edit_setup(&mut j, key, p, a)?,
        "tool" => edit_tool(&mut j, p, a)?,
        "machine" | "hook" => {
            let id = if key == "machine" { p["post_id"].as_str().unwrap_or(&j.post_id) } else { &j.post_id };
            let provider = crate::posts::get(id)?;
            if id != j.post_id {
                j.post_id = id.to_owned();
                j.machine = provider.defaults();
            }
            j.machine = provider.edit(&j.machine, key, p)?;
        }
        _ => edit_operation(&mut j, strategy(key)?, p, a)?,
    }
    let requested = match key {
        "setup" if a == "copy" || p["record"] == "new" => j.next_setup.checked_sub(1),
        "setup" | "stock" => id(p, "record").ok(),
        _ => id(p, "setup").ok(),
    };
    j.focus = requested.or(j.focus).filter(|n| j.setups.iter().any(|s| s.id == *n));
    j.check()?;
    Ok(j)
}
