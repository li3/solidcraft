//! Regression tests against the exact stock module shipped in the viewport.
#[rustfmt::skip]
#[allow(dead_code)]
#[path = "native/stock.rs"]
mod stock;
use machining::{job::Job, review, viewport};
use stock::{Cut, Playback};

fn model(data: &str) -> Job {
    serde_json::from_str(data).unwrap()
}
fn motions(j: &Job) -> Vec<Cut> {
    let data = viewport::motion(j, true).unwrap();
    assert_eq!(data["skipped"], serde_json::json!([]));
    serde_json::from_value(data["ops"].clone()).unwrap()
}
fn plate_job() -> Job {
    model(include_str!("../examples/plate.json"))
}
fn plate(i: usize) -> Playback {
    Playback::new(motions(&plate_job()), i).unwrap()
}

#[test]
fn stock_matches_the_desktop() {
    if let Ok(src) = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/ui-egui/src/plugin_motion/stock.rs")) {
        assert_eq!(src.replace("\r\n", "\n").trim(), include_str!("native/stock.rs").replace("\r\n", "\n").trim());
    }
}
#[test]
fn selection_and_limits() {
    let mut data = motions(&plate_job());
    assert_eq!(Playback::index(&data, Some((true, 2))), Some(1));
    assert_eq!(Playback::index(&data, Some((false, 3))), Some(2));
    assert!(Playback::index(&data, Some((true, 393))).is_none());
    data[0].stock[0] = 0.;
    assert!(Playback::new(data, 0).is_none());
    let mut p = plate(2);
    p.seek(f64::NAN);
    assert_eq!(p.segment, 0);
    p.seek(p.end() * 0.4375);
    let x = p.position;
    let cells = p.stock.height.clone();
    p.seek(p.end());
    p.seek(p.end() * 0.4375);
    assert_eq!(p.position, x);
    assert_eq!(p.stock.height, cells);
}
#[test]
fn rapids_do_not_remove_stock() {
    let mut ops = motions(&plate_job());
    ops[0].moves = vec![[0., 100., 15., 0.], [100., 100., -10., 0.], [200., 100., -10., 0.]];
    let mut p = Playback::new(ops, 0).unwrap();
    let start = p.stock.height.clone();
    p.seek(p.end());
    assert_eq!(p.stock.height, start);
}

fn h(p: &Playback, x: f64, y: f64) -> f32 {
    let s = &p.stock;
    s.height[(y / s.dy) as usize * s.nx + (x / s.dx) as usize]
}
#[test]
fn material() {
    let mut p = plate(0);
    assert!((h(&p, 10., 12.) - 30.).abs() < 1e-3);
    p.seek(p.end());
    assert!(p.stock.height.iter().all(|v| (*v - 27.).abs() < 1e-3));
    p.choose(1);
    assert!((h(&p, 120., 160.) - 27.).abs() < 1e-3);
    p.seek(p.end());
    assert!(p.stock.height.iter().all(|v| (*v - 24.).abs() < 1e-3));
    p.choose(2);
    assert!((h(&p, 120., 160.) - 24.).abs() < 1e-3);
    p.seek(p.end());
    let tabs = review::generate(&plate_job(), 3).unwrap().report.tabs;
    assert_eq!(tabs.len(), 8);
    for tab in tabs {
        assert!((h(&p, tab[0], tab[1]) - 3.).abs() < 0.001, "{tab:?}");
    }
    assert_eq!(h(&p, 200., 17.), 0.);
    assert_eq!(h(&p, 200., 35.), 24.);
    p.choose(3);
    assert_eq!(h(&p, 0.2, 0.2), 0.);
    assert_eq!(h(&p, 100., 0.5), 24.);
    p.seek(p.end());
    let edge = h(&p, 100., 0.5);
    assert!(edge < 23.);
    p.choose(4);
    assert_eq!(h(&p, 100., 0.5), edge);
    assert_eq!(h(&p, 180., 16.), 24.);
    p.seek(p.end());
    assert!((h(&p, 180., 16.) - 21.).abs() < 0.01);
    p.seek(0.);
    assert_eq!(h(&p, 180., 16.), 24.);
}
#[test]
fn stepped_replay() {
    let mut p = plate(0);
    for i in 0..5 {
        p.choose(i);
        let now = std::time::Instant::now();
        p.seek(p.end());
        let end = p.stock.height.clone();
        println!("replay {} {:?}", i, now.elapsed());
        p.seek(0.);
        for k in 1..=250 {
            p.seek(p.end() * k as f64 / 250.);
        }
        let diff = end.iter().zip(&p.stock.height).map(|(x, y)| (x - y).abs()).fold(0_f32, f32::max);
        println!("incremental error {}", diff);
        assert!(diff < 0.001);
    }
}
#[test]
fn pocket() {
    let ops = motions(&model(include_str!("../examples/tray.json")));
    let mut p = Playback::new(ops, 1).unwrap();
    assert_eq!(h(&p, 50., 30.), 12.);
    p.seek(p.end());
    assert!((h(&p, 50., 30.) - 7.4).abs() < 0.001);
    assert_eq!(h(&p, 15., 30.), 12.);
    assert_eq!(h(&p, 20., 16.), 12.);
    p.seek(0.);
    assert_eq!(h(&p, 50., 30.), 12.);
}
