//! Exercise the actual design pick, both open and closed paths, and part-local XY.
use machining::{
    dialog, edit,
    job::Job,
    review,
    sketch::{self, ProfileMode, Trace},
};
use serde_json::{Value, json};

fn plate() -> Job {
    serde_json::from_str(include_str!("../examples/plate.json")).unwrap()
}
fn channel() -> Value {
    serde_json::from_str(include_str!("channel.json")).unwrap()
}
fn curve(id: &str) -> Value {
    json!({"type":"external_sketch_curve","sketch":5,"id":id})
}
fn on_line(sk: &Value, which: &Value) -> Trace {
    sketch::resolve(sk, which, ProfileMode::OnLine, [0., 0.]).unwrap()
}
fn traced(trace: Trace) -> Job {
    edit::apply(&plate(), "profile", &json!({"setup":"3","record":"5","mode":"on_line","tool":"T4","_resolved_path":trace})).unwrap()
}
fn line(id: &str, a: [f64; 2], b: [f64; 2]) -> Value {
    json!({"id":id,"type":"line","start_at":a,"end_at":b,"construction":false})
}
#[test]
fn native_chain_pick_preserves_every_decoded_move() {
    let actual = on_line(&channel(), &curve("l1"));
    assert_eq!(actual.curves, ["l1", "a2", "l2", "a3", "l3", "a4", "l4", "a1"]);
    assert_eq!(actual.points.len(), 165);
    let loop_pick = on_line(&channel(), &json!({"type":"profile","sketch":5,"index":0}));
    assert_eq!(loop_pick.points, actual.points);
    assert_eq!(loop_pick.index, Some(0));
    let job = traced(actual);
    let op = job.operation(5).unwrap().1;
    assert_eq!(op.kind.key(), "profile");
    assert_eq!(op.mode, ProfileMode::OnLine);
    assert_eq!(job.operation(4).unwrap().1.kind.key(), "edge-finish");
    assert_eq!(job.operation(3).unwrap().1.mode, ProfileMode::Outside);
    let before = review::generate(&plate(), 5).unwrap();
    let after = review::generate(&job, 5).unwrap();
    assert_eq!(after.report.moves.len(), 338);
    assert_eq!(json!(before.report.moves), json!(after.report.moves));
    assert_eq!(after.report.min[2], -3.);
    assert!(job.ready(5).is_err());
    let data = dialog::updates(&job, "profile", &json!({"record":"5"})).unwrap();
    assert_eq!(data["mode"]["default"], "on_line");
    assert_eq!(data["source"]["default"], "saved");
    assert_eq!(data["tool"]["default"], "T4");
    let reopened: Job = serde_json::from_value(json!(job)).unwrap();
    let revived = reopened.operation(5).unwrap().1.trace().unwrap();
    assert!(revived.unchanged(&on_line(&channel(), &revived.pick_value())));
}
#[test]
fn a_single_line_stays_on_the_picked_curve_when_reversed() {
    let tr = sketch::resolve(&channel(), &curve("l1"), ProfileMode::Single, [0., 0.]).unwrap();
    assert_eq!(tr.points, vec![[36., 16.], [324., 16.]]);
    let mut j = traced(tr);
    j.setups[2].operations[1].mode = ProfileMode::Single;
    let check = |j: &Job| {
        let m = review::generate(j, 5).unwrap().report.moves;
        assert!(m.iter().all(|p| (p.y - 16.).abs() < 0.0001 && p.x >= 36. && p.x <= 324.));
        (m[0].x, m.last().unwrap().x)
    };
    assert_eq!(check(&j), (36., 324.));
    j.setups[2].operations[1].cutting.as_mut().unwrap().direction = machining::cutting::Direction::Conventional;
    assert_eq!(check(&j), (324., 36.));
}
#[test]
fn a_ramp_follows_an_open_corner_without_shortcutting() {
    let mut sk = channel();
    sk["curves"] = json!([line("first", [80., 80.], [90., 80.]), line("middle", [90., 120.], [90., 80.]), line("end", [90., 120.], [256., 120.])]);
    let tr = on_line(&sk, &curve("middle"));
    assert_eq!(tr.curves.len(), 3);
    assert!(!tr.closed());
    for reverse in [false, true] {
        let moves = tr.traverse(65., reverse).unwrap();
        for w in moves.windows(2) {
            assert!(tr.contains(sketch::between(w[0].0, w[1].0, 0.5)));
        }
    }
    let job = traced(tr);
    assert!(review::generate(&job, 5).is_ok());
}
#[test]
fn construction_branches_missing_and_tilted_sketches_are_rejected() {
    let mut sk = channel();
    let pick = |sk: &Value, id: &str| sketch::resolve(sk, &curve(id), ProfileMode::OnLine, [0., 0.]);
    assert!(pick(&sk, "l5").is_err());
    assert!(pick(&sk, "gone").is_err());
    sk["curves"] = json!([line("a", [20., 30.], [30., 30.]), line("b", [30., 30.], [35., 45.]), line("c", [30., 30.], [45., 30.])]);
    assert!(pick(&sk, "a").unwrap_err().contains("branches"));
    assert!(sketch::resolve(&sk, &curve("a"), ProfileMode::Single, [0., 0.]).is_ok());
    sk["world_plane"]["x_dir"] = json!([0., 0., 1.]);
    assert!(pick(&sk, "a").unwrap_err().contains("parallel"));
}
#[test]
fn plane_and_work_origin_are_applied_once() {
    let mut sk = channel();
    sk["curves"] = json!([line("a", [20., 30.], [160., 30.])]);
    sk["world_plane"] = json!({"origin":[210.,50.,22.],"x_dir":[0.,1.,0.],"y_dir":[-1.,0.,0.]});
    let path = sketch::resolve(&sk, &curve("a"), ProfileMode::OnLine, [100., 40.]).unwrap();
    assert_eq!(path.points, vec![[80., 30.], [80., 170.]]);
    let mut j = traced(path);
    j.setups[2].stock.origin = machining::job::Origin::Center;
    let r = review::generate(&j, 5).unwrap();
    assert_eq!(r.report.moves[0].x, -100.);
    assert_eq!(r.report.moves[0].y, -90.);
    assert_eq!(r.report.moves[0].z, 15.);
}
#[test]
fn changing_the_sketch_is_detected_even_with_the_same_curve_ids() {
    let mut sk = channel();
    sk["curves"] = json!([line("edge", [50., 30.], [250., 30.])]);
    let first = on_line(&sk, &curve("edge"));
    sk["curves"][0]["end_at"][1] = json!(42.);
    let next = on_line(&sk, &curve("edge"));
    assert!(!first.unchanged(&next));
    let job = traced(next);
    let mut m = review::generate(&job, 5).unwrap().report.moves;
    m[2].y += 0.002;
    assert!(review::verify(&job, 5, m).is_err());
    sk["curves"][0]["start_at"][1] = json!(2.);
    let bad = on_line(&sk, &curve("edge"));
    assert!(edit::apply(&plate(), "profile", &json!({"setup":"3","record":"5","mode":"on_line","tool":"T4","_resolved_path":bad})).is_err());
}
#[test]
fn a_center_cut_profiles_with_a_flat_or_ball_cutter() {
    let mut sk = channel();
    sk["curves"] = json!([line("line", [60., 110.], [300., 170.])]);
    let j = traced(on_line(&sk, &curve("line")));
    let flat = edit::apply(&j, "profile", &json!({"record":"5","setup":"3","tool":"T1","mode":"on_line"})).unwrap();
    assert_eq!(review::generate(&flat, 5).unwrap().report.min[2], -3.);
    assert!(edit::apply(&j, "profile", &json!({"record":"5","setup":"3","tool":"T3","mode":"on_line"})).is_err());
}
