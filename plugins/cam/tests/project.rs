use machining::{
    dialog,
    edit::apply,
    job::{Job, Origin},
    migrate, planner, posts, review, viewport,
};
use serde_json::{Value, json};

fn plate() -> Job {
    serde_json::from_str(include_str!("../examples/plate.json")).unwrap()
}
fn tray() -> Job {
    serde_json::from_str(include_str!("../examples/tray.json")).unwrap()
}
fn set(j: &Job, key: &str, p: Value) -> Job {
    apply(j, key, &p).unwrap()
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 0.00011, "{a} vs {b}")
}

#[test]
fn post_summary_obeys_the_host_hint_contract() {
    let job = plate();
    for (id, valid) in [("1", true), ("4", false), ("5", false)] {
        let fields = dialog::updates(&job, "post", &json!({"record":id})).unwrap();
        let hint = fields["record"]["hint"].as_str().unwrap();
        assert!(hint.len() <= 1024 && !hint.chars().any(char::is_control));
        assert!(hint.contains(if valid { "G54" } else { "Verify T" }), "{hint}");
        assert_eq!(fields["record"]["default"], id);
    }
}

#[test]
fn record_fields_do_not_shadow_the_document_in_a_declarative_host() {
    let manifest: Value = serde_json::from_str(include_str!("../native/machining/plugin.json")).unwrap();
    for entry in manifest["runtime"]["entries"].as_array().unwrap() {
        if matches!(entry["name"].as_str(), Some("stock" | "setup" | "face" | "profile" | "edge-finish" | "pocket" | "clearing")) {
            for (key, field) in entry["input_schema"]["properties"].as_object().unwrap() {
                if !matches!(key.as_str(), "bounds" | "relink" | "empty" | "action" | "remove" | "envelope") {
                    assert!(field.get("default").is_none(), "{}.{key} shadows the record", entry["name"]);
                }
            }
        }
    }
}

