//! Test-only providers prove dispatch without adding a second machine to the product.
use cam_post_altmill::AltMill;
use cam_postprocess::{Limits, Move, Path, PostProcessor, Registry, Result};
use machining::{job::Job, planner};
use serde_json::{Value, json};

struct Diagnostic(bool);
impl PostProcessor for Diagnostic {
    fn id(&self) -> &'static str {
        "test.trace"
    }
    fn descriptor(&self) -> Result<Value> {
        Ok(json!({"id":self.id(),"name":"Deterministic trace","settings":{},"api":1}))
    }
    fn defaults(&self) -> Value {
        json!({})
    }
    fn validate(&self, _: &Value) -> Result<Limits> {
        Ok(Limits { clearance: 15., stock_max: [1000.; 3], rpm: [1000, 24000], max_feed: 13000. })
    }
    fn fields(&self, _: &Value, _: &str, _: &Value) -> Result<Value> {
        Ok(json!({}))
    }
    fn edit(&self, _: &Value, _: &str, _: &Value) -> Result<Value> {
        Ok(json!({}))
    }
    fn emit(&self, path: &Path, _: &Value) -> Result<String> {
        serde_json::to_string(&path.moves).map_err(|e| e.to_string())
    }
    fn decode(&self, _: &Path, _: &Value, nc: &str) -> Result<Vec<Move>> {
        let mut moves: Vec<Move> = serde_json::from_str(nc).map_err(|e| e.to_string())?;
        if self.0 {
            moves[1].z += 1.;
        }
        Ok(moves)
    }
}
fn plan() -> Path {
    let j: Job = serde_json::from_str(include_str!("../examples/plate.json")).unwrap();
    planner::plan(&j, 1).unwrap()
}
#[test]
fn provider_is_chosen_by_id() {
    let providers: &[&dyn PostProcessor] = &[&AltMill, &Diagnostic(false)];
    let list = Registry::new(providers).unwrap();
    assert_eq!(list.descriptors().unwrap().len(), 2);
    assert!(list.find("absent").is_err());
    let path = plan();
    let post = list.compile("altmill", &AltMill.defaults(), &path).unwrap();
    let other = list.compile("test.trace", &json!({}), &path).unwrap();
    assert!(post.nc.contains("G90 G94"));
    assert!(other.nc.starts_with('['));
    assert_eq!(post.moves.len(), other.moves.len());
}
#[test]
fn duplicate_providers_and_divergent_replay_are_rejected() {
    assert!(Registry::new(&[&AltMill, &AltMill]).is_err());
    let providers: &[&dyn PostProcessor] = &[&Diagnostic(true)];
    let registry = Registry::new(providers).unwrap();
    let error = registry.compile("test.trace", &json!({}), &plan()).unwrap_err();
    assert!(error.contains("Decoded program"));
}
#[test]
fn dialect_rejects_extra_unsafe_or_mistimed_motion() {
    let p = plan();
    let settings = AltMill.defaults();
    let valid = AltMill.emit(&p, &settings).unwrap();
    for damaged in [
        valid.replace("M30", "M30\nM3"),
        valid.replace("G21", "G20"),
        valid.replace("G0 Z15.0000", "G0 Z0.0000"),
        valid.replace("F1700.0000", "F9999"),
        valid.replace("G54\n", "G55\n"),
    ] {
        assert_ne!(valid, damaged);
        assert!(AltMill.decode(&p, &settings, &damaged).is_err());
    }
    let mut unsafe_move = p.clone();
    unsafe_move.moves[1].f = 0.;
    assert!(AltMill.emit(&unsafe_move, &settings).is_err());
}
#[test]
fn hooks_are_settings_and_cannot_inject_motion() {
    for (stage, code, note, seconds) in
        [("after_program", 0, "After", 2), ("before_m", 7, "Unknown", 0), ("before_m", 3, "A) G0 X2", 0), ("after_m", 0, "All", 1)]
    {
        let p = json!({"stage":stage,"code":code,"note":note,"seconds":seconds});
        assert!(AltMill.edit(&AltMill.defaults(), "hook", &p).is_err());
    }
    assert!(AltMill.edit(&AltMill.defaults(), "machine", &json!({"speed":42})).is_err());
    let desc = AltMill.descriptor().unwrap();
    for (k, v) in desc["settings"].as_object().unwrap() {
        assert_eq!(v["default"].as_f64(), AltMill.defaults()[k].as_f64());
    }
}
#[test]
fn unavailable_post_cannot_be_replaced_silently() {
    let mut j: Job = serde_json::from_str(include_str!("../examples/tray.json")).unwrap();
    j.post_id = "other".into();
    assert!(j.check().unwrap_err().contains("unavailable"));
    assert!(planner::plan(&j, 2).is_err());
}
