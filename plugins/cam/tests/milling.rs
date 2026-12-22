//! Cross-check work coordinates, entry methods, clearance, swept area and post hooks.
use machining::{dialog, edit, job::Job, review, viewport};
use serde_json::{Value, json};
fn tray() -> Job {
    serde_json::from_str(include_str!("../examples/tray.json")).unwrap()
}
fn part() -> Job {
    serde_json::from_str(include_str!("../examples/plate.json")).unwrap()
}
fn apply(j: &Job, key: &str, p: Value) -> Job {
    edit::apply(j, key, &p).unwrap()
}
fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 0.00011, "{a} != {b}");
}
fn op(j: &Job, n: u32, mut p: Value) -> Job {
    let (s, o, t) = j.operation(n).unwrap();
    p["setup"] = json!(s.id.to_string());
    p["tool"] = json!(format!("T{}", t.id));
    p["record"] = json!(n.to_string());
    apply(j, o.kind.key(), p)
}
#[test]
fn signed_offsets_and_stock_zero_share_world_coordinates() {
    for (z_ref, dz, floor) in [("min", 2., 2.), ("max", 2., 6.), ("center", -2., 2.)] {
        let j = apply(
            &tray(),
            "stock",
            json!({"record":"1","part_z":12.,"x":140.,"y":100.,"z":20.,
            "origin":"upper_right","x_ref":"max","dx":5.,"y_ref":"center","dy":-2.,"z_ref":z_ref,"dz":dz,"zero_z":"center"}),
        );
        let s = &j.setups[0];
        near(s.stock.left, 35.);
        near(s.stock.front, 18.);
        near(j.base(s)[2], -floor);
        let q = j.envelope(s, None).unwrap();
        assert_eq!(q["zero"], json!([105., 82., 10. - floor]));
        let result = dialog::updates(&j, "stock", &json!({"record":"1","dx":7.})).unwrap();
        let v: Value = serde_json::from_str(result["envelope"]["default"].as_str().unwrap()).unwrap();
        near(v["base"][0].as_f64().unwrap(), -33.);
        let j = op(&j, 1, json!({"start_ref":"stock_top","end_ref":"part_top","end_offset":0.,"clearance":20.,"retract":3.}));
        near(j.setups[0].before(2).unwrap(), floor + 12.);
        let r = review::generate(&j, 1).unwrap();
        near(r.report.min[2], floor + 2.);
        assert!(r.nc.contains("G54 BACK RIGHT CENTER") && r.nc.contains("G0 Z30.0000"));
        assert!(r.report.moves.iter().any(|m| m.f > 0. && (m.z - 13.).abs() < 1e-5));
        let envelope = dialog::updates(&j, "face", &json!({"record":"1"})).unwrap();
        let v: Value = serde_json::from_str(envelope["envelope"]["default"].as_str().unwrap()).unwrap();
        near(v["planes"][3]["z"].as_f64().unwrap(), 12.);
    }
}
#[test]
fn bottom_and_center_zero_preserve_tabs_and_cut_coordinates() {
    let j = part();
    let origin = review::generate(&j, 3).unwrap().report;
    for (datum, fraction) in [("top", 0.), ("center", 0.5), ("bottom", 1.)] {
        let changed = apply(&j, "stock", json!({"record":"2","zero_z":datum}));
        let r = review::generate(&changed, 3).unwrap().report;
        assert_eq!(r.tabs.len(), origin.tabs.len());
        for (a, b) in r.tabs.iter().flatten().zip(origin.tabs.iter().flatten()) {
            near(*a, *b);
        }
        assert_eq!(r.moves.len(), origin.moves.len());
        for (a, b) in origin.moves.iter().zip(&r.moves) {
            near(a.z + origin.stock.z * fraction, b.z);
        }
        let ops = viewport::motion(&changed, true).unwrap();
        near(ops["ops"][2]["top"].as_f64().unwrap(), origin.stock.z * (1. - fraction));
    }
}
#[test]
fn rows_honor_direction_and_off_stock_entries() {
    for dir in ["climb", "conventional", "both"] {
        for entry in ["plunge", "ramp", "helix"] {
            let j = op(
                &tray(),
                1,
                json!({"direction":dir,"entry_type":entry,"ramp":15.,"helix_diameter":3.,"pitch":0.5,"override_cut":true,"entry":213.}),
            );
            let r = review::generate(&j, 1).unwrap().report;
            let dx = r.moves.windows(2).filter(|ab| ab[1].f > 0. && (ab[1].x - ab[0].x).abs() > 100.).map(|ab| ab[1].x > ab[0].x).collect::<Vec<_>>();
            assert!(dx.len() > 8);
            if dir == "both" {
                assert!(dx.windows(2).any(|w| w[0] != w[1]));
            } else {
                assert!(dx.iter().all(|&x| x == (dir == "conventional")));
            }
            for w in r.moves.windows(2).filter(|ab| ab[1].z < ab[0].z - 1e-5) {
                near(w[1].f, 213.);
            }
        }
    }
}
#[test]
fn direction_and_entry_retain_profiles_and_exposed_form_geometry() {
    for dir in ["climb", "conventional", "both"] {
        for entry in ["plunge", "ramp"] {
            let j = op(&part(), 3, json!({"entry_type":entry,"direction":dir}));
            let r = review::generate(&j, 3).unwrap().report;
            assert_eq!(r.tabs.len(), 8);
            let j = op(&part(), 5, json!({"entry_type":entry,"direction":dir}));
            near(review::generate(&j, 5).unwrap().report.min[2], -3.);
        }
        for entry in ["plunge", "ramp", "helix"] {
            let j = op(
                &part(),
                4,
                json!({"entry_type":entry,"direction":dir,"lead_in":true,"in_radius":10.,"lead_out":false,"ramp":30.,"helix_diameter":4.,"pitch":0.8}),
            );
            let report = review::generate(&j, 4).unwrap().report;
            near(report.moves[0].y, report.moves.last().unwrap().y - 10.);
        }
    }
}
fn swept(moves: &[cam_postprocess::Move], x: f64, y: f64, z: f64, r: f64) -> bool {
    moves.windows(2).any(|pair| {
        let (a, b) = (pair[0], pair[1]);
        if b.f == 0. || a.z > z + 0.0001 || b.z > z + 0.0001 {
            return false;
        }
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let u = (((x - a.x) * dx + (y - a.y) * dy) / (dx * dx + dy * dy).max(1e-16)).clamp(0., 1.);
        libm::hypot(x - a.x - u * dx, y - a.y - u * dy) <= r + 0.0002
    })
}
#[test]
fn adaptive_pocket_covers_floor_and_load_changes_lap_count() {
    let mut lengths = vec![];
    for load in [1.5, 0.9] {
        let j = op(
            &tray(),
            2,
            json!({"pattern":"adaptive","optimal_load":load,"entry_type":"helix","pitch":0.5,"helix_diameter":3.2,"step":2.5,"direction":"climb"}),
        );
        let r = review::generate(&j, 2).unwrap().report;
        lengths.push(r.moves.len());
        for x in (-29..=29).step_by(2) {
            for y in (-13..=13).step_by(2) {
                assert!(swept(&r.moves, x as f64, y as f64, -4.6, 3.175), "uncut floor at {x}, {y}");
            }
        }
    }
    assert!(lengths[1] > lengths[0]);
}
#[test]
fn outside_clearing_respects_an_offset_boss() {
    let j = apply(
        &tray(),
        "setup",
        json!({"record":"1","part_z":12.,"x":122.,"y":90.,"x_ref":"min","dx":8.,"y_ref":"max","dy":9.,"corner":6.,"origin":"lower_left"}),
    );
    let j = apply(
        &j,
        "clearing",
        json!({"record":"new","setup":"1","tool":"T7","entry_type":"ramp","optimal_load":1.2,"direction":"climb","step":1.,"ramp":15.}),
    );
    let r = review::generate(&j, 3).unwrap().report;
    for x in (0..=122).step_by(3) {
        for y in (0..=90).step_by(3) {
            let inside = (9..=107).contains(&x) && (22..=80).contains(&y);
            if inside && !((12..=104).contains(&x) || (25..=77).contains(&y)) {
                continue;
            }
            if x == 8 || x == 108 || y == 21 || y == 81 {
                continue;
            }
            assert_eq!(swept(&r.moves, x as f64, y as f64, -1., 3.175), !inside, "bad sweep at {x},{y}");
        }
    }
}
#[test]
fn raster_helix_fits_rounded_walls_and_an_exact_width() {
    // A 6.35 tool + 3.2 helix has exactly one possible Y centre at
    // 9.55 mm. Computing the two endpoints separately can invert them.
    for (height, radius) in [(9.55, 0.), (9.55, 4.), (28., 10.)] {
        for dir in ["climb", "conventional", "both"] {
            let mut j = op(&tray(), 2, json!({"pattern":"raster","entry_type":"helix","pitch":0.5,"helix_diameter":3.2,"direction":dir}));
            let o = &mut j.setups[0].operations[1];
            o.height = height;
            o.floor =
                Some(machining::floor::Floor { body: "Tray".into(), face: "floor".into(), z: 7.4, x: o.px, y: o.py, width: o.width, height, radius });
            let r = review::generate(&j, 2).unwrap().report;
            near(r.min[2], -4.6);
            assert!(r.moves.windows(2).any(|w| w[1].z < w[0].z && (w[1].y - w[0].y).abs() > 0.001));
        }
    }
}