#[test]
fn empty_document_and_empty_setup_are_valid() {
    let j = Job::default();
    j.check().unwrap();
    assert!(review::simulate(&j).is_err());
    let j = set(&j, "setup", json!({"record":"new","name":"Top","part_x":68,"part_y":34,"x":90,"y":65,"z":18,"center":true}));
    assert_eq!(j.setup(1).unwrap().stock.left, 11.);
    assert!(j.tools.is_empty());
    assert_eq!(j.focus, Some(1));
    assert!(viewport::motion(&j, true).is_err());
    assert_eq!(viewport::library(&j)["tools"], json!([]));
}
#[test]
fn legacy_project_remaps_without_changing_motion() {
    let migrated = migrate::convert(&serde_json::from_str(include_str!("../examples/legacy.json")).unwrap()).unwrap();
    let expected = plate();
    assert_eq!(migrated.setups.len(), 3);
    assert_eq!(migrated.tools.len(), 4);
    for (i, (len, z)) in [(576, -3.), (576, -3.), (1474, -24.25), (568, -8.8), (338, -3.)].iter().enumerate() {
        let id = i as u32 + 1;
        let computed = review::generate(&migrated, id).unwrap();
        assert_eq!(computed.report.moves.len(), *len);
        near(computed.report.min[2], *z);
        assert_eq!(computed.nc, review::generate(&expected, id).unwrap().nc);
        assert_eq!(migrated.ready(id).is_ok(), i < 3);
    }
    let profile = review::generate(&migrated, 3).unwrap().report;
    assert_eq!(profile.tabs.len(), 8);
    for [x, y, axis] in profile.tabs {
        assert!(profile.moves.windows(2).any(|w| {
            let (a, b) = (w[0], w[1]);
            let span = if axis == 0. { (a.x - b.x).abs() } else { (a.y - b.y).abs() };
            (a.z + 21.).abs() < 1e-4
                && (b.z + 21.).abs() < 1e-4
                && ((a.x + b.x) / 2. - x).abs() < 1e-4
                && ((a.y + b.y) / 2. - y).abs() < 1e-4
                && (span - 12. - 6.).abs() < 1e-4
        }));
    }
}
#[test]
fn independent_job_uses_one_tool_and_a_center_datum() {
    let j = tray();
    let p = review::generate(&j, 2).unwrap();
    assert_eq!(p.report.moves.len(), 140);
    assert_eq!(p.report.tool, 7);
    assert_eq!(p.report.stock.origin, Origin::Center);
    near(p.report.min[2], -4.6);
    near(p.report.stock.z, 12.);
    near(p.report.min[0], -26.825);
    near(p.report.max[0], 26.825);
    near(p.report.min[1], -10.825);
    near(p.report.max[1], 10.825);
    assert!(j.ready(2).is_err());
}
#[test]
fn origin_is_independent_of_part_offsets() {
    let j = plate();
    let orig = planner::plan(&j, 3).unwrap();
    for (origin, x, y) in [("lower_right", 400., 0.), ("upper_left", 0., 280.), ("upper_right", 400., 280.), ("center", 200., 140.)] {
        let modified = set(&j, "stock", json!({"record":"2","origin":origin}));
        let checks = review::generate(&modified, 3).unwrap();
        assert_eq!(checks.report.moves.len(), orig.moves.len());
        for (a, b) in orig.moves.iter().zip(checks.report.moves) {
            near(a.x - x, b.x);
            near(a.y - y, b.y);
            near(a.z, b.z);
        }
    }
}
#[test]
fn setup_copies_get_fresh_ids() {
    let j = set(&plate(), "setup", json!({"record":"2","action":"copy"}));
    assert_eq!(j.setup(4).unwrap().operations.iter().map(|o| o.id).collect::<Vec<_>>(), [6, 7]);
    assert_eq!(j.focus, Some(4));
    let j = set(&j, "setup", json!({"record":"1","action":"copy","empty":true}));
    assert!(j.setup(5).unwrap().operations.is_empty());
    assert!(apply(&j, "setup", &json!({"record":"4","action":"delete"})).is_err());
    let j = set(&j, "setup", json!({"record":"4","action":"delete","remove":true}));
    assert!(j.operation(6).is_err());
    assert!(j.operation(3).is_ok());
    assert_eq!(j.next_operation, 8);
}
#[test]
fn an_operation_can_move_and_change_order() {
    let j = set(&plate(), "face", json!({"record":"2","setup":"1","tool":"T1"}));
    assert_eq!(j.operation(2).unwrap().0.id, 1);
    near(j.setup(1).unwrap().before(2).unwrap(), 27.);
    near(j.setup(2).unwrap().before(3).unwrap(), 27.);
    let j = set(&j, "face", json!({"record":"2","setup":"1","tool":"T1","action":"earlier"}));
    assert_eq!(j.setups[0].operations[0].id, 2);
    assert_eq!(review::filename(&j, 2).unwrap(), "01-S1-OP2-face-T1");
    assert!(apply(&j, "face", &json!({"record":"2","setup":"1","tool":"T1","action":"earlier"})).is_err());
}
#[test]
fn tool_is_shared_but_local_overrides_survive() {
    let j = set(&plate(), "tool", json!({"record":"1","feed":1999,"rpm":15000}));
    assert_eq!(j.effective(1).unwrap().feed, 1999.);
    assert_eq!(j.effective(2).unwrap().rpm, 15000);
    assert_eq!(j.effective(3).unwrap().feed, 1500.);
    let j = set(&j, "tool", json!({"record":"1","action":"copy","id":29}));
    assert!(!j.tool(29).unwrap().verified);
    assert!(apply(&j, "tool", &json!({"record":"1","action":"delete","remove":true})).is_err());
    assert!(apply(&j, "tool", &json!({"record":"1","id":23})).is_err());
    assert!(apply(&j, "tool", &json!({"record":"2","action":"copy","id":1})).is_err());
    let j = set(&j, "tool", json!({"record":"29","action":"delete","remove":true}));
    assert!(j.tool(29).is_err());
}
#[test]
fn invalid_edits_are_atomic() {
    let j = plate();
    let original = json!(j);
    for (k, p) in [
        ("tool", json!({"record":"1","diameter":0})),
        ("tool", json!({"record":"1","shape":"ball","radius":3.175})),
        ("setup", json!({"record":"1","part_x":9000})),
        ("stock", json!({"record":"1","left":-1})),
        ("profile", json!({"record":"5","setup":"3","tool":"T1"})),
        ("face", json!({"record":"1","setup":"1","tool":"T1","depth":62})),
        ("setup", json!({"record":"new","name":"☃\nsecond"})),
        ("machine", json!({"post_id":"missing"})),
        ("hook", json!({"stage":"after_program","code":0,"seconds":1,"note":"Later"})),
    ] {
        assert!(apply(&j, k, &p).is_err(), "{k} {p}");
        assert_eq!(json!(j), original);
    }
}
#[test]
fn dynamic_choices_are_bound_to_ids_and_shape() {
    let j = plate();
    let field = dialog::updates(&j, "profile", &json!({"record":"5"})).unwrap();
    assert_eq!(field["tool"]["default"], "T4");
    assert_eq!(field["tool"]["choices"].as_array().unwrap().len(), 1);
    assert_eq!(field["inset"]["default"], 16.);
    assert_eq!(field["setup"]["default"], "3");
    let post = dialog::updates(&j, "machine", &json!({})).unwrap();
    assert_eq!(post["post_id"]["default"], "altmill");
    assert_eq!(post["clearance"]["default"], 15.);
}
#[test]
fn viewport_and_nc_readback_use_the_same_moves() {
    for j in [plate(), tray()] {
        let doc = viewport::motion(&j, true).unwrap();
        assert_eq!(doc["carving"], true);
        assert_eq!(doc["skipped"], json!([]));
        let replay = review::simulate(&j).unwrap();
        for (v, r) in doc["ops"].as_array().unwrap().iter().zip(replay["ops"].as_array().unwrap()) {
            assert_eq!(v["id"], r["id"]);
            assert_eq!(v["top"], r["stock"]["z"]);
            for (m, n) in v["moves"].as_array().unwrap().iter().zip(r["moves"].as_array().unwrap()) {
                assert_eq!(*m, json!([n["x"], n["y"], n["z"], n["f"]]));
            }
        }
        assert_eq!(viewport::motion(&j, false).unwrap()["ops"], doc["ops"]);
    }
}
#[test]
fn bad_geometry_excludes_entire_affected_setup() {
    let mut j = plate();
    j.setups[2].operations[1].inset = 2.;
    let view = viewport::motion(&j, true).unwrap();
    assert_eq!(view["skipped"].as_array().unwrap().len(), 1);
    assert_eq!(view["ops"].as_array().unwrap().len(), 3);
    assert!(review::simulate(&j).is_err());
    assert!(j.ready(5).is_err());
}
#[test]
fn post_settings_and_hooks_apply_to_the_selected_operation() {
    let mut j = plate();
    j = set(&j, "machine", json!({"post_id":"altmill","accessory":true,"dwell_s":6}));
    for (stage, code, secs) in [
        ("before_program", 0, 0),
        ("after_program", 0, 0),
        ("after_tool_change", 0, 0),
        ("before_tool_change", 0, 1),
        ("before_m", 3, 0),
        ("after_m", 8, 2),
    ] {
        j = set(&j, "hook", json!({"stage":stage,"code":code,"note":stage,"seconds":secs}));
    }
    let p = review::generate(&j, 1).unwrap();
    assert!(p.nc.starts_with("(HOOK before_program)"));
    assert!(p.nc.contains("(HOOK before_m)\nS16000 M3\nG4 P6\nM8\n(HOOK after_m)\nG4 P2"));
    assert!(p.nc.ends_with("M9\nM5\n(HOOK before_tool_change)\nG4 P1\n(HOOK after_program)\nM30\n"));
    let path = planner::plan(&j, 1).unwrap();
    let post = posts::get(&j.post_id).unwrap();
    assert!(post.decode(&path, &j.machine, &p.nc.replace("M8", "M7")).is_err());
    let j = set(&j, "machine", json!({"controlled":false,"accessory":false}));
    let text = review::generate(&j, 1).unwrap().nc;
    assert!(!text.lines().any(|l| matches!(l, "M8" | "M9" | "M5") || l.ends_with(" M3")));
}
#[test]
fn malformed_content_cannot_turn_into_script_or_nc() {
    let j = set(&plate(), "setup", json!({"record":"3","name":"x</script><script>z()"}));
    assert!(!review::generate(&j, 4).unwrap().nc.contains("script"));
    let mut data = json!(j);
    data["v"] = Value::Null;
    assert!(serde_json::from_value::<Job>(data).is_err());
}
