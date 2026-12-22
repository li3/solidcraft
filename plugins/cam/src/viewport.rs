//! The viewport consumes the same NC read-back as the offline review. No file
//! grant, controller connection or permanent design object is involved.
use crate::{Res, ensure, job::Job, review};
use serde_json::{Value, json};

pub fn motion(j: &Job, carving: bool) -> Res<Value> {
    j.check()?;
    let mut paths = vec![];
    let mut failures = vec![];
    let mut count = 0;
    for s in &j.setups {
        // A later cut can depend on material removed earlier in this setup.
        // An incomplete setup must never result in a partial, misleading replay.
        let mut local = vec![];
        let mut error = None;
        for o in &s.operations {
            let r = match review::generate(j, o.id) {
                Ok(v) => v.report,
                Err(e) => {
                    error = Some(format!("{} / {} • {e}", s.name, o.name));
                    break;
                }
            };
            count += r.moves.len();
            ensure(count <= 45000, "This job exceeds the viewport budget. Reduce the number of passes or moves.")?;
            let moves = r.moves.iter().map(|p| [p.x, p.y, p.z, p.f]).collect::<Vec<_>>();
            let stock = &s.stock;
            local.push(json!({
                "id":o.id,"label":o.name,"setup":s.name,"setup_id":s.id,"tool":j.tool(o.tool)?,
                "stock":[stock.x,stock.y,stock.z],"top":j.range(o.id)?.zero,"zero":stock.zero(),
                "base":j.base(s),
                "corner":if stock.released{s.part.corner}else{0.},
                "moves":moves
            }));
        }
        if let Some(e) = error {
            failures.push(e);
        } else {
            paths.extend(local);
        }
    }
    if paths.is_empty() {
        return Err(failures.first().cloned().unwrap_or_else(|| "Add a cutting operation first".to_owned()));
    }
    let data = json!({"type":"motion","version":1,"carving":carving,"ops":paths,"skipped":failures});
    ensure(data.to_string().len() < 1_000_000, "Too many moves for the viewport. Reduce the pass count.")?;
    Ok(data)
}

pub fn library(j: &Job) -> Value {
    let mut links = vec![];
    for s in &j.setups {
        for op in &s.operations {
            links.push(json!({"label":op.name,"setup":s.name,"tool":op.tool,"id":op.id,"kind":op.kind}));
        }
    }
    json!({"type":"library","version":1,"tools":j.tools,"links":links})
}