#[test]
fn reject_impossible_floor_geometry_before_generating_laps() {
    for radius in [-1., 20., 1e18] {
        let mut j = op(&tray(), 2, json!({"pattern":"adaptive"}));
        let o = &mut j.setups[0].operations[1];
        o.floor = Some(machining::floor::Floor {
            body: "Tray".into(),
            face: "floor".into(),
            z: 7.4,
            x: o.px,
            y: o.py,
            width: o.width,
            height: o.height,
            radius,
        });
        assert!(j.check().is_err());
    }
}

#[test]
fn invalid_entries_depths_and_load_are_blocked() {
    for mut p in [
        json!({"start_offset":-1.}),
        json!({"end_ref":"stock_bottom"}),
        json!({"clearance":4.}),
        json!({"entry_type":"helix","helix_diameter":9.}),
        json!({"entry_type":"helix","pitch":55.}),
        json!({"pattern":"adaptive","optimal_load":4.}),
        json!({"entry_type":"ramp","ramp":1.}),
    ] {
        p["setup"] = json!("1");
        p["record"] = json!("2");
        p["tool"] = json!("T7");
        assert!(edit::apply(&tray(), "pocket", &p).is_err(), "{p}");
    }
}
#[test]
fn hooks_accept_multiple_blocks_and_never_change_motion() {
    let j = part();
    let expected = review::generate(&j, 1).unwrap();
    let j = apply(&j, "hook", json!({"stage":"after_m","code":3,"block":"(AIR)\nM7\nG4 P0.5"}));
    let j = apply(&j, "hook", json!({"stage":"after_program","code":9,"block":"M9\n(DONE)"}));
    let actual = review::generate(&j, 1).unwrap();
    assert_eq!(actual.report.moves, expected.report.moves);
    assert!(actual.nc.contains("M3\n(AIR)\nM7\nG4 P0.5"));
    assert!(actual.nc.ends_with("M9\n(DONE)\nM30\n"));
    for block in ["G1 X0", "G20", "G91", "M30", "M3", "G4 P1 X3", "(comment) G0 X40", "G54 G55", "G4 P-1", "M5"] {
        assert!(edit::apply(&j, "hook", &json!({"stage":"after_m","code":3,"block":block})).is_err(), "{block}");
    }
}
